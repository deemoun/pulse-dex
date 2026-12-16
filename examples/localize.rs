// SPDX-License-Identifier: GPL-3.0-only
//! Update an existing translation while retaining all other configurations.
use pulse_dex::ApkSigner;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [input, output, pem, key, qualifier, text] = args.as_slice() else {
        return Err("Usage: localize APP.apk UPDATED.apk KEY.pem NAME CONFIG TEXT".into());
    };
    let key = key.to_str().ok_or("Expected UTF-8 key")?;
    let qualifier = qualifier.to_str().ok_or("Expected UTF-8 qualifier")?;
    let text = text.to_str().ok_or("Expected UTF-8 text")?;
    ApkSigner::from_pem(pem)?
        .edit_resources(input, output, |r| r.set_string(key, qualifier, text))?;
    Ok(())
}
