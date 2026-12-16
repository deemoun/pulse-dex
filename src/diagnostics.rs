// SPDX-License-Identifier: GPL-3.0-only
use crate::engine::types::SmaliClass;
use std::collections::BTreeSet;

/// A parser or declaration error for a Smali editor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// One-based line in the original editor buffer.
    pub line: usize,
    /// One-based UTF-8 byte column.
    pub column: usize,
    /// Human-readable problem.
    pub message: String,
}

/// Check a single editor buffer without writing files or assembling a DEX.
/// Reports duplicate declarations, missing class and the first parser error.
/// This does not perform Android bytecode verification.
pub fn diagnose(source: &str) -> Vec<Diagnostic> {
    let mut issues = Vec::new();
    let mut seen = BTreeSet::new();
    let mut class = false;
    for (i, line) in source.lines().enumerate() {
        let text = line.trim_start();
        let Some((kind, rest)) = text.split_once(char::is_whitespace) else {
            continue;
        };
        let duplicate = match kind {
            ".class" => std::mem::replace(&mut class, true),
            ".field" | ".method" => {
                let head = rest.split(['#', '=']).next().unwrap_or_default();
                let Some(sig) = head.split_whitespace().next_back() else {
                    continue;
                };
                !seen.insert((kind, sig))
            }
            _ => continue,
        };
        if duplicate {
            issues.push(Diagnostic {
                line: i + 1,
                column: line.len() - text.len() + 1,
                message: format!("Duplicate {kind} declaration"),
            });
        }
    }
    if !class {
        issues.push(Diagnostic {
            line: 1,
            column: 1,
            message: "Missing .class declaration".into(),
        });
    }
    if let Err(e) = SmaliClass::from_smali(source) {
        let message = e.to_string();
        let (line, column) = message
            .strip_prefix("Class parse error at line ")
            .and_then(|s| s.split_once(", column "))
            .and_then(|(l, r)| Some((l.parse().ok()?, r.split_once(':')?.0.parse().ok()?)))
            .unwrap_or((1, 1));
        issues.push(Diagnostic {
            line,
            column,
            message,
        });
    }
    issues.sort_by_key(|d| (d.line, d.column));
    issues
}
