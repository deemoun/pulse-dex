// SPDX-License-Identifier: GPL-3.0-only
//! Expressions for the integral Dalvik subset. Other expressions stay
//! opaque, especially invokes, field reads, casts, and array accesses.
use super::{
    Line,
    flow::Node::{self, *},
    simplify::local,
};
use std::collections::{HashMap, HashSet};
type Row = (usize, Node);

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Expr {
    Int(i32),
    Name(String),
    Unary(&'static str, Box<Expr>),
    Binary(String, Box<Expr>, Box<Expr>),
}
pub(super) fn number(s: &str) -> Option<i32> {
    if let Some(n) = s.strip_prefix("0x") {
        return u32::from_str_radix(n, 16).ok().map(|v| v as i32);
    }
    if let Some(n) = s.strip_prefix("-0x") {
        return i32::try_from(-i64::from_str_radix(n, 16).ok()?).ok();
    }
    s.parse().ok()
}
impl Expr {
    pub(super) fn stable(&self, check: &impl Fn(&str) -> bool) -> bool {
        match self {
            Self::Int(_) => true,
            Self::Name(s) => check(s),
            Self::Unary(_, a) => a.stable(check),
            Self::Binary(_, a, b) => a.stable(check) && b.stable(check),
        }
    }
    fn atom(s: &str) -> Self {
        number(s).map_or_else(|| Self::Name(s.to_owned()), Self::Int)
    }
    pub(super) fn mentions(&self, dst: &str) -> bool {
        match self {
            Self::Int(_) => false,
            Self::Name(n) => n == dst,
            Self::Unary(_, x) => x.mentions(dst),
            Self::Binary(_, x, y) => x.mentions(dst) || y.mentions(dst),
        }
    }
    pub(super) fn safe_cost(&self) -> usize {
        match self {
            Self::Int(_) | Self::Name(_) => 1,
            Self::Unary(_, x) => 1 + x.safe_cost(),
            Self::Binary(op, x, y) if op != "/" && op != "%" => 1 + x.safe_cost() + y.safe_cost(),
            _ => 100,
        }
    }
    fn eval(&self) -> Option<i32> {
        match self {
            Self::Int(n) => Some(*n),
            Self::Name(_) => None,
            Self::Unary("-", x) => Some(x.eval()?.wrapping_neg()),
            Self::Unary("~", x) => Some(!x.eval()?),
            Self::Unary(..) => None,
            Self::Binary(op, x, y) => {
                let (a, b) = (x.eval()?, y.eval()?);
                Some(match op.as_str() {
                    "+" => a.wrapping_add(b),
                    "-" => a.wrapping_sub(b),
                    "*" => a.wrapping_mul(b),
                    "/" if b != 0 => a.wrapping_div(b),
                    "%" if b != 0 => a.wrapping_rem(b),
                    "<<" => a.wrapping_shl(b as u32),
                    ">>" => a.wrapping_shr(b as u32),
                    ">>>" => (a as u32).wrapping_shr(b as u32) as i32,
                    "&" => a & b,
                    "|" => a | b,
                    "^" => a ^ b,
                    _ => return None,
                })
            }
        }
    }
    pub(super) fn print(&self) -> String {
        if let Some(v) = self.eval() {
            return v.to_string();
        }
        match self {
            Self::Name(n) => n.clone(),
            Self::Unary(op, x) => format!("{op}({})", x.print()),
            Self::Binary(op, x, y) => format!("{} {op} {}", x.operand(), y.operand()),
            Self::Int(_) => unreachable!(),
        }
    }
    fn operand(&self) -> String {
        if matches!(self, Self::Binary(..)) && self.eval().is_none() {
            format!("({})", self.print())
        } else {
            self.print()
        }
    }
}
fn simple(s: &str) -> Option<(&str, &str)> {
    let (dst, rhs) = s.strip_suffix(';')?.split_once(" = ")?;
    if dst.is_empty()
        || !dst
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
    {
        return None;
    }
    Some((dst, rhs))
}
fn integer(op: &str) -> bool {
    op.split('/')
        .next()
        .is_some_and(|s| s.ends_with("-int") && !s.contains("-to-"))
}
fn movable(op: &str) -> bool {
    op != "const/high16" && matches!(op.split('/').next(), Some("move" | "move-object" | "const"))
}
pub(super) fn pure(op: &str) -> bool {
    movable(op) || integer(op) && !op.starts_with("div-") && !op.starts_with("rem-")
}
fn assignment(s: &str) -> Option<&str> {
    let mut words = s.split_whitespace();
    let key = words.next()?;
    words.next()?.ends_with('=').then_some(key)
}
pub(super) fn optimize(rows: &mut [Row], ops: &[Line]) {
    if rows.len() > 4096
        || ops
            .iter()
            .any(|(_, s)| s.contains("wide") || s.contains("-long") || s.contains("-double"))
        || rows.iter().any(|(_, n)| matches!(n, Raw(_) | Dispatch(_)))
        || !ops.iter().any(|(_, op)| {
            op.starts_with("move ")
                || op.starts_with("move-object ")
                || op.contains("-int")
                || op.starts_with("const/")
        })
    {
        return;
    }
    let source: HashMap<_, _> = ops.iter().copied().collect();
    let mut facts = HashMap::<String, Expr>::new();
    for (line, node) in rows.iter_mut() {
        let Code(s) = node else {
            facts.clear();
            continue;
        };
        let Some(op) = source.get(line).and_then(|s| s.split_whitespace().next()) else {
            facts.clear();
            continue;
        };
        let Some((dst, rhs)) = simple(s) else {
            if let Some(w) = assignment(s) {
                invalidate(&mut facts, w)
            }
            if let Some(k) = s.strip_prefix("return ").and_then(|s| s.strip_suffix(';'))
                && let Some(Expr::Name(n)) = facts.get(k)
            {
                *s = format!("return {n};")
            }
            continue;
        };
        let dst = dst.to_owned();
        let atom = |s: &str| facts.get(s).cloned().unwrap_or_else(|| Expr::atom(s));
        let expr = if integer(op) {
            if matches!(op, "neg-int" | "not-int") {
                Some(Expr::Unary(
                    if op == "neg-int" { "-" } else { "~" },
                    Box::new(atom(&rhs[1..])),
                ))
            } else {
                let mut words = rhs.split_whitespace();
                match (words.next(), words.next(), words.next(), words.next()) {
                    (Some(a), Some(operator), Some(b), None) => Some(Expr::Binary(
                        operator.into(),
                        Box::new(atom(a)),
                        Box::new(atom(b)),
                    )),
                    _ => None,
                }
            }
        } else if movable(op) && local(&dst) {
            Some(atom(rhs))
        } else {
            None
        };
        if let Some(e) = &expr
            && integer(op)
            && (e.eval().is_some() || rhs.split_whitespace().any(|v| facts.contains_key(v)))
        {
            *s = format!("{dst} = {};", e.print())
        }
        invalidate(&mut facts, &dst);
        if let Some(e) = expr
            && local(&dst)
            && facts.len() < 128
        {
            if let Some(v) = e.eval() {
                facts.insert(dst, Expr::Int(v));
            } else if !e.mentions(&dst)
                && e.safe_cost() <= 9
                && !matches!(&e,Expr::Name(src) if !src.chars().all(|c|c.is_alphanumeric()||c=='_'||c=='$'))
            {
                facts.insert(dst, e);
            }
        }
    }
    // Backward liveness within a block. Unknown exits keep every value alive.
    let mut live = HashSet::new();
    let mut killed = HashSet::new();
    let mut terminal = false;
    for (line, n) in rows.iter_mut().rev() {
        let Code(s) = n else {
            live.clear();
            killed.clear();
            terminal = false;
            continue;
        };
        if s == "return;" || s.starts_with("return ") || s.starts_with("throw ") {
            terminal = true;
            live.clear();
            killed.clear()
        }
        let mut read = s.as_str();
        if let Some((dst, rhs)) = simple(s)
            && local(dst)
        {
            if (terminal || killed.contains(dst))
                && !live.contains(dst)
                && source
                    .get(line)
                    .and_then(|s| s.split_whitespace().next())
                    .is_some_and(pure)
            {
                *n = Skip;
                continue;
            }
            killed.insert(dst.to_owned());
            live.remove(dst);
            read = rhs;
        }
        for w in read
            .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '$')
            .filter(|s| local(s))
        {
            live.insert(w.to_owned());
        }
    }
}
fn invalidate(facts: &mut HashMap<String, Expr>, dst: &str) {
    facts.retain(|key, e| key != dst && !e.mentions(dst))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn integer_semantics() {
        let result = |op: &str, a, b| {
            Expr::Binary(op.into(), Box::new(Expr::Int(a)), Box::new(Expr::Int(b))).eval()
        };
        assert_eq!(result("+", i32::MAX, 1), Some(i32::MIN));
        assert_eq!(result("/", i32::MIN, -1), Some(i32::MIN));
        assert_eq!(result(">>>", -1, 33), Some(i32::MAX));
        assert_eq!(result("<<", 1, 32), Some(1));
        assert_eq!(result("/", 42, 0), None);
        assert_eq!(result("%", 42, 0), None);
    }
    #[test]
    fn invalidation_reaches_nested_operands() {
        let mut facts = HashMap::from([(
            "v2".into(),
            Expr::Binary(
                "+".into(),
                Box::new(Expr::Name("arg0".into())),
                Box::new(Expr::Int(1)),
            ),
        )]);
        invalidate(&mut facts, "arg0");
        assert!(facts.is_empty());
    }
}
