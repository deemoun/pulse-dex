// SPDX-License-Identifier: GPL-3.0-only
//! Backward may-liveness over normal and exceptional control flow.
// Missing edges or an exhausted budget disable elimination for this method.
use super::{
    Line,
    flow::Node::{self, *},
    ir::Method,
};
use std::collections::{HashMap, VecDeque};
type Row = (usize, Node);
fn register(s: &str) -> Option<u16> {
    s.strip_prefix('v')?.parse().ok()
}
pub(super) fn bit(s: &str, bank: u16) -> u128 {
    register(s)
        .filter(|n| n / 128 == bank)
        .map_or(0, |n| 1u128 << (n % 128))
}
fn tokens(s: &str) -> impl Iterator<Item = u16> + '_ {
    s.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '$')
        .filter_map(register)
}
fn uses(s: &str, bank: u16, wide: bool) -> u128 {
    let mut set = 0;
    for n in tokens(s) {
        if n / 128 == bank {
            set |= 1u128 << (n % 128)
        }
        // A wide operand can straddle two banks. Overestimate mixed-width
        // operands instead of dropping the high word of a live pair.
        if wide
            && let Some(hi) = n.checked_add(1)
            && hi / 128 == bank
        {
            set |= 1u128 << (hi % 128)
        }
    }
    set
}
fn transfer(n: &Node, bank: u16, wide: bool) -> Option<(u128, u128)> {
    Some(match n {
        Code(s) => {
            if let Some((dest, value)) = s.split_once(" = ")
                && register(dest).is_some()
            {
                (uses(value, bank, wide), bit(dest, bank))
            } else {
                (uses(s, bank, wide), 0)
            }
        }
        Branch { test, .. } => (uses(test, bank, false), 0),
        Dispatch(s) => (uses(s, bank, wide), 0),
        Raw(s) if s.starts_with(".catch") => (0, 0),
        Raw(s) if s.starts_with("move-exception ") || s.starts_with("monitor-") => (u128::MAX, 0),
        Raw(_) => return None,
        _ => (0, 0),
    })
}
#[cfg(test)]
fn analyze(rows: &[Row], ops: &[Line]) -> Option<Vec<u128>> {
    window(rows, ops, 0)
}
fn window(rows: &[Row], ops: &[Line], bank: u16) -> Option<Vec<u128>> {
    if rows.len() < 2 || rows.len() > 32768 {
        return None;
    }
    let wide = ops.iter().any(|(_, s)| {
        s.contains("wide")
            || s.contains("-long")
            || s.contains("-double")
            || s.contains(")J")
            || s.contains(")D")
    });
    let mut labels = HashMap::new();
    let mut effects = Vec::with_capacity(rows.len());
    for (i, (_, n)) in rows.iter().enumerate() {
        if let Label(l) = n
            && labels.insert(l.as_str(), i).is_some()
        {
            return None;
        }
        effects.push(transfer(n, bank, wide)?);
    }
    let mut budget = 524288usize;
    let method = Method::lower(rows, &labels, &mut budget, 1)?;
    let count = method.blocks.len();
    let mut predecessors = vec![Vec::new(); count];
    for (b, block) in method.blocks.iter().enumerate() {
        for e in &block.exits {
            predecessors[e.target].push(b)
        }
    }
    let mut after = vec![0; rows.len()];
    let mut entry = vec![0; count];
    let mut queued = vec![true; count];
    let mut work: VecDeque<_> = (0..count).rev().collect();
    while let Some(b) = work.pop_front() {
        queued[b] = false;
        let block = &method.blocks[b];
        budget =
            budget.checked_sub(block.rows.len() + block.exits.len() + predecessors[b].len())?;
        let (mut live, mut thrown) = (0, 0);
        for edge in &block.exits {
            if edge.exceptional {
                thrown |= entry[edge.target]
            } else {
                live |= entry[edge.target]
            }
        }
        for i in block.rows.clone().rev() {
            let (read, write) = effects[i];
            after[i] = live | thrown;
            live = (live & !write) | read | thrown;
            thrown = 0;
        }
        if entry[b] != live {
            entry[b] = live;
            for &p in &predecessors[b] {
                if !queued[p] {
                    work.push_back(p);
                    queued[p] = true
                }
            }
        }
    }
    Some(after)
}
pub(super) fn optimize(rows: &mut [Row], ops: &[Line]) {
    let branching = rows
        .iter()
        .any(|(_, n)| matches!(n, Branch { .. } | Jump(_) | Dispatch(_)));
    let composable=rows.windows(2).any(|p|matches!((&p[0].1,&p[1].1),(Code(a),Code(b)) if a.starts_with('v') && a.contains(" = ") && (b.contains('.')||b.contains('['))));
    let copies = ops.iter().any(|(_, s)| {
        s.starts_with("move-object") || s.starts_with("move ") || s.starts_with("move/")
    }) && !ops.iter().any(|(_, s)| {
        s.contains("wide")
            || s.contains("-double")
            || s.contains("-long")
            || s.starts_with(".catch")
    }) && !rows.iter().any(|(_, n)| matches!(n, Raw(_)));
    if !branching && !composable && !copies {
        return;
    }
    if rows.len() > 32768 {
        return;
    }
    // Compute the fixed point independently for occupied register banks.
    let mut banks = std::collections::BTreeSet::new();
    for (_, n) in rows.iter() {
        if let Code(s) = n
            && let Some((lhs, _)) = s.split_once(" = ")
            && let Some(r) = register(lhs)
        {
            banks.insert(r / 128);
        }
    }
    if banks.len() * rows.len() > 262144 {
        return;
    }
    for bank in banks {
        let Some(after) = window(rows, ops, bank) else {
            return;
        };
        if branching {
            eliminate(rows, ops, &after, bank);
        }
        if composable {
            super::primary::fuse(rows, &after, bank);
        }
        if copies {
            arguments(rows, ops, &after, bank);
        }
    }
}

