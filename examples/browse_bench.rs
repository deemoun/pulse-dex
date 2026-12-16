// SPDX-License-Identifier: GPL-3.0-only
use pulse_dex::{ApkBrowser, ApkFile, Result};
use std::{path::Path, time::Instant};

fn measure(path: &Path, reuse: bool) -> Result<(f64, Vec<String>)> {
    let start = Instant::now();
    let mut output = Vec::new();
    if reuse {
        let mut browser = ApkBrowser::open(path)?;
        for i in browser.len().saturating_sub(10)..browser.len() {
            output.push(browser.smali_at(i)?);
        }
    } else {
        let names = ApkFile::index(path)?;
        for i in names.len().saturating_sub(10)..names.len() {
            output.push(ApkFile::smali_at_path(path, i)?);
        }
    }
    Ok((start.elapsed().as_secs_f64() * 1000., output))
}

fn main() -> Result<()> {
    for path in std::env::args_os().skip(1) {
        let path = Path::new(&path);
        let mut times = [[0.; 3]; 2];
        for pair in 0..4 {
            let (first, a) = measure(path, pair % 2 == 1)?;
            let (second, b) = measure(path, pair % 2 == 0)?;
            assert_eq!(a.len(), b.len());
            for (x, y) in a.iter().zip(&b) {
                assert!(x == y, "Smali output differs");
            }
            if pair > 0 {
                times[pair % 2][pair - 1] = first;
                times[1 - pair % 2][pair - 1] = second;
            }
        }
        for group in &mut times {
            group.sort_by(f64::total_cmp);
        }
        println!(
            "{} independent {:.2} ms, browser {:.2} ms",
            path.display(),
            times[0][1],
            times[1][1]
        );
    }
    Ok(())
}
