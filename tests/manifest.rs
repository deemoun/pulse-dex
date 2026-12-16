// SPDX-License-Identifier: GPL-3.0-only
use native_apk::prelude::{ApiLevel, Apk, ApkBuilder, Manifest};
use pulse_dex::{
    AndroidManifest, ApkSigner, Error, assemble,
    manifest::{Value, attr},
    verify_apk,
};
use std::{fs, path::Path, process::Command};
use tempfile::tempdir;

fn fixture(path: &Path) {
    let mut app = ApkBuilder::new(Manifest::new(&"org.pulsedex.version".parse().unwrap()));
    app.min_sdk(ApiLevel::LOLLIPOP).label("Original");
    for name in ["A", "B"] {
        app.dex(
            assemble(&[format!(
                ".class public Ldemo/{name};\n.super Ljava/lang/Object;\n"
            )])
            .unwrap(),
        );
    }
    app.asset("unchanged", b"asset contents".as_slice())
        .unwrap();
    app.write(path).unwrap();
}

#[test]
fn update_preserves_identity_and_payloads() {
    let dir = tempdir().unwrap();
    let source = dir.path().join("input.apk");
    let base = dir.path().join("base.apk");
    let out = dir.path().join("updated.apk");
    fixture(&source);
    let signer = ApkSigner::ephemeral().unwrap();
    signer.sign(&source, &base).unwrap();
    let old = fs::read(&base).unwrap();
    signer
        .edit_manifest(&base, &out, |m| m.set_version(2, "Δ 2.0 🚀"))
        .unwrap();
    assert_eq!(fs::read(&base).unwrap(), old);
    assert_eq!(verify_apk(&out).unwrap(), verify_apk(&base).unwrap());
    let new = AndroidManifest::open(&out).unwrap();
    assert_eq!(new.package(), Some("org.pulsedex.version"));
    assert_eq!(new.version_code(), Some(2));
    assert_eq!(new.version_name(), Some("Δ 2.0 🚀"));
    let mut before = Apk::open(base).unwrap();
    let mut after = Apk::open(out).unwrap();
    for file in ["classes.dex", "classes2.dex", "assets/unchanged"] {
        assert_eq!(before.read(file).unwrap(), after.read(file).unwrap());
    }
}

#[test]
fn independent_fields_and_typed_tree_roundtrip() {
    let dir = tempdir().unwrap();
    let source = dir.path().join("input.apk");
    fixture(&source);
    let mut m = AndroidManifest::open(source).unwrap();
    m.set_version_name("1.2 release").unwrap();
    assert_eq!(m.version_code(), Some(1));
    m.set_version_code(2_100_000_000).unwrap();
    m.set_label("Demo & Test").unwrap();
    m.root_mut()
        .element_mut("application")
        .unwrap()
        .set_attr(attr::SUPPORTS_RTL, true);
    let result = AndroidManifest::from_axml(&m.to_axml().unwrap()).unwrap();
    assert_eq!(result.version_code(), Some(2_100_000_000));
    assert_eq!(result.version_name(), Some("1.2 release"));
    let app = result.root().element("application").unwrap();
    assert_eq!(
        app.android_attr(attr::LABEL),
        Some(&Value::String("Demo & Test".into()))
    );
    assert_eq!(
        app.android_attr(attr::SUPPORTS_RTL),
        Some(&Value::Bool(true))
    );
}

#[test]
fn invalid_edits_are_atomic() {
    assert!(AndroidManifest::from_axml(b"not AXML").is_err());
    let dir = tempdir().unwrap();
    let src = dir.path().join("input.apk");
    let out = dir.path().join("out.apk");
    fixture(&src);
    let mut m = AndroidManifest::open(&src).unwrap();
    let original = m.to_axml().unwrap();
    for (code, name) in [(0, "bad"), (2_100_000_001, "bad"), (2, "  "), (9, "a\0b")] {
        assert!(matches!(m.set_version(code, name), Err(Error::Manifest(_))));
        assert_eq!(original, m.to_axml().unwrap());
    }
    let signer = ApkSigner::ephemeral().unwrap();
    assert!(
        signer
            .edit_manifest(&src, &out, |m| m.set_version_code(0))
            .is_err()
    );
    assert!(!out.exists());
    fs::write(&out, b"untouched").unwrap();
    assert!(
        signer
            .edit_manifest(&src, &out, |m| m.set_version_code(5))
            .is_err()
    );
    assert_eq!(fs::read(out).unwrap(), b"untouched");
}

#[test]
fn cli_edit_and_print() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("base.apk");
    let out = dir.path().join("new.apk");
    fixture(&src);
    let tool = env!("CARGO_BIN_EXE_pulse-dex");
    assert!(
        Command::new(tool)
            .arg("set-version")
            .arg(src)
            .arg(&out)
            .args(["42", "4.2 beta", "--debug"])
            .status()
            .unwrap()
            .success()
    );
    let result = Command::new(tool)
        .arg("manifest")
        .arg(out)
        .output()
        .unwrap();
    assert!(result.status.success());
    let xml = String::from_utf8(result.stdout).unwrap();
    assert!(xml.contains("android:versionCode=\"42\""));
    assert!(xml.contains("android:versionName=\"4.2 beta\""));
}

#[test]
fn invalid_android_attribute_type_is_rejected() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("input.apk");
    fixture(&src);
    let mut m = AndroidManifest::open(src).unwrap();
    // android:description requires a resource reference.
    m.root_mut()
        .element_mut("application")
        .unwrap()
        .set_attr(attr::DESCRIPTION, "Example");
    assert!(matches!(m.to_axml(), Err(Error::Manifest(_))));
}
