// SPDX-License-Identifier: GPL-3.0-only
//! Conservative recovery for contiguous protected regions. Keep the
//! original labels and directives if any exceptional edge is ambiguous.
use super::{
    Registers,
    flow::{Node, Node::*, structure},
    ty,
};

type Row = (usize, Node);

fn raw(row: &Row) -> Option<&str> {
    if let Raw(s) = &row.1 { Some(s) } else { None }
}
fn label(rows: &[Row], name: &str) -> Option<usize> {
    let key = name.strip_prefix(':')?;
    rows.iter()
        .position(|(_, n)| matches!(n,Label(s) if s==key))
}
fn terminal(node: &Node) -> bool {
    matches!(node,Code(s) if s=="return;" || s.starts_with("return ") || s.starts_with("throw "))
}
fn blank(rows: &mut [Row]) {
    for (_, node) in rows {
        *node = Skip;
    }
}
fn refs(rows: &[Row], name: &str) -> usize {
    rows.iter()
        .filter(|(_, n)| matches!(n,Jump(s)|Branch{target:s,..} if s==name))
        .count()
}
fn closed(rows: &[Row], lo: usize, hi: usize) -> bool {
    let mut labels = std::collections::HashMap::new();
    for (i, (_, node)) in rows.iter().enumerate() {
        if let Label(name) = node
            && labels.insert(name, i).is_some()
        {
            return false;
        }
    }
    rows.iter().enumerate().all(|(i, (_, node))| match node {
        Jump(s) | Branch { target: s, .. } => labels
            .get(s)
            .is_some_and(|j| (lo..hi).contains(&i) == (lo..hi).contains(j)),
        _ => true,
    })
}

pub(super) fn lift(rows: &mut Vec<Row>, regs: &Registers) -> bool {
    if rows.len() > 4096
        || !rows
            .iter()
            .any(|r| raw(r).is_some_and(|s| s.starts_with(".catch")))
    {
        return false;
    }
    if recover(rows, regs).is_some() {
        return true;
    }
    if let Some(result) = nested(rows, regs) {
        *rows = result;
        return true;
    }
    false
}

