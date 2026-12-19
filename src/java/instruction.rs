// SPDX-License-Identifier: GPL-3.0-only
use super::{
    JavaView, Line, Registers,
    flow::{self, Node, Node::*},
    signature, ty, width,
};

fn call(s: &str, regs: &Registers, allocation: Option<(&str, &str)>) -> Option<String> {
    let (kind, args) = s.split_once(' ')?;
    let (list, reference) = args.strip_prefix('{')?.split_once("},")?;
    let (owner, member) = reference.trim().split_once("->")?;
    let (name, desc) = member.split_at(member.find('(')?);
    let (types, _) = signature(desc)?;
    let words = registers(list, regs)?;
    let receiver = match kind.split('/').next()? {
        "invoke-static" => ty(owner),
        "invoke-super" => "super".into(),
        "invoke-virtual" | "invoke-interface" | "invoke-direct" => words.first()?.clone(),
        _ => return None,
    };
    let mut pos = usize::from(!kind.starts_with("invoke-static"));
    let mut args = Vec::new();
    for t in types {
        args.push(words.get(pos)?.as_str());
        pos += width(t);
    }
    if pos != words.len() {
        return None;
    }
    // Match the full descriptor. Floating-point Intrinsics overloads
    // have different NaN and signed-zero behavior.
    if kind.starts_with("invoke-static") && owner == "Lkotlin/jvm/internal/Intrinsics;" {
        match (member, args.as_slice()) {
            ("areEqual(Ljava/lang/Object;Ljava/lang/Object;)Z", [x, y]) => {
                return Some(format!("java.util.Objects.equals({x}, {y})"));
            }
            ("stringPlus(Ljava/lang/String;Ljava/lang/Object;)Ljava/lang/String;", [x, y]) => {
                return Some(format!("(String.valueOf((Object) {x}) + {y})"));
            }
            (
                "checkNotNullParameter(Ljava/lang/Object;Ljava/lang/String;)V"
                | "checkParameterIsNotNull(Ljava/lang/Object;Ljava/lang/String;)V"
                | "checkNotNullExpressionValue(Ljava/lang/Object;Ljava/lang/String;)V"
                | "checkNotNull(Ljava/lang/Object;)V",
                _,
            ) => return Some(format!("Intrinsics.{name}({})", args.join(", "))),
            _ => {}
        }
    }
    if regs.readable && kind.starts_with("invoke-static") {
        match (owner, member, args.as_slice()) {
            (
                "Lkotlin/collections/CollectionsKt;",
                "first(Ljava/util/List;)Ljava/lang/Object;",
                [a],
            ) => return Some(format!("kotlin.collections.first({a})")),
            (
                "Lkotlin/collections/CollectionsKt;",
                "firstOrNull(Ljava/util/List;)Ljava/lang/Object;",
                [a],
            ) => return Some(format!("kotlin.collections.firstOrNull({a})")),
            (
                "Lkotlin/collections/CollectionsKt;",
                "last(Ljava/util/List;)Ljava/lang/Object;",
                [a],
            ) => return Some(format!("kotlin.collections.last({a})")),
            (
                "Lkotlin/collections/CollectionsKt;",
                "toList(Ljava/lang/Iterable;)Ljava/util/List;",
                [a],
            ) => return Some(format!("kotlin.collections.toList({a})")),
            ("Lkotlin/ranges/RangesKt;", "coerceIn(III)I", [v, a, b]) => {
                return Some(format!("kotlin.ranges.coerceIn({v}, {a}, {b})"));
            }
            ("Lkotlin/ranges/RangesKt;", "downTo(II)Lkotlin/ranges/IntProgression;", [a, b]) => {
                return Some(format!("kotlin.ranges.downTo({a}, {b})"));
            }
            ("Lkotlin/text/StringsKt;", "isBlank(Ljava/lang/CharSequence;)Z", [a]) => {
                return Some(format!("kotlin.text.isBlank({a})"));
            }
            (
                "Lkotlin/collections/CollectionsKt;",
                "listOf(Ljava/lang/Object;)Ljava/util/List;",
                [a],
            ) => return Some(format!("kotlin.collections.listOf({a})")),
            ("Lkotlin/collections/SetsKt;", "setOf(Ljava/lang/Object;)Ljava/util/Set;", [a]) => {
                return Some(format!("kotlin.collections.setOf({a})"));
            }
            ("Lkotlin/collections/MapsKt;", "mapOf(Lkotlin/Pair;)Ljava/util/Map;", [a]) => {
                return Some(format!("kotlin.collections.mapOf({a})"));
            }
            ("Lkotlin/ranges/RangesKt;", "until(II)Lkotlin/ranges/IntRange;", [a, b]) => {
                return Some(format!("kotlin.ranges.until({a}, {b})"));
            }
            ("Lkotlin/jvm/internal/Intrinsics;", "compare(II)I", [a, b]) => {
                return Some(format!("Integer.compare({a}, {b})"));
            }
            ("Lkotlin/jvm/internal/Intrinsics;", "compare(JJ)I", [a, b]) => {
                return Some(format!("Long.compare({a}, {b})"));
            }
            ("Lkotlin/collections/CollectionsKt;", "emptyList()Ljava/util/List;", []) => {
                return Some("kotlin.collections.emptyList()".into());
            }
            ("Lkotlin/collections/SetsKt;", "emptySet()Ljava/util/Set;", []) => {
                return Some("kotlin.collections.emptySet()".into());
            }
            ("Lkotlin/collections/MapsKt;", "emptyMap()Ljava/util/Map;", []) => {
                return Some("kotlin.collections.emptyMap()".into());
            }
            (
                "Lkotlin/TuplesKt;",
                "to(Ljava/lang/Object;Ljava/lang/Object;)Lkotlin/Pair;",
                [a, b],
            ) => return Some(format!("new kotlin.Pair({a}, {b})")),
            _ => {}
        }
    }
    let args = args.join(", ");
    if let Some((dest, allocated)) = allocation {
        if name != "<init>" || receiver != regs.get(dest) || !kind.starts_with("invoke-direct") {
            return None;
        }
        // Optimizers sometimes inline the entire constructor except Object.<init>.
        // Keep the exact initialization target visible in this pseudocode.
        if owner == "Ljava/lang/Object;"
            && allocated != owner
            && desc == "()V"
            && allocated.starts_with('L')
            && allocated.ends_with(';')
        {
            return Some(format!(
                "{receiver} = new {}() /* Object.<init> only */",
                ty(allocated)
            ));
        }
        if owner != allocated {
            if !regs.dex.is_some_and(|dex| dex.inherits(allocated, owner)) {
                return None;
            }
            return Some(format!(
                "{receiver} = new {}({args}) /* {}.<init> only */",
                ty(allocated),
                ty(owner)
            ));
        }
        return Some(format!("{receiver} = new {}({args})", ty(owner)));
    }
    if name == "<init>" {
        if receiver == "this" || receiver == "self" {
            return Some(format!(
                "{}({args})",
                if ty(owner) == regs.owner {
                    "this"
                } else {
                    "super"
                }
            ));
        }
        return None;
    }
    Some(format!("{receiver}.{name}({args})"))
}

