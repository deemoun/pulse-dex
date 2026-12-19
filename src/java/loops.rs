// SPDX-License-Identifier: GPL-3.0-only
//! Recover private loop regions before generic if/else recognition.
use super::{
    Line, Registers,
    flow::Node::{self, *},
    simplify::{local, mentions, references},
};
use std::collections::{HashMap, HashSet};
type Row = (usize, Node);

fn assign(row: &Row) -> Option<(&str, &str)> {
    let Code(s) = &row.1 else { return None };
    s.strip_suffix(';')?.split_once(" = ")
}
fn edge(n: &Node) -> Option<&str> {
    match n {
        Jump(t) | Branch { target: t, .. } => Some(t),
        _ => None,
    }
}

// A temporary may be reused for next() immediately, but must not be read
// on either successor before it is redefined.
fn dead(rows: &[Row], key: &str) -> bool {
    for row in rows {
        if let Some((dst, expr)) = assign(row)
            && dst == key
        {
            return !mentions(expr, key);
        }
        if references(&row.1, key) {
            return false;
        }
        if matches!(&row.1, Code(s) if s == "return;" || s.starts_with("return ") || s.starts_with("throw "))
        {
            return true;
        }
        if !matches!(row.1, Code(_) | Skip) {
            return false;
        }
    }
    true
}
pub(super) fn recover(
    rows: &mut [Row],
    labels: &HashMap<String, usize>,
    counts: &HashMap<String, usize>,
) {
    post_tests(rows, labels, counts);
    for start in 0..rows.len() {
        let Label(head) = &rows[start].1 else {
            continue;
        };
        let mut guard = start + 1;
        while guard < rows.len() && guard - start <= 8 && matches!(rows[guard].1, Code(_) | Skip) {
            guard += 1
        }
        let Some((
            _,
            Branch {
                test,
                inverse,
                target,
            },
        )) = rows.get(guard)
        else {
            continue;
        };
        let Some(&end) = labels.get(target) else {
            continue;
        };
        if end <= guard + 1 || !matches!(&rows[end - 1].1, Jump(to) if to == head) {
            continue;
        }
        let mut breaks = 1;
        let mut continues = 1;
        let mut valid = true;
        for (_, n) in &rows[guard + 1..end - 1] {
            if let Some(to) = edge(n) {
                if to == head {
                    continues += 1
                } else if to == target {
                    breaks += 1
                } else {
                    valid = false;
                    break;
                }
            } else if !matches!(n, Code(_) | Skip) {
                valid = false;
                break;
            }
        }
        if !valid || counts.get(head) != Some(&continues) || counts.get(target) != Some(&breaks) {
            continue;
        }
        let head = head.clone();
        let mut condition = inverse.clone();
        let mut prelude = guard != start + 1;
        if guard == start + 2
            && let Some((key, rhs)) = assign(&rows[start + 1])
            && local(key)
            && (inverse == key || inverse == &format!("!{key}"))
            && !mentions(rhs, key)
            && dead(&rows[guard + 1..end - 1], key)
            && dead(&rows[end + 1..], key)
        {
            condition = if inverse == key {
                rhs.into()
            } else {
                format!("!({rhs})")
            };
            prelude = false;
        }
        let test = test.clone();
        for (_, n) in &mut rows[guard + 1..end - 1] {
            if let Some(to) = edge(n) {
                let stmt = if to == head { "continue;" } else { "break;" };
                *n = if let Branch { test, .. } = n {
                    Code(format!("if ({test}) {stmt}"))
                } else {
                    Code(stmt.into())
                };
            }
        }
        if prelude {
            rows[start].1 = Open("while (true)".into());
            rows[guard].1 = Code(format!("if ({test}) break;"));
        } else {
            for (_, n) in &mut rows[start..guard] {
                *n = Skip
            }
            rows[guard].1 = Open(format!("while ({condition})"));
        }
        rows[end - 1].1 = Skip;
        rows[end].1 = Close(String::new());
    }
}

fn ident(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '$'))
}
fn path(s: &str) -> bool {
    s.split('.').all(ident)
}
fn cast<'a>(row: &'a Row, key: &str) -> Option<&'a str> {
    let (dst, rhs) = assign(row)?;
    let (ty, src) = rhs.strip_prefix('(')?.split_once(") ")?;
    (dst == key && src == key && path(ty)).then_some(ty)
}
fn fresh(base: &str, names: &mut HashSet<String>) -> String {
    let mut s = base.to_owned();
    let mut i = 2;
    while !names.insert(s.clone()) {
        s = format!("{base}{i}");
        i += 1;
    }
    s
}

