// SPDX-License-Identifier: GPL-3.0-only
mod flow;
mod handlers;
mod instruction;
mod payload;
mod simplify;
mod ssa;
mod values;
use crate::{DexFile, Error, Result};
use std::collections::BTreeMap;

/// Read-only Java-like pseudocode with links back to rendered Smali.
/// This is not Java source suitable for recompilation.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct JavaView {
    /// Pseudocode with a trailing newline.
    pub text: String,
    /// One-based input lines retained as Smali comments.
    pub unsupported: Vec<usize>,
    lines: Vec<usize>,
}
impl JavaView {
    /// Map a one-based output line to a one-based Smali source line.
    pub fn smali_line(&self, line: usize) -> Option<usize> {
        self.lines.get(line.checked_sub(1)?).copied()
    }
    fn push(&mut self, line: usize, depth: usize, text: &str) {
        self.lines.push(line);
        self.text.push_str(&"    ".repeat(depth));
        self.text.push_str(text);
        self.text.push('\n');
    }
}

impl DexFile {
    /// Render one class by its zero-based DEX index.
    pub fn java_at(&self, index: usize) -> Result<JavaView> {
        java_view(&self.smali_at(index)?)
    }
}
#[cfg(feature = "apk")]
impl crate::ApkFile {
    /// Render one class by its zero-based global APK index.
    pub fn java_at(&self, index: usize) -> Result<JavaView> {
        java_view(&self.smali_at(index)?)
    }
}
#[cfg(feature = "apk")]
impl<R: std::io::Read + std::io::Seek> crate::ApkBrowser<R> {
    /// Render one class using the browser's existing DEX cache.
    pub fn java_at(&mut self, index: usize) -> Result<JavaView> {
        java_view(&self.smali_at(index)?)
    }
}

