// SPDX-License-Identifier: GPL-3.0-only
use native_apk::prelude::{ApiLevel, Apk, ApkBuilder, Manifest};
use pulse_dex::{AndroidResources, ApkSigner, Error, assemble, verify_apk};
use std::{path::Path, process::Command};
use tempfile::tempdir;

fn fixture(path: &Path) {
    let mut app = ApkBuilder::new(Manifest::new(&"org.pulsedex.resources".parse().unwrap()));
    app.min_sdk(ApiLevel::LOLLIPOP)
        .dex(assemble(&[".class public LMain;\n.super Ljava/lang/Object;\n"]).unwrap());
    app.string("greeting", "Hello").unwrap();
    app.string("shared", "Hello").unwrap();
    app.localized_string("greeting", "ru".parse().unwrap(), "Привет")
        .unwrap();
    app.localized_string("greeting", "fr-rCA".parse().unwrap(), "Bonjour")
        .unwrap();
    app.write(path).unwrap();
}

#[test]
fn preserve_other_keys_and_locales() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("input.apk");
    fixture(&path);
    let mut resources = AndroidResources::open(path).unwrap();
    let mut expected = resources.strings(None).unwrap();
    let text = "Новая строка 🌿".repeat(15);
    let mut seen = 0;
    for row in &mut expected {
        if row.name == "greeting" {
            match row.config.as_str() {
                "ru" => {
                    resources.set_string_by_id(row.id, "ru", &text).unwrap();
                    row.text = text.clone();
                    seen += 1
                }
                "default" => {
                    resources.set_string("greeting", "default", "New").unwrap();
                    row.text = "New".into();
                    seen += 1
                }
                "fr-rCA" => {
                    assert_eq!(row.text, "Bonjour");
                    seen += 1
                }
                other => panic!("Unexpected configuration {other}"),
            }
        }
    }
    assert_eq!(seen, 3);
    let parsed = AndroidResources::from_arsc(resources.as_arsc()).unwrap();
    assert_eq!(parsed.strings(None).unwrap(), expected);
}

#[test]
fn exact_qualifiers_and_failed_edits_leave_table_intact() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("input.apk");
    fixture(&path);
    let mut r = AndroidResources::open(path).unwrap();
    let original = r.as_arsc().to_vec();
    for (name, config) in [
        ("missing", "default"),
        ("shared", "ru"),
        ("greeting", "fr"),
        ("greeting", "ru-rRU"),
    ] {
        assert!(matches!(
            r.set_string(name, config, "Wrong"),
            Err(Error::Resources(_))
        ));
    }
    r.set_string("greeting", "default", "Hello").unwrap();
    assert_eq!(r.as_arsc(), original);
    for size in [0, 8, original.len() - 1] {
        assert!(AndroidResources::from_arsc(&original[..size]).is_err());
    }
}

#[test]
fn signed_edit_preserves_manifest_and_dex() {
    let tmp = tempdir().unwrap();
    let src = tmp.path().join("in.apk");
    let out = tmp.path().join("out.apk");
    fixture(&src);
    let signer = ApkSigner::ephemeral().unwrap();
    assert!(
        signer
            .edit_resources(&src, &out, |r| {
                r.set_string("greeting", "ru", "Тест")?;
                r.set_string("missing", "default", "bad")
            })
            .is_err()
    );
    assert!(!out.exists());
    signer
        .edit_resources(&src, &out, |r| r.set_string("greeting", "fr-rCA", "Salut"))
        .unwrap();
    assert_eq!(verify_apk(&out).unwrap(), signer.fingerprint());
    let rows = AndroidResources::open(&out)
        .unwrap()
        .strings(Some("greeting"))
        .unwrap();
    assert!(
        rows.iter()
            .any(|r| r.config == "fr-rCA" && r.text == "Salut")
    );
    let mut a = Apk::open(src).unwrap();
    let mut b = Apk::open(out).unwrap();
    for key in ["AndroidManifest.xml", "classes.dex"] {
        assert_eq!(a.read(key).unwrap(), b.read(key).unwrap());
    }
}

#[test]
fn cli_batch() {
    let tmp = tempdir().unwrap();
    let src = tmp.path().join("in.apk");
    let out = tmp.path().join("out.apk");
    fixture(&src);
    let tool = env!("CARGO_BIN_EXE_pulse-dex");
    assert!(
        Command::new(tool)
            .arg("set-string")
            .arg(src)
            .arg(&out)
            .args([
                "--debug",
                "greeting",
                "ru",
                "Новый текст",
                "greeting",
                "default",
                "New text"
            ])
            .status()
            .unwrap()
            .success()
    );
    let result = Command::new(tool)
        .arg("strings")
        .arg(out)
        .arg("greeting")
        .output()
        .unwrap();
    assert!(result.status.success());
    let text = String::from_utf8(result.stdout).unwrap();
    assert!(text.contains("Новый текст") && text.contains("New text") && text.contains("Bonjour"));
    assert!(!text.contains("shared"));
}

#[test]
fn resource_only_apk() {
    let tmp = tempdir().unwrap();
    let src = tmp.path().join("resources.apk");
    let out = tmp.path().join("edited.apk");
    let mut app = ApkBuilder::new(Manifest::new(&"org.pulsedex.only".parse().unwrap()));
    app.min_sdk(ApiLevel::LOLLIPOP)
        .string("title", "Original")
        .unwrap();
    app.write(&src).unwrap();
    ApkSigner::ephemeral()
        .unwrap()
        .edit_resources(src, &out, |r| r.set_string("title", "default", "Updated"))
        .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_pulse-dex"))
        .arg("resources")
        .arg(&out)
        .output()
        .unwrap();
    assert!(result.status.success());
    let report = String::from_utf8(result.stdout).unwrap();
    assert!(report.contains("string/title") && report.contains("Updated"));
}
