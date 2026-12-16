// SPDX-License-Identifier: GPL-3.0-only
use pulse_dex::{Error, Job, Result};

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let usage = Error::InvalidInput("navigation INPUT [PREFIX]");
    let nav = Job::default().navigation(args.next().ok_or(usage)?)?;
    let prefix = args.next().unwrap_or_default();
    for key in nav.complete(&prefix).take(20) {
        if let Some(location) = nav.definition(key) {
            println!(
                "{} #{} line {}  {}  ({} uses)",
                location.dex,
                location.index,
                location.line,
                key,
                nav.usages(key).count()
            );
        }
    }
    Ok(())
}