fn ty(desc: &str) -> String {
    let base = desc.trim_start_matches('[');
    let name = match base {
        "I" => "int",
        "Z" => "boolean",
        "J" => "long",
        "V" => "void",
        "B" => "byte",
        "S" => "short",
        "C" => "char",
        "F" => "float",
        "D" => "double",
        _ => base
            .strip_prefix('L')
            .and_then(|s| s.strip_suffix(';'))
            .unwrap_or(base),
    };
    format!(
        "{}{}",
        name.replace('/', "."),
        "[]".repeat(desc.len() - base.len())
    )
}
fn signature(desc: &str) -> Option<(Vec<&str>, &str)> {
    let (mut args, result) = desc.strip_prefix('(')?.split_once(')')?;
    let mut types = Vec::new();
    while !args.is_empty() {
        let base = args.trim_start_matches('[');
        let width = match base.as_bytes().first()? {
            b'L' => base.find(';')? + 1,
            b'I' | b'Z' | b'J' | b'B' | b'S' | b'C' | b'F' | b'D' => 1,
            _ => return None,
        };
        let (arg, rest) = args.split_at(args.len() - base.len() + width);
        types.push(arg);
        args = rest;
    }
    Some((types, result))
}
fn width(t: &str) -> usize {
    if matches!(t, "J" | "D") { 2 } else { 1 }
}
fn mods(text: &str) -> String {
    text.split_whitespace()
        .filter(|m| {
            matches!(
                *m,
                "public"
                    | "private"
                    | "protected"
                    | "static"
                    | "abstract"
                    | "final"
                    | "native"
                    | "synchronized"
                    | "transient"
                    | "volatile"
            )
        })
        .map(|m| format!("{m} "))
        .collect()
}
fn split_decl(s: &str) -> (&str, &str) {
    s.rsplit_once(' ').unwrap_or(("", s))
}
type Line<'a> = (usize, &'a str);
#[derive(Default)]
struct Registers {
    types: BTreeMap<String, String>,
    names: BTreeMap<String, String>,
    locals: Option<usize>,
    owner: String,
}
impl Registers {
    fn get(&self, r: &str) -> String {
        if let Some(n) = r.strip_prefix('v').and_then(|s| s.parse::<usize>().ok())
            && let Some(base) = self.locals
            && n >= base
        {
            return self.get(&format!("p{}", n - base));
        }
        self.names.get(r).cloned().unwrap_or_else(|| r.to_owned())
    }
}
fn render_method(
    view: &mut JavaView,
    owner: &str,
    header: Line,
    body: &[Line],
    end: usize,
) -> Option<()> {
    let (prefix, desc) = header.1.strip_prefix(".method ")?.split_once('(')?;
    let (flags, name) = split_decl(prefix);
    let desc = format!("({desc}");
    let (types, result) = signature(&desc)?;
    let mut regs = Registers {
        owner: owner.into(),
        ..Default::default()
    };
    let instance = !flags.split_whitespace().any(|f| f == "static");
    let mut word = usize::from(instance);
    let mut params = Vec::new();
    let mut names = BTreeMap::new();
    let mut locals = BTreeMap::new();
    let valid = |s: &str| {
        s.starts_with(char::is_alphabetic)
            && s.chars().all(|c| c.is_alphanumeric() || c == '_')
            && !matches!(s, "this" | "self" | "super" | "null" | "true" | "false")
            && !["v", "p", "arg"].iter().any(|prefix| {
                s.strip_prefix(prefix)
                    .is_some_and(|n| n.parse::<usize>().is_ok())
            })
    };
    for &(_, line) in body {
        if let Some((reg, desc)) = line.strip_prefix(".local ").and_then(|s| s.split_once(','))
            && reg.starts_with('v')
            && let Some(name) = desc.split('"').nth(1)
            && valid(name)
        {
            locals
                .entry(reg)
                .and_modify(|prev| {
                    if *prev != name {
                        *prev = "";
                    }
                })
                .or_insert(name);
        }
        if let Some(param) = line.strip_prefix(".param ")
            && let Some((r, n)) = param.split_once(',')
        {
            let n = n.trim().trim_matches('"');
            if valid(n) {
                names.insert(r, n);
            }
        }
    }
    // Kotlin emits these checks even in builds stripped of debug names.
    // Read only a contiguous prologue, with no possible intervening writes.
    let mut prologue = body
        .iter()
        .map(|&(_, s)| s)
        .filter(|s| !s.starts_with('.') && !s.is_empty());
    let mut written = std::collections::BTreeSet::new();
    while let (Some(load), Some(call)) = (prologue.next(), prologue.next()) {
        let Some((tmp, literal)) = load
            .strip_prefix("const-string ")
            .or_else(|| load.strip_prefix("const-string/jumbo "))
            .and_then(|s| s.split_once(", "))
        else {
            break;
        };
        let Some(name) = literal.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
            break;
        };
        let Some((args, method)) = call
            .strip_prefix("invoke-static {")
            .and_then(|s| s.split_once("}, Lkotlin/jvm/internal/Intrinsics;->"))
        else {
            break;
        };
        let Some((arg, msg)) = args.split_once(", ") else {
            break;
        };
        if !matches!(
            method,
            "checkNotNullParameter(Ljava/lang/Object;Ljava/lang/String;)V"
                | "checkParameterIsNotNull(Ljava/lang/Object;Ljava/lang/String;)V"
        ) || tmp != msg
            || !tmp.starts_with('p') && !tmp.starts_with('v')
        {
            break;
        }
        written.insert(tmp);
        if valid(name) && !written.contains(arg) && !values::keyword(name) {
            names.entry(arg).or_insert(name);
        }
    }
    for (i, t) in types.iter().enumerate() {
        let key = format!("p{word}");
        let mut arg = names
            .get(key.as_str())
            .map_or_else(|| format!("arg{i}"), |n| n.to_string());
        if regs.names.values().any(|n| n == &arg) {
            arg = format!("arg{i}");
        }
        regs.types.insert(arg.clone(), ty(t));
        regs.names.insert(key, arg.clone());
        params.push(format!("{} {arg}", ty(t)));
        word += width(t);
    }
    regs.locals = body.iter().find_map(|(_, s)| {
        s.strip_prefix(".locals ")
            .and_then(|s| s.parse().ok())
            .or_else(|| {
                s.strip_prefix(".registers ")?
                    .parse::<usize>()
                    .ok()?
                    .checked_sub(word)
            })
    });
    for (reg, name) in locals {
        if !name.is_empty() && !regs.names.values().any(|n| n == name) {
            regs.names.insert(reg.into(), name.into());
        }
    }
    if instance {
        // DEX is allowed to reuse the receiver register after its last use.
        let overwritten = body.iter().any(|(_, s)| {
            s.split_once(' ').is_some_and(|(_, args)| {
                let first = args.split(',').next().unwrap_or("").trim();
                regs.get(first) == "p0"
                    && ![
                        "iput", "sput", "aput", "if-", "return", "throw", "monitor-", ".",
                    ]
                    .iter()
                    .any(|prefix| s.starts_with(prefix))
            })
        });
        regs.names.insert(
            "p0".into(),
            if overwritten {
                "self".into()
            } else {
                "this".into()
            },
        );
    }
    let params = params.join(", ");
    let head = match name {
        "<clinit>" => "static".to_string(),
        "<init>" => format!("{}{}({params})", mods(flags), owner.rsplit('.').next()?),
        _ => format!("{}{} {name}({params})", mods(flags), ty(result)),
    };
    if flags
        .split_whitespace()
        .any(|f| matches!(f, "abstract" | "native"))
    {
        view.push(header.0, 1, &format!("{head};"));
        return Some(());
    }
    view.push(header.0, 1, &format!("{head} {{"));
    if regs.names.get("p0").is_some_and(|v| v == "self") {
        view.push(header.0, 2, "var self = this;");
    }
    instruction::render(view, body, &regs);
    view.push(end, 1, "}");
    Some(())
}

