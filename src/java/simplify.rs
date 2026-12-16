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
        "instance-of" => "Z",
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
fn local(s: &str) -> bool {
    s.strip_prefix('v')
        .is_some_and(|n| n.parse::<u16>().is_ok())
}
fn mentions(text: &str, key: &str) -> bool {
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

fn references(node: &Node, key: &str) -> bool {
    match node {
        Code(s) | Open(s) | Handler(s) | Close(s) | Raw(s) | Dispatch(s) => mentions(s, key),
        Branch { test, .. } => mentions(test, key),
        _ => false,
    }
}

fn counted(rows: &mut [Row]) {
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
        if start < 2
            || end <= start + 2
            || !matches!(rows[start - 1].1, Skip)
            || !matches!(rows[end - 1].1, Skip)
        {
            continue;
        }
        let (Code(init), Open(test), Code(update)) =
            (&rows[start - 2].1, &rows[start].1, &rows[end - 2].1)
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
        if !local(key)
            || initial.trim_end_matches(';').parse::<i32>().is_err()
            || !mentions(cond, key)
        {
            continue;
        }
        let step = if update == &format!("{key} = {key} + 1;") {
            "++"
        } else if update == &format!("{key} = {key} - 1;")
            || update == &format!("{key} = {key} + -1;")
        {
            "--"
        } else {
            continue;
        };
        if rows[start + 1..end - 2]
            .iter()
            .any(|(_, n)| !matches!(n, Code(_) | Skip))
        {
            continue;
        }
        let scoped = !rows[..start - 2]
            .iter()
            .chain(&rows[end + 1..])
            .any(|(_, n)| references(n, key));
        let declaration = if scoped { "int " } else { "" };
        let head = format!("for ({declaration}{init} {cond}; {key}{step})");
        rows[start - 2].1 = Skip;
        rows[start].1 = Open(head);
        rows[end - 2].1 = Skip;
    }
}

pub(super) fn apply(rows: &mut [Row], regs: &Registers, ops: &[Line]) {
    returns(rows);
    counted(rows);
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
    let mut int_accumulators = BTreeSet::new();
    let mut hints = BTreeMap::new();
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