// Kotlin frequently copies this into the start of a contiguous register
// range for a super call. Only accept a proven copy in the entry block.
fn copied_receiver(prefix: &[Line], s: &str, regs: &Registers) -> Option<String> {
    if !regs.readable
        || prefix.len() > 64
        || !s.starts_with("invoke-direct")
        || !s.contains("-><init>(")
    {
        return None;
    }
    let (list, member) = s.split_once('{')?.1.split_once("},")?;
    let mut words = registers(list, regs)?;
    let dest = words.first()?;
    if !super::simplify::local(dest) || !matches!(regs.get("p0").as_str(), "this" | "self") {
        return None;
    }
    let mut copied = false;
    for &(_, op) in prefix {
        let (kind, args) = op.split_once(' ')?;
        if !matches!(
            kind.split('/').next()?,
            "move-object"
                | "move"
                | "const"
                | "const-string"
                | "const-class"
                | "iget"
                | "iget-object"
                | "sget"
                | "sget-object"
                | "check-cast"
        ) {
            return None;
        }
        let (out, rhs) = args.split_once(',')?;
        let name = regs.get(out.trim());
        if name == regs.get("p0") {
            return None;
        }
        if name == *dest {
            copied = kind.starts_with("move-object") && regs.get(rhs.trim()) == regs.get("p0");
        }
    }
    if !copied {
        return None;
    }
    // Retain the resolved arguments, including both words of wide values.
    words[0] = "p0".into();
    let (lo, _) = list.split_once("..")?;
    let start = lo.trim().strip_prefix('v')?.parse::<usize>().ok()?;
    for (i, word) in words.iter_mut().enumerate().skip(1) {
        *word = format!("v{}", start + i);
    }
    call(
        &format!("invoke-direct {{{}}},{}", words.join(", "), member),
        regs,
        None,
    )
}

