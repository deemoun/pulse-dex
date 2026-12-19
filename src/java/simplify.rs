// SPDX-License-Identifier: GPL-3.0-only
use super::{
    Line, Registers,
    flow::Node::{self, *},
    ty,
};
use std::collections::{BTreeMap, BTreeSet};
type Row = (usize, Node);

pub(super) fn inferred(op: &str) -> Option<String> {
    let (name, rest) = op.split_once(' ')?;
    let base = name.split('/').next()?;
    let descriptor = match base {
        "const-string" => "Ljava/lang/String;",
        "const-class" => "Ljava/lang/Class;",
        "array-length" | "cmp-long" | "cmpg-float" | "cmpl-float" | "cmpg-double"
        | "cmpl-double" => "I",
        "instance-of" | "aget-boolean" => "Z",
        "aget-byte" => "B",
        "aget-short" => "S",
        "aget-char" => "C",
        "const-method-type" => "Ljava/lang/invoke/MethodType;",
        "const-method-handle" => "Ljava/lang/invoke/MethodHandle;",
        "check-cast" | "new-instance" | "new-array" => rest.rsplit_once(',')?.1.trim(),
        _ if name.starts_with("iget") || name.starts_with("sget") => rest.rsplit_once(':')?.1,
        _ if name.starts_with("invoke-direct") && rest.contains("-><init>(") => {
            rest.split_once("},")?.1.trim().split_once("->")?.0
        }
        _ if name.starts_with("invoke-") => rest.rsplit_once(')')?.1,
        _ if name.starts_with("filled-new-array") => rest.rsplit_once(',')?.1.trim(),
        _ => {
            return match base.rsplit_once('-')?.1 {
                t @ ("long" | "int" | "float" | "double" | "char" | "byte" | "short") => {
                    Some(t.into())
                }
                _ => None,
            };
        }
    };
    (descriptor != "V").then(|| ty(descriptor))
}
pub(super) fn local(s: &str) -> bool {
    s.strip_prefix('v')
        .is_some_and(|n| n.parse::<u16>().is_ok())
}
pub(super) fn mentions(text: &str, key: &str) -> bool {
    text.split(|c: char| c != '_' && c != '$' && !c.is_alphanumeric())
        .any(|v| v == key)
}

// Fold only the last write immediately feeding a return. Keep the
// expression on its original line and inside the same protected region.
fn returns(rows: &mut [Row]) {
    if rows.iter().any(|(_, node)| match node {
        Raw(_) | Dispatch(_) | Jump(_) | Label(_) | Branch { .. } => true,
        Handler(s) => !s.starts_with("catch "),
        _ => false,
    }) {
        return;
    }
    for i in 1..rows.len() {
        let Code(ret) = &rows[i].1 else {
            continue;
        };
        if !ret.starts_with("return ") {
            continue;
        }
        let j = if i >= 2
            && matches!(rows[i - 1].1, Skip)
            && matches!(rows.get(i + 1), Some((_, Handler(_))))
        {
            i - 2
        } else {
            i - 1
        };
        let Code(assign) = &rows[j].1 else {
            continue;
        };
        if let Some((key, rhs)) = assign.split_once(" = ")
            && local(key)
            && ret == &format!("return {key};")
        {
            rows[j].1 = Code(format!("return {rhs}"));
            rows[i].1 = Skip;
        }
    }
}

pub(super) fn references(node: &Node, key: &str) -> bool {
    match node {
        Code(s) | Open(s) | Handler(s) | Close(s) | Raw(s) | Dispatch(s) => mentions(s, key),
        Branch { test, .. } => mentions(test, key),
        _ => false,
    }
}

