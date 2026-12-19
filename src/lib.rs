// SPDX-License-Identifier: GPL-3.0-only
//! Read APKs with `ApkFile` and browse or rebuild individual [DexFile]s. Use trusted DEX and Smali inputs.
//! Use `ApkSigner` to repack and sign APKs, then `verify_apk` to check a signature.
//! Class positions follow DEX class_def order and start at zero.
//!
//!     use pulse_dex::{assemble, DexFile};
//!
//!     let bytes = assemble(&[".class public LExample;\n.super Ljava/lang/Object;\n"])?;
//!     let dex = DexFile::from_bytes(&bytes)?;
//!     assert_eq!(dex.classes(), ["LExample;"]);
//!     assert_eq!(dex.smali_at(0)?, dex.smali("LExample;")?);
//!     # Ok::<(), pulse_dex::Error>(())
//!
//! # Directory builds
//!
//! [build] uses [BuildMode::Balanced]. Select [BuildMode::Fast] to keep
//! parsed bodies in memory or [BuildMode::LowMemory] to parse in two passes.
//! The threshold applies to each Smali directory separately. These modes do
//! not impose a hard memory limit or change in-memory [assemble] calls.
//!
//! ```no_run
//! use pulse_dex::{BuildMode, BuildOptions};
//! BuildOptions::default().build_with_mode("decoded/smali", "classes.dex", BuildMode::LowMemory)?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! Parallel operations use the current Rayon pool. The library does not configure
//! a global pool. For a bounded worker count use a local Rayon pool's install method.
#![deny(missing_docs)]

/// Version of the linked PulseDEX package, suitable for application About dialogs.
///
///     println!("Powered by PulseDEX {}", pulse_dex::VERSION);
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Low-level DEX and Smali types, parser and assembler.
#[allow(missing_docs)]
pub mod engine;

/// Typed editing of compiled Android manifests.
#[cfg(feature = "manifest")]
pub mod manifest;
#[cfg(feature = "manifest")]
pub use manifest::AndroidManifest;
#[cfg(feature = "signing")]
mod signing;
#[cfg(feature = "signing")]
pub use signing::{ApkSigner, verify_apk};
#[cfg(feature = "resources")]
pub mod resources;
#[cfg(feature = "resources")]
pub use resources::{AndroidResources, ResourceString};
#[cfg(feature = "apk")]
mod apk;
#[cfg(feature = "apk")]
mod folder;
#[cfg(feature = "apk")]
pub use apk::{ApkBrowser, ApkDex, ApkFile, ClassLocation};
#[cfg(feature = "apk")]
pub use folder::{ApktoolFolder, ResourceIds};
mod analysis;
mod buffer;
mod diagnostics;
pub use buffer::SmaliBuffer;
mod navigation;
pub use diagnostics::{Diagnostic, diagnose};
#[cfg(feature = "signing")]
mod incremental;
#[cfg(feature = "signing")]
pub use incremental::EditSession;
pub use navigation::{Location, Navigation, symbol_at};
mod java;
mod job;
pub use analysis::{Change, ClassChange, Hit, Scope};
pub use java::{JavaMethodReport, JavaStyle, JavaView, java_view, java_view_with_style};
pub use job::{CancellationToken, Job, Phase, Progress};
mod assembly;
pub use assembly::verify_dex;
mod error;
use crate::engine::dex::DexFile as RawDex;
pub use assembly::{BuildMode, BuildOptions, assemble, build};
pub use error::Error;
use rayon::prelude::*;
use std::{fs, io::Write, path::Path};

/// Result type returned by PulseDEX operations.
pub type Result<T> = std::result::Result<T, Error>;

fn version_of(magic: &[u8]) -> Result<u32> {
    if magic.len() != 8
        || !magic.starts_with(b"dex\n")
        || magic[7] != 0
        || !magic[4..7].iter().all(u8::is_ascii_digit)
    {
        return Err(Error::InvalidInput("Invalid DEX magic or version"));
    }
    Ok(magic[4..7]
        .iter()
        .fold(0, |n, digit| n * 10 + u32::from(digit - b'0')))
}

/// A parsed DEX with an ordered descriptor index. Methods are disassembled on demand.
pub struct DexFile {
    inner: RawDex,
    version: u32,
    classes: Vec<String>,
    java_parents: std::sync::OnceLock<std::collections::HashMap<String, Option<usize>>>,
}

