// SPDX-License-Identifier: GPL-3.0-only
use crate::engine::{dex::builder, types::SmaliClass};
use crate::{DexFile, Error, Result, version_of};
use rayon::prelude::*;
use std::{
    collections::HashSet,
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

fn minimum_version(classes: &[SmaliClass]) -> u32 {
    use crate::engine::types::Modifier;
    use crate::engine::{smali_ops::DexOp::*, types::SmaliOp};
    let interfaces = classes.iter().any(|c| {
        c.modifiers.contains(&Modifier::Interface)
            && c.methods
                .iter()
                .any(|m| m.name != "<clinit>" && !m.modifiers.contains(&Modifier::Abstract))
    });
    classes
        .iter()
        .flat_map(|c| &c.methods)
        .flat_map(|m| &m.ops)
        .map(|op| match op {
            SmaliOp::Op(ConstMethodHandle { .. } | ConstMethodType { .. }) => 39,
            SmaliOp::Op(
                InvokePolymorphic { .. }
                | InvokePolymorphicRange { .. }
                | InvokeCustom { .. }
                | InvokeCustomRange { .. },
            ) => 38,
            _ => 35,
        })
        .max()
        .unwrap_or(35)
        .max(if interfaces { 37 } else { 35 })
}

/// Memory and CPU policy for assembling one Smali directory at a time.
/// The choice does not change the DEX version, validation or class order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BuildMode {
    /// Parse once and keep the parsed method bodies through assembly.
    Fast,
    /// Use the two-pass path for directories containing at least 96 MiB of Smali.
    #[default]
    Balanced,
    /// Always snapshot Smali text and reparse method bodies in batches.
    LowMemory,
}
impl BuildMode {
    const THRESHOLD: u64 = 96 * 1024 * 1024;
    pub(crate) fn batch(self) -> usize {
        if self == Self::LowMemory { 16 } else { 128 }
    }
    pub(crate) fn compact(self, paths: &[PathBuf]) -> Result<bool> {
        match self {
            Self::Fast => Ok(false),
            Self::LowMemory => Ok(true),
            Self::Balanced => {
                let mut total = 0u64;
                for path in paths {
                    total = total.saturating_add(path.metadata()?.len());
                    if total >= Self::THRESHOLD {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
        }
    }
}
impl std::str::FromStr for BuildMode {
    type Err = Error;
    fn from_str(value: &str) -> Result<Self> {
        match value.to_ascii_lowercase().as_str() {
            "fast" => Ok(Self::Fast),
            "balanced" => Ok(Self::Balanced),
            "low-memory" | "lowmemory" => Ok(Self::LowMemory),
            _ => Err(Error::InvalidInput("Expected fast, balanced or low-memory")),
        }
    }
}

/// Assembly settings for both in-memory sources and directories.
#[derive(Debug, Clone, Copy, Default)]
pub struct BuildOptions {
    /// Standalone DEX 35 or 37 through 41. None preserves dex-version for folders and defaults to 35, raised as needed for modern invoke and method constants.
    pub version: Option<u32>,
    /// Also disassemble all output methods during verification. Defaults to false.
    pub strict: bool,
}

/// Assemble one complete Smali class per string, starting at DEX 035.
pub fn assemble(sources: &[impl AsRef<str> + Sync]) -> Result<Vec<u8>> {
    BuildOptions::default().assemble(sources)
}

/// Assemble a Smali directory into a new DEX file. Existing files are never replaced.
pub fn build(src: impl AsRef<Path>, dest: impl AsRef<Path>) -> Result<()> {
    BuildOptions::default().build(src, dest)
}

impl BuildOptions {
    /// Assemble and verify complete Smali classes in memory.
    pub fn assemble(&self, sources: &[impl AsRef<str> + Sync]) -> Result<Vec<u8>> {
        let classes = sources
            .par_iter()
            .enumerate()
            .map(|(i, s)| {
                SmaliClass::from_smali(s.as_ref())
                    .map_err(|e| Error::Smali(format!("source {i}: {e}")))
            })
            .collect::<Result<Vec<_>>>()?;
        self.encode(classes, self.version.unwrap_or(35), |_| Ok(()))
    }

    /// Build from a directory tree and write a new file after verification.
    pub fn build(&self, src: impl AsRef<Path>, dest: impl AsRef<Path>) -> Result<()> {
        self.build_with_progress(src, dest, |_| {})
    }

    /// Like [Self::build], with a synchronous callback after each phase.
    pub fn build_with_progress(
        &self,
        src: impl AsRef<Path>,
        dest: impl AsRef<Path>,
        report: impl FnMut(&'static str),
    ) -> Result<()> {
        self.build_with_mode_and_progress(src, dest, BuildMode::default(), report)
    }

    /// Build a directory with an explicit memory policy. The destination must be new.
    pub fn build_with_mode(
        &self,
        src: impl AsRef<Path>,
        dest: impl AsRef<Path>,
        mode: BuildMode,
    ) -> Result<()> {
        self.build_with_mode_and_progress(src, dest, mode, |_| {})
    }

    /// Like [Self::build_with_mode], reporting the same phases as [Self::build_with_progress].
    pub fn build_with_mode_and_progress(
        &self,
        src: impl AsRef<Path>,
        dest: impl AsRef<Path>,
        mode: BuildMode,
        mut report: impl FnMut(&'static str),
    ) -> Result<()> {
        let bytes = self.folder_bytes(src.as_ref(), mode, |stage| {
            report(stage);
            Ok(())
        })?;
        fs::File::create_new(dest)?.write_all(&bytes)?;
        report("Write DEX");
        Ok(())
    }

    pub(crate) fn folder_bytes(
        &self,
        src: &Path,
        mode: BuildMode,
        mut report: impl FnMut(&'static str) -> Result<()>,
    ) -> Result<Vec<u8>> {
        let paths = smali_paths(src)?;
        report("Index")?;
        let version = match self.version {
            Some(n) => n,
            None => match fs::read(src.join("dex-version")) {
                Ok(bytes) => version_of(&bytes)?,
                Err(e) if e.kind() == ErrorKind::NotFound => 35,
                Err(e) => return Err(e.into()),
            },
        };
        if paths.is_empty() {
            return Err(Error::InvalidInput("No Smali classes"));
        }
        if mode.compact(&paths)? {
            return self.compact_folder(&paths, version, mode.batch(), report);
        }
        let classes = paths
            .par_iter()
            .map(|path| SmaliClass::read_from_file(path).map_err(|e| Error::Smali(e.to_string())))
            .collect::<Result<Vec<_>>>()?;
        report("Read and parse")?;
        self.encode(classes, version, report)
    }

    /// Assemble and verify independent DEX shards. Never splits an inheritance
    /// family. For Android before API 21, use an explicit primary DEX instead.
    pub fn assemble_multidex(&self, sources: &[impl AsRef<str> + Sync]) -> Result<Vec<Vec<u8>>> {
        self.assemble_with_limit(sources, builder::DEX_REF_LIMIT)
    }

    /// As [Self::assemble_multidex], with a smaller reference budget per pool.
    pub fn assemble_with_limit(
        &self,
        sources: &[impl AsRef<str> + Sync],
        limit: usize,
    ) -> Result<Vec<Vec<u8>>> {
        let classes = sources
            .par_iter()
            .enumerate()
            .map(|(i, s)| {
                SmaliClass::from_smali(s.as_ref())
                    .map_err(|e| Error::Smali(format!("source {i}: {e}")))
            })
            .collect::<Result<Vec<_>>>()?;
        self.shards(classes, limit, 35)
    }

    pub(crate) fn shards(
        &self,
        classes: Vec<SmaliClass>,
        limit: usize,
        floor: u32,
    ) -> Result<Vec<Vec<u8>>> {
        if !(1..=builder::DEX_REF_LIMIT).contains(&limit) || classes.is_empty() {
            return Err(Error::InvalidInput(
                "Empty input or invalid DEX pool budget",
            ));
        }
        let mut seen = HashSet::new();
        for c in &classes {
            if !seen.insert(c.name.as_jni_type()) {
                return Err(Error::DuplicateClass(c.name.as_jni_type()));
            }
        }
        drop(seen);
        let groups = builder::partition(&classes, limit)?;
        let version = self
            .version
            .unwrap_or_else(|| floor.max(minimum_version(&classes)));
        if groups.len() == 1 {
            return Ok(vec![self.encode(classes, version, |_| Ok(()))?]);
        }
        let mut classes: Vec<_> = classes.into_iter().map(Some).collect();
        groups
            .into_iter()
            .map(|indices| {
                let group = indices
                    .into_iter()
                    .map(|i| {
                        classes[i]
                            .take()
                            .ok_or(Error::InvalidInput("Invalid DEX partition"))
                    })
                    .collect::<Result<_>>()?;
                self.encode(group, version, |_| Ok(()))
            })
            .collect()
    }

    fn encode(
        &self,
        classes: Vec<SmaliClass>,
        version: u32,
        report: impl FnMut(&'static str) -> Result<()>,
    ) -> Result<Vec<u8>> {
        if !matches!(version, 35 | 37..=41) {
            return Err(Error::UnsupportedVersion(version));
        }
        if classes.is_empty() {
            return Err(Error::InvalidInput("No Smali classes"));
        }
        let mut expected = HashSet::with_capacity(classes.len());
        for class in &classes {
            let descriptor = class.name.as_jni_type();
            if !expected.insert(descriptor) {
                return Err(Error::DuplicateClass(class.name.as_jni_type()));
            }
        }
        let version = if version < 39 {
            let minimum = minimum_version(&classes);
            if self.version.is_some() && version < minimum {
                return Err(Error::Dex(format!(
                    "Instructions require DEX {minimum:03} or newer"
                )));
            }
            version.max(minimum)
        } else {
            version
        };
        let bytes = builder::build_version(&classes, version)?;
        drop(classes);
        self.validate_output(bytes, version, expected, report)
    }

    fn compact_folder(
        &self,
        paths: &[PathBuf],
        version: u32,
        batch: usize,
        mut report: impl FnMut(&'static str) -> Result<()>,
    ) -> Result<Vec<u8>> {
        let (input, version) = self.read_compact(paths, version, batch)?;
        report("Read and parse")?;
        self.emit_compact(input, version, report)
    }
    fn emit_compact(
        &self,
        input: builder::CompactInput,
        version: u32,
        report: impl FnMut(&'static str) -> Result<()>,
    ) -> Result<Vec<u8>> {
        let expected = input.names().collect();
        self.validate_output(input.emit(version)?, version, expected, report)
    }
    #[cfg(any(feature = "apk", test))]
    pub(crate) fn compact_shards(
        &self,
        paths: &[PathBuf],
        floor: u32,
        limit: usize,
        batch: usize,
    ) -> Result<Vec<Vec<u8>>> {
        let (input, version) = self.read_compact(paths, self.version.unwrap_or(floor), batch)?;
        input
            .split(limit)?
            .into_iter()
            .map(|part| self.emit_compact(part, version, |_| Ok(())))
            .collect()
    }
    fn read_compact(
        &self,
        paths: &[PathBuf],
        version: u32,
        batch: usize,
    ) -> Result<(builder::CompactInput, u32)> {
        if paths.is_empty() {
            return Err(Error::InvalidInput("No Smali classes"));
        }
        if !matches!(version, 35 | 37..=41) {
            return Err(Error::UnsupportedVersion(version));
        }
        let mut input = builder::CompactInput::default();
        let mut expected = HashSet::with_capacity(paths.len());
        let mut required = 35;
        for chunk in paths.chunks(batch) {
            let batch = chunk
                .par_iter()
                .map(|path| {
                    let text = fs::read_to_string(path)?;
                    let class = SmaliClass::from_smali(&text)
                        .map_err(|e| Error::Smali(format!("{}: {e}", path.display())))?;
                    Ok((class, text))
                })
                .collect::<Result<Vec<_>>>()?;
            for (class, text) in batch {
                if !expected.insert(class.name.as_jni_type()) {
                    return Err(Error::DuplicateClass(class.name.as_jni_type()));
                }
                required = required.max(minimum_version(std::slice::from_ref(&class)));
                input.push(class, text);
            }
        }
        if self.version.is_some() && required > version {
            return Err(Error::Dex(format!(
                "Instructions require DEX {required:03} or newer"
            )));
        }
        Ok((input, version.max(required)))
    }

    fn validate_output(
        &self,
        bytes: Vec<u8>,
        version: u32,
        mut expected: HashSet<String>,
        mut report: impl FnMut(&'static str) -> Result<()>,
    ) -> Result<Vec<u8>> {
        verify_dex(&bytes)?;
        report("Assemble")?;
        let output = DexFile::from_vec(bytes)?;
        // Assembly may reorder superclasses before subclasses.
        if output.version() != version
            || output.classes().len() != expected.len()
            || !output.classes().iter().all(|name| expected.remove(name))
        {
            return Err(Error::Dex(
                "Version or class set changed during assembly".into(),
            ));
        }
        if self.strict {
            for batch in output.batches(128) {
                batch?;
            }
        }
        report("Verify")?;
        Ok(output.inner.data)
    }
}

/// Verify checksums and header bounds of one standalone DEX (not Android bytecode verification).
pub fn verify_dex(bytes: &[u8]) -> Result<()> {
    use sha1::{Digest, Sha1};
    if bytes.len() < 112
        || bytes[8..12] != adler2::adler32_slice(&bytes[12..]).to_le_bytes()
        || bytes[12..32] != Sha1::digest(&bytes[32..])[..]
    {
        return Err(Error::InvalidInput("Invalid DEX checksum or signature"));
    }
    crate::engine::dex::DexFile::checked_header(bytes)?;
    Ok(())
}

pub(crate) fn smali_paths(src: &Path) -> Result<Vec<PathBuf>> {
    if !src.symlink_metadata()?.is_dir() {
        return Err(Error::InvalidInput("Expected a Smali directory"));
    }
    let mut paths = Vec::new();
    let mut dirs = vec![(src.to_owned(), 0)];
    while let Some((dir, depth)) = dirs.pop() {
        if depth > 96 {
            return Err(Error::InvalidInput("Smali package nesting too deep"));
        }
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let ty = entry.file_type()?;
            if ty.is_dir() {
                dirs.push((entry.path(), depth + 1))
            } else if !ty.is_file() {
                return Err(Error::InvalidInput(
                    "Links and special files are unsupported in Smali folders",
                ));
            } else if entry.path().extension().is_some_and(|ext| ext == "smali") {
                paths.push(entry.path())
            }
        }
    }
    paths.sort();
    Ok(paths)
}

#[cfg(test)]
mod compact_tests {
    use super::*;
    #[test]
    fn policy_boundary_and_compact_partition() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("size");
        let f = fs::File::create_new(&file).unwrap();
        for (size, expected) in [
            (BuildMode::THRESHOLD - 1, false),
            (BuildMode::THRESHOLD, true),
        ] {
            f.set_len(size).unwrap();
            let paths = std::slice::from_ref(&file);
            assert_eq!(BuildMode::Balanced.compact(paths).unwrap(), expected);
            assert!(BuildMode::LowMemory.compact(paths).unwrap());
            assert!(!BuildMode::Fast.compact(paths).unwrap());
        }
        for i in 0..12 {
            fs::write(
                dir.path().join(format!("{i}.smali")),
                format!(".class public LTest{i};\n.super Ljava/lang/Object;\n"),
            )
            .unwrap();
        }
        let paths = smali_paths(dir.path()).unwrap();
        let parts = BuildOptions::default()
            .compact_shards(&paths, 35, 6, 2)
            .unwrap();
        assert!(parts.len() > 1);
        assert_eq!(
            parts
                .iter()
                .map(|d| DexFile::index(d).unwrap().len())
                .sum::<usize>(),
            12
        );
    }
    #[test]
    fn compact_and_regular_emit_identical_dex() {
        let dir = tempfile::tempdir().unwrap();
        for (name, parent) in [("A", "B"), ("B", "java/lang/Object")] {
            let source = format!(
                ".class public L{name};\n.super L{parent};\n.method static f()I\n.locals 1\nconst/4 v0, 1\nreturn v0\n.end method\n"
            );
            fs::write(dir.path().join(format!("{name}.smali")), source).unwrap();
        }
        let opts = BuildOptions {
            version: Some(39),
            strict: true,
        };
        let paths = smali_paths(dir.path()).unwrap();
        let compact = opts.compact_folder(&paths, 39, 16, |_| Ok(())).unwrap();
        assert_eq!(
            compact,
            opts.folder_bytes(dir.path(), BuildMode::Fast, |_| Ok(()))
                .unwrap()
        );
        assert!(
            opts.compact_folder(&paths, 39, 16, |_| Err(Error::InvalidInput("stop")))
                .is_err()
        );
    }
}
