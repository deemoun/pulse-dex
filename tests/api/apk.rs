// SPDX-License-Identifier: GPL-3.0-only
use super::{A, B, Scratch};
use pulse_dex::{ApkFile, BuildOptions, Error, Result, assemble};
use std::{
    fs,
    io::{Cursor, Write},
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

pub(super) fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (i, (name, data)) in entries.iter().enumerate() {
        let method = if i % 2 == 0 {
            CompressionMethod::Deflated
        } else {
            CompressionMethod::Stored
        };
        zip.start_file(
            *name,
            SimpleFileOptions::default().compression_method(method),
        )
        .unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn sample() -> Result<Vec<u8>> {
    let a = assemble(&[A])?;
    let b = BuildOptions {
        version: Some(39),
        strict: true,
    }
    .assemble(&[B])?;
    let c = assemble(&[A.replace("Ldemo/A;", "Ldemo/C;")])?;
    Ok(archive(&[
        ("classes10.dex", &c),
        ("classes2.dex", &b),
        ("classes.dex", &a),
        ("assets/classes.dex", b"ignored"),
        ("../classes3.dex", b"ignored"),
        ("classes01.dex", b"ignored"),
        ("classes1.dex", b"ignored"),
    ]))
}

#[test]
fn numeric_order_and_lookup() -> Result<()> {
    let apk = ApkFile::from_bytes(&sample()?)?;
    assert_eq!(
        apk.classes().collect::<Vec<_>>(),
        [
            ("classes.dex", "Ldemo/A;"),
            ("classes2.dex", "Ldemo/B;"),
            ("classes10.dex", "Ldemo/C;")
        ]
    );
    assert_eq!(apk.smali_at(1)?, apk.smali("Ldemo/B;")?);
    assert_eq!(apk.smali_at(2)?, apk.dex_files()[2].dex.smali_at(0)?);
    assert!(matches!(apk.smali_at(3), Err(Error::ClassIndex(3))));
    assert!(matches!(apk.smali("LX;"), Err(Error::ClassNotFound(_))));
    Ok(())
}

#[test]
fn single_dex_from_reader() -> Result<()> {
    let data = assemble(&[A, B])?;
    let apk = ApkFile::read(Cursor::new(archive(&[("classes.dex", &data)])))?;
    assert_eq!(apk.dex_files().len(), 1);
    assert_eq!(apk.dex_files()[0].dex.as_bytes(), data);
    assert_eq!(apk.smali_at(1)?, apk.smali("Ldemo/B;")?);
    Ok(())
}

#[test]
fn ambiguous_descriptor_keeps_index_access() -> Result<()> {
    let data = assemble(&[A])?;
    let apk = ApkFile::from_bytes(&archive(&[("classes.dex", &data), ("classes2.dex", &data)]))?;
    assert!(matches!(
        apk.smali("Ldemo/A;"),
        Err(Error::DuplicateClass(_))
    ));
    assert_eq!(apk.smali_at(0)?, apk.smali_at(1)?);
    Ok(())
}

#[test]
fn invalid_archives() -> Result<()> {
    let data = assemble(&[A])?;
    for bytes in [
        b"not a zip".to_vec(),
        archive(&[]),
        archive(&[("classes2.dex", &data)]),
    ] {
        assert!(matches!(ApkFile::from_bytes(&bytes), Err(Error::Apk(_))));
    }
    let broken = archive(&[("classes.dex", &data), ("classes2.dex", b"bad")]);
    assert!(
        matches!(ApkFile::from_bytes(&broken),Err(Error::Apk(msg)) if msg.contains("classes2.dex"))
    );
    Ok(())
}

#[test]
#[cfg(feature = "cli")]
fn direct_cli_and_separate_rebuilds() -> Result<()> {
    use pulse_dex::{DexFile, build};
    use std::process::Command;
    let tmp = Scratch::new();
    let input = tmp.0.join("test.APK");
    fs::write(&input, sample()?)?;
    let apk = ApkFile::open(&input)?;
    let run = |action: &str, target: &str| {
        Command::new(env!("CARGO_BIN_EXE_pulse-dex"))
            .arg(action)
            .arg(&input)
            .arg(tmp.0.join(target))
            .output()
            .unwrap()
            .status
            .success()
    };
    assert!(run("index", "index"));
    assert_eq!(
        fs::read_to_string(tmp.0.join("index"))?,
        "Ldemo/A;\nLdemo/B;\nLdemo/C;\n"
    );
    assert!(run("show:1", "class"));
    assert_eq!(
        fs::read_to_string(tmp.0.join("class"))?,
        apk.smali("Ldemo/B;")?
    );
    assert!(run("decode", "decoded"));
    assert!(!run("decode", "decoded"));
    let root = tmp.0.join("decoded");
    assert_eq!(fs::read_dir(&root)?.count(), 3);
    for (file, folder) in apk
        .dex_files()
        .iter()
        .zip(["smali", "smali_classes2", "smali_classes10"])
    {
        let out = tmp.0.join(&file.name);
        build(root.join(folder), &out)?;
        let dex = DexFile::open(out)?;
        assert_eq!(dex.version(), file.dex.version());
        assert_eq!(dex.classes(), file.dex.classes());
    }
    Ok(())
}

#[test]
fn streaming_lookup_stops_at_target() -> Result<()> {
    let tmp = Scratch::new();
    let path = tmp.0.join("sample.apk");
    fs::write(&path, sample()?)?;
    let full = ApkFile::open(&path)?;
    assert_eq!(
        ApkFile::index(&path)?,
        full.classes().map(|(_, name)| name).collect::<Vec<_>>()
    );
    for index in 0..3 {
        assert_eq!(ApkFile::smali_at_path(&path, index)?, full.smali_at(index)?);
    }
    assert!(matches!(
        ApkFile::smali_at_path(&path, 3),
        Err(Error::ClassIndex(3))
    ));
    let data = assemble(&[A])?;
    fs::write(
        &path,
        archive(&[("classes.dex", &data), ("classes2.dex", b"bad")]),
    )?;
    assert_eq!(ApkFile::smali_at_path(&path, 0)?, full.smali_at(0)?);
    assert!(ApkFile::smali_at_path(&path, 1).is_err());
    assert!(ApkFile::index(&path).is_err());
    Ok(())
}

#[test]
fn browser_matches_eager_order_and_content() -> Result<()> {
    let data = sample()?;
    let eager = ApkFile::from_bytes(&data)?;
    let mut browser = pulse_dex::ApkBrowser::from_bytes(&data)?;
    assert_eq!(browser.len(), 3);
    assert!(!browser.is_empty());
    for (index, ((name, descriptor), row)) in eager.classes().zip(browser.classes()).enumerate() {
        assert_eq!(browser.location(index)?, row);
        assert_eq!(
            (row.index, row.local_index, row.dex_name, row.descriptor),
            (index, 0, name, descriptor)
        );
    }
    for i in [2, 1, 0, 2] {
        assert_eq!(browser.smali_at(i)?, eager.smali_at(i)?);
    }
    assert_eq!(browser.smali("Ldemo/B;")?, eager.smali_at(1)?);
    assert!(matches!(
        browser.smali("LMissing;"),
        Err(Error::ClassNotFound(_))
    ));
    assert!(matches!(
        browser.smali_at(usize::MAX),
        Err(Error::ClassIndex(_))
    ));
    assert!(matches!(browser.location(3), Err(Error::ClassIndex(3))));
    Ok(())
}

#[test]
fn browser_duplicate_names_and_cache_lifetime() -> Result<()> {
    use std::{
        cell::Cell,
        io::{Read, Seek, SeekFrom},
        rc::Rc,
    };
    struct Counter(Cursor<Vec<u8>>, Rc<Cell<usize>>);
    impl Read for Counter {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            let n = self.0.read(b)?;
            self.1.set(self.1.get() + n);
            Ok(n)
        }
    }
    impl Seek for Counter {
        fn seek(&mut self, p: SeekFrom) -> std::io::Result<u64> {
            self.0.seek(p)
        }
    }
    let dex = assemble(&[A, B])?;
    let data = archive(&[("classes.dex", &dex), ("classes2.dex", &dex)]);
    let count = Rc::new(Cell::new(0));
    let mut browser = pulse_dex::ApkBrowser::read(Counter(Cursor::new(data), count.clone()))?;
    let initial = count.get();
    assert!(matches!(
        browser.smali("Ldemo/A;"),
        Err(Error::DuplicateClass(_))
    ));
    assert_eq!(browser.location(3)?.local_index, 1);
    assert_eq!(count.get(), initial);
    let first = browser.smali_at(0)?;
    let loaded = count.get();
    assert!(loaded > initial);
    browser.smali_at(1)?;
    assert_eq!(count.get(), loaded);
    assert_eq!(browser.smali_at(2)?, first);
    let switched = count.get();
    assert!(switched > loaded);
    browser.smali_at(0)?;
    let returned = count.get();
    assert!(returned > switched);
    browser.clear_cache();
    assert_eq!(browser.smali_at(0)?, first);
    assert!(count.get() > returned);
    Ok(())
}

#[test]
fn browser_rejects_broken_archive_and_late_entry() -> Result<()> {
    let dex = assemble(&[A])?;
    for data in [
        vec![],
        archive(&[]),
        archive(&[("classes.dex", &dex), ("classes2.dex", b"bad")]),
    ] {
        assert!(pulse_dex::ApkBrowser::from_bytes(&data).is_err());
    }
    Ok(())
}
