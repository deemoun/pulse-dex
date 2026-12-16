// SPDX-License-Identifier: GPL-3.0-only
use crate::{Error, Job, Phase, Result};
use rayon::prelude::*;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::Path,
    sync::Arc,
};

/// Location in the output of DexFile::smali_at or ApkBrowser::smali_at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Location<'a> {
    /// APK entry or standalone DEX filename.
    pub dex: &'a str,
    /// Zero-based global class index.
    pub index: usize,
    /// Class descriptor.
    pub class: &'a str,
    /// One-based source line.
    pub line: usize,
    /// Fully qualified enclosing method, if any.
    pub method: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "cache", derive(serde::Serialize, serde::Deserialize))]
struct Site {
    class: u32,
    line: u32,
    method: Option<std::num::NonZeroU32>,
}
#[derive(Default)]
#[cfg_attr(feature = "cache", derive(serde::Serialize, serde::Deserialize))]
struct Symbol {
    definition: Option<Site>,
    uses: Vec<Site>,
    calls: Vec<usize>,
}
#[cfg_attr(feature = "cache", derive(serde::Serialize, serde::Deserialize))]
struct Class {
    dex: Arc<str>,
    name: Arc<str>,
}

/// In-memory index of static symbols. Keys are JNI descriptors or fully qualified
/// Smali members, e.g. Ldemo/A;->run(I)V and Ldemo/A;->count:I.
#[derive(Default)]
#[cfg_attr(feature = "cache", derive(serde::Serialize, serde::Deserialize))]
pub struct Navigation {
    #[cfg_attr(feature = "cache", serde(skip))]
    keys: BTreeMap<Arc<str>, usize>,
    names: Vec<Arc<str>>,
    symbols: Vec<Symbol>,
    classes: Vec<Class>,
    parents: BTreeMap<usize, Vec<usize>>,
    children: BTreeMap<usize, Vec<usize>>,
}

fn type_end(s: &str) -> Option<usize> {
    let ty = s.trim_start_matches('[');
    let len = match ty.as_bytes().first()? {
        b'L' => ty.find(';')? + 1,
        b'V' | b'Z' | b'B' | b'S' | b'C' | b'I' | b'J' | b'F' | b'D' => 1,
        _ => return None,
    };
    Some(s.len() - ty.len() + len)
}

fn member_end(s: &str) -> Option<usize> {
    let start = s.find(['(', ':'])?;
    let i = if s.as_bytes()[start] == b'(' {
        s.find(')')? + 1
    } else {
        start + 1
    };
    Some(i + type_end(&s[i..])?)
}

