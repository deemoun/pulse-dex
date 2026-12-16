// SPDX-License-Identifier: GPL-3.0-only
use crate::{Error, Result};
pub use native_apk::{android::attr, res::Value, xml::Element};
use native_apk::{
    manifest::Manifest,
    prelude::{Apk, VersionCode},
};
use std::path::Path;

fn invalid(e: impl std::fmt::Display) -> Error {
    Error::Manifest(e.to_string())
}

fn literal(value: &str) -> Result<()> {
    if value.trim().is_empty() || value.chars().any(char::is_control) {
        return Err(invalid(
            "Expected a nonempty string without control characters",
        ));
    }
    Ok(())
}

/// A typed AndroidManifest.xml document. Edits only affect this in-memory copy.
/// Use `ApkSigner::edit_manifest` (signing feature) to write and sign an APK.
pub struct AndroidManifest(Manifest);

impl AndroidManifest {
    /// Read the compiled manifest directly from an APK, without loading DEX.
    pub fn open(input: impl AsRef<Path>) -> Result<Self> {
        Ok(Self(
            Apk::open(input)
                .map_err(invalid)?
                .manifest()
                .map_err(invalid)?,
        ))
    }

    /// Decode a binary AndroidManifest.xml entry (AXML).
    pub fn from_axml(bytes: &[u8]) -> Result<Self> {
        Ok(Self(Manifest::decode(bytes).map_err(invalid)?))
    }

    /// Encode compiled XML and check that its typed tree survives decoding.
    pub fn to_axml(&self) -> Result<Vec<u8>> {
        self.0.validate().map_err(invalid)?;
        let bytes = self.0.document().encode(&()).map_err(invalid)?;
        if Self::from_axml(&bytes)?.0.document() != self.0.document() {
            return Err(invalid("Manifest changed during binary XML round trip"));
        }
        Ok(bytes)
    }

    /// Access the typed XML tree including child components and resource references.
    pub fn root(&self) -> &Element {
        self.0.root()
    }

    /// Edit the XML tree directly. Prefer typed setters for validated version fields.
    pub fn root_mut(&mut self) -> &mut Element {
        self.0.root_mut()
    }

    /// Render a human-readable XML view. Resource IDs may remain numeric.
    pub fn to_xml(&self) -> String {
        self.0.document().to_string()
    }

    /// Application package name.
    pub fn package(&self) -> Option<&str> {
        self.0.package()
    }

    /// The low versionCode field, independent of versionCodeMajor.
    pub fn version_code(&self) -> Option<u32> {
        self.0.version_code()
    }

    /// Literal versionName, or None for absent or resource-backed values.
    pub fn version_name(&self) -> Option<&str> {
        self.0.version_name()
    }

    /// Set android:versionCode (1 through 2,100,000,000).
    pub fn set_version_code(&mut self, code: u32) -> Result<()> {
        let code = VersionCode::try_new(code).map_err(invalid)?;
        self.0
            .root_mut()
            .set_attr(attr::VERSION_CODE, code.get() as i32);
        Ok(())
    }

    /// Set a literal android:versionName, replacing any resource reference.
    pub fn set_version_name(&mut self, name: &str) -> Result<()> {
        literal(name)?;
        self.0.root_mut().set_attr(attr::VERSION_NAME, name);
        Ok(())
    }

    /// Validate both version fields before changing either.
    pub fn set_version(&mut self, code: u32, name: &str) -> Result<()> {
        literal(name)?;
        self.0
            .set_version(VersionCode::try_new(code).map_err(invalid)?, name);
        Ok(())
    }

    /// Replace the application label with a literal. Activity labels are unchanged.
    pub fn set_label(&mut self, label: &str) -> Result<()> {
        literal(label)?;
        self.0
            .root_mut()
            .element_mut("application")
            .ok_or_else(|| invalid("Missing application element"))?
            .set_attr(attr::LABEL, label);
        Ok(())
    }
}
