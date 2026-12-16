// SPDX-License-Identifier: GPL-3.0-only
use pulse_dex::DexFile;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let path = args.next().ok_or("Usage: inspect FILE.dex [DESCRIPTOR]")?;
    let dex = DexFile::open(path)?;
    if let Some(name) = args.next() {
        print!(
            "{}",
            dex.smali(name.to_str().ok_or("Expected UTF-8 descriptor")?)?
        );
    } else {
        println!("DEX {:03}, {} classes", dex.version(), dex.classes().len());
        for (index, name) in dex.classes().iter().enumerate() {
            println!("{index}\t{name}");
        }
    }
    Ok(())
}