// Dalvik invokes often need a contiguous run of argument registers.
// Remove a temporary copy only when the entire live range fits in a
// straight-line window and the source cannot change before its last use.
fn arguments(rows: &mut [Row], ops: &[Line], after: &[u128], bank: u16) {
    use super::simplify::mentions;
    for i in 0..rows.len() {
        let Code(s) = &rows[i].1 else { continue };
        let Some((dst, src)) = s.strip_suffix(';').and_then(|s| s.split_once(" = ")) else {
            continue;
        };
        let mask = bit(dst, bank);
        if mask == 0
            || src == dst
            || src.is_empty()
            || !src
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
        {
            continue;
        }
        let Ok(k) = ops.binary_search_by_key(&rows[i].0, |x| x.0) else {
            continue;
        };
        let Some((op, _)) = ops[k].1.split_once(' ') else {
            continue;
        };
        if !matches!(op.split('/').next(), Some("move" | "move-object")) {
            continue;
        }
        let mut end = None;
        for j in i + 1..rows.len().min(i + 17) {
            let text = match &rows[j].1 {
                Skip => continue,
                Code(s) => s,
                _ => break,
            };
            let mut words = text.split_whitespace();
            let lhs = words.next().unwrap_or("");
            if (lhs == src || lhs == dst) && words.next().is_some_and(|op| op.ends_with('=')) {
                break;
            }
            if after[j] & mask == 0 {
                if mentions(text, dst)
                    && (text.contains('(') || text.contains('.') || text.contains('['))
                {
                    end = Some(j)
                }
                break;
            }
        }
        let Some(j) = end else { continue };
        let names = std::collections::BTreeMap::from([(dst.to_owned(), src.to_owned())]);
        for (_, n) in &mut rows[i + 1..=j] {
            if let Code(text) = n {
                *text = super::values::rename(text, &names)
            }
        }
        rows[i].1 = Skip;
    }
}
fn eliminate(rows: &mut [Row], ops: &[Line], after: &[u128], bank: u16) {
    for ((line, n), live) in rows.iter_mut().zip(after) {
        let Code(s) = n else { continue };
        let Some((dst, _)) = s.split_once(" = ") else {
            continue;
        };
        let mask = bit(dst, bank);
        if mask == 0 || mask & live != 0 {
            continue;
        }
        if let Ok(i) = ops.binary_search_by_key(line, |x| x.0)
            && let Some((op, _)) = ops[i].1.split_once(' ')
            && super::expr::pure(op)
        {
            *n = Skip
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn branch(s: &str) -> Node {
        Branch {
            test: "arg0".into(),
            inverse: "!arg0".into(),
            target: s.into(),
        }
    }
    #[test]
    fn backedge_and_diamond() {
        let rows = vec![
            (1, Code("v0 = 3;".into())),
            (2, Label("head".into())),
            (3, Code("T.use(v0);".into())),
            (4, Code("v0 = 4;".into())),
            (5, branch("head")),
            (6, Code("return;".into())),
        ];
        let live = analyze(&rows, &[]).unwrap();
        assert_eq!(live[0] & 1, 1);
        assert_eq!(live[3] & 1, 1);
        let mut rows = vec![
            (1, Code("v0 = 3;".into())),
            (2, branch("b")),
            (3, Code("v0 = 4;".into())),
            (4, Jump("end".into())),
            (5, Label("b".into())),
            (6, Code("v0 = 5;".into())),
            (7, Label("end".into())),
            (8, Code("return v0;".into())),
        ];
        let ops = [
            (1, "const/4 v0, 3"),
            (3, "const/4 v0, 4"),
            (6, "const/4 v0, 5"),
        ];
        let mut one = rows.clone();
        one[5].1 = Skip;
        optimize(&mut one, &ops);
        assert!(matches!(one[0].1, Code(_)));
        optimize(&mut rows, &ops);
        assert!(matches!(rows[0].1, Skip));
        assert!(matches!(rows[2].1, Code(_)) && matches!(rows[5].1, Code(_)));
    }
    #[test]
    fn exception_reads_pre_write_register() {
        let rows = vec![
            (1, Code("v0 = 1;".into())),
            (2, Label("a".into())),
            (3, Code("v0 = T.read();".into())),
            (4, Label("b".into())),
            (5, Code("return;".into())),
            (6, Label("err".into())),
            (7, Code("return v0;".into())),
            (8, Raw(".catchall { :a .. :b } :err".into())),
        ];
        assert_eq!(analyze(&rows, &[]).unwrap()[0] & 1, 1);
    }
}

#[cfg(test)]
mod banks {
    use super::*;
    #[test]
    fn invoke_arguments_follow_only_stable_sources() {
        let ops = [
            (1, "move-object/from16 v0, p0"),
            (2, "move-object v1, p1"),
            (
                3,
                "invoke-static/range {v0 .. v1}, LT;->accept(Ljava/lang/Object;Ljava/lang/Object;)V",
            ),
        ];
        let mut rows = vec![
            (1, Code("v0 = this;".into())),
            (2, Code("v1 = arg0;".into())),
            (3, Code("T.accept(v0, v1);".into())),
        ];
        optimize(&mut rows, &ops);
        assert!(matches!(&rows[2].1,Code(s) if s=="T.accept(this, arg0);"));
        let mut rows = vec![
            (1, Code("v0 = arg0;".into())),
            (2, Code("arg0 = T.next();".into())),
            (3, Code("T.accept(v0, arg0);".into())),
        ];
        optimize(&mut rows, &ops);
        assert!(matches!(&rows[2].1,Code(s) if s=="T.accept(v0, arg0);"));
    }
    #[test]
    fn wide_crosses_bank_boundary() {
        let rows = vec![
            (1, Code("v127 = 4;".into())),
            (2, Code("return v127;".into())),
        ];
        let ops = [(1, "const-wide/16 v127, 4"), (2, "return-wide v127")];
        assert_eq!(window(&rows, &ops, 0).unwrap()[0], 1 << 127);
        assert_eq!(window(&rows, &ops, 1).unwrap()[0], 1);
    }
    #[test]
    fn large_method_high_register() {
        let mut rows = vec![(1, Skip); 5000];
        rows.push((2, Code("return v300;".into())));
        assert_eq!(window(&rows, &[], 2).unwrap()[0], 1 << 44);
    }
}
