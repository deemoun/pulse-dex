// SPDX-License-Identifier: GPL-3.0-only
mod ast;
mod cfg;
mod expr;
mod flow;
mod generics;
mod imports;
mod ir;
mod lifetimes;
mod live;
mod primary;
mod readable;

/// Extra source-level rewrites can be disabled for bytecode inspection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JavaStyle {
    /// Prefer shorter names and structured expressions.
    #[default]
    Readable,
    /// Preserve qualified names and intermediate operations from the base renderer.
    Conservative,
}

mod handlers;
mod instruction;
mod loops;
mod payload;
mod simplify;
mod ssa;
mod values;
use crate::{DexFile, Error, Result};
use std::collections::BTreeMap;

/// Per-method indicators for reviewing Java-like output. Counts may overlap.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct JavaMethodReport {
    /// Smali name and descriptor, including overload information.
    pub signature: String,
    /// One-based source line of the method declaration.
    pub smali_line: usize,
    /// Instructions preserved verbatim.
    pub unsupported: usize,
    /// Explicit jump edges left in the rendered body.
    pub jumps: usize,
}

/// Read-only Java-like pseudocode with links back to rendered Smali.
/// This is not Java source suitable for recompilation.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct JavaView {
    /// Pseudocode with a trailing newline.
    pub text: String,
    /// One-based input lines retained as Smali comments.
    pub unsupported: Vec<usize>,
    lines: Vec<usize>,
    methods: Vec<JavaMethodReport>,
    reordered: bool,
}
impl JavaView {
    /// Includes abstract and native declarations with no rendered body.
    pub fn method_reports(&self) -> &[JavaMethodReport] {
        &self.methods
    }

    /// Map a one-based output line to a one-based Smali source line.
    pub fn smali_line(&self, line: usize) -> Option<usize> {
        self.lines.get(line.checked_sub(1)?).copied()
    }
    fn push(&mut self, line: usize, depth: usize, text: &str) {
        self.reordered |= self.lines.last().is_some_and(|&prev| prev > line);
        self.lines.push(line);
        self.text.push_str(&"    ".repeat(depth));
        self.text.push_str(text);
        self.text.push('\n');
    }
}

