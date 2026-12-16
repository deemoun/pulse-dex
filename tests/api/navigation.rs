// SPDX-License-Identifier: GPL-3.0-only
use super::Scratch;
use pulse_dex::{CancellationToken, Error, Job, Phase, Result, assemble, diagnose, symbol_at};
use std::fs;

const BASE: &str = r#".class public Ldemo/Base;
.super Ljava/lang/Object;
.field public static value:I
.method public static run(I)V
    .locals 0
    return-void
.end method
.method public static run()V
    .locals 0
    return-void
.end method
"#;
const CHILD: &str = r#".class public Ldemo/Child;
.super Ldemo/Base;
.implements Ldemo/Callback;
.method public static start()V
    .locals 1
    const-string v0, "Ldemo/Base;->run()V"
    sget v0, Ldemo/Base;->value:I
    invoke-static {v0}, Ldemo/Base;->run(I)V
    invoke-static {v0}, Ldemo/Base;->run(I)V
    return-void
.end method
"#;
const RUN: &str = "Ldemo/Base;->run(I)V";
const START: &str = "Ldemo/Child;->start()V";

#[test]
fn hierarchy_usages_and_overloads() -> Result<()> {
    let tmp = Scratch::new();
    let path = tmp.0.join("test.dex");
    fs::write(
        &path,
        assemble(&[
            BASE,
            CHILD,
            ".class public Ldemo/Sub;\n.super Ldemo/Child;\n",
        ])?,
    )?;
    let nav = Job::default().navigation(&path)?;
    assert_eq!(
        nav.descendants("Ldemo/Base;"),
        ["Ldemo/Child;", "Ldemo/Sub;"]
    );
    assert_eq!(
        nav.descendants("Ldemo/Callback;"),
        ["Ldemo/Child;", "Ldemo/Sub;"]
    );
    assert_eq!(
        nav.parents("Ldemo/Child;").collect::<Vec<_>>(),
        ["Ldemo/Base;", "Ldemo/Callback;"]
    );
    assert_eq!(
        nav.complete("Ldemo/Base;->run").collect::<Vec<_>>(),
        ["Ldemo/Base;->run()V", RUN]
    );
    assert_eq!(nav.callers(RUN), [START]);
    assert_eq!(nav.callees(START).collect::<Vec<_>>(), [RUN]);
    assert_eq!(nav.usages(RUN).count(), 2);
    assert_eq!(nav.usages("Ldemo/Base;->run()V").count(), 0);
    assert_eq!(nav.usages("Ldemo/Base;->value:I").count(), 1);
    assert_eq!(nav.usages("Ldemo/Base;").count(), 4);
    assert!(nav.definition("Ldemo/Callback;").is_none());
    let dex = pulse_dex::DexFile::open(path)?;
    for key in [RUN, START, "Ldemo/Base;->value:I", "Ldemo/Child;"] {
        let loc = nav.definition(key).unwrap();
        let source = dex.smali_at(loc.index)?;
        let line = source.lines().nth(loc.line - 1).unwrap();
        let member = key.split("->").last().unwrap();
        assert_eq!(
            symbol_at(loc.class, line, line.find(member).unwrap()).as_deref(),
            Some(key)
        );
    }
    for loc in nav.usages(RUN) {
        assert_eq!(loc.method, Some(START));
        let source = dex.smali_at(loc.index)?;
        let line = source.lines().nth(loc.line - 1).unwrap();
        assert_eq!(
            symbol_at(loc.class, line, line.find("run").unwrap()).as_deref(),
            Some(RUN)
        );
    }
    Ok(())
}

#[test]
fn cursor_literals_arrays_and_comments() {
    let line = "    invoke-static {v0}, Ldemo/A;->test([Ldemo/B;)Ldemo/C;";
    for (part, key) in [
        ("demo/A", "Ldemo/A;"),
        ("test", "Ldemo/A;->test([Ldemo/B;)Ldemo/C;"),
        ("demo/B", "Ldemo/B;"),
        ("demo/C", "Ldemo/C;"),
    ] {
        assert_eq!(
            symbol_at("LX;", line, line.find(part).unwrap()).as_deref(),
            Some(key)
        );
    }
    for line in ["# Ldemo/A;", r#"const-string v0, "text \" Ldemo/A;""#] {
        assert!(symbol_at("LX;", line, line.find("demo").unwrap()).is_none());
    }
}

