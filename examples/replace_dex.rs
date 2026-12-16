// SPDX-License-Identifier: GPL-3.0-only
//! Replace a single DEX while keeping every other DEX intact. Test key only.
use pulse_dex::ApkSigner;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [original, name, dex, output] = args.as_slice() else {
        return Err("Usage: replace_dex INPUT.apk classes2.dex NEW.dex OUTPUT.apk".into());
    };
    let replacement = std::fs::read(dex)?;
    let signer = ApkSigner::ephemeral()?;
    signer.repack(
        original,
        output,
        &[(name.to_str().ok_or("Invalid name")?, &replacement)],
    )?;
    Ok(())
}
