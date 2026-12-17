// SPDX-License-Identifier: GPL-3.0-only
use super::{Line, Registers};
use std::collections::HashMap;
use std::fmt::Write;

fn key(text: &str) -> Option<i32> {
    match text.strip_prefix("0x") {
        Some(hex) => Some(u32::from_str_radix(hex, 16).ok()? as i32),
        None => text.parse().ok(),
    }
}

fn dispatch(op: &str, reg: &str, block: &[Line]) -> Option<String> {
    let header = block.first()?.1;
    let data = &block[1..];
    if op == "fill-array-data" {
        let width = key(header.strip_prefix(".array-data ")?)?;
        let mut text = format!("fillArrayData({reg}, {width}, {{\n");
        for &(_, line) in data {
            writeln!(
                text,
                "    {},",
                line.split_whitespace().collect::<Vec<_>>().join(", ")
            )
            .ok()?;
        }
        text.push_str("});");
        return Some(text);
    }
    let mut text = format!("switch ({reg}) {{\n");
    for (i, &(_, line)) in data.iter().enumerate() {
        let (value, label) = match op {
            "packed-switch" => {
                let base = key(header.strip_prefix(".packed-switch ")?)?;
                (base.checked_add(i.try_into().ok()?)?, line)
            }
            "sparse-switch" if header == ".sparse-switch" => {
                let (k, label) = line.split_once(" -> ")?;
                (key(k)?, label)
            }
            _ => return None,
        };
        writeln!(text, "    case {value}: goto {};", label.strip_prefix(':')?).ok()?;
    }
    text.push_str("    default: break;\n}");
    Some(text)
}

// Replace a single-user data table with dispatch at the instruction.
// Destinations remain explicit so shared cases and fall-through stay visible.
pub(super) fn collect(ops: &[Line], regs: &Registers) -> HashMap<usize, Option<String>> {
    let mut users = HashMap::new();
    let mut result = HashMap::new();
    for (i, &(_, line)) in ops.iter().enumerate() {
        if let Some((op, args)) = line.split_once(' ')
            && matches!(op, "packed-switch" | "sparse-switch" | "fill-array-data")
            && let Some((r, label)) = args.split_once(',')
        {
            users
                .entry(label.trim())
                .and_modify(|v| *v = None)
                .or_insert(Some((i, op, r)));
        }
    }
    if users.is_empty() {
        return result;
    }
    for (i, &(_, label)) in ops.iter().enumerate() {
        let Some(Some((site, op, r))) = users.remove(label) else {
            continue;
        };
        let end = match op {
            "packed-switch" => ".end packed-switch",
            "sparse-switch" => ".end sparse-switch",
            _ => ".end array-data",
        };
        if let Some(n) = ops[i + 1..].iter().position(|(_, s)| *s == end)
            && let Some(text) = dispatch(op, &regs.get(r), &ops[i + 1..i + 1 + n])
        {
            result.insert(site, Some(text));
            for j in i..=i + 1 + n {
                result.insert(j, None);
            }
        }
    }
    result
}

// Convert a private dispatch table into blocks in bytecode order. Keep
// shared/falling-through case labels. Never move the default body.
pub(super) fn structure(rows: &mut Vec<(usize, super::flow::Node)>) -> Option<()> {
    use super::flow::Node::*;
    if rows.len() > 4096 || rows.iter().any(|(_, n)| matches!(n, Raw(_))) {
        return None;
    }
    let mut found = false;
    // Work backwards so a completed inner switch becomes an ordinary
    // balanced scope inside its parent. Later splices preserve earlier indices.
    let indices: Vec<_> = rows
        .iter()
        .enumerate()
        .filter_map(|(i, (_, n))| matches!(n,Dispatch(s) if s.starts_with("switch (")).then_some(i))
        .collect();
    if indices.len() > 64 {
        return None;
    }
    for at in indices.into_iter().rev() {
        found |= single(rows, at).is_some();
    }
    found.then_some(())
}