#[test]
fn diagnostics_and_cancel() -> Result<()> {
    assert!(diagnose(BASE).is_empty());
    assert_eq!(
        diagnose(".class public LA;\n.super Ljava/lang/Object;\n.invalid\n")[0].line,
        3
    );
    assert_eq!(
        diagnose(".class public LA;\n.class public LB;\n")[0].line,
        2
    );
    assert!(!diagnose("").is_empty());
    let tmp = Scratch::new();
    let path = tmp.0.join("test.dex");
    fs::write(&path, assemble(&[BASE])?)?;
    let token = CancellationToken::default();
    let mut job = Job::new(token.clone(), |p| {
        assert_eq!(p.phase, Phase::Navigation);
        token.cancel();
    });
    assert!(matches!(job.navigation(path), Err(Error::Cancelled)));
    Ok(())
}

#[cfg(feature = "apk")]
#[test]
fn cross_dex() -> Result<()> {
    let tmp = Scratch::new();
    let path = tmp.0.join("test.apk");
    let base = assemble(&[BASE])?;
    let child = assemble(&[CHILD])?;
    fs::write(
        &path,
        super::apk::archive(&[("classes2.dex", &child), ("classes.dex", &base)]),
    )?;
    let nav = Job::default().navigation(&path)?;
    assert_eq!(nav.definition(RUN).unwrap().dex, "classes.dex");
    assert_eq!(nav.definition(START).unwrap().index, 1);
    assert_eq!(nav.usages(RUN).next().unwrap().dex, "classes2.dex");
    assert_eq!(nav.callers(RUN), [START]);
    fs::write(
        &path,
        super::apk::archive(&[("classes2.dex", &base), ("classes.dex", &base)]),
    )?;
    assert!(matches!(
        Job::default().navigation(&path),
        Err(Error::DuplicateClass(_))
    ));
    Ok(())
}

#[cfg(feature = "cache")]
#[test]
fn cache_roundtrip_invalidation_and_recovery() -> Result<()> {
    let dir = Scratch::new();
    let input = dir.0.join("test.dex");
    let cache = dir.0.join("cache");
    fs::write(&input, assemble(&[BASE, CHILD])?)?;
    let mut job = Job::default();
    let (first, hit) = job.navigation_cached(&input, &cache)?;
    assert!(!hit);
    let (second, hit) = job.navigation_cached(&input, &cache)?;
    assert!(hit);
    assert_eq!(first.definition(START), second.definition(START));
    assert_eq!(second.callers(RUN), [START]);
    assert_eq!(second.descendants("Ldemo/Base;"), ["Ldemo/Child;"]);
    let saved = fs::read_dir(&cache)?.next().unwrap()?.path();
    fs::write(saved, b"broken")?;
    assert!(!job.navigation_cached(&input, &cache)?.1);
    assert!(job.navigation_cached(&input, &cache)?.1);
    fs::write(&input, assemble(&[BASE])?)?;
    let (third, hit) = job.navigation_cached(&input, &cache)?;
    assert!(!hit);
    assert!(third.definition(START).is_none());
    Ok(())
}

#[test]
fn undo_redo_tracks_saved_revision_and_utf8() -> Result<()> {
    use pulse_dex::SmaliBuffer;
    let mut doc = SmaliBuffer::new("Test 🌿".into(), 4096);
    assert!(doc.replace(5..6, "A").is_err());
    assert!(!doc.is_dirty());
    doc.replace(5..9, "Я")?;
    doc.mark_saved();
    assert_eq!(doc.undo(), Some(5..9));
    assert_eq!(doc.text(), "Test 🌿");
    assert!(doc.is_dirty());
    assert_eq!(doc.redo(), Some(5..7));
    assert!(!doc.is_dirty());
    doc.undo();
    doc.replace(5..9, "new")?;
    assert!(doc.is_dirty());
    assert_eq!(doc.redo(), None);
    let mut small = SmaliBuffer::new(String::new(), 0);
    small.replace(0..0, "kept")?;
    assert_eq!(small.undo(), None);
    assert_eq!(small.text(), "kept");
    assert!(small.is_dirty());
    Ok(())
}
