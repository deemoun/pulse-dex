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
    super::loops::recover(nodes, &labels, &counts);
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
                    .is_some_and(|s| {
                        s.parse::<i32>().is_ok()
                            || s.chars().all(|c| c.is_alphanumeric() || c == '_')
                    }))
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
    if regs.readable {
        super::expr::optimize(&mut nodes, ops);
        super::live::optimize(&mut nodes, ops);
    }
    let mut lowering = super::ssa::recover(&mut nodes, regs, ops);
    if !super::handlers::lift(&mut nodes, regs) {
        fallthrough(&mut nodes);
        if regs.readable {
            super::cfg::recover(&mut nodes);
        }
        structure(&mut nodes);
        if regs.readable {
            super::readable::guards(&mut nodes);
            super::readable::early(&mut nodes);
            diamonds(&mut nodes);
            residual_loops(&mut nodes);
            regions(&mut nodes);
            shared_guards(&mut nodes);
        }
    }
    if regs.readable
        && nodes
            .iter()
            .any(|(_, n)| matches!(n,Dispatch(s) if s.starts_with("switch (")))
    {
        islands(&mut nodes);
    }
    let _ = super::payload::structure(&mut nodes);
    if regs.readable {
        islands(&mut nodes);
    }
    super::loops::iterators(&mut nodes, regs, ops);
    super::simplify::apply(&mut nodes, regs, ops, std::mem::take(&mut lowering.hints));
    if regs.readable {
        super::readable::apply(&mut nodes, regs, ops);
        lowering.finish(&mut nodes, regs);
        super::lifetimes::recover(&mut nodes, ops, regs);
        terminal_edges(&mut nodes);
        closed_loops(&mut nodes);
    }
    if regs.readable && super::ast::render(view, &nodes, regs.boolean) {
        return;
    }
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

// A private back edge without an exit label can still be a retry loop.
// Accept only straight-line statements and balanced conditionals inside.
fn closed_loops(rows: &mut [(usize, Node)]) {
    if rows.len() > 4096
        || !rows.iter().any(|(_, n)| matches!(n, Jump(_)))
        || rows
            .iter()
            .any(|(_, n)| matches!(n, Raw(_) | Dispatch(_) | Handler(_)))
    {
        return;
    }
    let mut entries = HashMap::new();
    let mut incoming = HashMap::new();
    for (i, (_, node)) in rows.iter().enumerate() {
        match node {
            Label(l) => {
                if entries.insert(l.clone(), i).is_some() {
                    return;
                }
            }
            Jump(t) | Branch { target: t, .. } => *incoming.entry(t.clone()).or_insert(0usize) += 1,
            _ => {}
        }
    }
    for end in 1..rows.len() {
        let Jump(t) = &rows[end].1 else {
            continue;
        };
        let Some(&start) = entries.get(t) else {
            continue;
        };
        if start >= end || incoming.get(t) != Some(&1) {
            continue;
        }
        let mut depth = 0;
        let balanced = rows[start + 1..end].iter().all(|(_, n)| {
            match n {
                Code(_) | Skip => {}
                Open(s) if s.starts_with("if (") => depth += 1,
                Else if depth > 0 => {}
                Close(s) if depth > 0 && s.is_empty() => depth -= 1,
                _ => return false,
            }
            true
        });
        if balanced && depth == 0 {
            rows[start].1 = Open("while (true)".into());
            rows[end].1 = Close(String::new());
        }
    }
}

