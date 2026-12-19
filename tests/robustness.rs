// SPDX-License-Identifier: GPL-3.0-only
#![cfg(feature = "cli")]
use native_apk::prelude::{Apk, ApkBuilder, Manifest};
use pulse_dex::{AndroidManifest, AndroidResources, ApkFile, DexFile, assemble};
use std::fs;
use tempfile::tempdir;

fn exercise(seed: &[u8], mut parse: impl FnMut(&[u8])) {
    let cases = std::env::var("PULSE_FUZZ_CASES").map_or(512, |s| s.parse::<usize>().unwrap());
    let mut state = 0x1234abcd_u32;
    let mut next = || {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        state as usize
    };
    for n in 0..cases {
        let mut input = seed.to_owned();
        let pos = (next() >> 8) % input.len();
        match n % 4 {
            0 => input.truncate(pos),
            1 => input[pos] ^= 1 << ((next() >> 16) % 8),
            2 => input[pos..].iter_mut().take(4).for_each(|v| *v = 0),
            _ => input[pos] = 255,
        }
        parse(&input);
    }
}

#[test]
fn mutated_containers_and_tables() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("seed.apk");
    let dex = assemble(&[".class public LMain;\n.super Ljava/lang/Object;\n"]).unwrap();
    let mut builder = ApkBuilder::new(Manifest::new(&"org.pulsedex.seed".parse().unwrap()));
    builder.dex(dex.clone());
    builder.string("greeting", "Hello").unwrap();
    builder.write(&path).unwrap();
    let mut apk = Apk::open(&path).unwrap();
    let arsc = apk.read("resources.arsc").unwrap();
    let xml = apk.read("AndroidManifest.xml").unwrap();
    AndroidResources::from_arsc(arsc.as_slice()).unwrap();
    AndroidManifest::from_axml(&xml).unwrap();
    ApkFile::open(&path).unwrap();
    exercise(&dex, |b| {
        let _ = DexFile::index(b);
        let _ = DexFile::from_bytes(b);
    });
    exercise(&fs::read(path).unwrap(), |b| {
        let _ = ApkFile::from_bytes(b);
        let _ = pulse_dex::ApkBrowser::from_bytes(b);
    });
    exercise(&arsc, |b| {
        let _ = AndroidResources::from_arsc(b);
    });
    exercise(&xml, |b| {
        let _ = AndroidManifest::from_axml(b);
    });
}

#[test]
fn oversized_sections_are_rejected() {
    let dex = assemble(&[".class public LMain;\n.super Ljava/lang/Object;\n"]).unwrap();
    for offset in [32, 56, 64, 72, 80, 88, 96, 104] {
        let mut data = dex.clone();
        data[offset..offset + 4].fill(255);
        assert!(DexFile::index(&data).is_err(), "offset {offset}");
        assert!(DexFile::from_vec(data).is_err(), "offset {offset}");
    }
}

#[test]
fn owned_input_and_multiple_batches_preserve_order() {
    let sources: Vec<_> = (0..513)
        .map(|i| format!(".class public LTest{i};\n.super Ljava/lang/Object;\n"))
        .collect();
    let bytes = assemble(&sources).unwrap();
    let names = DexFile::index(&bytes).unwrap();
    let ptr = bytes.as_ptr();
    let dex = DexFile::from_vec(bytes).unwrap();
    assert_eq!(dex.as_bytes().as_ptr(), ptr);
    assert_eq!(names, dex.classes());
    let expected = dex.disassemble().unwrap();
    let tmp = tempdir().unwrap();
    let folder = tmp.path().join("out");
    dex.disassemble_to(&folder).unwrap();
    let mut paths: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|p| p.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "smali"))
        .collect();
    paths.sort();
    assert_eq!(paths.len(), 513);
    for (path, text) in paths.iter().zip(expected) {
        assert_eq!(fs::read_to_string(path).unwrap(), text);
    }
}

const METHOD: &str = ".class public LProbe;\n.super Ljava/lang/Object;\n.method public static choose(I)I\n    .registers 2\n    const/4 v0, 0x1\n    if-eqz p0, :done\n    add-int/2addr v0, p0\n    :done\n    return v0\n.end method\n";

#[test]
fn mutated_method_dex_and_smali() {
    let seed = assemble(&[METHOD]).unwrap();
    pulse_dex::verify_dex(&seed).unwrap();
    exercise(&seed, |bytes| {
        let _ = pulse_dex::verify_dex(bytes);
        if let Ok(dex) = DexFile::from_bytes(bytes) {
            let _ = dex.disassemble();
        }
    });
    exercise(METHOD.as_bytes(), |bytes| {
        let text = String::from_utf8_lossy(bytes);
        if let Ok(output) = assemble(&[text.as_ref()]) {
            pulse_dex::verify_dex(&output).unwrap();
            DexFile::from_vec(output).unwrap().disassemble().unwrap();
        }
    });
}

#[test]
fn malformed_method_operands_are_rejected() {
    for bad in ["if-eqz p0, :missing", "if-eqz", "if-eqz p0,"] {
        let input = METHOD.replace("if-eqz p0, :done", bad);
        assert!(assemble(&[input]).is_err(), "{bad}");
    }
}
