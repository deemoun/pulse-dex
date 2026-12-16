// SPDX-License-Identifier: GPL-3.0-only
//! Render every class without retaining the full application in memory.
use pulse_dex::{Error, Job, Result};

fn main() -> Result<()> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or(Error::InvalidInput("java INPUT"))?;
    let (mut classes, mut lines, mut fallbacks, mut mixed) = (0, 0, 0, 0);
    let mut reasons = std::collections::BTreeMap::new();
    Job::default().java_views(path, |_, index, _, view| {
        assert_eq!(classes, index);
        let count = view.text.lines().count();
        assert!(view.smali_line(count).is_some());
        assert!(view.smali_line(count + 1).is_none());
        for line in view.text.lines() {
            if let Some(s) = line.trim_start().strip_prefix("// smali: ")
                && let Some(op) = s.split_whitespace().next()
            {
                let op = if op.starts_with(['0', '-', ':']) {
                    "payload"
                } else {
                    op
                };
                *reasons.entry(op.to_owned()).or_insert(0usize) += 1;
            }
        }
        classes += 1;
        lines += count;
        fallbacks += view.unsupported.len();
        mixed += usize::from(!view.unsupported.is_empty());
        Ok(())
    })?;
    println!(
        "{classes} classes, {lines} output lines, {fallbacks} retained Smali lines in {mixed} classes"
    );
    let mut ranked: Vec<_> = reasons.into_iter().collect();
    ranked.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    for (op, count) in ranked.iter().take(12) {
        println!("{op} {count}");
    }
    Ok(())
}
