// SPDX-License-Identifier: GPL-3.0-only
use crate::engine::types::SmaliClass;
use crate::{DexFile, Error, Job, Phase, Result};
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

/// Literal case-sensitive substring search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Class descriptors only. Does not decode methods.
    Class,
    /// Method definitions, including their JNI signatures.
    Method,
    /// Quoted Smali literals except source filenames.
    String,
    /// Any rendered Smali line.
    Line,
}

/// A matching line in the same rendering returned by DexFile::smali_at.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Hit {
    /// APK entry or standalone filename.
    pub dex: String,
    /// Zero-based global class index.
    pub index: usize,
    /// JNI descriptor.
    pub class: String,
    /// Method name and signature when inside a method.
    pub method: Option<String>,
    /// One-based Smali line.
    pub line: usize,
    /// Descriptor for class search, otherwise the matching source line.
    pub text: String,
}

/// Kind of class or method change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Only in the new input.
    Added,
    /// Only in the old input.
    Removed,
    /// Same identity with different rendered content.
    Modified,
}

/// Class-level change, including changes to overloaded methods.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ClassChange {
    /// JNI class descriptor.
    pub class: String,
    /// Class change type.
    pub change: Change,
    /// Previous DEX and global position.
    pub before: Option<(String, usize)>,
    /// Current DEX and global position.
    pub after: Option<(String, usize)>,
    /// Changed methods keyed by name and JNI signature.
    pub methods: BTreeMap<String, Change>,
}

type Hash = [u8; 32];
struct Snapshot {
    header: Hash,
    methods: BTreeMap<String, Hash>,
    location: (String, usize),
}

fn fingerprint(mut class: SmaliClass) -> Result<(String, Hash, BTreeMap<String, Hash>)> {
    let mut methods = BTreeMap::new();
    for method in std::mem::take(&mut class.methods) {
        let key = format!("{}{}", method.name, method.signature.to_jni());
        if methods
            .insert(key, Sha256::digest(method.to_string()).into())
            .is_some()
        {
            return Err(Error::Dex("Repeated method signature".into()));
        }
    }
    Ok((
        class.name.as_jni_type(),
        Sha256::digest(class.to_smali()).into(),
        methods,
    ))
}

fn literals(line: &str, query: &str) -> bool {
    let mut start = None;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if c == '\\' {
            escaped = true;
        } else if c == '"' {
            if let Some(pos) = start.take() {
                if line[pos..i].contains(query) {
                    return true;
                }
            } else {
                start = Some(i + 1);
            }
        }
    }
    false
}

fn matches(class: SmaliClass, scope: Scope, query: &str, dex: &str, index: usize) -> Vec<Hit> {
    // Only render matching classes when looking up method definitions.
    // Rendering is necessary for the exact line in the editor.
    if scope == Scope::Method
        && !class.methods.iter().any(|m| {
            m.name.contains(query) || format!("{}{}", m.name, m.signature.to_jni()).contains(query)
        })
    {
        return Vec::new();
    }
    let mut hits = Vec::new();
    let mut method = None;
    for (i, line) in class.to_smali().lines().enumerate() {
        let declaration = line.strip_prefix(".method ");
        if let Some(rest) = declaration {
            // Parameter or return descriptors can themselves contain spaces.
            let prefix = rest.split_once('(').map_or(rest, |(prefix, _)| prefix);
            let start = prefix.rfind(' ').map_or(0, |pos| pos + 1);
            method = Some(rest[start..].to_owned());
        }
        if line.contains(query)
            && match scope {
                Scope::Line => true,
                Scope::String => !line.starts_with(".source ") && literals(line, query),
                Scope::Method => {
                    declaration.is_some() && method.as_ref().is_some_and(|s| s.contains(query))
                }
                Scope::Class => false,
            }
        {
            hits.push(Hit {
                dex: dex.into(),
                index,
                class: class.name.as_jni_type(),
                method: method.clone(),
                line: i + 1,
                text: line.into(),
            });
        }
        if line == ".end method" {
            method = None;
        }
    }
    hits
}