fn translate(line: &str, regs: &Registers) -> Option<Node> {
    let (op, rest) = line.split_once(' ').unwrap_or((line, ""));
    let base = op.split('/').next()?;
    let r = |s: &str| regs.get(s.trim());
    if let Some(label) = op.strip_prefix(':') {
        return Some(Label(label.into()));
    }
    if base == "goto" {
        return Some(Jump(rest.strip_prefix(':')?.into()));
    }
    if base == "const-string" {
        let (d, s) = rest.split_once(',')?;
        return Some(Code(format!("{} = {};", r(d), s.trim())));
    }
    let fields: Vec<_> = rest.split(',').map(str::trim).collect();
    let a = fields[0];
    let d = r(a);
    let b = || fields.get(1).copied();
    let c = || fields.get(2).copied();
    if let Some(cmp) = base.strip_prefix("if-") {
        let (yes, no) = match cmp.trim_end_matches('z') {
            "eq" => ("==", "!="),
            "ne" => ("!=", "=="),
            "gt" => (">", "<="),
            "lt" => ("<", ">="),
            "ge" => (">=", "<"),
            "le" => ("<=", ">"),
            _ => return None,
        };
        let (other, to) = if cmp.ends_with('z') {
            ("0".into(), b()?)
        } else {
            (r(b()?), c()?)
        };
        return Some(Branch {
            test: format!("{d} {yes} {other}"),
            inverse: format!("{d} {no} {other}"),
            target: to.strip_prefix(':')?.into(),
        });
    }
    let text = match base {
        // Dalvik chooses a different unordered result for cmpg and cmpl.
        // Float.compare would distinguish signed zeros and mishandle NaN.
        "cmpg-float" | "cmpl-float" | "cmpg-double" | "cmpl-double" => {
            let (x, y) = (r(b()?), r(c()?));
            if base.starts_with("cmpg") {
                format!("{d} = ({x} < {y} ? -1 : ({x} == {y} ? 0 : 1))")
            } else {
                format!("{d} = ({x} > {y} ? 1 : ({x} == {y} ? 0 : -1))")
            }
        }
        "cmp-long" => format!("{d} = Long.compare({}, {})", r(b()?), r(c()?)),
        "return-void" => "return".into(),
        "return" | "return-object" | "return-wide" => format!("return {d}"),
        "throw" => format!("throw {d}"),
        "const" | "const-wide" => format!("{d} = {}", b()?),
        "move" | "move-wide" | "move-object" => format!("{d} = {}", r(b()?)),
        "const-class" => format!("{d} = {}.class", ty(b()?)),
        "check-cast" => format!("{d} = ({}) {d}", ty(b()?)),
        "instance-of" => format!("{d} = {} instanceof {}", r(b()?), ty(c()?)),
        "array-length" => format!("{d} = {}.length", r(b()?)),
        "new-array" => {
            let element = ty(c()?.strip_prefix('[')?);
            let name = element.trim_end_matches("[]");
            format!("{d} = new {name}[{}]{}", r(b()?), &element[name.len()..])
        }
        "neg-int" if regs.readable => format!("{d} = -{}", r(b()?)),
        "not-int" if regs.readable => format!("{d} = ~{}", r(b()?)),
        "nop" => return Some(Skip),
        _ => {
            let (action, suffix) = base.split_once('-').unwrap_or((base, ""));
            match action {
                "aget" => format!("{d} = {}[{}]", r(b()?), r(c()?)),
                "aput" => format!("{}[{}] = {d}", r(b()?), r(c()?)),
                "iget" | "iput" | "sget" | "sput" => {
                    let instance = action.starts_with('i');
                    let (owner, field) = if instance { c()? } else { b()? }.split_once("->")?;
                    let receiver = if instance { r(b()?) } else { ty(owner) };
                    let field = field.split_once(':')?.0;
                    if action.ends_with("get") {
                        format!("{d} = {receiver}.{field}")
                    } else {
                        format!("{receiver}.{field} = {d}")
                    }
                }
                "neg" | "not" => format!(
                    "{d} = {}{}",
                    if action == "neg" { "-" } else { "~" },
                    r(b()?)
                ),
                _ if suffix.starts_with("to-") => format!("{d} = ({}) {}", &suffix[3..], r(b()?)),
                _ => {
                    let operator = match action {
                        "add" => "+",
                        "rsub" | "sub" => "-",
                        "mul" => "*",
                        "div" => "/",
                        "rem" => "%",
                        "and" => "&",
                        "or" => "|",
                        "xor" => "^",
                        "shl" => "<<",
                        "shr" => ">>",
                        "ushr" => ">>>",
                        _ => return None,
                    };
                    if op.ends_with("/2addr") {
                        format!("{d} {operator}= {}", r(b()?))
                    } else if action == "rsub" {
                        format!("{d} = {} - {}", c()?, r(b()?))
                    } else {
                        format!("{d} = {} {operator} {}", r(b()?), r(c()?))
                    }
                }
            }
        }
    };
    Some(Code(format!("{text};")))
}

