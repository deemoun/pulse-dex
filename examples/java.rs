// SPDX-License-Identifier: GPL-3.0-only
//! Render every class without retaining the full application in memory.
use pulse_dex::{Error, Job, Result};

fn main() -> Result<()> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or(Error::InvalidInput("java INPUT"))?;
    let (mut classes, mut lines, mut fallbacks, mut mixed) = (0, 0, 0, 0);
    let (mut methods, mut partial, mut unstructured, mut both) = (0, 0, 0, 0);
    let mut jumps = 0;
    let mut loops = 0;
    let mut each = 0;
    let mut counts = [0usize; 7];
    let mut reasons = std::collections::BTreeMap::new();
    Job::default().java_views(path, |_, index, _, view| {
        assert_eq!(classes, index);
        for m in view.method_reports() {
            methods += 1;
            partial += usize::from(m.unsupported > 0);
            unstructured += usize::from(m.jumps > 0);
            both += usize::from(m.unsupported > 0 && m.jumps > 0);
        }
        let count = view.text.lines().count();
        assert!(view.smali_line(count).is_some());
        assert!(view.smali_line(count + 1).is_none());
        for line in view.text.lines() {
            let code = line.trim_start();
            for (count, matched) in counts.iter_mut().zip([
                code == "try {",
                code.starts_with("} catch ("),
                code == "} finally {",
                code.starts_with("synchronized ("),
                code.starts_with("case ") && code.ends_with(':'),
                code.contains(" ? ") && code.contains(" : "),
                code.contains("kotlin.jvm.internal.Intrinsics."),
            ]) {
                *count += usize::from(matched);
            }
            jumps += usize::from(
                code.starts_with("goto ") || code.starts_with("if (") && code.contains(") goto "),
            );
            loops += usize::from(
                code.starts_with("while (") || code.starts_with("for (") || code == "do {",
            );
            each += usize::from(code.starts_with("for (") && code.contains(" : "));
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
    println!(
        "{methods} methods, {partial} with retained Smali, {unstructured} with jumps, {both} with both"
    );
    println!("{jumps} jumps, {loops} loops, {each} enhanced for loops");
    println!("try/catch/finally/synchronized/cases/ternaries/Intrinsics {counts:?}");
    let mut ranked: Vec<_> = reasons.into_iter().collect();
    ranked.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    for (op, count) in ranked.iter().take(12) {
        println!("{op} {count}");
    }
    Ok(())
}
