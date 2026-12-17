// SPDX-License-Identifier: GPL-3.0-only
//! Separate typed parameter overwrites in straight-line code. Never
//! introduce a declaration that would have to escape a conditional.
use super::{
    Registers,
    flow::Node::{self, *},
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn keyword(s: &str) -> bool {
    "abstract _ assert boolean break byte case catch char class const continue default do double else enum extends final finally float for goto if implements import instanceof int interface long native new package private protected public return short static strictfp super switch synchronized this throw throws transient try void volatile while true false null var yield record sealed permits".split_whitespace().any(|k|k==s)
}
fn ident(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '$')
}
fn reference(t: &str) -> bool {
    !matches!(
        t,
        "byte" | "char" | "short" | "int" | "long" | "float" | "double" | "boolean" | "void"
    )
}

// Keep literals, qualified member names and method names intact.
pub(super) fn rename(text: &str, aliases: &BTreeMap<String, String>) -> String {
    if aliases.is_empty() {
        return text.into();
    }
    let mut out = String::new();
    let mut quote = None;
    let mut escape = false;
    let mut iter = text.char_indices().peekable();
    while let Some((i, c)) = iter.next() {
        if let Some(q) = quote {
            if escape {
                escape = false
            } else if c == '\\' {
                escape = true
            } else if c == q {
                quote = None
            }
        } else if matches!(c, '"' | '\'') {
            quote = Some(c)
        } else if ident(c) {
            while iter.peek().is_some_and(|(_, c)| ident(*c)) {
                iter.next();
            }
            let end = iter.peek().map_or(text.len(), |(j, _)| *j);
            let word = &text[i..end];
            if !text[..i].ends_with('.')
                && !text[end..].starts_with('(')
                && let Some(name) = aliases.get(word)
            {
                out.push_str(name)
            } else {
                out.push_str(word)
            }
            continue;
        }
        out.push(c);
    }
    out
}

pub(super) fn split(rows: &mut [(usize, Node)], regs: &Registers, hints: &BTreeMap<usize, String>) {
    if regs.types.is_empty() || rows.len() > 4096 {
        return;
    }
    let mut used = BTreeSet::new();
    let mut depth = 0usize;
    let mut root = 0;
    let mut candidates = BTreeSet::new();
    let mut blocked = BTreeSet::new();
    for (line, node) in rows.iter() {
        let text = match node {
            Skip | Else => continue,
            Open(s) if s.starts_with("if (") => {
                depth += 1;
                s
            }
            Open(s) if s.starts_with("synchronized (") && depth == 0 && used.is_empty() => {
                depth = 1;
                root = 1;
                s
            }
            Close(s) if s.is_empty() => {
                depth = depth.saturating_sub(1);
                continue;
            }
            Code(s) if depth >= root => {
                if let Some((key, _)) = s.split_once(" = ")
                    && regs.types.contains_key(key)
                {
                    if let Some(t) = hints.get(line)
                        && (depth == root || reference(t) && candidates.contains(key))
                    {
                        if depth == root && reference(t) {
                            candidates.insert(key.to_owned());
                        } else if depth == root {
                            blocked.insert(key.to_owned());
                        }
                    } else {
                        blocked.insert(key.to_owned());
                    }
                }
                s
            }
            Code(s) if s == "return;" => continue,
            _ => return,
        };
        used.extend(text.split(|c| !ident(c)).map(str::to_owned));
    }
    candidates.retain(|k| !blocked.contains(k));
    if candidates.is_empty() {
        return;
    }
    used.extend(regs.names.values().cloned());
    let mut aliases = BTreeMap::new();
    let mut types = regs.types.clone();
    for (line, node) in rows {
        match node {
            Open(s) => {
                for key in aliases.keys() {
                    for op in ["==", "!="] {
                        if *s == format!("if ({key} {op} 0)") {
                            *s = format!("if ({key} {op} null)");
                        }
                    }
                }
                *s = rename(s, &aliases);
                depth += 1;
            }
            Close(_) => depth = depth.saturating_sub(1),
            Code(s) => {
                if depth == root
                    && let Some((key, rhs)) = s.split_once(" = ")
                    && candidates.contains(key)
                    && let Some(t) = hints.get(line)
                    && types.get(key) != Some(t)
                {
                    let short = t.rsplit(['.', '$']).next().unwrap_or_default();
                    let stem = short
                        .strip_prefix('I')
                        .filter(|s| s.starts_with(char::is_uppercase))
                        .unwrap_or(short);
                    let mut chars = stem.chars();
                    let candidate = match chars.next() {
                        Some(first) if first.is_alphabetic() && stem.chars().all(ident) => {
                            format!("{}{}", first.to_lowercase(), chars.as_str())
                        }
                        _ => "value".into(),
                    };
                    let base = if keyword(&candidate) {
                        "value"
                    } else {
                        candidate.as_str()
                    };
                    let mut name = base.to_owned();
                    let mut suffix = 2;
                    while !used.insert(name.clone()) {
                        name = format!("{base}{suffix}");
                        suffix += 1;
                    }
                    let rhs = rename(rhs, &aliases);
                    aliases.insert(key.to_owned(), name.clone());
                    types.insert(key.to_owned(), t.clone());
                    *s = format!("{t} {name} = {rhs}");
                } else if !aliases.is_empty() {
                    *s = rename(s, &aliases)
                }
            }
            _ => {}
        }
    }
}
