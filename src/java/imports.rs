// SPDX-License-Identifier: GPL-3.0-only
use super::JavaView;
use std::collections::{BTreeSet, HashMap, HashSet};

// Only consider type descriptors actually present in the input. Never
// replace strings, end-of-line comments or retained Smali instructions.
pub(super) fn shorten(view: &mut JavaView, source: &str, package: &str, owner: &str) {
    let mut known = HashSet::new();
    let mut unique = HashMap::new();
    let mut rest = source;
    while let Some((_, s)) = rest.split_once('L') {
        let n = s
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$' | b'/'))
            .count();
        rest = &s[n..];
        if n == 0 || !matches!(s.as_bytes().get(n), Some(b';' | b'<')) {
            continue;
        }

        let Some((pkg, name)) = s[..n].rsplit_once('/') else {
            continue;
        };
        if !name.starts_with(char::is_uppercase)
            || name.contains('$')
            || name == owner
            || pkg.contains('$')
        {
            continue;
        }
        let full = s[..n].replace('/', ".");
        if known.contains(&full) {
            continue;
        }
        if unique.insert(name, true).is_some() {
            unique.insert(name, false);
        }
        known.insert(full);
    }
    if known.is_empty() {
        return;
    }
    let mut imports = BTreeSet::new();
    let mut text = String::with_capacity(view.text.len());
    let mut quote = None;
    let mut escape = false;
    let mut comment = false;
    let mut iter = view.text.char_indices().peekable();
    while let Some((i, c)) = iter.next() {
        if comment {
            comment = c != '\n'
        } else if let Some(q) = quote {
            if escape {
                escape = false
            } else if c == '\\' {
                escape = true
            } else if c == q {
                quote = None
            }
        } else if c == '/' && matches!(view.text.as_bytes().get(i + 1), Some(b'/' | b'*')) {
            comment = true
        } else if c == '"' || c == '\'' {
            quote = Some(c)
        } else if c.is_alphanumeric() || matches!(c, '_' | '$' | '.') {
            while iter
                .peek()
                .is_some_and(|(_, c)| c.is_alphanumeric() || matches!(c, '_' | '$' | '.'))
            {
                iter.next();
            }
            let end = iter.peek().map_or(view.text.len(), |x| x.0);
            let token = &view.text[i..end];
            let mut short = token;
            for (dot, _) in token.match_indices('.') {
                let suffix = &token[dot + 1..];
                if !suffix.starts_with(char::is_uppercase) {
                    continue;
                }
                let name = suffix.split('.').next().unwrap();
                let full = &token[..dot + 1 + name.len()];
                if unique.get(name) == Some(&true) && known.contains(full) {
                    let pkg = &token[..dot];
                    if pkg != package && pkg != "java.lang" {
                        imports.insert(full);
                    }
                    short = suffix;
                }
                break;
            }
            text.push_str(short);
            continue;
        }
        text.push(c)
    }
    if !imports.is_empty() {
        let offset = usize::from(!package.is_empty());
        let at = if offset == 0 {
            0
        } else {
            text.find('\n').unwrap() + 1
        };
        let mut header = String::new();
        for path in &imports {
            header.push_str(&format!("import {path};\n"))
        }
        text.insert_str(at, &header);
        view.lines.splice(
            offset..offset,
            std::iter::repeat_n(view.lines[0], imports.len()),
        );
    }
    view.text = text;
}