fn integer(s: &str) -> Option<i32> {
    let s = s.trim_end_matches(';');
    if let Some(hex) = s.strip_prefix("0x") {
        i32::from_str_radix(hex, 16).ok()
    } else if let Some(hex) = s.strip_prefix("-0x") {
        i32::from_str_radix(hex, 16).ok()?.checked_neg()
    } else {
        s.parse().ok()
    }
}
fn counted(rows: &mut [Row], regs: &Registers) {
    let mut stack = Vec::new();
    for end in 0..rows.len() {
        match &rows[end].1 {
            Open(_) => {
                stack.push(end);
                continue;
            }
            Close(_) => {}
            _ => continue,
        }
        let Some(start) = stack.pop() else {
            continue;
        };
        // Skip debug-only anchors on either side without moving the
        // initializer or update across any executable statement.
        let Some(init_at) = (0..start).rev().find(|&i| !matches!(rows[i].1, Skip)) else {
            continue;
        };
        let Some(step_at) = (start + 1..end).rev().find(|&i| !matches!(rows[i].1, Skip)) else {
            continue;
        };
        let (Code(init), Open(test), Code(update)) =
            (&rows[init_at].1, &rows[start].1, &rows[step_at].1)
        else {
            continue;
        };
        let Some(cond) = test
            .strip_prefix("while (")
            .and_then(|s| s.strip_suffix(')'))
        else {
            continue;
        };
        let Some((key, initial)) = init.split_once(" = ") else {
            continue;
        };
        if !local(key) || integer(initial).is_none() || !mentions(cond, key) {
            continue;
        }
        let Some(step) = update
            .strip_prefix(key)
            .and_then(|s| s.strip_prefix(" = "))
            .and_then(|s| s.strip_prefix(key))
            .and_then(|s| {
                s.strip_prefix(" + ")
                    .and_then(integer)
                    .or_else(|| s.strip_prefix(" - ").and_then(integer)?.checked_neg())
            })
        else {
            continue;
        };
        let step = match step {
            0 => continue,
            1 => "++".to_string(),
            -1 => "--".to_string(),
            n if n > 0 => format!(" += {n}"),
            n => format!(" -= {}", n.unsigned_abs()),
        };
        if rows[start + 1..step_at].iter().any(|(_, n)| {
            !matches!(n, Code(_) | Skip | Else)
                && !matches!(n, Open(h) if h.starts_with("if ("))
                && !matches!(n, Close(s) if s.is_empty())
                || matches!(n, Code(s) if s.ends_with("continue;"))
        }) {
            continue;
        }
        let scoped = !rows[..init_at]
            .iter()
            .chain(&rows[end + 1..])
            .any(|(_, n)| references(n, key));
        let declaration = if scoped { "int " } else { "" };
        let head = format!("for ({declaration}{init} {cond}; {key}{step})");
        let key = key.to_owned();
        rows[init_at].1 = Skip;
        let name = "index";
        let rename = scoped
            && !regs.names.values().any(|v| v == name)
            && !rows.iter().any(|(_, n)| references(n, name));
        rows[start].1 = Open(head);
        if rename {
            let names = BTreeMap::from([(key, name.to_owned())]);
            for (_, node) in &mut rows[start..step_at] {
                if let Open(s) | Code(s) = node {
                    *s = super::values::rename(s, &names)
                }
            }
        }
        rows[step_at].1 = Skip;
    }
}

pub(super) fn apply(
    rows: &mut [Row],
    regs: &Registers,
    ops: &[Line],
    mut hints: BTreeMap<usize, String>,
) {
    returns(rows);
    counted(rows, regs);
    let mut int_accumulators = BTreeSet::new();

    for &(n, s) in ops {
        if let Some((op, args)) = s.split_once(' ')
            && op.ends_with("-int/2addr")
            && let Some((dst, _)) = args.split_once(',')
        {
            int_accumulators.insert(regs.get(dst.trim()));
        }
        if let Some(t) = inferred(s)
            && t != "void"
        {
            hints.insert(n, t);
        }
    }
    if rows.len() <= 4096 {
        kotlin_checks(rows);
        propagate(rows, regs, &mut hints);
        ternaries(rows, &mut hints);
    }
    // Only declare locals with one assignment, before any branch. A DEX
    // register can hold unrelated types at different program points.
    let mut once = BTreeSet::new();
    let mut reused = BTreeSet::new();
    for (_, node) in rows.iter() {
        if let Code(s) = node
            && let Some((key, _)) = s.split_once(" = ")
            && !once.insert(key.to_owned())
        {
            reused.insert(key.to_owned());
        }
    }
    super::values::split(rows, regs, &hints);
    let mut seen = BTreeSet::new();
    for (line, node) in rows {
        if matches!(node, Skip) {
            continue;
        }
        let Code(text) = node else {
            break;
        };
        if let Some((key, rhs)) = text.split_once(" = ")
            && !reused.contains(key)
            && !seen.contains(key)
            && (local(key)
                || regs
                    .names
                    .iter()
                    .any(|(k, v)| k.starts_with('v') && v == key))
            && !mentions(rhs, key)
            && let Some(t) = hints.get(line).map(String::as_str).or_else(|| {
                (int_accumulators.contains(key) && rhs.trim_end_matches(';').parse::<i32>().is_ok())
                    .then_some("int")
            })
        {
            *text = format!("{t} {text}");
        }
        for token in text
            .split(|c: char| c != '_' && !c.is_alphanumeric())
            .filter(|v| !v.is_empty())
        {
            seen.insert(token.to_owned());
        }
    }
}

