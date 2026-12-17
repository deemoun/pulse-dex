// SPDX-License-Identifier: GPL-3.0-only
//! Classfile signatures preserved by dalvik.annotation.Signature.
use std::collections::BTreeMap;
pub(super) fn collect(source: &str) -> BTreeMap<usize, String> {
    let mut out = BTreeMap::new();
    if !source.contains("Ldalvik/annotation/Signature;") {
        return out;
    }
    let mut header = 0;
    let mut it = source.lines().enumerate();
    while let Some((n, s)) = it.next() {
        let s = s.trim();
        if s.starts_with(".class ") || s.starts_with(".field ") || s.starts_with(".method ") {
            header = n + 1
        } else if matches!(s, ".end field" | ".end method") {
            header = 0
        } else if s == ".annotation system Ldalvik/annotation/Signature;" && header > 0 {
            let mut sig = String::new();
            for (_, line) in it.by_ref() {
                if line.trim() == ".end annotation" {
                    break;
                }
                for token in line.split('"').skip(1).step_by(2) {
                    if sig.len() <= 16384 {
                        sig.push_str(token)
                    }
                }
            }
            if !sig.is_empty() && sig.len() <= 16384 {
                out.insert(header, sig);
            }
        }
    }
    out
}
struct Parser<'a>(&'a str);
fn valid(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '$' | '_'))
}
impl Parser<'_> {
    fn eat(&mut self, c: char) -> bool {
        if let Some(s) = self.0.strip_prefix(c) {
            self.0 = s;
            true
        } else {
            false
        }
    }
    fn ty(&mut self, depth: u8) -> Option<(String, String)> {
        if depth > 32 {
            return None;
        }
        if self.eat('[') {
            let (v, r) = self.ty(depth + 1)?;
            return Some((format!("{v}[]"), format!("[{r}")));
        }
        if self.eat('T') {
            let (name, rest) = self.0.split_once(';')?;
            self.0 = rest;
            return valid(name).then(|| (name.into(), "*".into()));
        }
        if !self.eat('L') {
            let c = self.0.get(..1)?;
            if !"ZBCDFIJSV".contains(c) {
                return None;
            }
            self.0 = &self.0[1..];
            return Some((super::ty(c), c.into()));
        }
        let end = self.0.find(['<', ';'])?;
        let name = &self.0[..end];
        if !name.split('/').all(valid) {
            return None;
        }
        self.0 = &self.0[end..];
        let mut text = name.replace('/', ".");
        if self.eat('<') {
            let mut args = vec![];
            while !self.eat('>') {
                if self.eat('*') {
                    args.push("?".into());
                    continue;
                }
                let prefix = if self.eat('+') {
                    "? extends "
                } else if self.eat('-') {
                    "? super "
                } else {
                    ""
                };
                if !self.0.starts_with(['L', 'T', '[']) {
                    return None;
                }
                args.push(format!("{prefix}{}", self.ty(depth + 1)?.0))
            }
            if args.is_empty() {
                return None;
            }
            text.push_str(&format!("<{}>", args.join(", ")))
        }
        self.eat(';').then(|| (text, format!("L{name};")))
    }
    fn params(&mut self) -> Option<String> {
        if !self.eat('<') {
            return Some(String::new());
        }
        let mut out = vec![];
        while !self.eat('>') {
            let (name, rest) = self.0.split_once(':')?;
            if !valid(name) {
                return None;
            }
            self.0 = rest;
            let mut bounds = vec![];
            loop {
                if !self.0.starts_with(':') {
                    let b = self.ty(0)?.0;
                    if b != "java.lang.Object" {
                        bounds.push(b)
                    }
                }
                if !self.eat(':') {
                    break;
                }
            }
            out.push(if bounds.is_empty() {
                name.to_owned()
            } else {
                format!("{name} extends {}", bounds.join(" & "))
            });
        }
        Some(format!("<{}>", out.join(", ")))
    }
    fn matched(&mut self, raw: &str) -> Option<String> {
        let (text, erased) = self.ty(0)?;
        let var = erased.trim_start_matches('[') == "*"
            && raw.trim_start_matches('[').starts_with('L')
            && raw.matches('[').count() == erased.matches('[').count();
        (var || erased == raw).then_some(text)
    }
}
pub(super) fn field(sig: &str, raw: &str) -> Option<String> {
    let mut p = Parser(sig);
    let v = p.matched(raw)?;
    p.0.is_empty().then_some(v)
}
pub(super) fn method(
    sig: &str,
    types: &[&str],
    result: &str,
) -> Option<(String, Vec<String>, String)> {
    let mut p = Parser(sig);
    let mut params = p.params()?;
    if !params.is_empty() {
        params.push(' ')
    }
    if !p.eat('(') {
        return None;
    }
    let args = types
        .iter()
        .map(|t| p.matched(t))
        .collect::<Option<Vec<_>>>()?;
    if !p.eat(')') {
        return None;
    }
    let ret = p.matched(result)?;
    (p.0.is_empty() || p.0.starts_with('^')).then_some((params, args, ret))
}
pub(super) fn class(
    sig: &str,
    parent: &str,
    interfaces: &[&str],
) -> Option<(String, String, Vec<String>)> {
    let mut p = Parser(sig);
    let params = p.params()?;
    let parent = p.matched(parent)?;
    let list = interfaces
        .iter()
        .map(|t| p.matched(t))
        .collect::<Option<Vec<_>>>()?;
    p.0.is_empty().then_some((params, parent, list))
}
