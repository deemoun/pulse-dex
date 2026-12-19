// SPDX-License-Identifier: GPL-3.0-only
use crate::hash_file;
use crate::{ApkSigner, BuildOptions, Error, Job, Result, apk::number, assembly::smali_paths};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

type Hash = [u8; 32];

fn snapshot(root: &Path) -> Result<BTreeMap<String, (PathBuf, Hash)>> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let dex = if name == "smali" {
            "classes.dex".into()
        } else if let Some(suffix) = name.strip_prefix("smali_classes") {
            let key = format!("classes{suffix}.dex");
            if suffix.is_empty() || number(key.as_bytes()).is_none() {
                return Err(Error::Apk(format!("Invalid directory {name}")));
            }
            key
        } else {
            continue;
        };
        let folder = entry.path();
        let mut hash = Sha256::new();
        let paths = smali_paths(&folder)?;
        hash.update(hash_file(&folder.join("dex-version"))?);
        for path in paths {
            let relative = path
                .strip_prefix(&folder)
                .unwrap()
                .as_os_str()
                .as_encoded_bytes();
            hash.update((relative.len() as u64).to_le_bytes());
            hash.update(relative);
            hash.update(hash_file(&path)?);
        }
        files.insert(dex, (folder, hash.finalize().into()));
    }
    Ok(files)
}

/// Baseline for incremental signed builds from an APK. Exclusively edit the
/// decoded files between calls. Keep the input and directory in place.
/// Each build compares against the original decode, so reverting an edit
/// restores the original DEX even after previous builds.
pub struct EditSession {
    input: PathBuf,
    original: Hash,
    root: PathBuf,
    baseline: BTreeMap<String, (PathBuf, Hash)>,
}
impl Job<'_> {
    /// Decode an APK into a new directory and remember hashes in memory.
    /// No metadata is added to the decoded tree.
    pub fn edit_session(
        &mut self,
        input: impl AsRef<Path>,
        root: impl AsRef<Path>,
    ) -> Result<EditSession> {
        self.check()?;
        let input = input.as_ref();
        if !input
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("apk"))
        {
            return Err(Error::InvalidInput("Expected .apk input"));
        }
        let original = hash_file(input)?;
        self.decode(input, &root)?;
        let root = root.as_ref().canonicalize()?;
        let baseline = snapshot(&root)?;
        self.check()?;
        Ok(EditSession {
            input: input.canonicalize()?,
            original,
            root,
            baseline,
        })
    }
}

impl EditSession {
    /// List changed DEX filenames. Changes include file additions and deletions.
    pub fn changed(&self) -> Result<Vec<String>> {
        if hash_file(&self.input)? != self.original {
            return Err(Error::InvalidInput("Original APK changed"));
        }
        let current = snapshot(&self.root)?;
        if current.keys().ne(self.baseline.keys()) {
            return Err(Error::InvalidInput("DEX directories changed"));
        }
        Ok(current
            .into_iter()
            .filter_map(|(name, (_, hash))| (self.baseline[&name].1 != hash).then_some(name))
            .collect())
    }
    /// Assemble changed folders, preserve untouched DEX bytes, sign and verify
    /// a fresh output APK. Returns the names of the reassembled entries.
    pub fn rebuild(&self, signer: &ApkSigner, output: impl AsRef<Path>) -> Result<Vec<String>> {
        self.rebuild_with_mode(signer, output, crate::BuildMode::default())
    }

    /// Like [Self::rebuild], selecting the assembly strategy per Smali directory.
    pub fn rebuild_with_mode(
        &self,
        signer: &ApkSigner,
        output: impl AsRef<Path>,
        mode: crate::BuildMode,
    ) -> Result<Vec<String>> {
        let changed = self.changed()?;
        if changed.is_empty() {
            signer.sign(&self.input, output)?;
            return Ok(changed);
        }
        let options = BuildOptions {
            strict: true,
            ..Default::default()
        };
        let mut bytes = Vec::new();
        for name in &changed {
            bytes.push(options.folder_bytes(&self.baseline[name].0, mode, |_| Ok(()))?);
        }
        let replacements = changed
            .iter()
            .zip(&bytes)
            .map(|(k, v)| (k.as_str(), v.as_slice()))
            .collect();
        signer.rewrite(&self.input, output.as_ref(), replacements)?;
        Ok(changed)
    }
}
