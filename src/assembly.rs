// SPDX-License-Identifier: GPL-3.0-only
use crate::engine::{dex::builder::build_dex_file_bytes, types::SmaliClass};
use crate::{DexFile, Error, Result, version_of};
use rayon::prelude::*;
use std::{
    collections::HashSet,
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

/// Assembly settings for both in-memory sources and directories.
#[derive(Debug, Clone, Copy, Default)]
pub struct BuildOptions {
    /// DEX 35, 37, 38 or 39. None preserves dex-version for folders and defaults to 35.
    pub version: Option<u32>,
    /// Also disassemble all output methods during verification. Defaults to false.
    pub strict: bool,
}

/// Assemble one complete Smali class per string into DEX 035.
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
        mut report: impl FnMut(&'static str),
    ) -> Result<()> {
        let bytes = self.folder_bytes(src.as_ref(), |stage| {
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
        let classes = paths
            .par_iter()
            .map(|path| SmaliClass::read_from_file(path).map_err(|e| Error::Smali(e.to_string())))
            .collect::<Result<Vec<_>>>()?;
        report("Read and parse")?;
        self.encode(classes, version, report)
    }

    fn encode(
        &self,
        classes: Vec<SmaliClass>,
        version: u32,
        mut report: impl FnMut(&'static str) -> Result<()>,
    ) -> Result<Vec<u8>> {
        if !matches!(version, 35 | 37 | 38 | 39) {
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
        let mut bytes = build_dex_file_bytes(&classes)?;
        drop(classes);
        // The version is outside the signature and checksum coverage.
        bytes
            .get_mut(..8)
            .ok_or(Error::InvalidInput("Truncated DEX header"))?
            .copy_from_slice(format!("dex\n{version:03}\0").as_bytes());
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
            output.inner.to_smali()?;
        }
        report("Verify")?;
        Ok(output.inner.data)
    }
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
