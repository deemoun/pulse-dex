// SPDX-License-Identifier: GPL-3.0-only
//! Java primary expressions lowered from the renderer's single-instruction
//! syntax. Only inline at the first evaluated use, never through a branch.
use super::{
    flow::Node::{self, *},
    live,
};
type Row = (usize, Node);
#[derive(Debug)]
enum Primary {
    Name(String),
    Field(Box<Self>, String),
    Index(Box<Self>, Box<Self>),
    Invoke(Box<Self>, String, Vec<Self>),
    Construct(String, Vec<Self>),
    Array(String, Box<Self>, String),
    Cast(String, Box<Self>),
}
fn ident(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
}
fn path(s: &str) -> bool {
    s.split('.').all(ident)
}
impl Primary {
    fn name(s: &str) -> Option<Self> {
        path(s).then(|| Self::Name(s.into()))
    }
    fn parse(s: &str) -> Option<Self> {
        if let Some(rest) = s.strip_prefix('(') {
            let (ty, var) = rest.split_once(") ")?;
            if !path(ty.trim_end_matches("[]")) {
                return None;
            }
            return Some(Self::Cast(ty.into(), Box::new(Self::name(var)?)));
        }
        let new = s.starts_with("new ");
        let s = s.strip_prefix("new ").unwrap_or(s);
        if let Some((base, tail)) = s.split_once('[') {
            let (index, suffix) = tail.split_once(']')?;
            let index = Box::new(Self::name(index)?);
            if new && path(base) && suffix.trim_end_matches("[]").is_empty() {
                return Some(Self::Array(base.into(), index, suffix.into()));
            }
            if new || !suffix.is_empty() {
                return None;
            }
            return Some(Self::Index(Box::new(Self::name(base)?), index));
        }
        if let Some((base, args)) = s.strip_suffix(')').and_then(|s| s.split_once('(')) {
            let args = if args.is_empty() {
                vec![]
            } else {
                args.split(", ").map(Self::name).collect::<Option<_>>()?
            };
            if new {
                return path(base).then(|| Self::Construct(base.into(), args));
            }
            let (obj, method) = base.rsplit_once('.')?;
            if !ident(method) {
                return None;
            }
            return Some(Self::Invoke(
                Box::new(Self::name(obj)?),
                method.into(),
                args,
            ));
        }
        let (obj, field) = s.rsplit_once('.')?;
        if new || !ident(field) {
            return None;
        }
        Some(Self::Field(Box::new(Self::name(obj)?), field.into()))
    }
    fn slot(&mut self, key: &str) -> Option<&mut Self> {
        match self {
            Self::Name(n) if n == key => Some(self),
            Self::Field(obj, _) | Self::Cast(_, obj) | Self::Array(_, obj, _) => obj.slot(key),
            Self::Index(obj, index) => {
                if matches!(obj.as_ref(),Self::Name(n) if n!=key && ident(n)) {
                    index.slot(key)
                } else {
                    obj.slot(key)
                }
            }
            Self::Invoke(obj, _, args) => {
                if matches!(obj.as_ref(),Self::Name(n) if n!=key && ident(n)) {
                    // Earlier operands must be simple local reads. A field or
                    // nested call could throw before the moved expression.
                    for arg in args {
                        if matches!(arg,Self::Name(n) if n!=key && ident(n)) {
                            continue;
                        }
                        return arg.slot(key);
                    }
                    None
                } else {
                    obj.slot(key)
                }
            }
            _ => None,
        }
    }
    fn print(&self) -> String {
        let join = |args: &[Self]| args.iter().map(Self::print).collect::<Vec<_>>().join(", ");
        match self {
            Self::Name(n) => n.clone(),
            Self::Field(obj, f) => format!("{}.{f}", obj.receiver()),
            Self::Index(obj, i) => format!("{}[{}]", obj.receiver(), i.print()),
            Self::Invoke(obj, m, args) => format!("{}.{m}({})", obj.receiver(), join(args)),
            Self::Construct(t, args) => format!("new {t}({})", join(args)),
            Self::Array(t, i, more) => format!("new {t}[{}]{more}", i.print()),
            Self::Cast(t, x) => format!("({t}) {}", x.print()),
        }
    }
    fn receiver(&self) -> String {
        if matches!(self, Self::Cast(..) | Self::Array(..)) {
            format!("({})", self.print())
        } else {
            self.print()
        }
    }
}

