// SPDX-License-Identifier: GPL-3.0-only
use crate::{
    BuildOptions, DexFile, Error, Result,
    apk::number,
    assembly::smali_paths,
    engine::{dex::builder::DEX_REF_LIMIT, types::SmaliClass},
    verify_dex,
};
use rayon::prelude::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

/// AAPT2 stable IDs keyed by type/name. IDs remain separate from DEX indices.
#[derive(Default, Debug)]
pub struct ResourceIds(BTreeMap<String, u32>);

fn valid(s: &str) -> bool {
    !s.is_empty()
        && !s
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || "=:/".contains(c))
}

impl ResourceIds {
    /// Parse the public declarations emitted by Apktool, rejecting collisions.
    pub fn parse(xml: &str) -> Result<Self> {
        let doc = roxmltree::Document::parse(xml).map_err(|e| Error::Resources(e.to_string()))?;
        let root = doc.root_element();
        if !root.has_tag_name("resources") {
            return Err(Error::InvalidInput("Expected resources root"));
        }
        let mut ids = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for n in root.children().filter(|n| n.is_element()) {
            let ty = n.attribute("type").unwrap_or_default();
            let name = n.attribute("name").unwrap_or_default();
            let id = n
                .attribute("id")
                .and_then(|s| s.strip_prefix("0x"))
                .and_then(|s| u32::from_str_radix(s, 16).ok())
                .ok_or(Error::InvalidInput("Invalid public resource ID"))?;
            if !n.has_tag_name("public")
                || !valid(ty)
                || !valid(name)
                || id >> 24 == 0
                || (id >> 16) & 255 == 0
                || !seen.insert(id)
                || ids.insert(format!("{ty}/{name}"), id).is_some()
            {
                return Err(Error::InvalidInput("Invalid or duplicate public resource"));
            }
        }
        Ok(Self(ids))
    }
    /// Immutable mapping from type/name to Android resource ID.
    pub fn entries(&self) -> &BTreeMap<String, u32> {
        &self.0
    }
    /// File contents for Android SDK aapt2 link --stable-ids.
    pub fn stable_ids(&self, package: &str) -> Result<String> {
        if !valid(package) {
            return Err(Error::InvalidInput("Invalid resource package"));
        }
        Ok(self
            .0
            .iter()
            .map(|(key, id)| format!("{package}:{key} = 0x{id:08x}\n"))
            .collect())
    }
}

/// An Apktool DEX workspace. Does not execute Java or compile XML.
pub struct ApktoolFolder {
    parts: BTreeMap<u32, PathBuf>,
    ids: ResourceIds,
    dex_floor: u32,
}

// Apktool 2 and 3 emit a numeric sdkInfo.minSdkVersion, optionally quoted.
// The caller of a static interface method may live in another DEX. Apply
// the Android 7 interface dispatch floor to every shard, including callers.
fn dex_floor(metadata: &str) -> u32 {
    let mut sdk = false;
    for line in metadata.lines() {
        let line = line.split('#').next().unwrap_or_default().trim_end();
        if line.is_empty() {
            continue;
        }
        if !line.starts_with(char::is_whitespace) {
            sdk = line == "sdkInfo:";
        } else if sdk && let Some(value) = line.trim_start().strip_prefix("minSdkVersion:") {
            let sdk = value
                .trim()
                .trim_matches(['\'', '"'])
                .parse::<u32>()
                .unwrap_or_default();
            if sdk >= 24 {
                return 37;
            }
        }
    }
    35
}
impl ApktoolFolder {
    /// Open a folder containing apktool.yml, Smali and/or original classes*.dex.
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let root = root.as_ref();
        if !root.symlink_metadata()?.is_dir()
            || !root.join("apktool.yml").symlink_metadata()?.is_file()
        {
            return Err(Error::InvalidInput("Expected an Apktool folder"));
        }
        let mut parts = BTreeMap::new();
        for item in fs::read_dir(root)? {
            let item = item?;
            let name = item.file_name();
            let Some(name) = name.to_str() else { continue };
            let kind = item.file_type()?;
            let id = if name == "smali" || name.starts_with("smali_classes") {
                if !kind.is_dir() {
                    return Err(Error::InvalidInput("Expected Smali directory"));
                }
                if name == "smali" {
                    1
                } else {
                    number(format!("{}.dex", &name[6..]).as_bytes())
                        .ok_or(Error::InvalidInput("Bad Smali suffix"))?
                }
            } else if let Some(id) = number(name.as_bytes()) {
                if !kind.is_file() {
                    return Err(Error::InvalidInput("Expected DEX file"));
                }
                id
            } else {
                continue;
            };
            if parts.insert(id, item.path()).is_some() {
                return Err(Error::InvalidInput("Duplicate DEX input"));
            }
        }
        if parts.is_empty() || parts.keys().copied().ne(1..=parts.len() as u32) {
            return Err(Error::InvalidInput("Missing DEX input"));
        }
        let mut public = root.to_owned();
        for component in ["res", "values", "public.xml"] {
            public.push(component);
            if public.is_symlink() {
                return Err(Error::InvalidInput("Linked resource path"));
            }
        }
        let ids = if public.try_exists()? {
            ResourceIds::parse(&fs::read_to_string(public)?)?
        } else {
            ResourceIds::default()
        };
        let dex_floor = dex_floor(&fs::read_to_string(root.join("apktool.yml"))?);
        Ok(Self {
            parts,
            ids,
            dex_floor,
        })
    }
    /// Original declarations for the caller's resource linker.
    pub fn resource_ids(&self) -> &ResourceIds {
        &self.ids
    }
    /// Process one source directory at a time. Additional DEX shards follow
    /// existing numbers. Callback errors stop processing; stage outputs first.
    pub fn build(
        &self,
        options: BuildOptions,
        emit: impl FnMut(&str, &[u8]) -> Result<()>,
    ) -> Result<()> {
        self.build_with_mode(options, crate::BuildMode::default(), emit)
    }
    /// Select the memory policy for each Smali tree. Raw DEX inputs pass through unchanged.
    pub fn build_with_mode(
        &self,
        options: BuildOptions,
        mode: crate::BuildMode,
        mut emit: impl FnMut(&str, &[u8]) -> Result<()>,
    ) -> Result<()> {
        let mut extra = self.parts.len() as u32;
        let mut names = BTreeSet::new();
        for (&id, path) in &self.parts {
            let shards = if path.is_dir() {
                let paths = smali_paths(path)?;
                if mode.compact(&paths)? {
                    options.compact_shards(&paths, self.dex_floor, DEX_REF_LIMIT, mode.batch())?
                } else {
                    let classes = paths
                        .par_iter()
                        .map(|p| {
                            SmaliClass::read_from_file(p)
                                .map_err(|e| Error::Smali(format!("{}: {e}", p.display())))
                        })
                        .collect::<Result<Vec<_>>>()?;
                    options.shards(classes, DEX_REF_LIMIT, self.dex_floor)?
                }
            } else {
                vec![fs::read(path)?]
            };
            for (i, data) in shards.into_iter().enumerate() {
                let n = if i == 0 {
                    id
                } else {
                    extra += 1;
                    extra
                };
                let file = if n == 1 {
                    "classes.dex".into()
                } else {
                    format!("classes{n}.dex")
                };
                verify_dex(&data)?;
                for class in DexFile::index(&data)? {
                    if !names.insert(class.clone()) {
                        return Err(Error::DuplicateClass(class));
                    }
                }
                emit(&file, &data)?;
            }
        }
        Ok(())
    }
}
