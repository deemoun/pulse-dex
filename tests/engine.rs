// SPDX-License-Identifier: GPL-3.0-only
use pulse_dex::{
    DexFile,
    engine::{dex, types::SmaliClass},
};

#[test]
fn engine_reads_public_api_output() -> pulse_dex::Result<()> {
    let src = ".class public LExample;\n.super Ljava/lang/Object;\n";
    let bytes = pulse_dex::assemble(&[src])?;
    let high = DexFile::from_bytes(&bytes)?;
    let low = dex::DexFile::from_bytes(&bytes)?.smali_at(0)?;
    let parsed = SmaliClass::from_smali(&high.smali_at(0)?).unwrap();
    assert_eq!(low.name.as_jni_type(), parsed.name.as_jni_type());
    Ok(())
}

#[cfg(feature = "android")]
#[test]
fn xml_text_survives_split_events() {
    use pulse_dex::engine::android::binary_xml::AndroidManifest;
    let xml = "<manifest> A &amp; B&#33;<![CDATA[ <x>]]> </manifest>";
    let doc = AndroidManifest::from_string(xml).unwrap();
    assert_eq!(doc.root().text.as_deref(), Some("A & B! <x>"));
    let copy = AndroidManifest::from_string(&doc.to_string().unwrap()).unwrap();
    assert_eq!(copy.root().text, doc.root().text);
    assert!(AndroidManifest::from_string("<manifest>&unknown;</manifest>").is_err());
}