pub(super) fn render(view: &mut JavaView, body: &[Line], regs: &Registers) {
    let ops: Vec<_> = body
        .iter()
        .copied()
        .filter(|(_, s)| {
            ![
                ".line ",
                ".locals ",
                ".registers ",
                ".param ",
                ".end param",
                ".prologue",
                ".epilogue",
                ".local ",
                ".end local ",
                ".restart local ",
            ]
            .iter()
            .any(|p| s.starts_with(p))
        })
        .collect();
    let payloads = super::payload::collect(&ops, regs);
    let mut nodes = Vec::new();
    let mut constructors = std::collections::BTreeMap::new();
    let mut i = 0;
    while i < ops.len() {
        let (n, s) = ops[i];
        if let Some(data) = payloads.get(&i) {
            nodes.push((
                n,
                match data {
                    Some(text) => Node::Dispatch(text.clone()),
                    None => Skip,
                },
            ));
            i += 1;
            continue;
        }
        let next = ops.get(i + 1).map_or("", |(_, s)| *s);
        let mut node = None;
        if let Some(args) = s
            .strip_prefix("filled-new-array ")
            .or_else(|| s.strip_prefix("filled-new-array/range "))
            && let Some((list, desc)) = args.strip_prefix('{').and_then(|a| a.split_once("},"))
            && desc.trim().starts_with('[')
            && let Some(dest) = next.strip_prefix("move-result-object ")
            && let Some(items) = registers(list, regs)
        {
            node = Some(Code(format!(
                "{} = new {} {{ {} }};",
                regs.get(dest),
                ty(desc.trim()),
                items.join(", ")
            )));
            i += 1;
        } else if let Some(expr) = constructors.remove(&i) {
            node = Some(Code(expr));
        } else if s.starts_with("invoke-")
            && let Some(expr) = call(s, regs, None).or_else(|| copied_receiver(&ops[..i], s, regs))
        {
            let text = if let Some((kind, dest)) = next.split_once(' ')
                && matches!(
                    kind,
                    "move-result" | "move-result-wide" | "move-result-object"
                ) {
                i += 1;
                format!("{} = {expr};", regs.get(dest))
            } else {
                format!("{expr};")
            };
            node = Some(Code(text));
        }
        // Allow straight-line argument setup before the constructor.
        if let Some((dest, t)) = s
            .strip_prefix("new-instance ")
            .and_then(|s| s.split_once(','))
        {
            for (j, &(_, candidate)) in ops.iter().enumerate().skip(i + 1).take(64) {
                if candidate.starts_with("invoke-direct")
                    && let Some(expr) = call(candidate, regs, Some((dest, t.trim())))
                {
                    constructors.insert(j, format!("{expr};"));
                    node = Some(Skip);
                    break;
                }
                if ![
                    "const",
                    "filled-new-array",
                    "xor-",
                    "neg-",
                    "not-",
                    "ushr-",
                    "float-to-",
                    "double-to-",
                    "cmp",
                    "div-",
                    "rem-",
                    "move",
                    "invoke-",
                    "sget",
                    "iget",
                    "new-instance",
                    "check-cast",
                    "new-array",
                    "aget",
                    "array-length ",
                    "instance-of ",
                    "add-",
                    "sub-",
                    "mul-",
                    "and-",
                    "or-",
                    "shl-",
                    "shr-",
                    "int-to-",
                    "long-to-",
                ]
                .iter()
                .any(|prefix| candidate.starts_with(prefix))
                    || touches(candidate, dest, regs)
                {
                    break;
                }
            }
        }
        nodes.push((
            n,
            node.or_else(|| translate(s, regs))
                .unwrap_or_else(|| Raw(s.into())),
        ));
        i += 1;
    }
    flow::emit(view, nodes, regs, &ops);
}

