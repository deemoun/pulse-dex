// SPDX-License-Identifier: GPL-3.0-only
//! Increment versionCode and assign a new versionName using a persistent identity.
use pulse_dex::{ApkSigner, Error};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [input, output, name, key] = args.as_slice() else {
        return Err("Usage: bump_version INPUT.apk OUTPUT.apk VERSION_NAME KEY.pem".into());
    };
    let name = name.to_str().ok_or("Expected UTF-8 versionName")?;
    ApkSigner::from_pem(key)?.edit_manifest(input, output, |manifest| {
        let code = manifest
            .version_code()
            .and_then(|v| v.checked_add(1))
            .ok_or(Error::InvalidInput("Missing versionCode or overflow"))?;
        manifest.set_version(code, name)
    })?;
    Ok(())
}