// Report the owner before a member, then any types inside its signature.
// Quoted literals and comments are never references.
fn references(line: &str, mut emit: impl FnMut(usize, &str)) {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'#' => break,
            b'"' | b'\'' => {
                let q = bytes[i];
                i += 1;
                while i < bytes.len() && bytes[i] != q {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'L' if i == 0 || !bytes[i - 1].is_ascii_lowercase() => {
                let rest = &line[i..];
                if let Some(n) = type_end(rest)
                    && !rest[..n].contains(['"', '#', ',', '(', ')', ':', '='])
                {
                    emit(i, &rest[..n]);
                    if let Some(tail) = rest[n..].strip_prefix("->")
                        && let Some(m) = member_end(tail)
                    {
                        emit(i, &rest[..n + 2 + m]);
                        i += n + 2 + tail.find(['(', ':']).unwrap();
                    } else {
                        i += n;
                    }
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
}

fn declaration(line: &str, owner: &str) -> Option<(usize, String)> {
    let text = line.trim_start();
    if text.starts_with(".class ") {
        return Some((line.find(owner)?, owner.into()));
    }
    if !(text.starts_with(".method ") || text.starts_with(".field ")) {
        return None;
    }
    let mark = line.find(['(', ':'])?;
    let start = line[..mark].rfind(char::is_whitespace)? + 1;
    let member = &line[start..];
    Some((
        start,
        format!("{owner}->{}", &member[..member_end(member)?]),
    ))
}

/// Resolve the token at a zero-based UTF-8 byte offset in a rendered Smali line.
/// Member names take precedence over their enclosing class. Pass the declaring
/// class descriptor as owner for method and field declarations.
pub fn symbol_at(owner: &str, line: &str, offset: usize) -> Option<String> {
    if offset >= line.len() {
        return None;
    }
    let mut found = None;
    if let Some((start, key)) = declaration(line, owner) {
        let len = key
            .strip_prefix(owner)
            .and_then(|v| v.strip_prefix("->"))
            .map_or(key.len(), str::len);
        if (start..start + len).contains(&offset) {
            found = Some(key);
        }
    }
    references(line, |start, key| {
        if (start..start + key.len()).contains(&offset)
            && !(key.contains("->") && offset < start + key.find("->").unwrap())
        {
            found = Some(key.into());
        }
    });
    found
}

impl Navigation {
    fn intern(&mut self, key: &str) -> usize {
        if let Some(&id) = self.keys.get(key) {
            return id;
        }
        let name: Arc<str> = key.into();
        let id = self.names.len();
        self.names.push(name.clone());
        self.keys.insert(name, id);
        self.symbols.push(Symbol::default());
        id
    }

    fn insert(&mut self, dex: Arc<str>, owner: &str, source: &str) -> Result<()> {
        let id = self.intern(owner);
        if self.symbols[id].definition.is_some() {
            return Err(Error::DuplicateClass(owner.into()));
        }
        let class = self.classes.len() as u32;
        self.classes.push(Class {
            dex,
            name: self.names[id].clone(),
        });
        let mut method = None;
        for (n, line) in source.lines().enumerate() {
            let mut site = Site {
                class,
                line: n as u32 + 1,
                method,
            };
            if let Some((_, key)) = declaration(line, owner) {
                let k = self.intern(&key);
                if line.starts_with(".method ") {
                    method = std::num::NonZeroU32::new(k as u32 + 1);
                    site.method = method;
                }
                if self.symbols[k].definition.replace(site).is_some() {
                    return Err(Error::Dex(format!("Duplicate definition {key}")));
                }
            }
            if line.starts_with(".class ") {
                continue;
            }
            if line == ".end method" {
                method = None;
                continue;
            }
            let parent = line.starts_with(".super ") || line.starts_with(".implements ");
            let invoke = line.trim_start().starts_with("invoke-");
            references(line, |_, key| {
                let target = self.intern(key);
                let uses = &mut self.symbols[target].uses;
                if uses.last() != Some(&site) {
                    uses.push(site);
                }
                if parent && target != id {
                    self.parents.entry(id).or_default().push(target);
                    self.children.entry(target).or_default().push(id);
                }
                if invoke
                    && key.contains("->")
                    && key.contains('(')
                    && let Some(m) = method
                {
                    self.symbols[m.get() as usize - 1].calls.push(target);
                }
            });
        }
        Ok(())
    }

    fn location(&self, s: Site) -> Location<'_> {
        let c = &self.classes[s.class as usize];
        Location {
            dex: &c.dex,
            index: s.class as usize,
            class: &c.name,
            line: s.line as usize,
            method: s.method.map(|i| &*self.names[i.get() as usize - 1]),
        }
    }

    /// Exact definition. External dependencies have no local definition.
    pub fn definition(&self, key: &str) -> Option<Location<'_>> {
        Some(self.location(self.symbols[*self.keys.get(key)?].definition?))
    }

    /// Static references, once per source line, including references to external symbols.
    pub fn usages(&self, key: &str) -> impl Iterator<Item = Location<'_>> {
        self.keys
            .get(key)
            .into_iter()
            .flat_map(|&i| &self.symbols[i].uses)
            .map(|&s| self.location(s))
    }

    /// Defined symbols in lexical order, suitable for a bounded completion list.
    pub fn complete<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = &'a str> {
        self.keys
            .range::<str, _>((
                std::ops::Bound::Included(prefix),
                std::ops::Bound::Unbounded,
            ))
            .take_while(move |(k, _)| k.starts_with(prefix))
            .filter_map(|(k, &i)| self.symbols[i].definition.map(|_| k.as_ref()))
    }

    /// Direct static call targets, including framework methods. Each target appears once.
    pub fn callees(&self, key: &str) -> impl Iterator<Item = &str> {
        self.keys
            .get(key)
            .into_iter()
            .flat_map(|&i| &self.symbols[i].calls)
            .map(|&i| self.names[i].as_ref())
    }

    /// Direct callers within the indexed input.
    pub fn callers(&self, key: &str) -> Vec<&str> {
        self.usages(key)
            .filter_map(|s| s.method)
            .filter(|m| self.callees(m).any(|k| k == key))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// Direct superclass and implemented interfaces.
    pub fn parents(&self, key: &str) -> impl Iterator<Item = &str> {
        self.keys
            .get(key)
            .and_then(|i| self.parents.get(i))
            .into_iter()
            .flatten()
            .map(|&i| self.names[i].as_ref())
    }

    /// Subclasses and interface implementors in breadth-first order.
    pub fn descendants(&self, key: &str) -> Vec<&str> {
        let Some(&root) = self.keys.get(key) else {
            return vec![];
        };
        let mut seen = BTreeSet::from([root]);
        let mut queue = VecDeque::from([root]);
        let mut out = Vec::new();
        while let Some(id) = queue.pop_front() {
            for &child in self.children.get(&id).into_iter().flatten() {
                if seen.insert(child) {
                    queue.push_back(child);
                    out.push(self.names[child].as_ref());
                }
            }
        }
        out
    }
}

impl Job<'_> {
    /// Build a reusable navigation index for a DEX or multidex APK.
    /// The input can be closed after indexing. Rebuild after edits.
    pub fn navigation(&mut self, path: impl AsRef<Path>) -> Result<Navigation> {
        let mut nav = Navigation::default();
        self.batches(path.as_ref(), Phase::Navigation, |dex, _, classes| {
            let dex: Arc<str> = dex.into();
            let rendered: Vec<_> = classes
                .into_par_iter()
                .map(|c| (c.name.as_jni_type(), c.to_smali()))
                .collect();
            for (owner, source) in rendered {
                nav.insert(dex.clone(), &owner, &source)?;
            }
            Ok(())
        })?;
        for s in &mut nav.symbols {
            s.calls.sort_unstable();
            s.calls.dedup();
        }
        self.check()?;
        Ok(nav)
    }
}

