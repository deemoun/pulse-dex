// SPDX-License-Identifier: GPL-3.0-only
use super::JavaView;
use std::collections::HashMap;

#[derive(Clone)]
pub(super) enum Node {
    Code(String),
    Dispatch(String),
    Raw(String),
    Label(String),
    Jump(String),
    Branch {
        test: String,
        inverse: String,
        target: String,
    },
    Open(String),
    Else,
    Handler(String),
    Close(String),
    Skip,
}
use Node::*;

// Consume a region only when every removed label has exactly one incoming
// branch. Inner regions are collapsed first. Never guess across exception
// handlers or switch payloads.
pub(super) fn structure(nodes: &mut [(usize, Node)]) {
    if nodes.len() > 4096 || nodes.iter().any(|(_, n)| matches!(n, Raw(_) | Dispatch(_))) {
        return;
    }
    let mut labels = HashMap::new();
    let mut counts = HashMap::new();
    for (i, (_, node)) in nodes.iter().enumerate() {
        match node {
            Label(l) => {
                if labels.insert(l.clone(), i).is_some() {
                    return;
                }
            }
            Branch { target, .. } | Jump(target) => {
                *counts.entry(target.clone()).or_insert(0usize) += 1
            }
            _ => {}
        }
    }
    // A true first predicate can skip the second test and enter the body.
    // Require a private entry label before removing it.
    for i in 0..nodes.len().saturating_sub(2) {
        let Branch {
            test: a,
            inverse: na,
            target: body,
        } = &nodes[i].1
        else {
            continue;
        };
        let Branch {
            test: b,
            inverse: nb,
            target: end,
        } = &nodes[i + 1].1
        else {
            continue;
        };
        if labels.get(body) == Some(&(i + 2))
            && counts.get(body) == Some(&1)
            && labels.get(end).is_some_and(|j| *j > i + 3)
        {
            nodes[i].1 = Branch {
                test: format!("({na}) && ({b})"),
                inverse: format!("({a}) || ({nb})"),
                target: end.clone(),
            };
            nodes[i + 1].1 = Skip;
            nodes[i + 2].1 = Skip;
        }
    }
    // Two consecutive jumps to the same target are a short-circuit OR.
    // On fallthrough both inverse conditions must hold.
    let mut prev: Option<usize> = None;
    for i in 0..nodes.len() {
        let (head, tail) = nodes.split_at_mut(i);
        let Branch {
            test,
            inverse,
            target,
        } = &tail[0].1
        else {
            prev = None;
            continue;
        };
        if let Some(j) = prev
            && let Some((
                _,
                Branch {
                    test: a,
                    inverse: b,
                    target: t,
                },
            )) = head.get_mut(j)
            && t == target
            && a.len() < 512
            && labels.get(t).is_some_and(|pos| *pos > i + 1)
            && let Some(count) = counts.get_mut(t)
        {
            *a = format!("({a}) || ({test})");
            *b = format!("({b}) && ({inverse})");
            *count -= 1;
            tail[0].1 = Skip;
        } else {
            prev = Some(i);
        }
    }
    let mut exits = HashMap::new();
    // Multiple early exits often share a return instruction. Inline only
    // plain register returns, before attempting single-entry regions.
    for (i, (_, node)) in nodes.iter().enumerate() {
        if let Label(key) = node
            && counts.get(key).copied().unwrap_or_default() > 1
            && let Some((_, Code(ret))) = nodes.get(i + 1)
            && (ret == "return;"
                || ret
                    .strip_prefix("return ")
                    .and_then(|s| s.strip_suffix(';'))
                    .is_some_and(|s| s.chars().all(|c| c.is_alphanumeric() || c == '_')))
        {
            exits.insert(key.clone(), ret.clone());
        }
    }
    for (_, node) in nodes.iter_mut() {
        match node {
            Jump(key) if exits.contains_key(key) => *node = Code(exits[key].clone()),
            Branch { test, target, .. } if exits.contains_key(target) => {
                *node = Code(format!("if ({test}) {}", exits[target]))
            }
            Label(key) if exits.contains_key(key) => *node = Skip,
            _ => {}
        }
    }
    let unique = |key: &str| {
        labels
            .get(key)
            .copied()
            .filter(|_| counts.get(key) == Some(&1))
    };
    let plain = |part: &[(usize, Node)]| {
        part.iter()
            .all(|(_, n)| !matches!(n, Branch { .. } | Jump(_) | Label(_)))
    };
    for i in (0..nodes.len()).rev() {
        let Branch {
            test,
            inverse,
            target,
        } = &nodes[i].1
        else {
            continue;
        };
        let Some(j) = unique(target) else { continue };
        if !matches!(nodes[j].1, Label(_)) {
            continue;
        }
        if j < i && plain(&nodes[j + 1..i]) {
            nodes[i].1 = Close(format!(" while ({test});"));
            nodes[j].1 = Open("do".into());
        } else if j > i + 1 {
            if let Jump(to) = &nodes[j - 1].1
                && plain(&nodes[i + 1..j - 1])
                && let Some(k) = unique(to)
            {
                if i > 0 && k == i - 1 && matches!(nodes[k].1, Label(_)) {
                    nodes[i].1 = Open(format!("while ({inverse})"));
                    nodes[k].1 = Skip;
                    nodes[j - 1].1 = Skip;
                    nodes[j].1 = Close(String::new());
                } else if k > j && matches!(nodes[k].1, Label(_)) && plain(&nodes[j + 1..k]) {
                    nodes[i].1 = Open(format!("if ({inverse})"));
                    nodes[j - 1].1 = Skip;
                    nodes[j].1 = Else;
                    nodes[k].1 = Close(String::new());
                }
            } else if plain(&nodes[i + 1..j]) {
                nodes[i].1 = Open(format!("if ({inverse})"));
                nodes[j].1 = Close(String::new());
            }
        }
    }
}

pub(super) fn emit(
    view: &mut JavaView,
    mut nodes: Vec<(usize, Node)>,
    regs: &super::Registers,
    ops: &[super::Line],
) {
    super::ssa::recover(&mut nodes, regs, ops);
    if !super::handlers::lift(&mut nodes, regs) {
        structure(&mut nodes);
    }
    super::simplify::apply(&mut nodes, regs, ops);
    let mut depth = 2;
    for (line, node) in nodes {
        match node {
            Code(s) => view.push(line, depth, &s),
            Dispatch(s) => {
                for text in s.lines() {
                    view.push(line, depth, text);
                }
            }
            Raw(s) => {
                view.unsupported.push(line);
                view.push(line, depth, &format!("// smali: {s}"));
            }
            Jump(to) => view.push(line, depth, &format!("goto {to};")),
            Branch { test, target, .. } => {
                view.push(line, depth, &format!("if ({test}) goto {target};"))
            }
            Label(label) => view.push(line, depth, &format!("{label}:")),
            Open(head) => {
                view.push(line, depth, &format!("{head} {{"));
                depth += 1;
            }
            Handler(head) => view.push(line, depth - 1, &format!("}} {head} {{")),
            Else => view.push(line, depth - 1, "} else {"),
            Close(tail) => {
                depth -= 1;
                view.push(line, depth, &format!("}}{tail}"));
            }
            Skip => {}
        }
    }
}
