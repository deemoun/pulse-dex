// SPDX-License-Identifier: GPL-3.0-only
use pulse_dex::{BuildOptions, DexFile, Error, Result, assemble, build, decode};
use std::{
    fs,
    io::ErrorKind,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

const A: &str = ".class public Ldemo/A;\n.super Ljava/lang/Object;\n";
const B: &str = ".class public Ldemo/B;\n.super Ldemo/A;\n";

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "pulse-api-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn class_order_and_owned_bytes() -> Result<()> {
    let bytes = assemble(&[B, A])?;
    let dex = DexFile::from_bytes(&bytes)?;
    assert_eq!(dex.as_bytes(), bytes);
    drop(bytes);
    assert_eq!(dex.version(), 35);
    assert_eq!(dex.classes(), ["Ldemo/A;", "Ldemo/B;"]);
    for (i, source) in dex.disassemble()?.iter().enumerate() {
        assert_eq!(*source, dex.smali_at(i)?);
        assert_eq!(*source, dex.smali(&dex.classes()[i])?);
    }
    Ok(())
}

#[test]
fn edit_one_class_and_keep_the_other() -> Result<()> {
    let dex = DexFile::from_bytes(&assemble(&[A, B])?)?;
    let mut sources = dex.disassemble()?;
    sources[1] = sources[1].replace("Ldemo/B;", "Ldemo/C;");
    let rebuilt = DexFile::from_bytes(&assemble(&sources)?)?;
    assert_eq!(rebuilt.classes(), ["Ldemo/A;", "Ldemo/C;"]);
    assert_eq!(rebuilt.smali_at(0)?, dex.smali_at(0)?);
    assert!(rebuilt.smali_at(1)?.contains(".super Ldemo/A;"));
    Ok(())
}

#[test]
fn invalid_lookups() -> Result<()> {
    let dex = DexFile::from_bytes(&assemble(&[A])?)?;
    assert!(matches!(dex.smali_at(1), Err(Error::ClassIndex(1))));
    assert!(matches!(dex.smali("Ldemo/a;"),Err(Error::ClassNotFound(s)) if s=="Ldemo/a;"));
    Ok(())
}

#[test]
fn strict_version_roundtrip() -> Result<()> {
    for version in [35, 37, 38, 39] {
        let options = BuildOptions {
            version: Some(version),
            strict: true,
        };
        let dex = DexFile::from_bytes(&options.assemble(&[A, B])?)?;
        assert_eq!(dex.version(), version);
    }
    assert!(matches!(
        BuildOptions {
            version: Some(36),
            strict: false
        }
        .assemble(&[A]),
        Err(Error::UnsupportedVersion(36))
    ));
    Ok(())
}

#[test]
fn malformed_inputs() {
    for bytes in [
        b"".as_slice(),
        b"dex\n035\0",
        b"dex\nXYZ\0",
        b"PK\x03\x04abcd",
    ] {
        assert!(DexFile::from_bytes(bytes).is_err());
    }
    assert!(matches!(assemble(&["bad smali"]), Err(Error::Smali(_))));
    assert!(matches!(
        assemble(&[] as &[&str]),
        Err(Error::InvalidInput(_))
    ));
    assert!(matches!(assemble(&[A,A]),Err(Error::DuplicateClass(s)) if s=="Ldemo/A;"));
}

#[test]
fn folder_roundtrip_and_no_overwrite() -> Result<()> {
    let scratch = Scratch::new();
    let input = scratch.0.join("input.dex");
    let folder = scratch.0.join("decoded");
    let output = scratch.0.join("output.dex");
    fs::write(
        &input,
        BuildOptions {
            version: Some(38),
            strict: true,
        }
        .assemble(&[A, B])?,
    )?;
    decode(&input, &folder)?;
    assert!(
        matches!(decode(&input,&folder),Err(Error::Io(e)) if e.kind()==ErrorKind::AlreadyExists)
    );
    build(&folder, &output)?;
    assert_eq!(DexFile::open(&output)?.version(), 38);
    let before = fs::read(&output)?;
    assert!(
        matches!(build(&folder,&output),Err(Error::Io(e)) if e.kind()==ErrorKind::AlreadyExists)
    );
    assert_eq!(fs::read(output)?, before);
    Ok(())
}

#[test]
fn nested_sources_and_version_override() -> Result<()> {
    let scratch = Scratch::new();
    let root = &scratch.0;
    fs::create_dir(root.join("demo"))?;
    fs::write(root.join("demo/A.smali"), A)?;
    let out = root.join("rebuilt.dex");
    fs::write(root.join("dex-version"), b"bad")?;
    assert!(matches!(build(root, &out), Err(Error::InvalidInput(_))));
    assert!(!out.exists());
    BuildOptions {
        version: Some(37),
        strict: false,
    }
    .build(root, &out)?;
    assert_eq!(DexFile::open(out)?.version(), 37);
    Ok(())
}

#[test]
fn folder_progress_and_missing_input() -> Result<()> {
    let scratch = Scratch::new();
    let input = scratch.0.join("input.dex");
    assert!(matches!(DexFile::open(&input),Err(Error::Io(e)) if e.kind()==ErrorKind::NotFound));
    fs::write(&input, assemble(&[A])?)?;
    let mut phases = vec![];
    let dir = scratch.0.join("decoded");
    pulse_dex::decode_with_progress(input, &dir, |phase| phases.push(phase))?;
    BuildOptions::default().build_with_progress(dir, scratch.0.join("output.dex"), |phase| {
        phases.push(phase)
    })?;
    assert!(phases.contains(&"Disassemble"));
    assert!(phases.contains(&"Assemble"));
    assert_eq!(phases.last(), Some(&"Write DEX"));
    Ok(())
}

#[cfg(feature = "apk")]
#[path = "api/apk.rs"]
mod apk;

#[path = "api/analysis.rs"]
mod analysis;

#[path = "api/navigation.rs"]
mod navigation;

#[path = "api/java.rs"]
mod java;
