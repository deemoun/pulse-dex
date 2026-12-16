// SPDX-License-Identifier: GPL-3.0-only
use super::{Line, Registers};
use std::collections::HashMap;
use std::fmt::Write;

fn key(text: &str) -> Option<i32> {
    match text.strip_prefix("0x") {
        Some(hex) => Some(u32::from_str_radix(hex, 16).ok()? as i32),
        None => text.parse().ok(),
    }
}

fn dispatch(op: &str, reg: &str, block: &[Line]) -> Option<String> {
    let header = block.first()?.1;
    let data = &block[1..];
    if op == "fill-array-data" {
        let width = key(header.strip_prefix(".array-data ")?)?;
        let mut text = format!("fillArrayData({reg}, {width}, {{\n");
        for &(_, line) in data {
            writeln!(
                text,
                "    {},",
                line.split_whitespace().collect::<Vec<_>>().join(", ")
            )
            .ok()?;
        }
        text.push_str("});");
        return Some(text);
    }
    let mut text = format!("switch ({reg}) {{\n");
    for (i, &(_, line)) in data.iter().enumerate() {
        let (value, label) = match op {
            "packed-switch" => {
                let base = key(header.strip_prefix(".packed-switch ")?)?;
                (base.checked_add(i.try_into().ok()?)?, line)
            }
            "sparse-switch" if header == ".sparse-switch" => {
                let (k, label) = line.split_once(" -> ")?;
                (key(k)?, label)
            }
            _ => return None,
        };
        writeln!(text, "    case {value}: goto {};", label.strip_prefix(':')?).ok()?;
    }
    text.push_str("    default: break;\n}");
    Some(text)
}

// Replace a single-user data table with dispatch at the instruction.
// Destinations remain explicit so shared cases and fall-through stay visible.
pub(super) fn collect(ops: &[Line], regs: &Registers) -> HashMap<usize, Option<String>> {
    let mut users = HashMap::new();
    let mut result = HashMap::new();
    for (i, &(_, line)) in ops.iter().enumerate() {
        if let Some((op, args)) = line.split_once(' ')
            && matches!(op, "packed-switch" | "sparse-switch" | "fill-array-data")
            && let Some((r, label)) = args.split_once(',')
        {
            users
                .entry(label.trim())
                .and_modify(|v| *v = None)
                .or_insert(Some((i, op, r)));
        }
    }
    if users.is_empty() {
        return result;
    }
    for (i, &(_, label)) in ops.iter().enumerate() {
        let Some(Some((site, op, r))) = users.remove(label) else {
            continue;
        };
        let end = match op {
            "packed-switch" => ".end packed-switch",
            "sparse-switch" => ".end sparse-switch",
            _ => ".end array-data",
        };
        if let Some(n) = ops[i + 1..].iter().position(|(_, s)| *s == end)
            && let Some(text) = dispatch(op, &regs.get(r), &ops[i + 1..i + 1 + n])
        {
            result.insert(site, Some(text));
            for j in i..=i + 1 + n {
                result.insert(j, None);
            }
        }
    }
    result
}
