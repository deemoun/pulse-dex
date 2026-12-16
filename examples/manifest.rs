// SPDX-License-Identifier: GPL-3.0-only
//! Inspect the manifest without extracting classes.dex.
use pulse_dex::AndroidManifest;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or("Usage: manifest APP.apk")?;
    let manifest = AndroidManifest::open(path)?;
    eprintln!(
        "Package {:?}, versionCode {:?}, versionName {:?}",
        manifest.package(),
        manifest.version_code(),
        manifest.version_name()
    );
    println!("{}", manifest.to_xml());
    Ok(())
}
