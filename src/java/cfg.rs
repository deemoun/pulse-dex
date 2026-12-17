// SPDX-License-Identifier: GPL-3.0-only
//! Instruction CFG with a synthetic exit. Compute immediate dominators
//! in reverse postorder, and postdominators on the reversed graph.
use super::flow::Node::{self, *};
use std::collections::HashMap;
type Row = (usize, Node);
const NONE: usize = usize::MAX;
fn tree(succ: &[Vec<usize>], pred: &[Vec<usize>], root: usize) -> Option<Vec<usize>> {
    let n = succ.len();
    let mut seen = vec![false; n];
    let mut order = Vec::new();
    let mut stack = vec![(root, false)];
    while let Some((i, finish)) = stack.pop() {
        if finish {
            order.push(i);
            continue;
        }
        if std::mem::replace(&mut seen[i], true) {
            continue;
        }
        stack.push((i, true));
        stack.extend(succ[i].iter().map(|&j| (j, false)));
    }
    order.reverse();
    let mut rank = vec![NONE; n];
    for (k, &i) in order.iter().enumerate() {
        rank[i] = k
    }
    let mut dom = vec![NONE; n];
    dom[root] = root;
    let mut budget = 64 * n;
    loop {
        let mut changed = false;
        for &i in order.iter().skip(1) {
            budget = budget.checked_sub(1)?;
            let mut parent = NONE;
            for &j in &pred[i] {
                if dom[j] == NONE {
                    continue;
                }
                if parent == NONE {
                    parent = j;
                    continue;
                }
                let mut other = j;
                while parent != other {
                    budget = budget.checked_sub(1)?;
                    if rank[parent] > rank[other] {
                        parent = dom[parent]
                    } else {
                        other = dom[other]
                    }
                }
            }
            if dom[i] != parent {
                dom[i] = parent;
                changed = true
            }
        }
        if !changed {
            return Some(dom);
        }
    }
}
fn dominates(dom: &[usize], a: usize, mut b: usize) -> bool {
    while b != NONE && b != a && dom[b] != b {
        b = dom[b]
    }
    b == a
}
pub(super) fn recover(rows: &mut Vec<Row>) {
    let n = rows.len();
    if !(5..=4096).contains(&n)
        || rows
            .iter()
            .any(|(_, r)| !matches!(r, Code(_) | Skip | Label(_) | Branch { .. } | Jump(_)))
    {
        return;
    }
    let mut labels = HashMap::new();
    let mut counts = HashMap::new();
    for (i, (_, r)) in rows.iter().enumerate() {
        match r {
            Label(l) => {
                if labels.insert(l.as_str(), i).is_some() {
                    return;
                }
            }
            Jump(t) | Branch { target: t, .. } => *counts.entry(t.as_str()).or_insert(0usize) += 1,
            _ => {}
        }
    }
    if !counts.values().any(|&c| c > 1) {
        return;
    }
    // Simple shared returns and single-target guards already have a
    // cheaper dedicated pass, including short-circuit simplification.
    if counts.len() < 2 {
        return;
    }
    let mut succ = vec![vec![]; n + 1];
    let mut pred = vec![vec![]; n + 1];
    let mut sites = vec![vec![]; n];
    for (i, (_, r)) in rows.iter().enumerate() {
        if let Jump(t) | Branch { target: t, .. } = r {
            let Some(&j) = labels.get(t.as_str()) else {
                return;
            };
            succ[i].push(j);
            sites[j].push(i);
        }
        match r {
            Jump(_) => {}
            Code(s) if s == "return;" || s.starts_with("return ") || s.starts_with("throw ") => {
                succ[i].push(n)
            }
            _ => succ[i].push(i + 1),
        }
        for &j in &succ[i] {
            pred[j].push(i)
        }
    }
    let Some(dom) = tree(&succ, &pred, 0) else {
        return;
    };
    let Some(post) = tree(&pred, &succ, n) else {
        return;
    };
    let mut budget = 65536usize;
    let mut closes = vec![0; n];
    for end in 0..n {
        let incoming = &sites[end];
        if incoming.len() < 2
            || incoming[0] >= end
            || incoming.last().unwrap() >= &end
            || end - incoming[0] > 512
        {
            continue;
        }
        let start = incoming[0];
        if budget < end - start {
            break;
        }
        budget -= end - start;
        // Natural loop with a private latch and shared break/continue edges.
        if let Some(head) = start.checked_sub(1)
            && matches!(rows[head].1, Label(_))
            && sites[head].last() == Some(&(end - 1))
            && matches!(rows[end - 1].1, Jump(_))
            && matches!(rows[start].1, Branch { .. })
            && sites[head].iter().all(|&i| i > start)
            && dominates(&dom, head, end - 1)
            && dominates(&post, end, head)
            && (start..end).all(|i| {
                pred[i].iter().all(|&j| j >= head && j < end)
                    && succ[i].iter().all(|&j| j >= head && j <= end)
            })
            && (start..end).all(|i| {
                !matches!(rows[i].1, Open(_) | Close(_))
                    && (succ[i].iter().all(|&j| j > i || j == head))
            })
        {
            let Branch { inverse, .. } = &rows[start].1 else {
                continue;
            };
            rows[head].1 = Open(format!("while ({inverse})"));
            rows[start].1 = Skip;
            for (targets, keyword) in [(incoming, "break"), (&sites[head], "continue")] {
                for &i in targets {
                    if i == start || i == end - 1 {
                        continue;
                    }
                    rows[i].1 = Code(match &rows[i].1 {
                        Branch { test, .. } => format!("if ({test}) {keyword};"),
                        _ => format!("{keyword};"),
                    });
                }
            }
            rows[end - 1].1 = Close(String::new());
            rows[end].1 = Skip;
            continue;
        }
        if incoming.windows(2).all(|p| p[1] == p[0] + 1) || incoming.len() > 32 {
            continue;
        }
        // Shared forward join. Every guard dominates its fallthrough region.
        if !incoming
            .iter()
            .all(|&i| matches!(rows[i].1, Branch { .. }) && post[i] == end && dom[i] != NONE)
        {
            continue;
        }
        let mut guard = start;
        if !(start..end).all(|i| {
            if incoming.binary_search(&i).is_ok() {
                guard = i
            }
            (i == start
                || pred[i]
                    .iter()
                    .all(|&j| j >= guard && j < i || i == guard && j >= start && j < i))
                && succ[i].iter().all(|&j| j > i && j <= end)
                && !matches!(rows[i].1, Open(_) | Close(_))
        }) {
            continue;
        }
        for &i in incoming {
            let Branch { inverse, .. } = &rows[i].1 else {
                unreachable!()
            };
            rows[i].1 = Open(format!("if ({inverse})"));
        }
        closes[end] = incoming.len();
    }
    for (i, c) in closes.into_iter().enumerate().rev() {
        if c > 0 {
            let line = rows[i].0;
            rows.splice(i..=i, std::iter::repeat_n((line, Close(String::new())), c));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diamond_with_backedge_and_unreachable_block() {
        let out = vec![vec![1, 2], vec![3], vec![3], vec![0, 4], vec![], vec![]];
        let input = vec![vec![3], vec![0], vec![0], vec![1, 2], vec![3], vec![]];
        let dom = tree(&out, &input, 0).unwrap();
        let post = tree(&input, &out, 4).unwrap();
        assert_eq!(dom, [0, 0, 0, 0, 3, NONE]);
        assert_eq!(post, [3, 3, 3, 4, 4, NONE]);
        assert!(!dominates(&dom, 1, 3));
        assert!(dominates(&post, 3, 0));
    }

    #[test]
    fn loop_with_an_inner_guard_and_two_exits() {
        let branch = |t: &str| Branch {
            test: "done".into(),
            inverse: "!done".into(),
            target: t.into(),
        };
        let mut rows = vec![
            (1, Label("head".into())),
            (2, branch("end")),
            (3, branch("skip")),
            (4, Code("work();".into())),
            (5, Label("skip".into())),
            (6, branch("end")),
            (7, Jump("head".into())),
            (8, Label("end".into())),
            (9, Code("return;".into())),
        ];
        let mut external = rows.clone();
        external.insert(0, (0, branch("skip")));
        recover(&mut external);
        assert!(matches!(external[1].1, Label(_)));
        recover(&mut rows);
        assert!(matches!(&rows[0].1,Open(s) if s=="while (!done)"));
        assert!(matches!(&rows[5].1,Code(s) if s=="if (done) break;"));
    }
}
