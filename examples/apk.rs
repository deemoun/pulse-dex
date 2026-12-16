// SPDX-License-Identifier: GPL-3.0-only
use pulse_dex::ApkFile;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let apk = ApkFile::open(args.next().ok_or("Usage: apk FILE.apk [DESCRIPTOR]")?)?;
    if let Some(name) = args.next() {
        print!(
            "{}",
            apk.smali(name.to_str().ok_or("Expected UTF-8 descriptor")?)?
        );
    } else {
        for file in apk.dex_files() {
            println!(
                "{}: DEX {:03}, {} classes",
                file.name,
                file.dex.version(),
                file.dex.classes().len()
            );
        }
        for (index, (file, name)) in apk.classes().enumerate() {
            println!("{index}\t{file}\t{name}");
        }
    }
    Ok(())
}