// Collapse an inner catch only if its continuation lies inside the outer
// protected range. Work on a copy so failures preserve both directives.
fn nested(rows: &[Row], regs: &Registers) -> Option<Vec<Row>> {
    let n = rows.len().checked_sub(2)?;
    let region = |i: usize| {
        let rule = raw(&rows[i])?.strip_prefix(".catch ")?;
        let (_, rest) = rule.split_once('{')?;
        let (range, target) = rest.split_once('}')?;
        let (lo, hi) = range.split_once("..")?;
        Some((
            label(rows, lo.trim())?,
            label(rows, hi.trim())?,
            label(rows, target.trim())?,
            i,
        ))
    };
    let mut pair = [region(n)?, region(n + 1)?];
    pair.sort_unstable();
    let [(outer, limit, _, od), (a, b, h, id)] = pair;
    let Jump(to) = &rows.get(b + 1)?.1 else {
        return None;
    };
    let end = label(rows, &format!(":{to}"))?;
    if !(outer < a && a < b && b < h && h < end && end < limit) || !closed(rows, a, end + 1) {
        return None;
    }
    // A catch variable cannot be read after its scope ends.
    if let Some(reg) = raw(rows.get(h + 1)?).and_then(|s| s.strip_prefix("move-exception ")) {
        let var = regs.get(reg);
        if rows[end + 1..n].iter().any(|(_, node)| match node {
            Code(s) | Raw(s) => s
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .any(|v| v == var),
            Label(_) | Jump(_) | Skip => false,
            _ => true,
        }) {
            return None;
        }
    }
    let mut inner = rows[a..=end].to_vec();
    inner.push(rows[id].clone());
    recover(&mut inner, regs)?;
    inner.pop();
    if inner.len() != end - a + 1 {
        return None;
    }
    let mut result = rows[..n].to_vec();
    result[a..=end].clone_from_slice(&inner);
    result.push(rows[od].clone());
    recover(&mut result, regs)?;
    Some(result)
}
fn recover(rows: &mut Vec<Row>, regs: &Registers) -> Option<()> {
    if rows.iter().any(|(_, n)| matches!(n, Dispatch(_))) {
        return None;
    }
    let mut directives = rows
        .iter()
        .enumerate()
        .filter_map(|(i, r)| raw(r).filter(|s| s.starts_with(".catch")).map(|s| (i, s)));
    let (directive, rule) = directives.next()?;
    if directives.next().is_some() {
        return None;
    }
    let (kind, rest) = rule.split_once('{')?;
    let (range, target) = rest.split_once('}')?;
    let (lo, hi) = range.split_once("..")?;
    let (lo, hi, target) = (lo.trim(), hi.trim(), target.trim());
    let (a, b, h) = (label(rows, lo)?, label(rows, hi)?, label(rows, target)?);
    if !(a < b && b < h) || [lo, hi, target].iter().any(|s| refs(rows, &s[1..]) != 0) {
        return None;
    }
    let all = kind.trim() == ".catchall";
    let exception = if all {
        "Throwable".to_owned()
    } else {
        ty(kind.trim().strip_prefix(".catch ")?)
    };
    let moved = raw(rows.get(h + 1)?).and_then(|s| s.strip_prefix("move-exception "));
    let var = moved
        .map(|r| regs.get(r))
        .unwrap_or_else(|| "ignored".into());
    let start = h + 1 + usize::from(moved.is_some());
    let last = if directive == rows.len() - 1 {
        directive
    } else if directive == b + 1 {
        rows.len()
    } else {
        return None;
    };
    let normal = b + 1 + usize::from(directive == b + 1);
    if normal >= h || start >= last {
        return None;
    }
    let rethrows =
        moved.is_some() && matches!(&rows[last-1].1,Code(s) if s==&format!("throw {var};"));

    if all
        && a > 0
        && moved.is_some()
        && let Some(lock) = raw(&rows[a - 1]).and_then(|s| s.strip_prefix("monitor-enter "))
    {
        let exit = format!("monitor-exit {lock}");
        // Either a direct handler, or a handler that jumps backwards to
        // a shared monitor-exit and rethrow sequence.
        let release = if rethrows && start + 2 == last && raw(&rows[start]) == Some(&exit) {
            if raw(&rows[b - 1]) == Some(&exit) {
                b - 1
            } else if raw(&rows[normal]) == Some(&exit) {
                normal
            } else {
                return None;
            }
        } else if b >= 4
            && start + 1 == last
            && h == b + 2
            && matches!(&rows[b+1].1,Code(s) if s==&format!("throw {var};"))
            && matches!((&rows[start].1,&rows[b-2].1),(Jump(t),Label(l)) if t==l && refs(rows,t)==1)
            && raw(&rows[b - 1]) == Some(&exit)
            && raw(&rows[b - 4]) == Some(&exit)
            && terminal(&rows[b - 3].1)
        {
            b - 4
        } else {
            return None;
        };
        if release <= a
            || !closed(rows, a + 1, release)
            || rows[a + 1..release]
                .iter()
                .any(|r| raw(r).is_some_and(|s| s.starts_with("monitor-")))
        {
            return None;
        }
        let lock_name = regs.get(lock);
        if var==lock_name || rows[a+1..release].iter().any(|(_,n)|matches!(n,Code(text) if text.split_once(" = ").is_some_and(|(key,_)|key==lock_name))){
            return None;
        }
        let head = format!("synchronized ({lock_name})");
        structure(&mut rows[a + 1..release]);
        rows[a - 1].1 = Open(head);
        rows[a].1 = Skip;
        rows[release].1 = Close(String::new());
        if release < b - 1 {
            blank(&mut rows[release + 2..h]);
        }
        if release != b {
            rows[b].1 = Skip;
        }
        blank(&mut rows[h..last]);
        rows[directive].1 = Skip;
        return Some(());
    }

    if !closed(rows, a + 1, b) {
        return None;
    }
    // A catch-all is finally only when the normal and exceptional paths
    // contain identical straight-line cleanup followed by a rethrow.
    let cleanup_matches = |(x, y): (&Row, &Row)| {
        let (Code(s), Code(t)) = (&x.1, &y.1) else {
            return false;
        };
        s == t
            && !terminal(&x.1)
            && !s
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .any(|v| v == var)
    };
    if all
        && rethrows
        && last > start + 1
        && h - normal == last - start
        && matches!(&rows[h-1].1,Code(s) if s.starts_with("return"))
        && rows[normal..h - 1]
            .iter()
            .zip(&rows[start..last - 1])
            .all(cleanup_matches)
    {
        structure(&mut rows[a + 1..b]);
        rows[a].1 = Open("try".into());
        rows[b].1 = Handler("finally".into());
        blank(&mut rows[h..last]);
        rows[directive].1 = Skip;
        let ret = std::mem::replace(&mut rows[h - 1].1, Close(String::new()));
        rows[h] = (rows[h - 1].0, ret);
        return Some(());
    }

    if normal + 1 != h || var == "this" {
        return None;
    }
    let (end, join) = match &rows[normal].1 {
        Jump(to) => {
            let k = label(rows, &format!(":{to}"))?;
            if k <= start || k >= last || refs(rows, to) != 1 {
                return None;
            }
            (k, true)
        }
        Code(s) if s.starts_with("return") && terminal(&rows[last - 1].1) => (last, false),
        _ => return None,
    };
    if !closed(rows, start, end) {
        return None;
    }
    // A catch argument is local to its block. Avoid hiding a register
    // whose value is also live in the continuation.
    if moved.is_some()
        && join
        && end + 1 < last
        && rows[end + 1..last].iter().any(|(_, n)| match n {
            Code(s) => s
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .any(|v| v == var),
            _ => true,
        })
    {
        return None;
    }
    structure(&mut rows[a + 1..b]);
    structure(&mut rows[start..end]);
    rows[a].1 = Open("try".into());
    rows[b].1 = Skip;
    if join {
        rows[normal].1 = Skip;
    }
    rows[h].1 = Handler(format!("catch ({exception} {var})"));
    if start > h + 1 {
        rows[h + 1].1 = Skip;
    }
    rows[directive].1 = Skip;
    if join {
        rows[end].1 = Close(String::new());
    } else {
        rows.push((rows[last - 1].0, Close(String::new())));
    }
    Some(())
}
