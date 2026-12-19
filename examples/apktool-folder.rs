//! Reassemble the DEX part of an Apktool folder without running Java.
//! Use a fresh destination. A failure may leave earlier DEX files there.
use pulse_dex::{ApktoolFolder, BuildOptions};
use std::{env, fs, io::Write, path::PathBuf};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let folder = ApktoolFolder::open(args.next().ok_or("expected decoded folder")?)?;
    let out = PathBuf::from(args.next().ok_or("expected new output folder")?);
    fs::create_dir(&out)?;
    let mode = std::env::var("PULSE_DEX_BUILD_MODE")
        .unwrap_or_else(|_| "balanced".into())
        .parse()?;
    if let Some(package) = args.next() {
        let ids = folder
            .resource_ids()
            .stable_ids(package.to_str().ok_or("invalid package")?)?;
        fs::File::create_new(out.join("ids.txt"))?.write_all(ids.as_bytes())?;
    }
    folder.build_with_mode(BuildOptions::default(), mode, |name, bytes| {
        fs::File::create_new(out.join(name))?.write_all(bytes)?;
        Ok(())
    })?;
    Ok(())
}
