// SPDX-License-Identifier: GPL-3.0-only
//! List package types and all localizations of a string.
use pulse_dex::AndroidResources;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let resources = AndroidResources::open(args.next().ok_or("Usage: resources APP.apk KEY")?)?;
    let key = args.next().ok_or("Expected a string key")?;
    for package in resources.table()?.packages() {
        println!("{} (0x{:02x})", package.name(), package.id());
        for ty in package.types() {
            println!("  {}: {} configurations", ty.name(), ty.configs().count());
        }
    }
    for row in resources.strings(Some(key.to_str().ok_or("Expected UTF-8 key")?))? {
        println!("{:#010x} {} {:?}", row.id, row.config, row.text);
    }
    Ok(())
}