// Only inline adjacent field reads. A chain consumes its receiver first,
// so no calls, writes or possible null checks can change evaluation order.
fn chains(rows: &mut [Row]) {
    let mut prev: Option<usize> = None;
    for i in 0..rows.len() {
        if matches!(rows[i].1, Skip) {
            continue;
        }
        if let Some(j) = prev
            && let Some((key, first)) = assign(&rows[j])
            && local(key)
            && path(first)
            && first.contains('.')
            && first.len() < 512
            && let Some((dst, next)) = assign(&rows[i])
            && dst == key
            && let Some(field) = next.strip_prefix(key).and_then(|s| s.strip_prefix('.'))
            && ident(field)
        {
            rows[i].1 = Code(format!("{key} = {first}.{field};"));
            rows[j].1 = Skip;
        }
        prev = Some(i);
    }
}

pub(super) fn iterators(rows: &mut [Row], regs: &Registers, ops: &[Line]) {
    if rows.len() > 4096
        || rows.iter().any(|(_, n)| {
            matches!(
                n,
                Raw(_) | Dispatch(_) | Handler(_) | Jump(_) | Label(_) | Branch { .. }
            )
        })
    {
        return;
    }
    chains(rows);
    if !rows
        .iter()
        .any(|(_, n)| matches!(n, Open(s) if s.ends_with(".hasNext())")))
    {
        return;
    }
    let source: HashMap<_, _> = ops.iter().copied().collect();
    let mut names: HashSet<_> = regs.names.values().cloned().collect();
    for guard in 0..rows.len() {
        if !matches!(rows[guard].1, Open(_)) {
            continue;
        }
        let _ = iterator(rows, guard, &source, &mut names);
    }
}
fn instance_call(op: &str, signature: &str) -> bool {
    (op.starts_with("invoke-interface") || op.starts_with("invoke-virtual"))
        && op.ends_with(signature)
}

fn iterator(
    rows: &mut [Row],
    guard: usize,
    source: &HashMap<usize, &str>,
    names: &mut HashSet<String>,
) -> Option<()> {
    let Open(cond) = &rows[guard].1 else {
        return None;
    };
    let it = cond.strip_prefix("while (")?.strip_suffix(".hasNext())")?;
    if !local(it) || guard < 3 || !instance_call(source.get(&rows[guard - 1].0)?, "->hasNext()Z") {
        return None;
    }
    if !matches!(rows[guard - 1].1, Skip) || !matches!(rows[guard - 2].1, Skip) {
        return None;
    }
    let mut init = guard - 3;
    let checked = cast(&rows[init], it);
    if checked.is_some() {
        init = init.checked_sub(1)?;
    }
    let (reg, call) = assign(&rows[init])?;
    let receiver = call.strip_suffix(".iterator()")?;
    if reg != it
        || !path(receiver)
        || !instance_call(
            source.get(&rows[init].0)?,
            "->iterator()Ljava/util/Iterator;",
        )
    {
        return None;
    }
    let next = (guard + 1..rows.len()).find(|&i| !matches!(rows[i].1, Skip))?;
    let (item, call) = assign(rows.get(next)?)?;
    if item == it
        || !local(item)
        || call != format!("{it}.next()")
        || !instance_call(source.get(&rows[next].0)?, "->next()Ljava/lang/Object;")
    {
        return None;
    }
    let candidate = (next + 1..rows.len()).find(|&i| !matches!(rows[i].1, Skip))?;
    let ty = cast(&rows[candidate], item);
    let body = candidate + usize::from(ty.is_some());
    let end = body
        + rows[body..]
            .iter()
            .position(|(_, n)| !matches!(n, Code(_) | Skip))?;
    if !matches!(&rows[end].1, Close(s) if s.is_empty())
        || rows[body..end].iter().any(|(_, n)| references(n, it))
        || rows[end + 1..]
            .iter()
            .any(|(_, n)| references(n, it) || references(n, item))
    {
        return None;
    }
    // Inline the source only when iterator() overwrites the same register.
    let mut start = init;
    let mut collection = receiver.to_owned();
    if init > 0
        && let Some((dst, rhs)) = assign(&rows[init - 1])
        && dst == receiver
        && dst == it
        && path(rhs)
        && rhs.contains('.')
    {
        collection = rhs.to_owned();
        start -= 1;
    }
    let label = fresh("item", names);
    let mut body_text = Vec::new();
    let alias = std::collections::BTreeMap::from([(item.to_owned(), label.clone())]);
    let mut alive = true;
    for (i, row) in rows.iter().enumerate().take(end).skip(body) {
        let Code(s) = &row.1 else { continue };
        if !alive {
            continue;
        }

        let updated = if let Some((dst, rhs)) = assign(row)
            && dst == item
        {
            alive = false;
            format!("{item} = {};", super::values::rename(rhs, &alias))
        } else {
            if s.starts_with(&format!("{item} ")) {
                return None;
            }
            super::values::rename(s, &alias)
        };
        body_text.push((i, updated));
    }
    let type_name = ty.unwrap_or("Object");
    let call = format!("{collection}.iterator()");
    let head = if let Some(t) = checked {
        let name = fresh("iterator", names);
        let decl = format!("{t} {name} = ({t}) {call};");
        let value = if ty.is_some() {
            format!("({type_name}) ")
        } else {
            String::new()
        };
        (
            Some(decl),
            format!("while ({name}.hasNext())"),
            Some(format!("{type_name} {label} = {value}{name}.next();")),
        )
    } else {
        (
            None,
            format!("for ({type_name} {label} : {collection})"),
            None,
        )
    };
    for (_, n) in &mut rows[start..body] {
        *n = Skip
    }
    if let Some(decl) = head.0 {
        rows[init].1 = Code(decl)
    }
    rows[guard].1 = Open(head.1);
    if let Some(value) = head.2 {
        rows[next].1 = Code(value)
    }
    for (i, s) in body_text {
        rows[i].1 = Code(s)
    }
    let _ = inline_field_call(rows, body, end);
    Some(())
}