// Resolve residual jumps to a pure return. Never duplicate calls or
// cross an exception region, a switch, or a scope boundary.
fn terminal_edges(rows: &mut [(usize, Node)]) {
    if rows.len() > 4096
        || !rows
            .iter()
            .any(|(_, n)| matches!(n, Jump(_) | Branch { .. }))
        || rows.iter().any(|(_, n)| {
            matches!(
                n,
                Raw(_) | Dispatch(_) | Handler(_) | Open(_) | Close(_) | Else
            )
        })
    {
        return;
    }
    let mut labels = HashMap::new();
    for (i, (_, n)) in rows.iter().enumerate() {
        if let Label(l) = n
            && labels.insert(l.clone(), i).is_some()
        {
            return;
        }
    }
    let mut removed = std::collections::HashSet::new();
    for i in 0..rows.len() {
        let (target, test) = match &rows[i].1 {
            Jump(t) => (t, None),
            Branch { target, test, .. } => (target, Some(test)),
            _ => continue,
        };
        let Some(&j) = labels.get(target) else {
            continue;
        };
        let Some((_, Code(s))) = rows[j + 1..].iter().find(|(_, n)| !matches!(n, Skip)) else {
            continue;
        };
        if s != "return;"
            && !s
                .strip_prefix("return ")
                .and_then(|x| x.strip_suffix(';'))
                .is_some_and(|v| {
                    matches!(v, "null" | "true" | "false" | "this")
                        || super::simplify::local(v)
                        || v.parse::<i32>().is_ok()
                })
        {
            continue;
        }
        removed.insert(j);
        rows[i].1 = Code(if let Some(t) = test {
            format!("if ({t}) {s}")
        } else {
            s.clone()
        });
    }
    for i in removed {
        rows[i].1 = Skip;
    }
}

// Normalize a private "if p goto body; goto exit; body:" into a single
// inverted branch. Keep the original condition's source anchor.
fn fallthrough(nodes: &mut Vec<(usize, Node)>) {
    if nodes.len() > 4096
        || !nodes.iter().any(|(_, n)| matches!(n, Jump(_)))
        || nodes.iter().any(|(_, n)| matches!(n, Raw(_) | Dispatch(_)))
    {
        return;
    }
    let mut incoming = HashMap::new();
    let mut labels = std::collections::HashSet::new();
    for (_, n) in nodes.iter() {
        match n {
            Label(l) if !labels.insert(l.clone()) => return,
            Jump(t) | Branch { target: t, .. } => *incoming.entry(t.clone()).or_insert(0usize) += 1,
            _ => {}
        }
    }
    for i in 1..nodes.len().saturating_sub(1) {
        let (Jump(to), Label(label)) = (&nodes[i].1, &nodes[i + 1].1) else {
            continue;
        };
        if to == label {
            if incoming.get(to) == Some(&1) {
                nodes[i + 1].1 = Skip
            }
            nodes[i].1 = Skip;
        } else if let Branch {
            test,
            inverse,
            target,
        } = &nodes[i - 1].1
            && target == label
            && labels.contains(to)
        {
            let private = incoming.get(label) == Some(&1);
            nodes[i - 1].1 = Branch {
                test: inverse.clone(),
                inverse: test.clone(),
                target: to.clone(),
            };
            nodes[i].1 = Skip;
            if private {
                nodes[i + 1].1 = Skip;
            }
        }
    }
    nodes.retain(|(_, n)| !matches!(n, Skip));
}