// Only collapse a diamond whose two paths contain one assignment to the
// same synthetic local. Keep debug-named writes visible to the reader.
fn ternaries(rows: &mut [Row], hints: &mut BTreeMap<usize, String>) {
    let mut stack = Vec::new();
    for end in 0..rows.len() {
        match &rows[end].1 {
            Open(_) => {
                stack.push(end);
                continue;
            }
            Close(s) if s.is_empty() => {}
            Close(_) => {
                stack.pop();
                continue;
            }
            _ => continue,
        }
        let Some(i) = stack.pop() else { continue };
        let Open(head) = &rows[i].1 else { continue };
        let Some(test) = head.strip_prefix("if (").and_then(|s| s.strip_suffix(')')) else {
            continue;
        };
        let mut active = rows[i + 1..end].iter().filter(|(_, n)| !matches!(n, Skip));
        let (Some((left, Code(a))), Some((_, Else)), Some((right, Code(b))), None) =
            (active.next(), active.next(), active.next(), active.next())
        else {
            continue;
        };
        let (Some((k, x)), Some((l, y))) = (
            a.strip_suffix(';').and_then(|s| s.split_once(" = ")),
            b.strip_suffix(';').and_then(|s| s.split_once(" = ")),
        ) else {
            continue;
        };
        if k != l
            || !local(k)
            || x.contains(" ? ")
            || y.contains(" ? ")
            || test.len() + x.len() + y.len() > 512
        {
            continue;
        }
        let text = format!("{k} = ({test}) ? {x} : {y};");
        if let Some(t) = hints.get(left)
            && Some(t) == hints.get(right)
        {
            hints.insert(rows[i].0, t.clone());
        }
        rows[i].1 = Code(text);
        for (_, node) in &mut rows[i + 1..=end] {
            *node = Skip
        }
    }
}

// Propagate only along the straight-line prefix. A label, a compound
// write or an unknown instruction invalidates our assumptions.
fn propagate(rows: &[Row], regs: &Registers, hints: &mut BTreeMap<usize, String>) {
    let mut known = regs.types.clone();
    for (line, node) in rows {
        if matches!(node, Skip) {
            continue;
        }
        let Code(s) = node else { break };
        let Some((dst, rhs)) = s.strip_suffix(';').and_then(|s| s.split_once(" = ")) else {
            break;
        };
        if !local(dst) && !regs.names.values().any(|v| v == dst) {
            continue;
        }
        let allocation = rhs
            .strip_prefix("new ")
            .and_then(|s| s.split_once('('))
            .map(|(name, _)| name.to_owned())
            .filter(|s| !s.contains('['));
        // A conditional with two known operands of the same type preserves it.
        let branch_type = || {
            let (_, arms) = rhs.split_once(" ? ")?;
            let (yes, no) = arms.split_once(" : ")?;
            let (left, right) = (known.get(yes)?, known.get(no)?);
            (left == right).then(|| left.clone())
        };
        let inferred = allocation
            .or_else(branch_type)
            .or_else(|| hints.get(line).cloned())
            .or_else(|| known.get(rhs).cloned())
            .or_else(|| {
                let (arr, index) = rhs.split_once('[')?;
                if !index.ends_with(']') || index.contains('[') {
                    return None;
                }
                Some(known.get(arr)?.strip_suffix("[]")?.to_string())
            });
        if let Some(t) = inferred {
            hints.insert(*line, t.clone());
            known.insert(dst.to_owned(), t);
        } else {
            known.remove(dst);
        }
    }
}

// Kotlin frequently materializes a source name in a short-lived register.
// Keep the exact check (including its exception type) and inline only the
// string literal when no later instruction can observe that register.
fn kotlin_checks(rows: &mut [Row]) {
    for i in 1..rows.len() {
        let (Code(load), Code(call)) = (&rows[i - 1].1, &rows[i].1) else {
            continue;
        };
        if !call.starts_with("Intrinsics.check") {
            continue;
        }
        let Some((tmp, literal)) = load.strip_suffix(';').and_then(|s| s.split_once(" = ")) else {
            continue;
        };
        if !local(tmp) || !literal.starts_with('"') || !literal.ends_with('"') {
            continue;
        }
        let Some(prefix) = call.strip_suffix(&format!(", {tmp});")) else {
            continue;
        };
        if mentions(prefix, tmp) {
            continue;
        }
        let dead = rows[i + 1..]
            .iter()
            .find_map(|(_, n)| match n {
                Code(s)
                    if s.split_once(" = ")
                        .is_some_and(|(dst, rhs)| dst == tmp && !mentions(rhs, tmp)) =>
                {
                    Some(true)
                }
                Code(s) if mentions(s, tmp) => Some(false),
                Code(s)
                    if s == "return;" || s.starts_with("return ") || s.starts_with("throw ") =>
                {
                    Some(true)
                }
                Code(_) | Skip => None,
                _ => Some(false),
            })
            .unwrap_or(true);
        if dead {
            rows[i].1 = Code(format!("{prefix}, {literal});"));
            rows[i - 1].1 = Skip;
        }
    }
}
