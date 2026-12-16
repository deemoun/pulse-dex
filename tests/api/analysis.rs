// SPDX-License-Identifier: GPL-3.0-only
use super::{A, B, Scratch};
use pulse_dex::{
    BuildOptions, CancellationToken, Change, DexFile, Error, Job, Phase, Result, Scope, assemble,
};
use std::fs;

const DEMO: &str = r#".class public Ldemo/Example;
.super Ljava/lang/Object;
.source "Welcome.java"

.method public static greet()Ljava/lang/String;
    .locals 1
    const-string v0, "Welcome"
    return-object v0
.end method

.method public static greet(I)V
    .locals 0
    return-void
.end method
"#;

#[test]
fn class_method_literal_and_line() -> Result<()> {
    let dir = Scratch::new();
    let input = dir.0.join("demo.dex");
    fs::write(&input, assemble(&[DEMO])?)?;
    let text = DexFile::open(&input)?.smali_at(0)?;
    for (scope, query, count) in [
        (Scope::Class, "Example", 1),
        (Scope::Method, "greet", 2),
        (Scope::Method, "greet(I)", 1),
        (Scope::String, "Welcome", 1),
        (Scope::String, "const-string", 0),
        (Scope::Line, "Welcome", 2),
        (Scope::Line, "welcome", 0),
    ] {
        let mut hits = Vec::new();
        Job::default().search(&input, scope, query, |h| {
            hits.push(h);
            Ok(())
        })?;
        assert_eq!(hits.len(), count, "{scope:?} {query}");
        for h in hits {
            assert_eq!(h.class, "Ldemo/Example;");
            assert_eq!(h.index, 0);
            assert!(text.lines().nth(h.line - 1).unwrap().contains(&h.text));
            if scope == Scope::String {
                assert_eq!(h.method.as_deref(), Some("greet()Ljava/lang/String;"));
            }
        }
    }
    assert!(
        Job::default()
            .search(&input, Scope::Class, "", |_| Ok(()))
            .is_err()
    );
    Ok(())
}

#[test]
fn overloads_fields_and_class_changes() -> Result<()> {
    let dir = Scratch::new();
    let old = dir.0.join("old.dex");
    let new = dir.0.join("new.dex");
    fs::write(&old, assemble(&[DEMO, A, B])?)?;
    let changed = DEMO
        .replace("\"Welcome\"", "\"Hello\"")
        .replace("greet(I)V", "other(I)V");
    let field = format!("{A}.field public number:I\n");
    fs::write(
        &new,
        assemble(&[&changed, &field, &A.replace("demo/A", "demo/C")])?,
    )?;
    let mut job = Job::default();
    assert!(job.diff(&old, &old)?.is_empty());
    let diff = job.diff(&old, &new)?;
    assert_eq!(diff.len(), 4);
    assert_eq!(diff[0].change, Change::Modified);
    assert!(diff[0].methods.is_empty());
    assert_eq!(diff[1].change, Change::Removed);
    assert_eq!(diff[2].change, Change::Added);
    assert_eq!(
        diff[3].methods["greet()Ljava/lang/String;"],
        Change::Modified
    );
    assert_eq!(diff[3].methods["greet(I)V"], Change::Removed);
    assert_eq!(diff[3].methods["other(I)V"], Change::Added);
    Ok(())
}