/// Render one canonical Smali class, such as the output of [DexFile::smali_at].
/// Annotations and debug directives are omitted. Unknown instructions remain visible.
pub fn java_view(source: &str) -> Result<JavaView> {
    let mut lines = Vec::new();
    let mut annotation = false;
    for (n, line) in source.lines().enumerate() {
        let s = line.trim();
        if s.starts_with(".annotation ") {
            annotation = true;
        }
        if annotation {
            if s == ".end annotation" {
                annotation = false;
            }
            continue;
        }
        if !s.is_empty() && !s.starts_with('#') {
            lines.push((n + 1, s));
        }
    }
    let &(first, header) = lines.first().ok_or(Error::InvalidInput("Empty Smali"))?;
    let (flags, desc) = split_decl(
        header
            .strip_prefix(".class ")
            .ok_or(Error::InvalidInput("Missing .class"))?,
    );
    let owner = ty(desc);
    let (package, name) = owner.rsplit_once('.').unwrap_or(("", &owner));
    let mut view = JavaView::default();
    if !package.is_empty() {
        view.push(first, 0, &format!("package {package};"));
    }
    let interface = flags.split_whitespace().any(|f| f == "interface");
    let mut head = format!(
        "{}{} {name}",
        mods(flags),
        if interface { "interface" } else { "class" }
    );
    if let Some(parent) = lines.iter().find_map(|(_, s)| s.strip_prefix(".super "))
        && parent != "Ljava/lang/Object;"
    {
        head.push_str(&format!(" extends {}", ty(parent)));
    }
    let interfaces: Vec<_> = lines
        .iter()
        .filter_map(|(_, s)| s.strip_prefix(".implements ").map(ty))
        .collect();
    if !interfaces.is_empty() {
        head.push_str(if interface {
            " extends "
        } else {
            " implements "
        });
        head.push_str(&interfaces.join(", "));
    }
    view.push(first, 0, &format!("{head} {{"));
    let mut i = 1;
    while i < lines.len() {
        let (n, line) = lines[i];
        if let Some(field) = line.strip_prefix(".field ") {
            let (decl, value) = field
                .split_once(" = ")
                .map_or((field, String::new()), |(d, v)| (d, format!(" = {v}")));
            let (flags, member) = split_decl(decl);
            let (name, t) = member
                .split_once(':')
                .ok_or(Error::InvalidInput("Malformed field"))?;
            view.push(n, 1, &format!("{}{} {name}{value};", mods(flags), ty(t)));
        } else if line.starts_with(".method ") {
            let end = lines[i + 1..]
                .iter()
                .position(|(_, s)| *s == ".end method")
                .ok_or(Error::InvalidInput("Unterminated method"))?
                + i
                + 1;
            render_method(
                &mut view,
                &owner,
                lines[i],
                &lines[i + 1..end],
                lines[end].0,
            )
            .ok_or(Error::InvalidInput("Malformed method signature"))?;
            i = end;
        }
        i += 1;
    }
    view.push(source.lines().count(), 0, "}");
    Ok(view)
}

impl JavaView {
    /// First one-based pseudocode line anchored at this Smali line.
    /// Omitted or merged instructions have no separate anchor.
    pub fn java_line(&self, smali_line: usize) -> Option<usize> {
        let i = self.lines.partition_point(|&n| n < smali_line);
        (self.lines.get(i) == Some(&smali_line)).then_some(i + 1)
    }
}

impl crate::Job<'_> {
    /// Stream Java-like views in class order. The callback receives the DEX
    /// filename, global index, class descriptor and rendered view. A sink
    /// error stops processing. Progress and cancellation use [crate::Phase::Java].
    pub fn java_views(
        &mut self,
        path: impl AsRef<std::path::Path>,
        mut sink: impl FnMut(&str, usize, &str, JavaView) -> Result<()>,
    ) -> Result<()> {
        use rayon::prelude::*;
        let token = self.token.clone();
        self.batches(path.as_ref(), crate::Phase::Java, |name, base, classes| {
            let views: Vec<_> = classes
                .into_par_iter()
                .map(|c| (c.name.as_jni_type(), java_view(&c.to_smali())))
                .collect();
            for (i, (descriptor, view)) in views.into_iter().enumerate() {
                if token.is_cancelled() {
                    return Err(Error::Cancelled);
                }
                sink(name, base + i, &descriptor, view?)?;
            }
            Ok(())
        })
    }
}