impl DexFile {
    /// Read a standalone DEX file from disk.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::from_vec(fs::read(path)?)
    }

    /// Parse a DEX into an owned representation. The input can be dropped afterwards.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        Self::from_vec(bytes.to_vec())
    }

    /// Parse an owned DEX, reusing the caller's allocation for the original bytes.
    pub fn from_vec(bytes: Vec<u8>) -> Result<Self> {
        let version = Self::file_version(&bytes)?;
        let inner = RawDex::from_vec(bytes)?;
        let mut classes = Vec::with_capacity(inner.class_defs.len());
        for def in &inner.class_defs {
            let index = *inner
                .types
                .get(def.class_idx)
                .ok_or(Error::InvalidInput("Missing class type"))?;
            let desc = inner
                .strings
                .get(index)
                .ok_or(Error::InvalidInput("Missing class name"))?
                .to_string()?;
            Self::check_descriptor(&desc)?;
            classes.push(desc);
        }
        Ok(Self {
            inner,
            version,
            classes,
            java_parents: Default::default(),
        })
    }

    fn file_version(bytes: &[u8]) -> Result<u32> {
        version_of(
            bytes
                .get(..8)
                .ok_or(Error::InvalidInput("Truncated DEX header"))?,
        )
    }

    fn check_descriptor(desc: &str) -> Result<()> {
        if desc.is_empty() || desc.chars().any(char::is_control) {
            return Err(Error::InvalidInput("Invalid class descriptor"));
        }
        Ok(())
    }

    /// Read the ordered descriptor list directly from DEX tables.
    /// Method bodies and unrelated sections are not verified.
    pub fn index(bytes: &[u8]) -> Result<Vec<String>> {
        Self::file_version(bytes)?;
        let names = RawDex::class_descriptors(bytes)?;
        for name in &names {
            Self::check_descriptor(name)?;
        }
        Ok(names)
    }

    /// Numeric header version, for example 35 for DEX 035.
    pub fn version(&self) -> u32 {
        self.version
    }

    /// Original DEX bytes, without any reassembly.
    pub fn as_bytes(&self) -> &[u8] {
        self.inner.to_bytes()
    }

    /// JNI descriptors in class definition order, for example Lcom/example/Main;.
    pub fn classes(&self) -> &[String] {
        &self.classes
    }

    /// Disassemble just one class by its zero-based position in the class table.
    pub fn smali_at(&self, index: usize) -> Result<String> {
        if index >= self.classes.len() {
            return Err(Error::ClassIndex(index));
        }
        Ok(self.inner.smali_at(index)?.to_smali())
    }

    /// Look up a descriptor by exact, case-sensitive match and disassemble that class.
    pub fn smali(&self, descriptor: &str) -> Result<String> {
        let i = self
            .classes
            .iter()
            .position(|s| s == descriptor)
            .ok_or_else(|| Error::ClassNotFound(descriptor.into()))?;
        self.smali_at(i)
    }

    /// Render all classes in the same order as [Self::classes].
    pub fn disassemble(&self) -> Result<Vec<String>> {
        Ok(self
            .inner
            .to_smali()?
            .into_par_iter()
            .map(|c| c.to_smali())
            .collect())
    }

    fn batches(
        &self,
        size: usize,
    ) -> impl Iterator<Item = Result<Vec<crate::engine::types::SmaliClass>>> + '_ {
        let batches = self
            .inner
            .smali_batches(std::num::NonZeroUsize::new(size).unwrap());
        batches.map(|result| result.map_err(Error::from))
    }

    /// Consume the DEX and write indexed Smali files plus dex-version to a new directory.
    /// On failure the new directory may contain partial output.
    pub fn disassemble_to(self, dest: impl AsRef<Path>) -> Result<()> {
        self.write_folder(dest.as_ref(), |_| {}, |_| Ok(()))
    }

    fn write_folder(
        self,
        dest: &Path,
        mut report: impl FnMut(&'static str),
        mut progress: impl FnMut(usize) -> Result<()>,
    ) -> Result<()> {
        // Bound the number of decoded class trees held at once. The DEX stays
        // available throughout for references between classes in separate batches.
        let batches = self.batches(256);
        progress(0)?;
        fs::create_dir(dest)?;
        fs::File::create_new(dest.join("dex-version"))?.write_all(&self.inner.header.magic)?;
        let mut base = 0;
        for batch in batches {
            let classes = batch?;
            report("Disassemble");
            let count = classes.len();
            classes.into_par_iter().enumerate().try_for_each(
                |(local, class)| -> std::io::Result<()> {
                    let index = base + local;
                    let label: String = class
                        .name
                        .as_java_type()
                        .chars()
                        .take(90)
                        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                        .collect();
                    fs::File::create_new(dest.join(format!("{index:06}_{label}.smali")))?
                        .write_all(class.to_smali().as_bytes())
                },
            )?;
            base += count;
            report("Render and write");
            progress(base)?;
        }
        Ok(())
    }
}

/// Decode a DEX file to a new directory using the CLI's numbered file layout.
pub fn decode(src: impl AsRef<Path>, dest: impl AsRef<Path>) -> Result<()> {
    DexFile::open(src)?.disassemble_to(dest)
}

/// Like [decode], with a synchronous callback after each processing phase.
/// Disassembly and writing alternate once per batch.
pub fn decode_with_progress(
    src: impl AsRef<Path>,
    dest: impl AsRef<Path>,
    mut report: impl FnMut(&'static str),
) -> Result<()> {
    let dex = DexFile::open(src)?;
    report("Read DEX");
    dex.write_folder(dest.as_ref(), report, |_| Ok(()))
}

#[cfg(any(feature = "signing", feature = "cache"))]
pub(crate) fn hash_file(path: &Path) -> Result<[u8; 32]> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    if !path.symlink_metadata()?.is_file() {
        return Err(Error::InvalidInput("Expected a regular file"));
    }
    let mut digest = Sha256::new();
    let mut file = fs::File::open(path)?;
    let mut buf = [0; 16384];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        digest.update(&buf[..n]);
    }
    Ok(digest.finalize().into())
}
