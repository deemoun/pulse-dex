// SPDX-License-Identifier: GPL-3.0-only
use native_apk::prelude::{ApiLevel, Apk, ApkBuilder, Manifest};
use pulse_dex::{ApkFile, ApkSigner, Error, assemble, verify_apk};
use std::{fs, path::Path, process::Command};
use tempfile::tempdir;

fn dex(name: &str) -> Vec<u8> {
    assemble(&[format!(
        ".class public Ldemo/{name};\n.super Ljava/lang/Object;\n"
    )])
    .unwrap()
}
fn fixture(path: &Path) {
    let mut app = ApkBuilder::new(Manifest::new(&"org.pulsedex.example".parse().unwrap()));
    app.min_sdk(ApiLevel::LOLLIPOP)
        .dex(dex("Main"))
        .dex(dex("Second"));
    app.asset("keep.txt", b"keep me".as_slice()).unwrap();
    app.write(path).unwrap();
}

#[test]
fn resign_and_replace_only_secondary() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("original.apk");
    fixture(&src);
    let old = dir.path().join("old.apk");
    let out = dir.path().join("updated.apk");
    ApkSigner::ephemeral().unwrap().sign(&src, &old).unwrap();
    let signer = ApkSigner::ephemeral().unwrap();
    let second = dex("Renamed");
    signer
        .repack(&old, &out, &[("classes2.dex", &second)])
        .unwrap();
    assert_ne!(verify_apk(&old).unwrap(), signer.fingerprint());
    assert_eq!(verify_apk(&out).unwrap(), signer.fingerprint());
    let mut before = Apk::open(old).unwrap();
    let mut after = Apk::open(out).unwrap();
    for file in ["classes.dex", "assets/keep.txt", "AndroidManifest.xml"] {
        assert_eq!(before.read(file).unwrap(), after.read(file).unwrap());
    }
    assert_eq!(after.read("classes2.dex").unwrap(), second);
}

#[test]
fn partial_smali_folder_keeps_primary() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("in.apk");
    let out = dir.path().join("out.apk");
    fixture(&src);
    let decoded = dir.path().join("decoded");
    fs::create_dir(&decoded).unwrap();
    let secondary = decoded.join("smali_classes2");
    fs::create_dir(&secondary).unwrap();
    fs::write(
        secondary.join("Example.smali"),
        ".class public Ldemo/Example;\n.super Ljava/lang/Object;\n",
    )
    .unwrap();
    ApkSigner::ephemeral()
        .unwrap()
        .rebuild(&src, decoded, &out)
        .unwrap();
    let result = ApkFile::open(&out).unwrap();
    assert_eq!(result.dex_files()[0].dex.as_bytes(), dex("Main"));
    assert!(result.smali("Ldemo/Example;").is_ok());
}

#[test]
fn invalid_changes_never_publish() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("in.apk");
    let out = dir.path().join("out.apk");
    fixture(&src);
    let signer = ApkSigner::ephemeral().unwrap();
    let d = dex("Demo");
    let entry = ("classes.dex", d.as_slice());
    for edits in [
        vec![],
        vec![entry, entry],
        vec![("classes3.dex", &d)],
        vec![("assets/a.dex", &d)],
        vec![("classes.dex", b"bad")],
    ] {
        assert!(signer.repack(&src, &out, &edits).is_err());
        assert!(!out.exists());
    }
    fs::write(&out, b"keep").unwrap();
    assert!(
        matches!(signer.sign(&src,&out),Err(Error::Io(e)) if e.kind()==std::io::ErrorKind::AlreadyExists)
    );
    assert_eq!(fs::read(out).unwrap(), b"keep");
    assert!(signer.sign(&src, &src).is_err());
}

#[test]
fn reject_unsigned_and_tampered_files() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("in.apk");
    let out = dir.path().join("out.apk");
    fixture(&src);
    assert!(verify_apk(&src).is_err());
    ApkSigner::ephemeral().unwrap().sign(&src, &out).unwrap();
    let mut bytes = fs::read(&out).unwrap();
    bytes[10] ^= 1;
    fs::write(&out, bytes).unwrap();
    assert!(verify_apk(&out).is_err());
}

#[test]
fn pem_key_reuse_and_cli() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("in.apk");
    let out = dir.path().join("out.apk");
    let decoded = dir.path().join("decoded");
    let key = dir.path().join("test.pem");
    let pair = rcgen::KeyPair::generate().unwrap();
    let cert = rcgen::CertificateParams::default()
        .self_signed(&pair)
        .unwrap();
    fs::write(&key, format!("{}{}", pair.serialize_pem(), cert.pem())).unwrap();
    fixture(&src);
    let run = |args: &[&Path]| {
        Command::new(env!("CARGO_BIN_EXE_pulse-dex"))
            .args(args)
            .status()
            .unwrap()
            .success()
    };
    assert!(run(&[Path::new("sign"), &src, &out, &key]));
    assert!(run(&[Path::new("verify"), &out]));
    let updated = dir.path().join("update.apk");
    ApkFile::open(&out)
        .unwrap()
        .disassemble_to(&decoded)
        .unwrap();
    assert!(run(&[Path::new("repack"), &out, &decoded, &updated, &key]));
    assert_eq!(verify_apk(out).unwrap(), verify_apk(updated).unwrap());
}

#[test]
fn incremental_rebuild_preserves_other_dex_and_detects_revert() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("original.apk");
    fixture(&src);
    let decoded = dir.path().join("work");
    let session = pulse_dex::Job::default()
        .edit_session(&src, &decoded)
        .unwrap();
    let signer = ApkSigner::ephemeral().unwrap();
    assert!(session.changed().unwrap().is_empty());
    let second = fs::read_dir(decoded.join("smali_classes2"))
        .unwrap()
        .map(|p| p.unwrap().path())
        .find(|p| p.extension().is_some_and(|s| s == "smali"))
        .unwrap();
    let original = fs::read_to_string(&second).unwrap();
    fs::write(&second, original.replace("Second", "Changed")).unwrap();
    let out = dir.path().join("changed.apk");
    assert_eq!(session.rebuild(&signer, &out).unwrap(), ["classes2.dex"]);
    assert_eq!(verify_apk(&out).unwrap(), signer.fingerprint());
    let mut before = Apk::open(&src).unwrap();
    let mut after = Apk::open(&out).unwrap();
    assert_eq!(
        before.read("classes.dex").unwrap(),
        after.read("classes.dex").unwrap()
    );
    assert_ne!(
        before.read("classes2.dex").unwrap(),
        after.read("classes2.dex").unwrap()
    );
    assert!(session.rebuild(&signer, &out).is_err());
    fs::write(&second, original).unwrap();
    let reverted = dir.path().join("reverted.apk");
    assert!(session.rebuild(&signer, &reverted).unwrap().is_empty());
    assert_eq!(
        before.read("classes2.dex").unwrap(),
        Apk::open(reverted).unwrap().read("classes2.dex").unwrap()
    );
    drop(before);
    fs::write(&src, b"changed").unwrap();
    assert!(session.changed().is_err());
}
