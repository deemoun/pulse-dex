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
    if let Some(result) = regions(rows, regs)
        .or_else(|| nested(rows, regs))
        .or_else(|| {
            if regs.readable {
                hierarchy(rows, regs, 0)
            } else {
                None
            }
        })
    {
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

// DEX places directives either after the protected range or at method end.
// Resolve every boundary before editing. Reject shared normal entry points.
struct Rule {
    a: usize,
    b: usize,
    h: usize,
    kind: Option<String>,
}
fn regions(rows: &[Row], regs: &Registers) -> Option<Vec<Row>> {
    if rows.iter().any(|(_, n)| matches!(n, Dispatch(_))) {
        return None;
    }
    let mut code = Vec::new();
    let mut rules = Vec::new();
    let mut labels = std::collections::HashMap::new();
    for row in rows {
        if let Some(s) = raw(row).filter(|s| s.starts_with(".catch")) {
            if rules.len() >= 32 {
                return None;
            }
            rules.push(s);
        } else {
            if let Label(name) = &row.1
                && labels.insert(name.as_str(), code.len()).is_some()
            {
                return None;
            }
            code.push(row.clone())
        }
    }
    let lookup = |s: &str| labels.get(s.trim().strip_prefix(':')?).copied();
    let mut parsed = Vec::new();
    for rule in rules {
        let (k, rest) = rule.split_once('{')?;
        let (span, to) = rest.split_once('}')?;
        let (lo, hi) = span.split_once("..")?;
        let (a, b, h) = (lookup(lo)?, lookup(hi)?, lookup(to)?);
        if a >= b || b > h {
            return None;
        }
        let kind = if k.trim() == ".catchall" {
            None
        } else {
            let desc = k.trim().strip_prefix(".catch ")?;
            if !desc.starts_with('L') || !desc.ends_with(';') {
                return None;
            }
            Some(ty(desc))
        };
        parsed.push(Rule { a, b, h, kind })
    }
    let first = parsed.first()?;
    let (a, b, h) = (first.a, first.b, first.h);

    let private = |i: usize| matches!(&code[i].1,Label(s) if refs(&code,s)==0);
    if !private(a) {
        return None;
    }
    if first.kind.is_none()
        && a > 0
        && let Some(lock) = raw(&code[a - 1]).and_then(|s| s.strip_prefix("monitor-enter "))
    {
        if !private(b) || !private(h) {
            return None;
        }
        let lock = lock.to_owned();
        if regs.readable && parsed.len() >= 3 {
            return split_monitor(code, &parsed, &lock, regs);
        }
        return monitor(code, &parsed, lock, regs);
    }
    if !closed(&code, a + 1, b) {
        return None;
    }
    // An ignored exception resumes at the first instruction after the try.
    if b == h && parsed.len() == 1 {
        let t = first.kind.as_deref().unwrap_or("Throwable");
        if code
            .get(h + 1)
            .and_then(raw)
            .is_some_and(|s| s.starts_with("move-exception"))
        {
            return None;
        }
        structure(&mut code[a + 1..b]);
        code[a].1 = Open("try".into());
        let anchor = code[b].0;
        code.splice(
            b..b,
            [
                (anchor, Handler(format!("catch ({t} ignored)"))),
                (anchor, Close(String::new())),
            ],
        );
        if private_label(&code[b + 2], &code) {
            code[b + 2].1 = Skip
        }
        return Some(code);
    }
    if !private(b) || !private(h) {
        return None;
    }
    if parsed.len() == 1 && first.kind.is_some() && regs.readable {
        return detached(code, first, regs);
    }
    if first.kind.is_some()
        && parsed.iter().any(|r| r.kind.is_none() && r.a != a)
        && (regs.readable || parsed.len() == 3)
    {
        return typed_finally(code, &parsed, regs);
    }
    if parsed.iter().any(|r| r.a != a || r.b != b || !private(r.h)) {
        return None;
    }
    if first.kind.is_none()
        && parsed.len() == 1
        && let Jump(target) = &code.get(h.checked_sub(1)?)?.1
    {
        let join = *labels.get(target.as_str())?;
        let var = regs.get(raw(code.get(h + 1)?)?.strip_prefix("move-exception ")?);
        if join <= h + 3
            || h <= b + 2
            || refs(&code, target) != 1
            || join - h - 3 != h - b - 2
            || !matches!(&code[join-1].1, Code(s) if s == &format!("throw {var};"))
            || !same_cleanup(&code[b + 1..h - 1], &code[h + 2..join - 1], &var)
        {
            return None;
        }
        structure(&mut code[a + 1..b]);
        code[a].1 = Open("try".into());
        code[b].1 = Handler("finally".into());
        blank(&mut code[h - 1..join]);
        code[join].1 = Close(String::new());
        return Some(code);
    }
    if parsed.len() == 1 && regs.readable && first.kind.is_none() {
        return detached(code, first, regs);
    }
    if parsed.len() < 2 || b + 2 != h {
        return None;
    }
    // Preserve catch priority. Group adjacent types sharing one handler.
    let mut groups: Vec<(usize, String)> = vec![];
    let mut seen = std::collections::HashSet::new();
    for r in &parsed {
        let t = r.kind.as_deref().unwrap_or("Throwable");
        if seen.contains("java.lang.Exception")
            || seen.contains("java.lang.Throwable")
            || seen.contains("Throwable")
            || !seen.insert(t)
        {
            return None;
        }
        if let Some((at, types)) = groups.last_mut() {
            if *at > r.h {
                return None;
            }
            if *at == r.h {
                if r.kind.is_none() || matches!(t, "java.lang.Exception" | "java.lang.Throwable") {
                    return None;
                }
                types.push_str(" | ");
                types.push_str(t);
                continue;
            }
        }
        groups.push((r.h, t.to_owned()))
    }
    let join = match &code[b + 1].1 {
        Jump(t) => Some(*labels.get(t.as_str())?),
        node if terminal(node) => None,
        _ => return None,
    };
    let end = join.unwrap_or(code.len());
    if end <= groups.last()?.0 {
        return None;
    }

    for (i, (pos, t)) in groups.iter().enumerate() {
        let stop = groups.get(i + 1).map_or(end, |v| v.0);
        let moved = raw(code.get(pos + 1)?).and_then(|s| s.strip_prefix("move-exception "));
        let name = moved.map_or_else(|| "ignored".into(), |r| regs.get(r));
        let start = pos + 1 + usize::from(moved.is_some());
        if start >= stop
            || name == "this"
            || moved.is_some()
                && code[end..]
                    .iter()
                    .any(|(_, n)| super::simplify::references(n, &name))
        {
            return None;
        }
        let last = match &code[stop - 1].1 {
            Jump(to) if join.is_some() && labels.get(to.as_str()) == join.as_ref() => {
                code[stop - 1].1 = Skip;
                stop - 1
            }
            n if terminal(n) || stop == end && join.is_some() => stop,
            _ => return None,
        };
        if !closed(&code, start, last) {
            return None;
        }
        structure(&mut code[start..last]);
        code[*pos].1 = Handler(format!("catch ({t} {name})"));
        if start > pos + 1 {
            code[pos + 1].1 = Skip
        }
    }
    structure(&mut code[a + 1..b]);
    code[a].1 = Open("try".into());
    code[b].1 = Skip;
    if let Some(j) = join {
        code[b + 1].1 = Skip;
        if !private_label(&code[j], &code) {
            return None;
        }
        code[j].1 = Close(String::new())
    } else {
        code.push((code.last()?.0, Close(String::new())))
    }
    Some(code)
}
fn private_label(r: &Row, rows: &[Row]) -> bool {
    matches!(&r.1,Label(s) if refs(rows,s)==0)
}

// R8 may protect the monitor-exit itself with a second catch-all and route
// the handler back through a shared release/throw tail.
fn monitor(mut code: Vec<Row>, rules: &[Rule], lock: String, regs: &Registers) -> Option<Vec<Row>> {
    let Rule { a, b, h, .. } = rules[0];
    if rules.len() > 2 || h + 3 != code.len() {
        return None;
    }
    let ex = regs.get(raw(&code[h + 1])?.strip_prefix("move-exception ")?);
    let Jump(back) = &code[h + 2].1 else {
        return None;
    };
    let release = label(&code, &format!(":{back}"))?;
    let exit = format!("monitor-exit {lock}");
    let lock = regs.get(&lock);
    if ex == lock
        || refs(&code, back) != 1
        || release <= a + 1
        || release + 3 != h - 1
        || raw(&code[release + 1]) != Some(&exit)
        || !matches!(&code[h-1].1,Code(s) if s==&format!("throw {ex};"))
    {
        return None;
    }
    let stop = if let Some(second) = rules.get(1) {
        if second.kind.is_some()
            || second.a != release
            || second.b != release + 2
            || second.h != h
            || b >= release
            || !private_label(&code[second.b], &code)
            || raw(&code[b - 1]) != Some(&exit)
            || !terminal(&code[release - 1].1)
        {
            return None;
        }
        b
    } else {
        if b != release + 2 || !terminal(&code[release - 1].1) {
            return None;
        }
        release
    };
    if !closed(&code, a + 1, stop) {
        return None;
    }
    let mut releases = 0;
    for i in a + 1..stop {
        if raw(&code[i]) == Some(&exit) {
            if i + 1 != stop && !matches!(&code[i+1].1,Code(s) if s.starts_with("return")) {
                return None;
            }
            releases += 1;
        } else if raw(&code[i]).is_some()
            || matches!(&code[i].1, Code(s) if s.split_whitespace().next() == Some(lock.as_str()))
            || matches!(&code[i].1, Code(s) if s.starts_with("return") && raw(&code[i-1]) != Some(&exit))
        {
            return None;
        }
    }
    if releases == 0 {
        return None;
    }
    code[a - 1].1 = Open(format!("synchronized ({lock})"));
    code[a].1 = Skip;
    for row in &mut code[a + 1..stop] {
        if raw(row) == Some(&exit) {
            row.1 = Skip
        }
    }
    structure(&mut code[a + 1..stop]);
    code[stop].1 = Close(String::new());
    if stop < release {
        // An earlier guard may skip the monitor and enter its continuation.
        // Local structuring must not consume a label used by that guard.
        if closed(&code, stop + 1, release) {
            structure(&mut code[stop + 1..release]);
        }
        blank(&mut code[release..]);
    } else {
        blank(&mut code[stop + 1..]);
    }
    Some(code)
}

fn same_cleanup(left: &[Row], right: &[Row], exception: &str) -> bool {
    let mut left = left.iter().filter(|r| !matches!(r.1, Skip)).peekable();
    let mut right = right.iter().filter(|r| !matches!(r.1, Skip));
    left.peek().is_some() && left.all(|x|{
        matches!((&x.1,right.next()),(Code(a),Some((_,Code(b)))) if a == b && !terminal(&x.1) && !super::simplify::mentions(a,exception))
    }) && right.next().is_none()
}

// The typed handler itself must also be protected by the catch-all.
// All three paths execute identical cleanup outside their protected ranges.
fn typed_finally(mut rows: Vec<Row>, rules: &[Rule], regs: &Registers) -> Option<Vec<Row>> {
    let count = rules.iter().take_while(|r| r.kind.is_some()).count();
    if count == 0 || rules.len() != 2 * count + 1 || rules[count..].iter().any(|r| r.kind.is_some())
    {
        return None;
    }
    let Rule {
        a, b, h: cleanup, ..
    } = rules[count];
    let first = rules[0].h;
    if first <= b + 2
        || cleanup <= first
        || !private_label(&rows[cleanup], &rows)
        || rows[a + 1..b].iter().any(|(_, n)| terminal(n))
    {
        return None;
    }
    let Jump(to) = &rows[first - 1].1 else {
        return None;
    };
    let join = label(&rows, &format!(":{to}"))?;
    let thrown = regs.get(raw(rows.get(cleanup + 1)?)?.strip_prefix("move-exception ")?);
    let normal = &rows[b + 1..first - 1];
    if join <= cleanup + 3
        || refs(&rows, to) != count + 1
        || thrown == "this"
        || !matches!(&rows[join-1].1,Code(s) if s==&format!("throw {thrown};"))
        || !same_cleanup(normal, &rows[cleanup + 2..join - 1], &thrown)
    {
        return None;
    }
    let mut arms = Vec::new();
    let mut types = std::collections::HashSet::new();
    for (i, r) in rules[..count].iter().enumerate() {
        let h = r.h;
        let kind = r.kind.as_deref()?;
        let next = rules[i + 1].h;
        let guard = &rules[count + 1 + i];
        let (start, end) = (guard.a, guard.b);
        if r.a != a
            || r.b != b
            || guard.h != cleanup
            || start != h + 2
            || end <= start + 1
            || end + 2 >= next
            || ![h, start, end]
                .iter()
                .all(|&j| private_label(&rows[j], &rows))
            || !closed(&rows, start + 1, end)
            || types.contains("java.lang.Throwable")
            || !types.insert(kind)
            || !matches!(&rows[next-1].1,Jump(j) if j==to)
        {
            return None;
        }
        let caught = regs.get(raw(&rows[h + 1])?.strip_prefix("move-exception ")?);
        if caught == "this"
            || !same_cleanup(normal, &rows[end + 1..next - 1], &caught)
            || rows[join..]
                .iter()
                .any(|(_, n)| super::simplify::references(n, &caught))
            || rows[start + 1..end].iter().any(|(_, n)| terminal(n))
        {
            return None;
        }
        arms.push((h, start, end, next, format!("catch ({kind} {caught})")));
    }
    structure(&mut rows[a + 1..b]);
    rows[a].1 = Open("try".into());
    blank(&mut rows[b..first]);
    for (h, start, end, next, header) in arms {
        structure(&mut rows[start + 1..end]);
        rows[h].1 = Handler(header);
        blank(&mut rows[h + 1..=start]);
        if next == cleanup {
            rows[end].1 = Handler("finally".into());
        } else {
            blank(&mut rows[end..next]);
        }
    }
    blank(&mut rows[cleanup - 1..join]);
    rows[join].1 = Close(String::new());
    Some(rows)
}
// A terminal out-of-line catch cannot fall through into the normal
// continuation. Move the continuation after the catch, outside the try.
fn detached(mut code: Vec<Row>, rule: &Rule, regs: &Registers) -> Option<Vec<Row>> {
    let Rule { a, b, h, .. } = *rule;
    let kind = rule.kind.as_deref().unwrap_or("Throwable");
    if h <= b + 1
        || h + 1 >= code.len()
        || !terminal(&code[h - 1].1)
        || !terminal(&code.last()?.1)
        || !closed(&code, h + 1, code.len())
        || !closed(&code, b + 1, h)
        || code
            .iter()
            .any(|(_, n)| matches!(n,Raw(s) if !s.starts_with("move-exception ")))
    {
        return None;
    }
    let moved = raw(&code[h + 1]).and_then(|s| s.strip_prefix("move-exception "));
    let var = moved
        .map(|v| regs.get(v))
        .unwrap_or_else(|| "ignored".into());
    if var == "this" {
        return None;
    }
    let start = h + 1 + usize::from(moved.is_some());
    if start >= code.len() || code[start..].iter().any(|r| raw(r).is_some()) {
        return None;
    }
    structure(&mut code[a + 1..b]);
    // Fold only identical normal and exceptional cleanup. The rest of
    // the normal continuation stays outside the protected scope.
    let size = code.len() - start - 1;
    if rule.kind.is_none()
        && start > h + 1
        && b + 1 + size < h
        && matches!(&code.last()?.1,Code(s) if s==&format!("throw {var};"))
        && same_cleanup(
            &code[b + 1..b + 1 + size],
            &code[start..code.len() - 1],
            &var,
        )
        && closed(&code, b + 1 + size, h)
    {
        code[a].1 = Open("try".into());
        code[b].1 = Handler("finally".into());
        code.truncate(h);
        code.insert(b + 1 + size, (code[b].0, Close(String::new())));
        return Some(code);
    }
    structure(&mut code[b + 1..h]);
    structure(&mut code[start..]);
    let mut handler = code.split_off(h);
    let normal = code.split_off(b + 1);
    code[a].1 = Open("try".into());
    code[b].1 = Skip;
    handler[0].1 = Handler(format!("catch ({kind} {var})"));
    if start > h + 1 {
        handler[1].1 = Skip
    }
    code.extend(handler);
    code.push((code.last()?.0, Close(String::new())));
    code.extend(normal);
    Some(code)
}

// Kotlin may split a synchronized block around early returns. Every gap
// must be a non-throwing predicate followed by release and return.
fn split_monitor(
    mut code: Vec<Row>,
    rules: &[Rule],
    lock: &str,
    regs: &Registers,
) -> Option<Vec<Row>> {
    let Rule { a, h, .. } = rules[0];
    let last = rules.last()?;
    let release = last.a;
    if h + 3 != code.len()
        || last.b != release + 2
        || h != last.b + 2
        || rules.iter().any(|r| r.kind.is_some() || r.h != h)
        || !private_label(&code[last.b], &code)
        || !closed(&code, a + 1, release)
    {
        return None;
    }
    let ex = regs.get(raw(&code[h + 1])?.strip_prefix("move-exception ")?);
    let exit = format!("monitor-exit {lock}");
    let name = regs.get(lock);
    if ex == name
        || raw(&code[release + 1]) != Some(&exit)
        || !matches!(&code[h-1].1,Code(s) if s==&format!("throw {ex};"))
        || !matches!((&code[h+2].1,&code[release].1),(Jump(j),Label(l)) if j==l && refs(&code,l)==1)
    {
        return None;
    }
    for (i, pair) in rules.windows(2).enumerate() {
        let (lo, hi, next) = (pair[0].a, pair[0].b, pair[1].a);
        if next <= hi
            || !private_label(&code[hi], &code)
            || code[lo + 1..hi].iter().any(|(_, n)| match n {
                Code(s) => {
                    s.starts_with("return") || s.split_whitespace().next() == Some(name.as_str())
                }
                Skip => false,
                _ => true,
            })
        {
            return None;
        }
        if i + 2 == rules.len() {
            if next != hi + 3 {
                return None;
            }
        } else if next != hi + 4
            || !matches!((&code[hi+1].1,&code[next].1),(Branch{target,..},Label(l)) if target==l && refs(&code,l)==1)
        {
            return None;
        }
        if raw(&code[next - 2]) != Some(&exit)
            || !matches!(&code[next-1].1,Code(s) if s.starts_with("return"))
        {
            return None;
        }
        code[hi].1 = Skip;
        code[next - 2].1 = Skip;
    }
    code[a - 1].1 = Open(format!("synchronized ({name})"));
    code[a].1 = Skip;
    structure(&mut code[a + 1..release]);
    code[release].1 = Close(String::new());
    code.truncate(release + 1);
    Some(code)
}

// Fold the innermost closed handler first. A normal join is private to
// this region. Leave overlapping ranges and shared handlers untouched.
fn hierarchy(rows: &[Row], regs: &Registers, depth: usize) -> Option<Vec<Row>> {
    if depth >= 12 {
        return None;
    }
    let mut code = vec![];
    let mut directives = vec![];
    for row in rows {
        if raw(row).is_some_and(|s| s.starts_with(".catch")) {
            directives.push(row.clone())
        } else {
            code.push(row.clone())
        }
    }
    if !(2..=24).contains(&directives.len()) {
        return None;
    }
    let mut ranges = vec![];
    for row in &directives {
        let (_, tail) = raw(row)?.split_once('{')?;
        let (span, handler) = tail.split_once('}')?;
        let (left, right) = span.split_once("..")?;
        ranges.push((
            label(&code, left.trim())?,
            label(&code, right.trim())?,
            label(&code, handler.trim())?,
        ));
    }
    for (k, &(a, b, h)) in ranges.iter().enumerate() {
        if a >= b || b >= h {
            continue;
        }
        let Some((_, Jump(target))) = code.get(h - 1) else {
            continue;
        };
        let Some(end) = label(&code, &format!(":{target}")) else {
            continue;
        };
        if end <= h || !closed(&code, a, end + 1) || refs(&code, target) != 1 {
            continue;
        }
        if ranges.iter().enumerate().any(|(i, &(x, y, z))| {
            i != k
                && ((a..=end).contains(&x)
                    || (a..=end).contains(&y)
                    || (a..=end).contains(&z)
                    || (x < a && y > end && z < end))
        }) {
            continue;
        }
        if let Some(reg) = code
            .get(h + 1)
            .and_then(raw)
            .and_then(|s| s.strip_prefix("move-exception "))
        {
            let var = regs.get(reg);
            if code[end + 1..]
                .iter()
                .any(|(_, n)| super::simplify::references(n, &var))
            {
                continue;
            }
        }
        let mut inner = code[a..=end].to_vec();
        inner.push(directives[k].clone());
        let folded = if recover(&mut inner, regs).is_some() {
            inner
        } else if let Some(r) = regions(&inner, regs) {
            r
        } else {
            continue;
        };
        if folded
            .iter()
            .any(|row| raw(row).is_some_and(|s| s.starts_with(".catch")))
        {
            continue;
        }
        let mut next = code.clone();
        next.splice(a..=end, folded);
        next.extend(
            directives
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != k)
                .map(|(_, d)| d.clone()),
        );
        if recover(&mut next, regs).is_some() {
            return Some(next);
        }
        return regions(&next, regs).or_else(|| hierarchy(&next, regs, depth + 1));
    }
    None
}
