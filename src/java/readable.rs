// SPDX-License-Identifier: GPL-3.0-only
//! Optional local rewrites. Never carry expressions across control-flow edges.
use super::{
    JavaView, Line, Registers,
    flow::Node::{self, *},
    simplify::{local, mentions},
    values,
};
use std::collections::{BTreeMap, HashMap, HashSet};
type Row = (usize, Node);

fn text(node: &Node) -> Option<&str> {
    match node {
        Code(s) | Open(s) | Close(s) | Handler(s) => Some(s),
        _ => None,
    }
}
fn assignment(s: &str) -> Option<(&str, &str, &str)> {
    let (lhs, rhs) = s.strip_suffix(';')?.split_once(" = ")?;
    let (ty, key) = lhs.rsplit_once(' ').unwrap_or(("", lhs));
    local(key).then_some((ty, key, rhs))
}
fn temporary(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '$'))
}
// A store in the same block kills the previous value. Stop at any branch.
fn dead(rows: &[Row], key: &str) -> bool {
    for (_, n) in rows {
        match n {
            Skip => continue,
            Code(s) => {
                if let Some((_, dst, rhs)) = assignment(s)
                    && dst == key
                {
                    return !mentions(rhs, key);
                }
                if mentions(s, key) {
                    return false;
                }
                if terminal(s) {
                    return true;
                }
                if s.starts_with("if ") || s == "break;" || s == "continue;" {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}
fn terminal(s: &str) -> bool {
    s == "return;" || s.starts_with("return ") || s.starts_with("throw ")
}

// Multiple forward guards can share a single continuation. Require every
// incoming edge to be a guard in this exact straight-line region.
pub(super) fn guards(rows: &mut Vec<Row>) {
    if rows.len() > 4096 || rows.iter().any(|(_, n)| matches!(n, Raw(_) | Dispatch(_))) {
        return;
    }
    let mut edges = HashMap::<String, Vec<usize>>::new();
    let mut labels = HashSet::new();
    for (i, (_, n)) in rows.iter().enumerate() {
        match n {
            Branch { target, .. } | Jump(target) => {
                edges.entry(target.clone()).or_default().push(i)
            }
            Label(l) if !labels.insert(l) => return,
            _ => {}
        }
    }
    let mut close = HashMap::new();
    for end in 0..rows.len() {
        let Label(label) = &rows[end].1 else { continue };
        let Some(sites) = edges.get(label) else {
            continue;
        };
        if !(2..=12).contains(&sites.len()) || sites.last().is_some_and(|i| *i >= end) {
            continue;
        }
        // A shared guard may surround complete nested regions, but it
        // cannot enter an else arm or leave a partially open scope.
        let mut depth = 0usize;
        let balanced = rows[sites[0]..end].iter().all(|(_, n)| match n {
            Code(_) | Skip => true,
            Open(_) => {
                depth += 1;
                true
            }
            Close(_) if depth > 0 => {
                depth -= 1;
                true
            }
            Else => depth > 0,
            Branch { target, .. } => depth == 0 && target == label,
            _ => false,
        });
        if !balanced || depth != 0 {
            continue;
        }
        for &i in sites {
            let Branch { inverse, .. } = &rows[i].1 else {
                unreachable!()
            };
            rows[i].1 = Open(format!("if ({inverse})"));
        }
        close.insert(end, sites.len());
    }
    for (i, count) in close
        .into_iter()
        .collect::<BTreeMap<_, _>>()
        .into_iter()
        .rev()
    {
        let line = rows[i].0;
        rows.splice(
            i..=i,
            std::iter::repeat_n((line, Close(String::new())), count),
        );
    }
}

// A terminating then-arm cannot reach the else-arm. Keep the latter's
// local declarations scoped by doing this before type inference.
pub(super) fn early(rows: &mut [Row]) {
    let mut stack = vec![];
    for i in 0..rows.len() {
        match &rows[i].1 {
            Open(s) => stack.push((s.starts_with("if ("), None)),
            Else => {
                if let Some((true, branch)) = stack.last_mut() {
                    *branch = Some(i)
                }
            }
            Close(_) => {
                if let Some((true, Some(at))) = stack.pop()
                    && let Some((_, Code(s))) =
                        rows[..at].iter().rev().find(|(_, n)| !matches!(n, Skip))
                    && terminal(s)
                {
                    rows[at].1 = Close(String::new());
                    rows[i].1 = Skip;
                }
            }
            _ => {}
        }
    }
}

fn boolean(s: &str) -> Option<&'static str> {
    match s {
        "0" | "0x0" => Some("false"),
        "1" | "0x1" => Some("true"),
        _ => None,
    }
}
fn booleans(rows: &mut [Row], regs: &Registers) {
    for (_, n) in rows {
        let Code(s) = n else { continue };
        if regs.boolean
            && let Some(rhs) = s.strip_prefix("return ").and_then(|s| s.strip_suffix(';'))
        {
            if let Some(b) = boolean(rhs) {
                *s = format!("return {b};")
            } else if let Some((cond, arms)) = rhs.split_once(" ? ")
                && let Some((yes, no)) = arms.split_once(" : ")
                && let (Some(a), Some(b)) = (boolean(yes), boolean(no))
            {
                *s = format!("return {cond} ? {a} : {b};");
            }
        }
    }
}
fn quoted(s: &str) -> bool {
    let Some(inner) = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
        return false;
    };
    let mut escaped = false;
    for c in inner.chars() {
        if escaped {
            escaped = false
        } else if c == '\\' {
            escaped = true
        } else if c == '"' {
            return false;
        }
    }
    !escaped
}

// Kotlin stringPlus is left-associative. Only a known String literal or
// the immediately preceding String concatenation can replace valueOf.
fn string_plus(rows: &mut [Row], ops: &[Line]) {
    let mut previous = None;
    let mut chain = None;
    for i in 0..rows.len() {
        if matches!(rows[i].1, Skip) {
            continue;
        }
        let last = previous.replace(i);
        let generated = chain.take();
        let Some(j) = last else { continue };
        let (Code(a), Code(b)) = (&rows[j].1, &rows[i].1) else {
            continue;
        };
        let Some((_, key, rhs)) = assignment(a) else {
            continue;
        };
        if rhs.len() > 240 || !(quoted(rhs) || generated == Some(j)) {
            continue;
        }
        let Ok(k) = ops.binary_search_by_key(&rows[i].0, |p| p.0) else {
            continue;
        };
        if !ops[k].1.ends_with("Lkotlin/jvm/internal/Intrinsics;->stringPlus(Ljava/lang/String;Ljava/lang/Object;)Ljava/lang/String;"){continue}
        let Some((left, right)) = b.split_once(&format!("(String.valueOf((Object) {key}) + "))
        else {
            continue;
        };
        let Some(arg) = right.strip_suffix(");") else {
            continue;
        };
        if !temporary(arg) || arg == key || !(left == "return " || left.ends_with(" = ")) {
            continue;
        }
        if left != format!("{key} = ") && !dead(&rows[i + 1..], key) {
            continue;
        }
        let out = format!("{left}{rhs} + {arg};");
        rows[j].1 = Skip;
        rows[i].1 = Code(out);
        chain = Some(i)
    }
}
fn builders(rows: &mut [Row], source: &HashMap<usize, &str>) {
    for i in 0..rows.len() {
        let Code(s) = &rows[i].1 else { continue };
        let Some((lhs, rhs)) = s.split_once(" = ") else {
            continue;
        };
        let Some(key) = lhs.split_whitespace().last().filter(|k| temporary(k)) else {
            continue;
        };
        let Some(initial) = rhs
            .strip_prefix("new java.lang.StringBuilder(")
            .and_then(|s| s.strip_suffix(");"))
        else {
            continue;
        };
        let mut parts = Vec::new();
        // A proven constant constructor argument may be a capacity or
        // the first string. Keep the defining write for any other uses.
        let mut initial = initial;
        if !initial.is_empty()
            && temporary(initial)
            && let Some((_, Code(prev))) = rows[..i].iter().rev().find(|(_, n)| !matches!(n, Skip))
            && let Some((lhs, literal)) = prev.strip_suffix(';').and_then(|s| s.split_once(" = "))
            && lhs.split_whitespace().last() == Some(initial)
            && (quoted(literal) || literal.parse::<u32>().is_ok())
        {
            initial = literal;
        }
        let capacity = source
            .get(&rows[i].0)
            .is_some_and(|s| s.ends_with("Ljava/lang/StringBuilder;-><init>(I)V"))
            && initial.parse::<u32>().is_ok_and(|v| v <= 65536);
        if !initial.is_empty() && !capacity {
            if !quoted(initial)
                || !source.get(&rows[i].0).is_some_and(|op| {
                    op.ends_with("Ljava/lang/StringBuilder;-><init>(Ljava/lang/String;)V")
                })
            {
                continue;
            }
            parts.push(initial.to_owned());
        }
        let mut pending = None;
        for j in i + 1..rows.len().min(i + 48) {
            if matches!(rows[j].1, Skip) {
                continue;
            }
            let Code(s) = &rows[j].1 else { break };
            let Some(op) = source.get(&rows[j].0) else {
                break;
            };
            // One adjacent field read, literal or call can supply the
            // next operand. Require its result to die at that append.
            if pending.is_none()
                && let Some((_, dst, value)) = assignment(s)
                && dst != key
                && !mentions(value, key)
                && value.len() < 256
                && (op.starts_with("const-string")
                    || op.starts_with("const/")
                    || op.starts_with("iget")
                    || op.starts_with("sget")
                    || op.starts_with("invoke-"))
            {
                pending = Some((dst, value, op.starts_with("const/")));
                continue;
            }
            let call = s.strip_prefix(&format!("{key} = ")).unwrap_or(s);
            if let Some(arg) = call
                .strip_prefix(&format!("{key}.append("))
                .and_then(|s| s.strip_suffix(");"))
            {
                let Some((_, sig)) = op.split_once("Ljava/lang/StringBuilder;->append(") else {
                    break;
                };
                if !(temporary(arg)
                    || quoted(arg)
                    || arg.parse::<i32>().is_ok() && sig.starts_with("I)"))
                    || key == arg
                    || !matches!(
                        sig.split_once(')').map(|v| v.0),
                        Some(
                            "I" | "J"
                                | "F"
                                | "D"
                                | "Z"
                                | "C"
                                | "Ljava/lang/String;"
                                | "Ljava/lang/Object;"
                        )
                    )
                {
                    break;
                }
                if let Some((reg, literal, numeric)) = pending.take() {
                    if numeric {
                        if reg != arg || !dead(&rows[j + 1..], reg) {
                            break;
                        }
                        let Some(value) = super::expr::number(literal) else {
                            break;
                        };
                        let part = match sig.split_once(')').map(|v| v.0) {
                            Some("C") if (0..=65535).contains(&value) => format!("(char) {value}"),
                            Some("Z") if matches!(value, 0 | 1) => (value == 1).to_string(),
                            Some("I") => value.to_string(),
                            _ => break,
                        };
                        parts.push(part);
                        continue;
                    }
                    if matches!(sig.as_bytes().first(), Some(b'C' | b'Z'))
                        || reg != arg
                        || !dead(&rows[j + 1..], reg)
                    {
                        break;
                    }
                    parts.push(if quoted(literal) {
                        literal.to_owned()
                    } else {
                        format!("({literal})")
                    });
                } else {
                    parts.push(arg.to_owned());
                }
                continue;
            }
            if pending.is_some()
                || parts.is_empty()
                || !op.ends_with("Ljava/lang/StringBuilder;->toString()Ljava/lang/String;")
            {
                break;
            }
            let Some(lhs) = s.strip_suffix(&format!("{key}.toString();")) else {
                break;
            };
            if lhs != "return " && !lhs.ends_with(" = ") {
                break;
            }
            if lhs != format!("{key} = ") && !dead(&rows[j + 1..], key) {
                break;
            }
            let prefix = if parts[0].starts_with('"') {
                ""
            } else {
                r#""" + "#
            };
            let out = format!("{lhs}{prefix}{};", parts.join(" + "));
            for (_, n) in &mut rows[i..j] {
                *n = Skip
            }
            rows[j].1 = Code(out);
            break;
        }
    }
}

// Only consume the first operand of the immediately following statement.
// Other operands may throw or mutate state. Keep calls in evaluation order.
fn inline(rows: &mut [Row]) {
    let mut last: Option<usize> = None;
    for i in 0..rows.len() {
        if matches!(rows[i].1, Skip) {
            continue;
        }
        let Some(j) = last.replace(i) else { continue };
        let (Code(a), Code(b)) = (&rows[j].1, &rows[i].1) else {
            continue;
        };
        let Some((_, key, rhs)) = assignment(a) else {
            continue;
        };
        if rhs.len() > 320 || rhs.contains("/*") || rhs.contains(" -> ") || rhs.contains(" = ") {
            continue;
        }
        let (prefix, tail) = if let Some(s) = b.strip_prefix("return ") {
            ("return ", s)
        } else if let Some((left, right)) = b.split_once(" = ")
            && left.split_whitespace().last().is_some_and(temporary)
        {
            (&b[..left.len() + 3], right)
        } else {
            ("", b.as_str())
        };
        // A constant supplied as the sole argument has no side effects.
        // Avoid treating a quoted substring as a call.
        if (rhs.parse::<i32>().is_ok() || rhs.starts_with('"') && rhs.ends_with('"'))
            && let Some(callee) = tail.strip_suffix(&format!("({key});"))
            && callee.split('.').all(temporary)
            && !mentions(callee, key)
            && dead(&rows[i + 1..], key)
        {
            rows[i].1 = Code(format!("{prefix}{callee}({rhs});"));
            rows[j].1 = Skip;
            continue;
        }
        let Some(rest) = tail.strip_prefix(key) else {
            continue;
        };
        if [
            " + ", " - ", " * ", " / ", " % ", " & ", " | ", " ^ ", " << ", " >> ", " >>> ",
        ]
        .iter()
        .any(|op| rest.starts_with(op))
            && !prefix.is_empty()
            && !mentions(rest, key)
            && !rhs.contains('?')
            && !rhs.contains("++")
            && !rhs.contains("--")
            && (prefix == format!("{key} = ") || dead(&rows[i + 1..], key))
        {
            let merged = format!("{prefix}({rhs}){rest}");
            rows[j].1 = Skip;
            rows[i].1 = Code(merged);
            continue;
        }
        if !(rest == ";" && !prefix.is_empty() || rest.starts_with('.') || rest.starts_with('['))
            || mentions(rest, key)
        {
            continue;
        }
        if prefix != format!("{key} = ") && !dead(&rows[i + 1..], key) {
            continue;
        }
        // Literals and non-primary expressions cannot be used as bare receivers.
        if rest != ";"
            && (rhs.contains(' ')
                || rhs.starts_with(['(', '-'])
                || rhs.starts_with(char::is_numeric)
                || rhs == "null")
        {
            continue;
        }
        let merged = format!("{prefix}{rhs}{rest}");
        rows[j].1 = Skip;
        rows[i].1 = Code(merged);
    }
}

fn names(rows: &mut [Row], regs: &Registers) {
    let mut used: HashSet<String> = regs.names.values().cloned().collect();
    for (_, n) in rows.iter() {
        if let Some((lhs, _)) = text(n).and_then(|s| s.split_once(" = "))
            && let Some((_, name)) = lhs.rsplit_once(' ')
        {
            used.insert(name.into());
        }
    }
    let mut aliases = BTreeMap::new();
    let mut writes = HashSet::new();
    let mut blocked = HashSet::new();
    for (_, n) in rows.iter() {
        let Some(s) = text(n) else { continue };
        if let Some((ty, k, rhs)) = assignment(s) {
            if !writes.insert(k.to_owned()) {
                blocked.insert(k.to_owned());
            }
            if ty.is_empty() || ty.contains(' ') || aliases.len() >= 96 {
                continue;
            }
            let stem = ty.trim_end_matches("[]").rsplit('.').next().unwrap_or(ty);
            let base = match stem {
                "boolean" => "flag".into(),
                "int" if rhs.ends_with(".size()") => "size".into(),
                "int" if rhs.ends_with(".length") => "length".into(),
                "int" if rhs.ends_with(".getId()") => "id".into(),
                "int" if rhs.ends_with(".getWidth()") => "width".into(),
                "int" if rhs.ends_with(".getHeight()") => "height".into(),
                "int" if rhs.ends_with(".getCount()") => "count".into(),
                "long" if rhs.ends_with(".getTime()") => "time".into(),
                "String" => "text".into(),
                "Iterator" => "iterator".into(),
                "int" if rhs.ends_with(".hashCode()") => "hash".into(),
                "int" if rhs.ends_with(".ordinal()") => "ordinal".into(),
                "int" if rhs.ends_with(".read()") => "readValue".into(),
                "long" if rhs.ends_with(".currentTimeMillis()") => "timeMillis".into(),
                "long" if rhs.ends_with(".nanoTime()") => "timeNanos".into(),
                "float" | "double" => "decimal".into(),
                "long" => "longValue".into(),
                "Exception" | "Throwable" => "error".into(),
                _ if ty.ends_with("[]") => "array".into(),
                _ if stem.len() <= 2 && stem.chars().all(|c| c.is_ascii_alphabetic()) => {
                    "value".into()
                }
                "Object" => "value".into(),
                _ if stem.len() > 2 && stem.starts_with(char::is_uppercase) && temporary(stem) => {
                    let mut c = stem.chars();
                    format!("{}{}", c.next().unwrap().to_lowercase(), c.as_str())
                }
                _ => continue,
            };
            if values::keyword(&base) {
                continue;
            }
            let mut name = base.clone();
            let mut suffix = 2;
            while !used.insert(name.clone()) {
                name = format!("{base}{suffix}");
                suffix += 1
            }
            aliases.insert(k.to_owned(), name);
        }
    }
    aliases.retain(|k, _| !blocked.contains(k));
    if aliases.is_empty() {
        return;
    }
    for (_, n) in rows {
        if let Code(s) | Open(s) | Close(s) = n {
            *s = values::rename(s, &aliases)
        }
    }
}

pub(super) fn apply(rows: &mut [Row], regs: &Registers, ops: &[Line]) {
    if rows.len() <= 4096
        && !rows
            .iter()
            .any(|(_, n)| matches!(n, Raw(_) | Handler(_) | Dispatch(_)))
    {
        let builder = ops.iter().any(|(_, s)| {
            s.starts_with("new-instance ") && s.ends_with("Ljava/lang/StringBuilder;")
        });
        let mut source = HashMap::new();
        if builder {
            source.extend(ops.iter().copied());
            builders(rows, &source);
        }
        if ops.iter().any(|(_, op)| op.contains("->stringPlus(")) {
            string_plus(rows, ops);
        }
        inline(rows);
        if builder {
            builders(rows, &source);
        }
        if rows.len() > 1 {
            versions(rows, regs, &mut source, ops);
        }
    }
    if rows.len() > 4096
        || rows.iter().any(|(_, n)| {
            matches!(
                n,
                Dispatch(_) | Raw(_) | Label(_) | Handler(_) | Branch { .. } | Jump(_)
            )
        })
    {
        return;
    }
    void_guard(rows);
    booleans(rows, regs);
    names(rows, regs);
}

// Show the SAM expression beside its actual implementation. Keep the class,
// captures and bridge methods available for navigation.
pub(super) fn lambda(
    view: &mut JavaView,
    flags: &str,
    name: &str,
    interfaces: &[&str],
    source: &[Line],
) {
    let kotlin = matches!(interfaces, [iface] if iface.starts_with("Lkotlin/jvm/functions/Function") && name.contains('$'));
    if interfaces.len() != 1
        || !(flags.split_whitespace().any(|m| m == "synthetic")
            || kotlin
            || name.contains("$$ExternalSyntheticLambda")
            || name.contains("$$Lambda$"))
    {
        return;
    }
    let (method, arity) = match interfaces[0] {
        "Lkotlin/jvm/functions/Function0;" => ("invoke", 0),
        "Lkotlin/jvm/functions/Function1;" => ("invoke", 1),
        "Lkotlin/jvm/functions/Function2;" => ("invoke", 2),
        "Lkotlin/jvm/functions/Function3;" => ("invoke", 3),
        "Lkotlin/jvm/functions/Function4;" => ("invoke", 4),
        "Lkotlin/jvm/functions/Function5;" => ("invoke", 5),
        "Ljava/util/function/IntConsumer;"
        | "Ljava/util/function/LongConsumer;"
        | "Ljava/util/function/DoubleConsumer;" => ("accept", 1),
        "Ljava/util/function/UnaryOperator;" | "Ljava/util/function/IntFunction;" => ("apply", 1),
        "Ljava/util/function/BinaryOperator;" => ("apply", 2),
        "Ljava/util/function/IntPredicate;" | "Ljava/util/function/LongPredicate;" => ("test", 1),
        "Ljava/util/function/ToIntFunction;" => ("applyAsInt", 1),
        "Ljava/util/Comparator;" => ("compare", 2),
        "Landroid/view/View$OnLongClickListener;" => ("onLongClick", 1),
        "Ljava/lang/Runnable;" => ("run", 0),
        "Ljava/util/concurrent/Callable;" => ("call", 0),
        "Ljava/util/function/Supplier;" => ("get", 0),
        "Ljava/util/function/Function;" => ("apply", 1),
        "Ljava/util/function/Consumer;" => ("accept", 1),
        "Ljava/util/function/Predicate;" => ("test", 1),
        "Ljava/util/function/BiConsumer;" => ("accept", 2),
        "Ljava/util/function/BiFunction;" => ("apply", 2),
        "Landroid/view/View$OnClickListener;" => ("onClick", 1),
        _ => return,
    };
    let lines: Vec<_> = view.text.lines().collect();
    let needle = format!(" {method}(");
    let mut methods = lines.iter().enumerate().filter(|(i, s)| {
        s.starts_with("    public ")
            && s.contains(&needle)
            && (!kotlin
                || !source
                    .binary_search_by_key(&view.lines[*i], |x| x.0)
                    .is_ok_and(|j| source[j].1.split_whitespace().any(|w| w == "bridge")))
            && s.ends_with(") {")
    });
    let Some((i, header)) = methods.next() else {
        return;
    };
    if methods.next().is_some() {
        return;
    }
    let Some((_, params)) = header.split_once('(') else {
        return;
    };
    let args: Vec<_> = params
        .trim_end_matches(") {")
        .split(',')
        .filter_map(|s| s.split_whitespace().last())
        .collect();
    if args.len() != arity {
        return;
    }
    let Some(end) = lines[i + 1..].iter().position(|s| *s == "    }") else {
        return;
    };
    let mut body = &lines[i + 1..i + 1 + end];
    if body.last().is_some_and(|s| s.trim() == "return;") {
        body = &body[..body.len() - 1]
    }
    let Some((last, setup)) = body.split_last() else {
        return;
    };
    if setup.len() > 12 {
        return;
    }
    let mut captures = BTreeMap::new();
    for stmt in setup {
        let Some((lhs, rhs)) = stmt
            .trim()
            .strip_suffix(';')
            .and_then(|s| s.split_once(" = "))
        else {
            return;
        };
        let Some(key) = lhs.split_whitespace().last().filter(|k| temporary(k)) else {
            return;
        };
        let rhs = values::rename(rhs, &captures);
        if rhs != "this"
            && !(kotlin
                && rhs.strip_prefix("this.$").is_some_and(|s| {
                    !s.is_empty()
                        && s.chars()
                            .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
                }))
            && !rhs
                .strip_prefix("this.f$")
                .is_some_and(|n| n.parse::<usize>().is_ok())
        {
            return;
        }
        captures.insert(key.to_owned(), rhs);
    }
    let resolved = values::rename(last.trim(), &captures);
    let s = resolved.as_str();
    if !s.ends_with(");") || s.contains(" = ") || s.contains("//") || s.starts_with("throw ") {
        return;
    }
    let expr = s
        .trim_end_matches(';')
        .strip_prefix("return ")
        .unwrap_or(s.trim_end_matches(';'));
    let note = format!("        // Lambda: ({}) -> {expr}\n", args.join(", "));
    let offset = lines[..=i].iter().map(|s| s.len() + 1).sum();
    view.text.insert_str(offset, &note);
    view.lines.insert(i + 1, view.lines[i]);
}

// A terminal void return is the only successor of this outer conditional.
// No statement from the body may be reachable from another label.
fn void_guard(rows: &mut [Row]) {
    let Some(end) = rows.iter().rposition(|(_, n)| !matches!(n, Skip)) else {
        return;
    };
    if !matches!(&rows[end].1,Code(s) if s=="return;") {
        return;
    }
    let Some(close) = rows[..end].iter().rposition(|(_, n)| !matches!(n, Skip)) else {
        return;
    };
    if !matches!(&rows[close].1,Close(s) if s.is_empty()) {
        return;
    }
    let mut depth = 1;
    for i in (0..close).rev() {
        match &rows[i].1 {
            Close(_) => depth += 1,
            Else | Handler(_) if depth == 1 => return,
            Open(s) => {
                depth -= 1;
                if depth != 0 {
                    continue;
                }
                if close - i < 4 {
                    return;
                }
                if let Some(cond) = s.strip_prefix("if (").and_then(|s| s.strip_suffix(')')) {
                    rows[i].1 = Code(format!("if (!({cond})) return;"));
                    rows[close].1 = Skip;
                }
                return;
            }
            _ => {}
        }
    }
}

// Local SSA renaming. Split successive definitions only where the next
// write kills the old value, or where a terminal instruction ends its life.
// A join, loop, or unknown use keeps the original register.
fn versions<'a>(
    rows: &mut [Row],
    regs: &Registers,
    source: &mut HashMap<usize, &'a str>,
    ops: &[Line<'a>],
) {
    let mut taken: HashSet<String> = regs.names.values().cloned().collect();
    let mut defs = HashMap::new();
    let mut spans = Vec::new();
    for (i, (_, node)) in rows.iter().enumerate() {
        match node {
            Skip => continue,
            Code(s) if !s.starts_with("if ") && !s.contains("++") && !s.contains("--") => {
                if let Some((ty, k, _)) = assignment(s) {
                    if let Some(first) = defs.insert(k.to_owned(), i) {
                        spans.push((first, i, k.to_owned()));
                    }
                    if !ty.is_empty() {
                        taken.insert(k.to_owned());
                    }
                }
                if terminal(s) {
                    defs.clear()
                }
            }
            _ => defs.clear(),
        }
    }
    if spans.is_empty() {
        return;
    }
    if source.is_empty() {
        source.extend(ops.iter().copied());
    }
    for (_, node) in rows.iter() {
        if let Some(s) = text(node) {
            taken.extend(
                s.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '$')
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned),
            );
        }
    }
    for (first, end, key) in spans.into_iter().take(64) {
        if end - first > 128 {
            continue;
        }
        let Code(start) = &rows[first].1 else {
            continue;
        };
        let Some((ty, _, rhs)) = assignment(start) else {
            continue;
        };
        let hint = source
            .get(&rows[first].0)
            .and_then(|s| super::simplify::inferred(s));
        let base = match hint.as_deref().unwrap_or(ty) {
            "java.lang.String" => "text",
            "int" if rhs.ends_with(".size()") => "size",
            "boolean" => "flag",
            "int" => "number",
            _ if rhs.starts_with('"') => "text",
            _ => "value",
        };
        let mut name = base.to_owned();
        let mut suffix = 2;
        while !taken.insert(name.clone()) {
            name = format!("{base}{suffix}");
            suffix += 1;
        }
        let aliases = BTreeMap::from([(key.clone(), name.clone())]);
        let mut edits = vec![];
        let mut safe = true;
        for (j, (_, node)) in rows[first + 1..=end].iter().enumerate() {
            let Code(s) = node else { continue };
            if !mentions(s, &key) {
                continue;
            }
            let new = if first + j + 1 == end {
                let Some((lhs, rhs)) = s.split_once(" = ") else {
                    safe = false;
                    break;
                };
                format!("{lhs} = {}", values::rename(rhs, &aliases))
            } else {
                if s.contains("= ") && !s.contains(" = ") {
                    safe = false;
                    break;
                }
                values::rename(s, &aliases)
            };
            if *s != new {
                edits.push((first + j + 1, new))
            }
        }
        if safe && !edits.is_empty() {
            let decl = if ty.is_empty() { "var" } else { ty };
            let decl = format!("{decl} {name} = {rhs};");
            rows[first].1 = Code(decl);
            for (j, s) in edits {
                rows[j].1 = Code(s)
            }
        }
    }
}

#[cfg(test)]
mod guard_tests {
    use super::*;
    #[test]
    fn complete_inner_scope_only() {
        let guard = || Branch {
            test: "stop".into(),
            inverse: "!stop".into(),
            target: "done".into(),
        };
        let mut rows = vec![
            (1, guard()),
            (2, Open("if (ready)".into())),
            (3, Code("work();".into())),
            (4, Close("".into())),
            (5, guard()),
            (6, Code("after();".into())),
            (7, Label("done".into())),
        ];
        let mut bad = rows.clone();
        bad.swap(3, 4);
        guards(&mut bad);
        assert!(matches!(bad[0].1, Branch { .. }));
        guards(&mut rows);
        assert_eq!(rows.len(), 8);
        assert!(matches!(rows[0].1, Open(_)));
        assert!(matches!(rows[7].1, Close(_)));
    }
}