impl Job<'_> {
    fn visit(
        &mut self,
        path: &Path,
        mut visit: impl FnMut(&mut Self, &str, Vec<u8>) -> Result<()>,
    ) -> Result<()> {
        self.check()?;
        if path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("apk"))
        {
            #[cfg(feature = "apk")]
            return crate::ApkFile::walk(
                std::io::BufReader::new(fs::File::open(path)?),
                |name, _, bytes| {
                    visit(self, &name, bytes)?;
                    Ok(true)
                },
            );
            #[cfg(not(feature = "apk"))]
            return Err(Error::InvalidInput(
                "Enable the apk feature to read APK files",
            ));
        }
        visit(
            self,
            &path.file_name().unwrap_or_default().to_string_lossy(),
            fs::read(path)?,
        )
    }

    pub(crate) fn batches(
        &mut self,
        path: &Path,
        phase: Phase,
        mut process: impl FnMut(&str, usize, Vec<SmaliClass>) -> Result<()>,
    ) -> Result<()> {
        self.batches_with_dex(path, phase, |name, base, classes, _| {
            process(name, base, classes)
        })
    }
    pub(crate) fn batches_with_dex(
        &mut self,
        path: &Path,
        phase: Phase,
        mut process: impl FnMut(&str, usize, Vec<SmaliClass>, &DexFile) -> Result<()>,
    ) -> Result<()> {
        let mut global = 0;
        self.visit(path, |job, name, bytes| {
            job.check()?;
            let dex = DexFile::from_vec(bytes)?;
            let total = dex.classes().len();
            job.event(phase, name, 0, total)?;
            let mut done = 0;
            for batch in dex.batches(64) {
                let classes = batch?;
                job.check()?;
                let n = classes.len();
                process(name, global, classes, &dex)?;
                done += n;
                global += n;
                job.event(phase, name, done, total)?;
            }
            Ok(())
        })
    }

    /// Stream hits in DEX, class and line order. A sink error stops the search.
    pub fn search(
        &mut self,
        path: impl AsRef<Path>,
        scope: Scope,
        query: &str,
        mut sink: impl FnMut(Hit) -> Result<()>,
    ) -> Result<()> {
        if query.is_empty() {
            return Err(Error::InvalidInput("Empty search query"));
        }
        if scope == Scope::Class {
            let mut index = 0;
            return self.visit(path.as_ref(), |job, name, bytes| {
                job.check()?;
                let names = DexFile::index(&bytes)?;
                let total = names.len();
                job.event(Phase::Search, name, 0, total)?;
                for (i, class) in names.into_iter().enumerate() {
                    if class.contains(query) {
                        sink(Hit {
                            dex: name.into(),
                            index,
                            text: class.clone(),
                            class,
                            method: None,
                            line: 1,
                        })?;
                        job.check()?;
                    }
                    index += 1;
                    if (i + 1) % 256 == 0 || i + 1 == total {
                        job.event(Phase::Search, name, i + 1, total)?;
                    }
                }
                Ok(())
            });
        }
        let token = self.token.clone();
        self.batches(path.as_ref(), Phase::Search, |name, base, classes| {
            let groups: Vec<_> = classes
                .into_par_iter()
                .enumerate()
                .map(|(i, c)| matches(c, scope, query, name, base + i))
                .collect();
            for hit in groups.into_iter().flatten() {
                if token.is_cancelled() {
                    return Err(Error::Cancelled);
                }
                sink(hit)?;
            }
            Ok(())
        })
    }

    /// Decode to a new directory. Cancellation can leave partial output.
    pub fn decode(&mut self, path: impl AsRef<Path>, dest: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let dest = dest.as_ref();
        let apk = path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("apk"));
        self.visit(path, |job, name, bytes| {
            job.check()?;
            let dex = DexFile::from_vec(bytes)?;
            let total = dex.classes().len();
            let folder = if apk {
                if name == "classes.dex" {
                    fs::create_dir(dest)?;
                    dest.join("smali")
                } else {
                    dest.join(format!("smali_{}", name.trim_end_matches(".dex")))
                }
            } else {
                dest.to_owned()
            };
            dex.write_folder(
                &folder,
                |_| {},
                |n| job.event(Phase::Decode, name, n, total),
            )
        })
    }

    fn snapshot(&mut self, path: &Path, phase: Phase) -> Result<BTreeMap<String, Snapshot>> {
        let mut map = BTreeMap::new();
        self.batches(path, phase, |name, base, classes| {
            let items: Vec<_> = classes.into_par_iter().map(fingerprint).collect();
            for (i, item) in items.into_iter().enumerate() {
                let (key, header, methods) = item?;
                let snapshot = Snapshot {
                    header,
                    methods,
                    location: (name.into(), base + i),
                };
                if map.insert(key.clone(), snapshot).is_some() {
                    return Err(Error::DuplicateClass(key));
                }
            }
            Ok(())
        })?;
        Ok(map)
    }

    /// Compare rendered classes and methods by descriptor and signature.
    /// Moving a class between DEX files alone does not count as a change.
    pub fn diff(
        &mut self,
        before: impl AsRef<Path>,
        after: impl AsRef<Path>,
    ) -> Result<Vec<ClassChange>> {
        let old = self.snapshot(before.as_ref(), Phase::Before)?;
        let new = self.snapshot(after.as_ref(), Phase::After)?;
        let keys: BTreeSet<_> = old.keys().chain(new.keys()).collect();
        let total = keys.len();
        self.event(Phase::Compare, "classes", 0, total)?;
        let mut output = Vec::new();
        for (i, key) in keys.into_iter().enumerate() {
            let a = old.get(key);
            let b = new.get(key);
            if let Some(change) = difference(
                a.map(|s| (&s.header, &s.methods)),
                b.map(|s| (&s.header, &s.methods)),
            ) {
                let empty = BTreeMap::new();
                let left = a.map_or(&empty, |s| &s.methods);
                let right = b.map_or(&empty, |s| &s.methods);
                let methods = left
                    .keys()
                    .chain(right.keys())
                    .filter_map(|k| difference(left.get(k), right.get(k)).map(|c| (k.clone(), c)))
                    .collect();
                output.push(ClassChange {
                    class: key.clone(),
                    change,
                    before: a.map(|s| s.location.clone()),
                    after: b.map(|s| s.location.clone()),
                    methods,
                });
            }
            if (i + 1) % 256 == 0 || i + 1 == total {
                self.event(Phase::Compare, "classes", i + 1, total)?;
            }
        }
        Ok(output)
    }
}
fn difference<T: PartialEq>(a: Option<T>, b: Option<T>) -> Option<Change> {
    match (a, b) {
        (Some(x), Some(y)) if x != y => Some(Change::Modified),
        (Some(_), None) => Some(Change::Removed),
        (None, Some(_)) => Some(Change::Added),
        _ => None,
    }
}