fn single(rows: &mut Vec<(usize, super::flow::Node)>, at: usize) -> Option<()> {
    use super::flow::Node::*;
    let Dispatch(table) = &rows.get(at)?.1 else {
        return None;
    };
    let mut foreign = std::collections::HashSet::new();
    for (i, (_, node)) in rows.iter().enumerate() {
        if i != at
            && let Dispatch(s) = node
        {
            for line in s.lines() {
                if let Some((_, target)) = line.split_once(": goto ") {
                    foreign.insert(target.strip_suffix(';')?);
                }
            }
        }
    }
    let mut lines = table.lines();
    let header = lines.next()?.strip_suffix(" {")?;
    if !header.starts_with("switch (") {
        return None;
    }
    let mut cases = HashMap::<&str, Vec<&str>>::new();
    let mut keys = std::collections::HashSet::new();
    for s in lines.take_while(|s| !s.trim_start().starts_with("default:")) {
        let (case, to) = s.trim().split_once(": goto ")?;
        if !keys.insert(case) {
            return None;
        }
        cases.entry(to.strip_suffix(';')?).or_default().push(case)
    }
    if keys.is_empty() {
        return None;
    }
    let mut labels = HashMap::new();
    for (i, (_, n)) in rows.iter().enumerate() {
        if let Label(name) = n
            && labels.insert(name.as_str(), i).is_some()
        {
            return None;
        }
        if matches!(n,Jump(t)|Branch{target:t,..} if cases.contains_key(t.as_str())) {
            return None;
        }
    }
    let mut arms = Vec::new();
    for (name, values) in cases {
        let pos = *labels.get(name)?;
        if pos <= at || foreign.contains(name) {
            return None;
        }
        arms.push((pos, format!("{}:", values.join(":\n"))))
    }
    arms.sort_unstable();
    let last = arms.last()?.0;
    let mut join = None;
    let mut end = None;
    let mut out = vec![
        (rows[at].0, Open(header.to_owned())),
        (rows[at].0, Dispatch("default:".into())),
    ];
    let mut arms = arms.into_iter().peekable();
    let mut terminated = false;
    let mut depth = 0usize;
    for (i, (line, node)) in rows.iter().enumerate().skip(at + 1) {
        if depth > 0 {
            match node {
                Open(_) => depth += 1,
                Close(_) => depth -= 1,
                Dispatch(s) if s.contains("goto ") => return None,
                Label(_) | Jump(_) | Branch { .. } | Raw(_) => return None,
                _ => {}
            }
            out.push((*line, node.clone()));
            continue;
        }
        if join == Some(i) {
            if !terminated {
                out.push((*line, Code("    break;".into())))
            }
            end = Some(i);
            break;
        }
        if arms.peek().is_some_and(|a| a.0 == i) {
            out.push((*line, Dispatch(arms.next()?.1)));
            terminated = false;
            continue;
        }
        if matches!(node, Skip) {
            continue;
        }
        if terminated {
            return None;
        }
        match node {
            Open(_) => {
                depth = 1;
                out.push((*line, node.clone()));
            }
            Code(s) => {
                terminated = s == "return;" || s.starts_with("return ") || s.starts_with("throw ");
                out.push((*line, Code(format!("    {s}"))));
            }
            Jump(t) => {
                let dest = *labels.get(t.as_str())?;
                if foreign.contains(t.as_str())
                    || dest <= last
                    || dest <= i
                    || join.is_some_and(|j| j != dest)
                {
                    return None;
                }
                join = Some(dest);
                terminated = true;
                out.push((*line, Code("    break;".into())));
            }
            _ => return None,
        }
        if i > last && terminated && join.is_none() {
            end = Some(i + 1);
            break;
        }
    }
    let mut end = end?;
    if depth != 0 || arms.peek().is_some() || end <= last {
        return None;
    }
    if let Some(j) = join {
        if end!=j ||rows[..at].iter().chain(&rows[j..]).any(|(_,n)|matches!(n,Jump(t)|Branch{target:t,..} if labels.get(t.as_str())==Some(&j))){return None}
        end += 1;
    }
    out.push((rows[end - 1].0, Close(String::new())));
    rows.splice(at..end, out);
    Some(())
}