fn parts(s: &str) -> Option<(&str, &str)> {
    let s = s.strip_suffix(';')?;
    if let Some((lhs, rhs)) = s.split_once(" = ") {
        return (ident(lhs)
            || lhs
                .split_once('.')
                .is_some_and(|(obj, field)| ident(obj) && ident(field)))
        .then_some((lhs, rhs));
    }
    if let Some(value) = s.strip_prefix("return ") {
        return Some(("return", value));
    }
    Some(("", s))
}
pub(super) fn fuse(rows: &mut [Row], live: &[u128], bank: u16) {
    // Leave iterator protocols intact for enhanced-for recognition.
    if rows.iter().any(|(_, n)| {
        matches!(n, Raw(_) | Dispatch(_)) || matches!(n,Code(s) if s.contains(".hasNext()"))
    }) {
        return;
    }
    // Keep the final conversion visible to the concatenation pass.
    let builder = rows
        .iter()
        .any(|(_, n)| matches!(n,Code(s) if s.contains("new java.lang.StringBuilder(")));
    let mut pending = None;
    for i in 1..rows.len() {
        let prev = pending.take();
        let (Code(a), Code(b)) = (&rows[i - 1].1, &rows[i].1) else {
            continue;
        };
        let (Some((key, value)), Some((dest, expr))) = (parts(a), parts(b)) else {
            continue;
        };
        let mask = live::bit(key, bank);
        if mask == 0
            || dest.split_once('.').is_some_and(|(obj, _)| obj == key)
            || key == "return"
            || (key != dest && live[i] & mask != 0)
            || value.len() + expr.len() > 300
            || builder && value.ends_with(".toString()")
            || value.contains("StringBuilder")
            || expr.contains(".append(")
            || value.contains(".append(")
            || value.contains(".iterator(")
            || expr.contains(".hasNext(")
            || expr
                .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
                .filter(|s| *s == key)
                .count()
                != 1
        {
            continue;
        }
        let Some(mut tree) = Primary::parse(expr) else {
            continue;
        };
        let Some(slot) = tree.slot(key) else { continue };
        let Some(replacement) = prev.or_else(|| Primary::parse(value)) else {
            continue;
        };
        *slot = replacement;
        let rendered = tree.print();
        let merged = Code(if dest == "return" {
            format!("return {rendered};")
        } else if dest.is_empty() {
            format!("{rendered};")
        } else {
            format!("{dest} = {rendered};")
        });
        pending = (dest != "return" && ident(dest)).then_some(tree);
        rows[i - 1].1 = Skip;
        rows[i].1 = merged;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_reads_keep_order_and_parentheses() {
        let mut rows = vec![
            (1, Code("v0 = new Item(arg0);".into())),
            (2, Code("v0 = v0.items;".into())),
            (3, Code("v0 = v0[arg1];".into())),
            (4, Code("v0 = (Widget) v0;".into())),
            (5, Code("v1 = v0.name();".into())),
        ];
        fuse(&mut rows, &[0; 5], 0);
        assert!(
            matches!(&rows[4].1,Code(s) if s=="v1 = ((Widget) new Item(arg0).items[arg1]).name();")
        );
        let mut a = Primary::parse("new int[v0]").unwrap();
        *a.slot("v0").unwrap() = Primary::parse("x.count()").unwrap();
        assert_eq!(a.print(), "new int[x.count()]");
    }
    #[test]
    fn later_argument_preserves_evaluation_order() {
        let mut rows = vec![
            (1, Code("v0 = x.next();".into())),
            (2, Code("x.test(arg0, v0);".into())),
        ];
        fuse(&mut rows, &[1, 0], 0);
        assert!(matches!(&rows[1].1,Code(s) if s=="x.test(arg0, x.next());"));
        rows[0].1 = Code("v0 = x.next();".into());
        rows[1].1 = Code("x.test(arg0.field, v0);".into());
        fuse(&mut rows, &[1, 0], 0);
        assert!(matches!(rows[0].1, Code(_)));
    }
    #[test]
    fn field_store_and_return_do_not_repeat_receiver() {
        for (last, want) in [
            ("this.item = v0.get();", "this.item = x.next().get();"),
            ("return v0.field;", "return x.next().field;"),
        ] {
            let mut rows = vec![(1, Code("v0 = x.next();".into())), (2, Code(last.into()))];
            fuse(&mut rows, &[1, 0], 0);
            assert!(matches!(&rows[1].1,Code(s) if s==want));
        }
        let mut rows = vec![
            (1, Code("v0 = x.next();".into())),
            (2, Code("v0.item = v0.get();".into())),
        ];
        fuse(&mut rows, &[1, 0], 0);
        assert!(matches!(rows[0].1, Code(_)));
    }
    #[test]
    fn repeated_or_live_call_is_not_copied() {
        for (second, mask) in [("x.test(v0, v0);", 0), ("x.test(v0);", 1)] {
            let mut rows = vec![(1, Code("v0 = x.next();".into())), (2, Code(second.into()))];
            fuse(&mut rows, &[1, mask], 0);
            assert!(matches!(rows[0].1, Code(_)));
        }
    }
}