#[test]
fn cancel_from_another_thread_and_between_batches() -> Result<()> {
    let dir = Scratch::new();
    let input = dir.0.join("large.dex");
    let sources: Vec<_> = (0..513)
        .map(|i| A.replace("demo/A", &format!("demo/A{i}")))
        .collect();
    fs::write(&input, assemble(&sources)?)?;
    let token = CancellationToken::default();
    let worker = token.clone();
    let (send, recv) = std::sync::mpsc::sync_channel(0);
    let (resume, wait) = std::sync::mpsc::sync_channel(0);
    std::thread::scope(|s| {
        let handle = s.spawn(|| {
            Job::new(worker, move |p| {
                if p.completed > 0 {
                    send.send(p).unwrap();
                    wait.recv().unwrap();
                }
            })
            .search(&input, Scope::Line, ".class", |_| Ok(()))
        });
        let event = recv.recv().unwrap();
        assert_eq!(
            (event.phase, event.completed, event.total),
            (Phase::Search, 64, 513)
        );
        token.cancel();
        resume.send(()).unwrap();
        assert!(matches!(handle.join().unwrap(), Err(Error::Cancelled)));
    });
    let token = CancellationToken::default();
    let mut job = Job::new(token.clone(), |p| {
        if p.completed > 0 {
            token.cancel()
        }
    });
    let out = dir.0.join("out");
    assert!(matches!(job.decode(&input, &out), Err(Error::Cancelled)));
    assert_eq!(fs::read_dir(&out)?.count(), 257);
    assert!(matches!(job.diff(&input, &input), Err(Error::Cancelled)));
    Ok(())
}

#[test]
fn cancel_build_before_write() -> Result<()> {
    let dir = Scratch::new();
    let dest = dir.0.join("out.dex");
    fs::write(dir.0.join("A.smali"), A)?;
    let token = CancellationToken::default();
    let mut job = Job::new(token.clone(), |p| {
        assert_eq!(p.phase, Phase::Build);
        if p.completed == 4 {
            token.cancel();
        }
    });
    assert!(matches!(
        job.build(&BuildOptions::default(), &dir.0, &dest),
        Err(Error::Cancelled)
    ));
    assert!(!dest.exists());
    Job::default().build(&BuildOptions::default(), &dir.0, &dest)?;
    assert_eq!(DexFile::open(dest)?.classes(), ["Ldemo/A;"]);
    Ok(())
}

#[cfg(feature = "apk")]
#[test]
fn multidex_moves_duplicate_and_edited_apk() -> Result<()> {
    let dir = Scratch::new();
    let old = dir.0.join("old.apk");
    let new = dir.0.join("new.apk");
    let a = assemble(&[A])?;
    let demo = assemble(&[DEMO])?;
    let write = |x: &[u8], y: &[u8]| {
        fs::write(
            &new,
            super::apk::archive(&[("classes2.dex", y), ("classes.dex", x)]),
        )
    };
    write(&demo, &a)?;
    fs::copy(&new, &old)?;
    write(&a, &demo)?;
    let mut job = Job::default();
    assert!(job.diff(&old, &new)?.is_empty());
    let mut hits = Vec::new();
    job.search(&new, Scope::String, "Welcome", |h| {
        hits.push(h);
        Ok(())
    })?;
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].dex, "classes2.dex");
    assert_eq!(hits[0].index, 1);
    let out = dir.0.join("out");
    job.decode(&new, &out)?;
    assert!(out.join("smali_classes2/dex-version").exists());
    write(&a, &assemble(&[DEMO.replace("Welcome", "Hello")])?)?;
    let diff = job.diff(&old, &new)?;
    assert_eq!(diff.len(), 1);
    assert_eq!(diff[0].before, Some(("classes.dex".into(), 0)));
    assert_eq!(diff[0].after, Some(("classes2.dex".into(), 1)));
    assert_eq!(diff[0].methods.len(), 1);
    #[cfg(feature = "cli")]
    {
        let bin = env!("CARGO_BIN_EXE_pulse-dex");
        let diff = std::process::Command::new(bin)
            .arg("diff")
            .arg(&old)
            .arg(&new)
            .output()?;
        assert!(diff.status.success());
        assert!(String::from_utf8_lossy(&diff.stdout).contains("greet()Ljava/lang/String;"));
        let hits = std::process::Command::new(bin)
            .arg("search")
            .arg(&new)
            .args(["string", "Hello"])
            .output()?;
        assert!(hits.status.success());
        assert!(String::from_utf8_lossy(&hits.stdout).contains("classes2.dex"));
    }
    write(&a, &a)?;
    assert!(matches!(
        job.diff(&old, &new),
        Err(Error::DuplicateClass(_))
    ));
    Ok(())
}