impl DexFile {
    // Resolve optimized constructor calls only against unambiguous local
    // class definitions. No class loading or cross-DEX guesses.
    fn inherits(&self, allocated: &str, owner: &str) -> bool {
        let index = self.java_parents.get_or_init(|| {
            let mut map = std::collections::HashMap::new();
            for (name, def) in self.classes.iter().zip(&self.inner.class_defs) {
                map.entry(name.clone())
                    .and_modify(|p| *p = None)
                    .or_insert(Some(def.superclass_idx));
            }
            map
        });
        let mut name = allocated.to_owned();
        for _ in 0..32 {
            let Some(Some(id)) = index.get(&name) else {
                return false;
            };
            let Some(parent) = self
                .inner
                .types
                .get(*id)
                .and_then(|i| self.inner.strings.get(*i))
                .and_then(|s| s.to_string().ok())
            else {
                return false;
            };
            if parent == owner {
                return true;
            }
            name = parent;
        }
        false
    }
    /// Render one class by its zero-based DEX index.
    pub fn java_at(&self, index: usize) -> Result<JavaView> {
        self.java_at_with_style(index, JavaStyle::Readable)
    }
    /// Render a DEX class using the requested readability policy.
    pub fn java_at_with_style(&self, index: usize, style: JavaStyle) -> Result<JavaView> {
        render_class(&self.smali_at(index)?, Some(self), style)
    }
}
#[cfg(feature = "apk")]
impl crate::ApkFile {
    /// Render one class by its zero-based global APK index.
    pub fn java_at(&self, index: usize) -> Result<JavaView> {
        self.java_at_with_style(index, JavaStyle::Readable)
    }
    /// Render a class in this APK using the requested style.
    pub fn java_at_with_style(&self, index: usize, style: JavaStyle) -> Result<JavaView> {
        let (dex, local) = self.dex_at(index)?;
        dex.java_at_with_style(local, style)
    }
}
#[cfg(feature = "apk")]
impl<R: std::io::Read + std::io::Seek> crate::ApkBrowser<R> {
    /// Render one class using the browser's existing DEX cache.
    pub fn java_at(&mut self, index: usize) -> Result<JavaView> {
        self.java_at_with_style(index, JavaStyle::Readable)
    }
    /// Use the cached DEX with a caller-selected rendering style.
    pub fn java_at_with_style(&mut self, index: usize, style: JavaStyle) -> Result<JavaView> {
        self.render(index, |dex, local| dex.java_at_with_style(local, style))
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
struct Registers<'a> {
    dex: Option<&'a DexFile>,
    types: BTreeMap<String, String>,
    names: BTreeMap<String, String>,
    locals: Option<usize>,
    owner: String,
    readable: bool,
    boolean: bool,
    integer_result: bool,
}
impl Registers<'_> {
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
    dex: Option<&DexFile>,
    header: Line,
    (style, generic): (JavaStyle, Option<&str>),
    body: &[Line],
    end: usize,
) -> Option<()> {
    let (prefix, desc) = header.1.strip_prefix(".method ")?.split_once('(')?;
    let (flags, name) = split_decl(prefix);
    let desc = format!("({desc}");
    let (types, result) = signature(&desc)?;
    let generic = generic.and_then(|sig| generics::method(sig, &types, result));
    let mut regs = Registers {
        readable: style == JavaStyle::Readable,
        boolean: result == "Z",
        integer_result: matches!(result, "Z" | "I" | "B" | "S" | "C"),
        dex,
        owner: owner.into(),
        ..Default::default()
    };
    let instance = !flags.split_whitespace().any(|f| f == "static");
    let mut word = usize::from(instance);
    let mut params = Vec::new();
    let mut names = BTreeMap::new();
    let mut locals = BTreeMap::new();
    let valid = |s: &str| {
        !values::keyword(s)
            && s.starts_with(char::is_alphabetic)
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
        let display = generic.as_ref().map_or_else(|| ty(t), |g| g.1[i].clone());
        params.push(format!("{display} {arg}"));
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
    let prefix = generic.as_ref().map_or("", |g| g.0.as_str());
    let ret = generic.as_ref().map_or_else(|| ty(result), |g| g.2.clone());
    let head = match name {
        "<clinit>" => "static".to_string(),
        "<init>" => format!(
            "{}{prefix}{}({params})",
            mods(flags),
            owner.rsplit('.').next()?
        ),
        _ => format!("{}{prefix}{ret} {name}({params})", mods(flags)),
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
    java_view_with_style(source, JavaStyle::Readable)
}
/// Render standalone Smali with explicit control over readability rewrites.
pub fn java_view_with_style(source: &str, style: JavaStyle) -> Result<JavaView> {
    render_class(source, None, style)
}
fn render_class(source: &str, dex: Option<&DexFile>, style: JavaStyle) -> Result<JavaView> {
    let meta = if style == JavaStyle::Readable {
        generics::collect(source)
    } else {
        BTreeMap::new()
    };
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
    let parent = lines
        .iter()
        .find_map(|(_, s)| s.strip_prefix(".super "))
        .unwrap_or("Ljava/lang/Object;");
    let raw: Vec<_> = lines
        .iter()
        .filter_map(|(_, s)| s.strip_prefix(".implements "))
        .collect();
    let (params, base, interfaces) = meta
        .get(&first)
        .and_then(|s| generics::class(s, parent, &raw))
        .unwrap_or_else(|| {
            (
                String::new(),
                ty(parent),
                raw.iter().map(|s| ty(s)).collect(),
            )
        });
    head.push_str(&params);
    if parent != "Ljava/lang/Object;" {
        head.push_str(&format!(" extends {base}"));
    }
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
            let display = meta
                .get(&n)
                .and_then(|s| generics::field(s, t))
                .unwrap_or_else(|| ty(t));
            view.push(n, 1, &format!("{}{display} {name}{value};", mods(flags)));
        } else if line.starts_with(".method ") {
            let end = lines[i + 1..]
                .iter()
                .position(|(_, s)| *s == ".end method")
                .ok_or(Error::InvalidInput("Unterminated method"))?
                + i
                + 1;
            let start = view.text.len();
            let before = view.unsupported.len();
            render_method(
                &mut view,
                &owner,
                dex,
                lines[i],
                (style, meta.get(&n).map(String::as_str)),
                &lines[i + 1..end],
                lines[end].0,
            )
            .ok_or(Error::InvalidInput("Malformed method signature"))?;
            let jumps = view.text[start..]
                .lines()
                .map(|line| {
                    let s = line.trim();
                    usize::from(
                        s.starts_with("goto ")
                            || s.starts_with("if (") && s.contains(") goto ")
                            || (s.starts_with("case ") || s.starts_with("default:"))
                                && s.contains(": goto "),
                    )
                })
                .sum();
            view.methods.push(JavaMethodReport {
                signature: lines[i]
                    .1
                    .split_whitespace()
                    .last()
                    .unwrap_or_default()
                    .to_owned(),
                smali_line: n,
                unsupported: view.unsupported.len() - before,
                jumps,
            });
            i = end;
        }
        i += 1;
    }
    view.push(source.lines().count(), 0, "}");
    if style == JavaStyle::Readable {
        readable::lambda(&mut view, flags, name, &raw, &lines);
        imports::shorten(&mut view, source, package, name);
    }
    Ok(view)
}

impl JavaView {
    /// First one-based pseudocode line anchored at this Smali line.
    /// Omitted or merged instructions have no separate anchor.
    pub fn java_line(&self, smali_line: usize) -> Option<usize> {
        // Detached catch bodies may precede their original continuation.
        if self.reordered {
            return self
                .lines
                .iter()
                .position(|&n| n == smali_line)
                .map(|i| i + 1);
        }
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
        sink: impl FnMut(&str, usize, &str, JavaView) -> Result<()>,
    ) -> Result<()> {
        self.java_views_with_style(path, JavaStyle::Readable, sink)
    }
    /// Stream a full export with an explicit rendering style.
    pub fn java_views_with_style(
        &mut self,
        path: impl AsRef<std::path::Path>,
        style: JavaStyle,
        mut sink: impl FnMut(&str, usize, &str, JavaView) -> Result<()>,
    ) -> Result<()> {
        use rayon::prelude::*;
        let token = self.token.clone();
        self.batches_with_dex(
            path.as_ref(),
            crate::Phase::Java,
            |name, base, classes, dex| {
                let views: Vec<_> = classes
                    .into_par_iter()
                    .map(|c| {
                        (
                            c.name.as_jni_type(),
                            render_class(&c.to_smali(), Some(dex), style),
                        )
                    })
                    .collect();
                for (i, (descriptor, view)) in views.into_iter().enumerate() {
                    if token.is_cancelled() {
                        return Err(Error::Cancelled);
                    }
                    sink(name, base + i, &descriptor, view?)?;
                }
                Ok(())
            },
        )
    }
}