// Recover single-entry regions even when inner blocks have outgoing edges.
// Never introduce a scope around an entry reachable from outside.
fn regions(rows: &mut [(usize, Node)]) {
    if rows.len() > 4096
        || rows
            .iter()
            .any(|(_, n)| matches!(n, Raw(_) | Dispatch(_) | Handler(_)))
    {
        return;
    }
    let mut labels = HashMap::new();
    let mut edges: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, (_, node)) in rows.iter().enumerate() {
        match node {
            Label(l) => {
                if labels.insert(l.clone(), i).is_some() {
                    return;
                }
            }
            Branch { target, .. } | Jump(target) => {
                edges.entry(target.clone()).or_default().push(i)
            }
            _ => {}
        }
    }
    // A terminal successor can be shared by arbitrarily many predecessors.
    for (name, sites) in &edges {
        let Some(&end) = labels.get(name) else { return };
        let Some((_, Code(s))) = rows[end + 1..]
            .iter()
            .find(|(_, n)| !matches!(n, Skip | Label(_)))
        else {
            continue;
        };
        if !(s == "return;"
            || ["return ", "throw "].iter().any(|p| {
                s.strip_prefix(p)
                    .and_then(|r| r.strip_suffix(';'))
                    .is_some_and(|r| {
                        r.parse::<i32>().is_ok()
                            || r.len() < 100
                                && r.chars()
                                    .all(|c| c.is_alphanumeric() || matches!(c, '_' | '$'))
                    })
            }))
        {
            continue;
        }
        let exit = s.clone();
        for &i in sites {
            rows[i].1 = match &rows[i].1 {
                Branch { test, .. } => Code(format!("if ({test}) {exit}")),
                _ => Code(exit.clone()),
            };
        }
        rows[end].1 = Skip;
    }
    let mut budget = 65536usize;
    for i in (0..rows.len()).rev() {
        let Branch {
            target, inverse, ..
        } = &rows[i].1
        else {
            continue;
        };
        let end = labels[target];
        if end <= i + 1 || edges[target].len() != 1 || !matches!(rows[end].1, Label(_)) {
            continue;
        }
        let mut depth = 0;
        let mut valid = true;
        for (_, n) in &rows[i + 1..end] {
            if budget == 0 {
                return;
            }
            budget -= 1;
            match n {
                Open(_) => depth += 1,
                Close(_) if depth > 0 => depth -= 1,
                Close(_) | Else if depth == 0 => {
                    valid = false;
                    break;
                }
                Label(l)
                    if edges
                        .get(l)
                        .is_some_and(|e| e.iter().any(|&j| j <= i || j >= end)) =>
                {
                    valid = false;
                    break;
                }
                _ => {}
            }
        }
        if valid && depth == 0 {
            rows[i].1 = Open(format!("if ({inverse})"));
            rows[end].1 = Close(String::new());
        }
    }
}

// A conditional can skip an entire block even when other edges also
// target its exit. Keep that label outside all newly introduced scopes.
// Only wrap balanced regions with no inner labels or unstructured entries.
fn shared_guards(rows: &mut Vec<(usize, Node)>) {
    if rows.len() > 4096
        || !rows.iter().any(|(_, n)| matches!(n, Branch { .. }))
        || rows
            .iter()
            .any(|(_, n)| matches!(n, Raw(_) | Dispatch(_) | Handler(_)))
    {
        return;
    }
    let mut labels = HashMap::new();
    for (i, (_, n)) in rows.iter().enumerate() {
        if let Label(l) = n
            && labels.insert(l.clone(), i).is_some()
        {
            return;
        }
    }
    let mut opens = Vec::new();
    let mut closes = vec![0usize; rows.len()];
    let mut budget = 65536usize;
    let mut counts = HashMap::new();
    for (_, n) in rows.iter() {
        if let Jump(t) | Branch { target: t, .. } = n {
            *counts.entry(t.clone()).or_insert(0usize) += 1;
        }
    }
    for i in (0..rows.len()).rev() {
        let Branch {
            target, inverse, ..
        } = &rows[i].1
        else {
            continue;
        };
        let Some(&end) = labels.get(target) else {
            continue;
        };
        if end <= i + 1 || end - i > budget {
            continue;
        }
        budget -= end - i;
        let mut depth = 0;
        let mut has_code = false;
        let valid = rows[i + 1..end].iter().all(|(_, n)| {
            match n {
                Label(_) => return false,
                Open(_) => depth += 1,
                Else if depth == 0 => return false,
                Close(_) if depth == 0 => return false,
                Close(_) => depth -= 1,
                Skip => {}
                _ => has_code = true,
            }
            true
        });
        if valid && has_code && depth == 0 && closes[end] < 16 {
            *counts.get_mut(target).unwrap() -= 1;
            opens.push((i, format!("if ({inverse})")));
            closes[end] += 1;
        }
    }
    if opens.is_empty() {
        return;
    }
    for (i, header) in opens {
        rows[i].1 = Open(header);
    }
    for i in (0..rows.len()).rev() {
        if closes[i] == 0 {
            continue;
        }
        let line = rows[i].0;
        if let Label(l) = &rows[i].1
            && counts[l] == 0
        {
            rows[i].1 = Skip;
        }
        rows.splice(i..i, (0..closes[i]).map(|_| (line, Close(String::new()))));
    }
}

