// SPDX-License-Identifier: GPL-3.0-only
use pulse_dex::ApkBrowser;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mut browser = ApkBrowser::open(args.next().ok_or("Usage: browse FILE.apk [INDEX ...]")?)?;
    if args.len() == 0 {
        for row in browser.classes() {
            println!(
                "{}\t{}\t{}\t{}",
                row.index, row.dex_name, row.local_index, row.descriptor
            );
        }
    }
    for arg in args {
        let index = arg.parse()?;
        let row = browser.location(index)?;
        eprintln!("{} #{} {}", row.dex_name, row.local_index, row.descriptor);
        println!("{}", browser.smali_at(index)?);
    }
    Ok(())
}
