// SPDX-License-Identifier: GPL-3.0-only
//! Reassemble the Smali directories of a decoded APK with your own PEM key.
use pulse_dex::{ApkSigner, verify_apk};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [original, decoded, output, pem] = args.as_slice() else {
        return Err("Usage: repack INPUT.apk DECODED OUTPUT.apk KEY.pem".into());
    };
    let signer = ApkSigner::from_pem(pem)?;
    signer.rebuild(original, decoded, output)?;
    assert_eq!(verify_apk(output)?, signer.fingerprint());
    Ok(())
}