// Fold a private pair of arms even when other paths share the join.
// The join stays outside both arms, so external edges keep their target.
fn diamonds(rows: &mut Vec<(usize, Node)>) {
    if rows.len() > 4096
        || !rows.iter().any(|(_, n)| matches!(n, Jump(_)))
        || rows
            .iter()
            .any(|(_, n)| matches!(n, Raw(_) | Handler(_) | Dispatch(_)))
    {
        return;
    }
    let mut budget = 65536;
    for _ in 0..32 {
        let mut labels = HashMap::new();
        let mut counts = HashMap::new();
        for (i, (_, n)) in rows.iter().enumerate() {
            match n {
                Label(l) => {
                    if labels.insert(l, i).is_some() {
                        return;
                    }
                }
                Jump(l) | Branch { target: l, .. } => *counts.entry(l).or_insert(0) += 1,
                _ => {}
            }
        }
        let mut found = None;
        for (i, (_, n)) in rows.iter().enumerate().rev() {
            let Branch {
                inverse, target, ..
            } = n
            else {
                continue;
            };
            let Some(&mid) = labels.get(target) else {
                return;
            };
            if mid <= i + 2 || counts[target] != 1 {
                continue;
            }
            let Jump(join) = &rows[mid - 1].1 else {
                continue;
            };
            let Some(&end) = labels.get(join) else { return };
            if end <= mid + 1 {
                continue;
            }
            if budget < end - i {
                return;
            }
            budget -= end - i;
            let balanced = |slice: &[(usize, Node)]| {
                let mut depth = 0;
                for (_, n) in slice {
                    match n {
                        Open(_) => depth += 1,
                        Close(_) if depth > 0 => depth -= 1,
                        Else if depth > 0 => {}
                        Code(_) | Skip => {}
                        _ => return false,
                    }
                }
                depth == 0
            };
            if balanced(&rows[i + 1..mid - 1]) && balanced(&rows[mid + 1..end]) {
                found = Some((i, mid, end, inverse.clone(), counts[join] > 1));
                break;
            }
        }
        let Some((i, mid, end, inverse, shared)) = found else {
            break;
        };
        rows[i].1 = Open(format!("if ({inverse})"));
        rows[mid - 1].1 = Else;
        rows[mid].1 = Skip;
        if shared {
            rows.insert(end, (rows[end].0, Close(String::new())))
        } else {
            rows[end].1 = Close(String::new())
        }
    }
}
// Retain shared exit labels for branches outside the loop.
// Only balanced inner regions can be enclosed by the new loop.
fn residual_loops(rows: &mut [(usize, Node)]) {
    if rows.len() > 4096
        || !rows.iter().any(|(_, n)| matches!(n, Jump(_)))
        || rows
            .iter()
            .any(|(_, n)| matches!(n, Raw(_) | Dispatch(_) | Handler(_)))
    {
        return;
    }
    let mut labels = HashMap::new();
    let mut incoming: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, (_, n)) in rows.iter().enumerate() {
        match n {
            Label(l) => {
                if labels.insert(l.clone(), i).is_some() {
                    return;
                }
            }
            Branch { target, .. } | Jump(target) => {
                incoming.entry(target.clone()).or_default().push(i)
            }
            _ => {}
        }
    }
    let mut budget = 65536usize;
    for i in 1..rows.len().saturating_sub(1) {
        let (Jump(head), Label(exit)) = (&rows[i].1, &rows[i + 1].1) else {
            continue;
        };
        let Some(&start) = labels.get(head) else {
            continue;
        };
        if start >= i
            || head == exit
            || !matches!(rows[start].1, Label(_))
            || !incoming.contains_key(exit)
        {
            continue;
        }
        if budget < i - start {
            break;
        }
        budget -= i - start;
        if incoming[head].iter().any(|&p| p <= start || p > i) {
            continue;
        }
        let mut depth = 0usize;
        let mut valid = true;
        for (_, n) in &rows[start + 1..i] {
            match n {
                Open(h) if h.starts_with("if (") => depth += 1,
                Close(s) if s.is_empty() && depth > 0 => depth -= 1,
                Else if depth > 0 => {}
                Code(_) | Skip => {}
                Branch { target, .. } | Jump(target) if target == head || target == exit => {}
                _ => {
                    valid = false;
                    break;
                }
            }
        }
        if !valid || depth != 0 {
            continue;
        }
        let shared = incoming[exit].iter().any(|&p| p <= start || p > i);
        let guard = match &rows[start + 1].1 {
            Branch {
                target, inverse, ..
            } if target == exit => Some(inverse.clone()),
            _ => None,
        };
        for (name, action) in [(head.clone(), "continue"), (exit.clone(), "break")] {
            for &p in &incoming[&name] {
                if p == i || p <= start || p > i {
                    continue;
                }
                rows[p].1 = Code(match &rows[p].1 {
                    Branch { test, .. } => format!("if ({test}) {action};"),
                    _ => format!("{action};"),
                });
            }
        }
        if let Some(cond) = guard {
            rows[start].1 = Skip;
            rows[start + 1].1 = Open(format!("while ({cond})"));
        } else {
            rows[start].1 = Open("while (true)".into());
        }
        rows[i].1 = Close(String::new());
        if !shared {
            rows[i + 1].1 = Skip;
        }
    }
}

