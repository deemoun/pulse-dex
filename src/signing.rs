// SPDX-License-Identifier: GPL-3.0-only
use crate::{AndroidManifest, BuildOptions, DexFile, Error, Result, apk::number};
use native_apk::sign::{Keystore, Signer, SigningIdentity, verify};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{BufReader, BufWriter, Write},
    path::Path,
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

fn signing(e: impl std::fmt::Display) -> Error {
    Error::Signing(e.to_string())
}

/// Verify the APK signature and return the first signer's SHA-256 certificate
/// fingerprint. Compare against a trusted fingerprint to authenticate the signer.
pub fn verify_apk(path: impl AsRef<Path>) -> Result<[u8; 32]> {
    Ok(verify(path)
        .map_err(signing)?
        .certificate()
        .sha256_fingerprint())
}

/// A reusable signing identity. Signing schemes follow the APK manifest's SDK levels.
/// All operations require a fresh destination and leave the source unchanged.
pub struct ApkSigner(Signer);

impl ApkSigner {
    /// Create a fresh in-memory P-256 identity for local testing (minimum API 18).
    /// Keep the same instance to sign compatible updates within a session.
    pub fn ephemeral() -> Result<Self> {
        let key = rcgen::KeyPair::generate().map_err(signing)?;
        let mut params = rcgen::CertificateParams::default();
        params.distinguished_name = rcgen::DistinguishedName::new();
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "PulseDEX Debug");
        let cert = params.self_signed(&key).map_err(signing)?;
        let identity =
            SigningIdentity::from_der(&key.serialize_der(), cert.der()).map_err(signing)?;
        Ok(Self(Signer::new(identity)))
    }

    /// Load an unencrypted private key and certificate chain from one PEM file.
    pub fn from_pem(path: impl AsRef<Path>) -> Result<Self> {
        Ok(Self(Signer::new(
            SigningIdentity::from_pem_file(path).map_err(signing)?,
        )))
    }

    /// Load a JKS or PKCS#12 identity. None uses the store password for the key.
    pub fn from_keystore(
        path: impl AsRef<Path>,
        password: &str,
        alias: &str,
        key_password: Option<&str>,
    ) -> Result<Self> {
        let store = Keystore::open(path, password).map_err(signing)?;
        Ok(Self(Signer::new(
            store.identity(alias, key_password).map_err(signing)?,
        )))
    }

    /// SHA-256 fingerprint of this identity's signing certificate.
    pub fn fingerprint(&self) -> [u8; 32] {
        self.0.identities()[0].certificate().sha256_fingerprint()
    }

    /// Align and sign a new copy without changing DEX contents.
    pub fn sign(&self, input: impl AsRef<Path>, output: impl AsRef<Path>) -> Result<()> {
        self.publish(input.as_ref(), output.as_ref())
    }

    #[cfg(feature = "resources")]
    /// Edit resources.arsc, then align, sign and verify a new APK.
    pub fn edit_resources(
        &self,
        input: impl AsRef<Path>,
        output: impl AsRef<Path>,
        edit: impl FnOnce(&mut crate::AndroidResources) -> Result<()>,
    ) -> Result<()> {
        let input = input.as_ref();
        let mut resources = crate::AndroidResources::open(input)?;
        edit(&mut resources)?;
        self.rewrite(
            input,
            output.as_ref(),
            BTreeMap::from([("resources.arsc", resources.as_arsc())]),
        )
    }

    /// Edit the compiled manifest, preserve the existing DEX and resources,
    /// then align, sign and verify a new APK. Returning an error cancels the edit.
    pub fn edit_manifest(
        &self,
        input: impl AsRef<Path>,
        output: impl AsRef<Path>,
        edit: impl FnOnce(&mut AndroidManifest) -> Result<()>,
    ) -> Result<()> {
        let input = input.as_ref();
        let mut manifest = AndroidManifest::open(input)?;
        edit(&mut manifest)?;
        let bytes = manifest.to_axml()?;
        self.rewrite(
            input,
            output.as_ref(),
            BTreeMap::from([("AndroidManifest.xml", bytes.as_slice())]),
        )
    }

    /// Replace named DEX entries, align, sign and verify. Other DEX entries are copied.
    /// Use the original entry name and a complete DEX byte slice.
    pub fn repack(
        &self,
        input: impl AsRef<Path>,
        output: impl AsRef<Path>,
        replacements: &[(&str, &[u8])],
    ) -> Result<()> {
        let mut map = BTreeMap::new();
        for &(name, bytes) in replacements {
            if number(name.as_bytes()).is_none() || map.insert(name, bytes).is_some() {
                return Err(Error::Apk(format!(
                    "Invalid or duplicate DEX replacement: {name}"
                )));
            }
            DexFile::from_bytes(bytes)?;
        }
        self.rewrite(input.as_ref(), output.as_ref(), map)
    }

    /// Assemble smali and smali_classesN directories from an APK decode.
    /// Omitted directories keep their original DEX. At least one must be present.
    pub fn rebuild(
        &self,
        input: impl AsRef<Path>,
        decoded: impl AsRef<Path>,
        output: impl AsRef<Path>,
    ) -> Result<()> {
        self.rebuild_with_mode(input, decoded, output, crate::BuildMode::default())
    }

    /// Like [Self::rebuild], selecting the assembly strategy per Smali directory.
    pub fn rebuild_with_mode(
        &self,
        input: impl AsRef<Path>,
        decoded: impl AsRef<Path>,
        output: impl AsRef<Path>,
        mode: crate::BuildMode,
    ) -> Result<()> {
        let mut files = BTreeMap::new();
        let options = BuildOptions {
            strict: true,
            ..Default::default()
        };
        for entry in fs::read_dir(decoded)? {
            let entry = entry?;
            let folder = entry.file_name();
            let Some(folder) = folder.to_str() else {
                continue;
            };
            let name = if folder == "smali" {
                "classes.dex".to_string()
            } else if let Some(suffix) = folder.strip_prefix("smali_classes") {
                let name = format!("classes{suffix}.dex");
                if suffix.is_empty() || number(name.as_bytes()).is_none() {
                    return Err(Error::Apk(format!("Invalid DEX directory: {folder}")));
                }
                name
            } else {
                continue;
            };
            files.insert(name, options.folder_bytes(&entry.path(), mode, |_| Ok(()))?);
        }
        let map = files
            .iter()
            .map(|(name, data)| (name.as_str(), data.as_slice()))
            .collect();
        self.rewrite(input.as_ref(), output.as_ref(), map)
    }

    pub(crate) fn rewrite(
        &self,
        input: &Path,
        output: &Path,
        mut replacements: BTreeMap<&str, &[u8]>,
    ) -> Result<()> {
        if replacements.is_empty() {
            return Err(Error::InvalidInput("No replacement DEX files"));
        }
        let mut archive = ZipArchive::new(BufReader::new(File::open(input)?))?;
        let dex_edit = replacements
            .keys()
            .any(|name| number(name.as_bytes()).is_some());
        if archive.has_duplicate_names()
            || (dex_edit && archive.index_for_name_raw(b"classes.dex").is_none())
        {
            return Err(Error::Apk(
                "Expected unique entries and a root classes.dex for DEX edits".into(),
            ));
        }
        for name in replacements.keys() {
            if archive.index_for_name_raw(name.as_bytes()).is_none() {
                return Err(Error::Apk(format!("Missing APK entry: {name}")));
            }
        }
        let mut temp = tempfile::NamedTempFile::new()?;
        let mut writer = ZipWriter::new(BufWriter::new(temp.as_file_mut()));
        writer.set_raw_comment(archive.comment().into())?;
        for i in 0..archive.len() {
            let entry = archive.by_index_raw(i)?;
            let name = std::str::from_utf8(entry.name_raw())
                .map_err(|_| Error::Apk("Invalid UTF-8 entry name".into()))?;
            if let Some(bytes) = replacements.remove(name) {
                writer.start_file(
                    name,
                    SimpleFileOptions::default().compression_method(entry.compression()),
                )?;
                writer.write_all(bytes)?;
            } else {
                writer.raw_copy_file(entry)?;
            }
        }
        writer.finish()?.flush()?;
        // The signer strips previous JAR signatures and realigns stored entries.
        self.publish(temp.path(), output)
    }

    fn publish(&self, input: &Path, output: &Path) -> Result<()> {
        if output.try_exists()? {
            return Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists).into());
        }
        let dir = output
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let staged = tempfile::NamedTempFile::new_in(dir)?.into_temp_path();
        self.0.sign(input, &staged).map_err(signing)?;
        if verify_apk(&staged)? != self.fingerprint() {
            return Err(Error::Signing("Unexpected signer certificate".into()));
        }
        staged
            .persist_noclobber(output)
            .map_err(|e| Error::Io(e.error))?;
        Ok(())
    }
}
