// SPDX-License-Identifier: GPL-3.0-only
//! Compiled Android resources and exact configuration string edits.
mod binary;
use crate::{Error, Result};
use native_apk::prelude::Apk;
pub use native_apk::res::{Config, EntryValue, ResourceId, ResourceTable, Value};
use std::path::Path;

fn invalid(e: impl std::fmt::Display) -> Error {
    Error::Resources(e.to_string())
}
fn qualifier(c: &Config) -> String {
    if c.is_default() {
        "default".into()
    } else {
        c.to_string()
    }
}

/// One literal string value, identified by resource ID and full configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceString {
    /// Packed Android resource ID.
    pub id: u32,
    /// Resource key without the string/ prefix.
    pub name: String,
    /// Android qualifiers such as default, ru, fr-rCA or en-night.
    pub config: String,
    /// Original Unicode text without style markup.
    pub text: String,
}

/// An owned resources.arsc table. Each edit targets one existing plain string.
/// Resource references, bags, styles and other resource types can be inspected
/// through [Self::table]. They are preserved during plain string edits.
pub struct AndroidResources(Vec<u8>);

impl AndroidResources {
    /// Load resources.arsc from an APK without disassembling any classes.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let data = Apk::open(path)
            .map_err(invalid)?
            .read_limited("resources.arsc", 256 * 1024 * 1024)
            .map_err(invalid)?;
        Self::from_arsc(data)
    }

    /// Validate and load a standalone compiled resource table.
    pub fn from_arsc(data: impl Into<Vec<u8>>) -> Result<Self> {
        let result = Self(data.into());
        result.table()?;
        Ok(result)
    }

    /// The current compiled resource table, including edits.
    pub fn as_arsc(&self) -> &[u8] {
        &self.0
    }

    /// Parse a borrowed view of every package, resource and configuration.
    pub fn table(&self) -> Result<ResourceTable<'_>> {
        ResourceTable::parse(&self.0).map_err(invalid)
    }

    /// List literal strings in all configurations, optionally filtered by key.
    pub fn strings(&self, name: Option<&str>) -> Result<Vec<ResourceString>> {
        let table = self.table()?;
        let mut rows = vec![];
        for r in table.resources().filter(|r| r.type_name() == "string") {
            let key = r.name();
            if name.is_some_and(|s| s != key) {
                continue;
            }
            for (config, value) in r.values() {
                if let EntryValue::Simple(Value::String(text)) = value {
                    rows.push(ResourceString {
                        id: r.id().0,
                        name: key.to_string(),
                        config: qualifier(config),
                        text,
                    });
                }
            }
        }
        Ok(rows)
    }

    /// Replace an existing literal by unique key and exact qualifier, without locale fallback.
    pub fn set_string(&mut self, name: &str, config: &str, text: &str) -> Result<()> {
        self.replace(None, name, config, text)
    }

    /// Select a string by packed resource ID when names are ambiguous.
    pub fn set_string_by_id(&mut self, id: u32, config: &str, text: &str) -> Result<()> {
        self.replace(Some(id), "", config, text)
    }

    fn replace(&mut self, by_id: Option<u32>, name: &str, config: &str, text: &str) -> Result<()> {
        let table = self.table()?;
        let mut matches = table.resources().filter(|r| {
            r.type_name() == "string" && by_id.map_or_else(|| r.name() == name, |id| r.id().0 == id)
        });
        let resource = matches
            .next()
            .ok_or_else(|| invalid("String resource not found"))?;
        if matches.next().is_some() {
            return Err(invalid("Ambiguous string key, use its resource ID"));
        }
        let id = resource.id();
        let spec = table
            .packages()
            .iter()
            .find(|p| p.id() == id.package())
            .and_then(|p| p.types().iter().find(|t| t.id() == id.type_id()))
            .ok_or_else(|| invalid("Missing string type"))?;
        // Configurations occur in type-chunk order, including variants where this key is absent.
        let mut configs = spec
            .configs()
            .enumerate()
            .filter(|(_, c)| qualifier(c) == config);
        let (ordinal, selected) = configs
            .next()
            .ok_or_else(|| invalid(format!("Unknown configuration: {config}")))?;
        if configs.next().is_some() {
            return Err(invalid("Ambiguous resource configuration"));
        }
        let Some(EntryValue::Simple(Value::String(old))) = resource.value(selected) else {
            return Err(invalid(format!("No literal string for {config}")));
        };
        if old == text {
            return Ok(());
        }
        let updated = binary::replace(&self.0, id, ordinal, text)?;
        let checked = ResourceTable::parse(&updated).map_err(invalid)?;
        if checked.get(id).and_then(|r| r.value(selected))
            != Some(EntryValue::Simple(Value::String(text.into())))
        {
            return Err(invalid("String failed read-back verification"));
        }
        drop(matches);
        drop(configs);
        self.0 = updated;
        Ok(())
    }
}