// Keep cross-region targets and opaque instructions in place. Split until
// every remaining edge stays inside its own contiguous interval.
pub(super) fn islands(rows: &mut Vec<(usize, Node)>) {
    if rows.len() > 4096
        || !rows
            .iter()
            .any(|(_, n)| matches!(n, Raw(_) | Dispatch(_) | Handler(_) | Open(_)))
        || !rows
            .iter()
            .any(|(_, n)| matches!(n, Branch { .. } | Jump(_)))
    {
        return;
    }
    let mut cut = vec![false; rows.len()];
    let mut labels = HashMap::new();
    let mut external = std::collections::HashSet::new();
    for (i, (_, n)) in rows.iter().enumerate() {
        match n {
            Label(l) => {
                if labels.insert(l.as_str(), i).is_some() {
                    return;
                }
            }
            Raw(s) | Dispatch(s) => {
                cut[i] = true;
                for word in s.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '$') {
                    external.insert(word);
                }
            }
            Open(_) | Close(_) | Handler(_) | Else => cut[i] = true,
            _ => {}
        }
    }
    for (l, &i) in &labels {
        if external.contains(l)
            || !l
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
        {
            cut[i] = true
        }
    }
    let mut edges = vec![];
    for (i, (_, n)) in rows.iter().enumerate() {
        if let Branch { target, .. } | Jump(target) = n {
            let Some(&j) = labels.get(target.as_str()) else {
                return;
            };
            edges.push((i, j))
        }
    }
    let mut section = vec![0; rows.len()];
    for _ in 0..=16 {
        let mut part = 0;
        for (i, &barrier) in cut.iter().enumerate() {
            part += usize::from(barrier);
            section[i] = part
        }
        let mut changed = false;
        for &(a, b) in &edges {
            if section[a] != section[b] || cut[a] || cut[b] {
                changed |= !cut[a] || !cut[b];
                cut[a] = true;
                cut[b] = true;
            }
        }
        if !changed {
            let mut start = 0;
            let mut spans = vec![];
            for end in 0..=rows.len() {
                if end < rows.len() && !cut[end] {
                    continue;
                }
                if end > start + 1
                    && rows[start..end]
                        .iter()
                        .any(|(_, n)| matches!(n, Branch { .. }))
                {
                    spans.push(start..end)
                }
                start = end + 1;
            }
            for span in spans.into_iter().rev() {
                let mut part: Vec<_> = rows.drain(span.clone()).collect();
                fallthrough(&mut part);
                super::cfg::recover(&mut part);
                structure(&mut part);
                super::readable::guards(&mut part);
                residual_loops(&mut part);
                regions(&mut part);
                rows.splice(span.start..span.start, part);
            }
            return;
        }
    }
}
#[cfg(test)]
mod region_tests {
    use super::*;

    fn branch(target: &str) -> Node {
        Branch {
            test: "flag".into(),
            inverse: "!flag".into(),
            target: target.into(),
        }
    }