#[cfg(feature = "cache")]
mod cache {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::{fs, io::Write};

    impl Navigation {
        fn restore(bytes: &[u8], key: &[u8]) -> Option<Self> {
            let (digest, payload) = bytes.split_at_checked(32)?;
            if Sha256::new()
                .chain_update(key)
                .chain_update(payload)
                .finalize()
                .as_slice()
                != digest
            {
                return None;
            }
            let mut nav: Navigation = postcard::from_bytes(payload).ok()?;
            let n = nav.names.len();
            if n != nav.symbols.len() {
                return None;
            }
            for (i, name) in nav.names.iter().enumerate() {
                if nav.keys.insert(name.clone(), i).is_some() {
                    return None;
                }
            }
            let valid = |s: &Site| {
                (s.class as usize) < nav.classes.len()
                    && s.line > 0
                    && s.method.is_none_or(|m| m.get() as usize <= n)
            };
            for s in &nav.symbols {
                if !s.definition.as_ref().is_none_or(valid)
                    || !s.uses.iter().all(valid)
                    || s.calls.iter().any(|&i| i >= n)
                {
                    return None;
                }
            }
            for (&k, v) in nav.parents.iter().chain(&nav.children) {
                if k >= n || v.iter().any(|&i| i >= n) {
                    return None;
                }
            }
            Some(nav)
        }
    }

    impl Job<'_> {
        /// Open a persistent index in an application-controlled cache directory.
        /// Returns the navigation index and whether it came from disk. Entries
        /// include local symbol names. The caller manages retention and cleanup.
        pub fn navigation_cached(
            &mut self,
            path: impl AsRef<Path>,
            directory: impl AsRef<Path>,
        ) -> Result<(Navigation, bool)> {
            self.check()?;
            let path = path.as_ref();
            let dir = directory.as_ref();
            #[cfg(not(feature = "apk"))]
            if path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("apk"))
            {
                return Err(Error::InvalidInput(
                    "Enable the apk feature to read APK files",
                ));
            }
            let hash = crate::hash_file(path)?;
            let key = Sha256::new()
                .chain_update(concat!("navigation-v1-", env!("CARGO_PKG_VERSION")))
                .chain_update(hash)
                .chain_update(path.file_name().unwrap_or_default().as_encoded_bytes())
                .finalize();
            let name = key.iter().map(|b| format!("{b:02x}")).collect::<String>();
            let file = dir.join(format!("{name}.pdx"));
            self.check()?;
            match fs::read(&file) {
                Ok(data) => {
                    if let Some(nav) = Navigation::restore(&data, &key) {
                        self.check()?;
                        return Ok((nav, true));
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
            let nav = self.navigation(path)?;
            if hash != crate::hash_file(path)? {
                return Err(Error::InvalidInput("Input changed while indexing"));
            }
            let payload = postcard::to_stdvec(&nav)
                .map_err(|_| Error::InvalidInput("Cannot encode navigation cache"))?;
            let checksum = Sha256::new()
                .chain_update(key)
                .chain_update(&payload)
                .finalize();
            self.check()?;
            fs::create_dir_all(dir)?;
            let mut temp = tempfile::NamedTempFile::new_in(dir)?;
            temp.write_all(&checksum)?;
            temp.write_all(&payload)?;
            self.check()?;
            temp.persist(file).map_err(|e| Error::Io(e.error))?;
            Ok((nav, false))
        }
    }
}