// The final two loads and the call must have exactly the same left-to-right
// evaluation order. Both temporaries must be dead after the call and on
// re-entry to the loop. Only handle the complete straight-line body.
fn inline_field_call(rows: &mut [Row], body: usize, end: usize) -> Option<()> {
    let mut indices = (body..end).filter(|&i| !matches!(rows[i].1, Skip));
    let (a, b, c) = (indices.next()?, indices.next()?, indices.next()?);
    if indices.next().is_some() {
        return None;
    }
    let (recv, object) = assign(&rows[a])?;
    let (arg, value) = assign(&rows[b])?;
    if !local(recv)
        || !local(arg)
        || arg == recv
        || !path(object)
        || !path(value)
        || !object.contains('.')
        || !value.contains('.')
        || [recv, arg].iter().any(|k| {
            mentions(object, k)
                || mentions(value, k)
                || rows[end + 1..].iter().any(|(_, n)| references(n, k))
        })
    {
        return None;
    }
    let Code(call) = &rows[c].1 else { return None };
    let method = call
        .strip_prefix(recv)?
        .strip_prefix('.')?
        .strip_suffix(&format!("({arg});"))?;
    if !ident(method) {
        return None;
    }
    rows[c].1 = Code(format!("{object}.{method}({value});"));
    rows[a].1 = Skip;
    rows[b].1 = Skip;
    Some(())
}

// Fold a boolean producer into a post-test only if the previous iteration
// cannot supply an observable value of the temporary.
fn post_tests(rows: &mut [Row], labels: &HashMap<String, usize>, counts: &HashMap<String, usize>) {
    for i in 1..rows.len() {
        let Branch { test, target, .. } = &rows[i].1 else {
            continue;
        };
        let Some(&start) = labels.get(target) else {
            continue;
        };
        if start >= i - 1 || counts.get(target) != Some(&1) {
            continue;
        }
        let Some((key, rhs)) = assign(&rows[i - 1]) else {
            continue;
        };
        if !local(key)
            || mentions(rhs, key)
            || !(test == key || test == &format!("!{key}"))
            || !rows[start + 1..i - 1]
                .iter()
                .all(|(_, n)| matches!(n, Code(_) | Skip) && !references(n, key))
            || !dead(&rows[i + 1..], key)
        {
            continue;
        }
        let cond = if test == key {
            rhs.to_owned()
        } else {
            format!("!({rhs})")
        };
        rows[i].1 = Close(format!(" while ({cond});"));
        rows[i - 1].1 = Skip;
        rows[start].1 = Open("do".into());
    }
}