    #[test]
    fn guards_keep_shared_exit_and_reject_external_entry() {
        let mut rows = vec![
            (1, Jump("exit".into())),
            (2, branch("exit")),
            (3, Code("work();".into())),
            (4, Label("exit".into())),
        ];
        super::shared_guards(&mut rows);
        assert!(matches!(rows[1].1, Open(_)));
        assert!(matches!(rows[3].1, Close(_)));
        assert!(matches!(rows[4].1, Label(_)));
        let mut crossed = vec![
            (1, branch("exit")),
            (2, Label("other".into())),
            (3, Code("work();".into())),
            (4, Label("exit".into())),
        ];
        super::shared_guards(&mut crossed);
        assert!(matches!(crossed[0].1, Branch { .. }));
    }

    #[test]
    fn shared_join_keeps_external_label() {
        let mut rows = vec![
            (1, branch("out")),
            (2, branch("other")),
            (3, Code("a();".into())),
            (4, Jump("out".into())),
            (5, Label("other".into())),
            (6, Code("b();".into())),
            (7, Label("out".into())),
        ];
        diamonds(&mut rows);
        assert!(matches!(rows[1].1, Open(_)) && matches!(rows[3].1, Else));
        assert!(matches!(rows[6].1, Close(_)) && matches!(rows[7].1, Label(_)));
    }
    #[test]
    fn loop_break_and_continue_keep_outer_exit() {
        let mut rows = vec![
            (1, branch("out")),
            (2, Label("head".into())),
            (3, branch("out")),
            (4, branch("head")),
            (5, branch("out")),
            (6, Jump("head".into())),
            (7, Label("out".into())),
        ];
        residual_loops(&mut rows);
        assert!(matches!(&rows[2].1,Open(h) if h=="while (!flag)"));
        assert!(matches!(&rows[3].1,Code(s) if s.ends_with("continue;")));
        assert!(matches!(&rows[4].1,Code(s) if s.ends_with("break;")));
        assert!(matches!(&rows[6].1, Label(_)));
    }
    #[test]
    fn external_entry_keeps_explicit_edges() {
        let mut rows = [
            (1, branch("inside")),
            (2, branch("end")),
            (3, Label("inside".into())),
            (4, Code("work();".into())),
            (5, Label("end".into())),
            (6, Code("more();".into())),
        ];
        regions(&mut rows);
        assert!(matches!(rows[1].1, Branch { .. }));
        // Only the outer edge is a valid region. The inner edge must
        // still jump out to the original end label.
        assert!(matches!(rows[0].1, Open(_)));
        assert!(matches!(rows[2].1, Close(_)));
        assert!(matches!(&rows[4].1, Label(l) if l=="end"));
    }

    #[test]
    fn exit_with_side_effects_is_never_duplicated() {
        let mut rows = [
            (1, branch("end")),
            (2, Code("work();".into())),
            (3, Label("end".into())),
            (4, Code("return compute();".into())),
        ];
        regions(&mut rows);
        assert!(matches!(rows[0].1, Open(_)));
        assert!(matches!(rows[2].1, Close(_)));
        assert!(matches!(&rows[3].1,Code(s) if s=="return compute();"));
    }
}

#[cfg(test)]
mod island_tests {
    use super::*;
    #[test]
    fn switch_entry_preserved_while_private_guard_is_recovered() {
        let mut rows = vec![
            (1, Dispatch("case 0: goto entry;".into())),
            (2, Label("entry".into())),
            (
                3,
                Branch {
                    target: "done".into(),
                    test: "a".into(),
                    inverse: "!a".into(),
                },
            ),
            (4, Code("work();".into())),
            (5, Label("done".into())),
            (6, Code("after();".into())),
            (7, Raw("unsupported".into())),
        ];
        let mut shared = rows.clone();
        shared[0].1 = Dispatch("case 0: goto done;".into());
        islands(&mut shared);
        assert!(matches!(shared[2].1, Branch { .. }) && matches!(shared[4].1, Label(_)));
        islands(&mut rows);
        assert!(
            matches!(rows[1].1, Label(_))
                && matches!(rows[2].1, Open(_))
                && matches!(rows[4].1, Close(_))
        );
        assert!(matches!(rows[6].1, Raw(_)));
    }
}
