// SPDX-License-Identifier: GPL-3.0-only
//! Split register lifetimes at definite, non-bypassable writes, after
//! structuring. A backedge or a forward jump spanning a write forbids a split.
use super::{
    Line, Registers,
    flow::Node::{self, *},
    simplify::{inferred, local, mentions},
    values,
};
use std::collections::{BTreeMap, HashMap, HashSet};
type Row = (usize, Node);
fn text(n: &Node) -> Option<&str> {
    match n {
        Code(s) | Open(s) | Close(s) => Some(s),
        Branch { test, .. } => Some(test),
        _ => None,
    }
}
fn stem(ty: &str) -> &str {
    if ty.ends_with("[]") {
        return "array";
    }
    match ty {
        "boolean" => "flag",
        "java.lang.String" => "text",
        "long" => "longValue",
        "double" => "doubleValue",
        "int" | "short" | "byte" | "float" => "number",
        "java.util.List" | "java.util.ArrayList" => "list",
        "java.util.Iterator" => "iterator",
        "java.util.Set" | "java.util.HashSet" => "set",
        "java.lang.StringBuilder" => "builder",
        "android.content.Context" => "context",
        "android.os.Bundle" => "bundle",
        "android.content.Intent" => "intent",
        "android.view.View" => "view",
        "android.net.Uri" => "uri",
        "java.util.Map" => "map",
        "java.lang.Class" => "type",
        "java.lang.Throwable" => "error",
        _ => "value",
    }
}
pub(super) fn recover(rows: &mut [Row], ops: &[Line], regs: &Registers) {
    if rows.len() > 16384
        || !rows
            .iter()
            .any(|(_, n)| matches!(n, Open(_) | Branch { .. } | Jump(_)))
        || rows
            .iter()
            .any(|(_, n)| matches!(n, Raw(_) | Dispatch(_) | Handler(_)))
    {
        return;
    }
    let mut labels = HashMap::new();
    for (i, (_, n)) in rows.iter().enumerate() {
        if let Label(l) = n
            && labels.insert(l.as_str(), i).is_some()
        {
            return;
        }
    }
    let mut span = vec![0i32; rows.len() + 1];
    for (i, (_, n)) in rows.iter().enumerate() {
        if let Branch { target, .. } | Jump(target) = n {
            let Some(&j) = labels.get(target.as_str()) else {
                return;
            };
            span[i.min(j)] += 1;
            span[i.max(j) + 1] -= 1;
        }
    }
    let mut used: HashSet<String> = regs.names.values().cloned().collect();
    let mut sites = BTreeMap::<String, Vec<usize>>::new();
    let mut starts = HashSet::new();
    let (mut depth, mut crossing) = (0i32, 0i32);
    for (i, (_, n)) in rows.iter().enumerate() {
        crossing += span[i];
        if let Some(s) = text(n) {
            for word in s
                .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '$')
                .filter(|w| w.ends_with(|c: char| c.is_ascii_digit()) && !local(w))
            {
                used.insert(word.into());
            }
            if let Code(s) = n
                && let Some((lhs, rhs)) = s.split_once(" = ")
            {
                if let Some((_, decl)) = lhs.rsplit_once(' ') {
                    used.insert(decl.into());
                }
                if depth == 0 && crossing == 0 && local(lhs) && !mentions(rhs, lhs) {
                    starts.insert(i);
                }
            }
            for key in s
                .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '$')
                .filter(|k| local(k))
            {
                let list = sites.entry(key.into()).or_default();
                if list.last() != Some(&i) {
                    list.push(i)
                }
            }
        }
        match n {
            Open(_) => depth += 1,
            Close(_) => depth -= 1,
            _ => {}
        }
    }
    if depth != 0 {
        return;
    }
    let mut edits = BTreeMap::<usize, BTreeMap<String, String>>::new();
    for (key, ids) in sites {
        if used.contains(&key) {
            continue;
        }
        let mut lifetime = 0;
        for (p, &start) in ids.iter().enumerate() {
            if !starts.contains(&start)
                || !matches!(&rows[start].1,Code(s) if s.split_once(" = ").is_some_and(|(l,_)|l==key))
            {
                continue;
            }
            let end=p+1+ids[p+1..].iter().take_while(|&&i|!(starts.contains(&i)&&matches!(&rows[i].1,Code(s) if s.split_once(" = ").is_some_and(|(l,_)|l==key)))).count();
            if end == p + 1 {
                continue;
            }
            let mut ty = None;
            let mut ok = true;
            for &i in &ids[p..end] {
                if let Code(s) = &rows[i].1
                    && s.split_whitespace().next() == Some(key.as_str())
                {
                    let Some(t) = ops
                        .binary_search_by_key(&rows[i].0, |x| x.0)
                        .ok()
                        .and_then(|j| inferred(ops[j].1))
                    else {
                        ok = false;
                        break;
                    };
                    if ty.as_ref().is_some_and(|v| v != &t) {
                        ok = false;
                        break;
                    }
                    ty = Some(t);
                }
            }
            let Some(t) = ty.filter(|_| ok) else { continue };
            let base = format!("{}{}", stem(&t), &key[1..]);
            lifetime += 1;
            let name = if lifetime == 1 {
                base
            } else {
                format!("{base}_{lifetime}")
            };
            if !used.insert(name.clone()) {
                continue;
            }
            for &i in &ids[p..end] {
                edits
                    .entry(i)
                    .or_default()
                    .insert(key.clone(), name.clone());
            }
            if let Code(s) = &mut rows[start].1 {
                *s = format!("{t} {s}")
            }
        }
    }
    for (i, map) in edits {
        match &mut rows[i].1 {
            Code(s) | Open(s) | Close(s) => *s = values::rename(s, &map),
            Branch { test, inverse, .. } => {
                *test = values::rename(test, &map);
                *inverse = values::rename(inverse, &map)
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_definite_writes_in_separate_scopes() {
        let mut rows = Vec::new();
        for i in [1, 5] {
            rows.extend([
                (i, Code("v0 = T.read();".into())),
                (i + 1, Open("if (flag)".into())),
                (i + 2, Code("T.use(v0);".into())),
                (i + 3, Close(String::new())),
            ]);
        }
        let read = "invoke-static {}, Ldemo/T;->read()Ljava/lang/String;";
        recover(&mut rows, &[(1, read), (5, read)], &Registers::default());
        assert!(matches!(&rows[2].1,Code(s) if s=="T.use(text0);"));
        assert!(matches!(&rows[6].1,Code(s) if s=="T.use(text0_2);"));
    }
}