fn registers(list: &str, regs: &Registers) -> Option<Vec<String>> {
    Some(if let Some((lo, hi)) = list.split_once("..") {
        let (lo, hi) = (lo.trim(), hi.trim());
        let absolute = |s: &str| -> Option<usize> {
            let n = s.get(1..)?.parse::<u16>().ok()? as usize;
            if s.starts_with('p') {
                regs.locals?.checked_add(n)
            } else {
                Some(n)
            }
        };
        let (a, b) = (absolute(lo)?, absolute(hi)?);
        if b.checked_sub(a)? > 254 {
            return None;
        }
        (a..=b).map(|n| regs.get(&format!("v{n}"))).collect()
    } else {
        list.split(',')
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(|v| regs.get(v))
            .collect()
    })
}

// An invoke-range may set up a completely unrelated argument list. Check
// its interior registers too, including parameter aliases.
fn touches(s: &str, dest: &str, regs: &Registers) -> bool {
    let key = regs.get(dest);
    if let Some((_, args)) = s.split_once(" {")
        && let Some((list, _)) = args.split_once('}')
    {
        return registers(list, regs).is_none_or(|words| words.contains(&key));
    }
    let args = s.split_once(' ').map_or("", |p| p.1);
    args.split(',')
        .map(str::trim)
        .take_while(|s| {
            s.starts_with(['v', 'p']) && s.get(1..).is_some_and(|n| n.parse::<u16>().is_ok())
        })
        .any(|r| regs.get(r) == key)
}
