// SPDX-License-Identifier: GPL-3.0-only
use pulse_dex::{ApkFile, build};
use std::{env, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let usage = "Usage: multidex FILE.apk NEW_DIR";
    let apk = ApkFile::open(args.next().ok_or(usage)?)?;
    let dest = PathBuf::from(args.next().ok_or(usage)?);
    let files: Vec<_> = apk
        .dex_files()
        .iter()
        .map(|file| (file.name.clone(), file.smali_dir()))
        .collect();
    apk.disassemble_to(&dest)?;
    for (name, folder) in files {
        build(dest.join(folder), dest.join(&name))?;
        println!("Rebuilt {name}");
    }
    Ok(())
}
