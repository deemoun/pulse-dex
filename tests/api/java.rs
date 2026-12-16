// SPDX-License-Identifier: GPL-3.0-only
use pulse_dex::{DexFile, Error, Result, assemble, java_view};

const COUNT: &str = r#".class public final Ldemo/Counter;
.super Ljava/lang/Object;
.field public count:I
.method public static sum(I)I
    .locals 2
    const/4 v0, 0
    const/4 v1, 0
    :again
    if-ge v0, p0, :done
    add-int/2addr v1, v0
    add-int/lit8 v0, v0, 1
    goto :again
    :done
    return v1
.end method
"#;

#[test]
fn loop_and_mapping_from_dex() -> Result<()> {
    let dex = DexFile::from_vec(assemble(&[COUNT])?)?;
    let view = dex.java_at(0)?;
    let smali = dex.smali_at(0)?;
    assert_eq!(view, java_view(&smali)?);
    assert!(
        view.text.contains("public static int sum(int arg0)"),
        "{}",
        view.text
    );
    assert!(view.text.contains("while (v0 < arg0) {"), "{}", view.text);
    assert!(view.text.contains("v1 += v0;"));
    assert!(view.unsupported.is_empty());
    for (i, line) in view.text.lines().enumerate() {
        let source = smali
            .lines()
            .nth(view.smali_line(i + 1).unwrap() - 1)
            .unwrap();
        if line.contains("while") {
            assert!(source.contains("if-ge"));
        }
    }
    assert_eq!(view.smali_line(0), None);
    assert_eq!(view.smali_line(view.text.lines().count() + 1), None);
    assert!(matches!(dex.java_at(1), Err(Error::ClassIndex(1))));
    Ok(())
}

#[test]
fn branch_loop_overloads_and_names() -> Result<()> {
    let view = java_view(
        r#".class public Ldemo/Math;
.super Ljava/lang/Object;
.method public static choose(I)I
    .locals 1
    .param p0, "limit"
    .local v0, "total":I
    if-lez p0, :neg
    const/4 v0, 1
    goto :done
    :neg
    const/4 v0, -1
    :done
    return v0
.end method
.method public static choose(II)V
    .locals 0
    :again
    sub-int/2addr p0, p1
    if-gtz p0, :again
    return-void
.end method
"#,
    )?;
    for expected in [
        "int choose(int limit)",
        "if (limit > 0) {",
        "} else {",
        "total = -1;",
        "return total;",
        "do {",
        "} while (arg0 > 0);",
    ] {
        assert!(view.text.contains(expected), "{expected}\n{}", view.text);
    }
    assert!(!view.text.contains("goto"));
    Ok(())
}

#[test]
fn calls_wide_arrays_and_fields() -> Result<()> {
    let view = java_view(
        r#".class public Ldemo/Test;
.super Ljava/lang/Object;
.implements Ljava/lang/Runnable;
.field public name:Ljava/lang/String;
.method public constructor <init>()V
    .locals 0
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public static work(JI[Ljava/lang/String;)I
    .registers 6
    invoke-static/range {p0 .. p2}, Ldemo/Util;->read(JI)I
    .line 14
    move-result v0
    aget-object v1, v5, v0
    invoke-virtual {v1}, Ljava/lang/String;->length()I
    move-result v0
    return v0
.end method
.method public run()V
    .locals 2
    new-instance v0, Ldemo/Item;
    const-string v1, "a, b"
    invoke-direct {v0, v1}, Ldemo/Item;-><init>(Ljava/lang/String;)V
    iput-object v1, p0, Ldemo/Test;->name:Ljava/lang/String;
    return-void
.end method
"#,
    )?;
    for expected in [
        "implements java.lang.Runnable",
        "public Test()",
        "super();",
        "v0 = demo.Util.read(arg0, arg1);",
        "v1 = arg2[v0];",
        "return v1.length();",
        "v0 = new demo.Item(v1);",
        r#"v1 = "a, b";"#,
        "this.name = v1;",
    ] {
        assert!(view.text.contains(expected), "{expected}\n{}", view.text);
    }
    assert!(view.unsupported.is_empty());
    Ok(())
}

#[test]
fn ambiguous_flow_and_malformed_input() -> Result<()> {
    let view = java_view(
        ".class public LX;\n.method public static f(I)V\n    if-eqz p0, :end\n    if-ltz p0, :end\n    monitor-enter p0\n:end\nreturn-void\n.end method\n",
    )?;
    assert_eq!(view.unsupported, [5]);
    assert!(view.text.contains("// smali: monitor-enter p0"));
    assert_eq!(view.text.matches("goto end;").count(), 2);
    assert!(java_view("").is_err());
    assert!(java_view(".class public LX;\n.method public foo(I)V").is_err());
    assert!(java_view(".class public LX;\n.method public foo([)V\n.end method").is_err());
    Ok(())
}

#[cfg(feature = "apk")]
#[test]
fn multidex_browser_and_cli() -> Result<()> {
    use pulse_dex::{ApkBrowser, ApkFile};
    let bytes = super::apk::archive(&[
        ("classes.dex", &assemble(&[super::A])?),
        ("classes2.dex", &assemble(&[COUNT])?),
    ]);
    let mut browser = ApkBrowser::from_bytes(&bytes)?;
    let view = browser.java_at(1)?;
    assert_eq!(view, ApkFile::from_bytes(&bytes)?.java_at(1)?);
    assert!(view.text.contains("class Counter"));
    #[cfg(feature = "cli")]
    {
        let dir = super::Scratch::new();
        let path = dir.0.join("input.apk");
        let out = dir.0.join("Counter.java");
        std::fs::write(&path, bytes)?;
        let run = || {
            std::process::Command::new(env!("CARGO_BIN_EXE_pulse-dex"))
                .arg("java:1")
                .arg(&path)
                .arg(&out)
                .output()
        };
        assert!(run()?.status.success());
        assert!(!run()?.status.success());
        assert_eq!(std::fs::read_to_string(&out)?, view.text);
    }
    Ok(())
}

#[test]
fn packed_sparse_and_array_data() -> Result<()> {
    let view = java_view(
        r#".class public LX;
.method public static f(I)V
.locals 2
packed-switch p0, :table
sparse-switch p0, :other
filled-new-array {p0, p0}, [I
move-result-object v0
fill-array-data v0, :values
:a
return-void
:b
return-void
:table
.packed-switch 0xffffffff
:a
:b
.end packed-switch
:other
.sparse-switch
0x2a -> :b
.end sparse-switch
:values
.array-data 0x4
1 2
.end array-data
.end method"#,
    )?;
    for expected in [
        "switch (arg0)",
        "case -1: goto a;",
        "case 0: goto b;",
        "case 42: goto b;",
        "v0 = new int[] { arg0, arg0 };",
        "fillArrayData(v0, 4, {",
        "1, 2,",
    ] {
        assert!(view.text.contains(expected), "{expected}\n{}", view.text);
    }
    assert!(view.unsupported.is_empty());
    assert_eq!(view.java_line(4), Some(3));
    assert_eq!(view.smali_line(4), Some(4));
    assert_eq!(view.java_line(0), None);
    Ok(())
}

#[test]
fn job_streams_in_order_and_cancels() -> Result<()> {
    use pulse_dex::{CancellationToken, Job, Phase};
    let tmp = super::Scratch::new();
    let path = tmp.0.join("counter.dex");
    std::fs::write(&path, assemble(&[COUNT, super::A])?)?;
    let token = CancellationToken::default();
    let mut events = vec![];
    let mut hits = vec![];
    let mut job = Job::new(token.clone(), |event| events.push(event));
    let result = job.java_views(&path, |_, index, _, view| {
        assert!(!view.text.is_empty());
        hits.push(index);
        token.cancel();
        Ok(())
    });
    drop(job);
    assert!(matches!(result, Err(Error::Cancelled)));
    assert_eq!(hits, [0]);
    assert_eq!(events[0].phase, Phase::Java);
    assert_eq!(events[0].total, 2);
    Ok(())
}

const RECOVERY: &str = include_str!("fixtures/Recovery.smali");

#[test]
fn structured_exceptions_types_and_for_survive_dex() -> Result<()> {
    let dex = DexFile::from_vec(assemble(&[RECOVERY])?)?;
    let view = dex.java_at(0)?;
    assert!(view.unsupported.is_empty(), "{}", view.text);
    for expected in [
        "catch (java.lang.NumberFormatException v1)",
        "return java.lang.Integer.parseInt(arg0);",
        "} finally {",
        "synchronized (arg0) {",
        "int v1 = 0;",
        "for (int v0 = 0; v0 < arg0; v0++)",
        "java.lang.String v0 = java.lang.Integer.toString(arg0);",
        "return arg0 + arg0;",
    ] {
        assert!(view.text.contains(expected), "{expected}\n{}", view.text);
    }
    let mut prev = 0;
    for (i, _) in view.text.lines().enumerate() {
        let line = view.smali_line(i + 1).unwrap();
        assert!(line >= prev);
        assert!(view.java_line(line).unwrap() <= i + 1);
        prev = line;
    }
    Ok(())
}

#[test]
fn mismatched_cleanup_and_locks_keep_fallbacks() -> Result<()> {
    let mismatched = RECOVERY.replace(
        "move-exception v0\n    invoke-interface {p1}",
        "move-exception v0\n    invoke-interface {p0}",
    );
    assert!(!java_view(&mismatched)?.text.contains("finally {"));
    let wrong_lock = RECOVERY.replace(
        "move-exception v0\n    monitor-exit p0",
        "move-exception v0\n    monitor-exit p1",
    );
    let view = java_view(&wrong_lock)?;
    assert!(!view.text.contains("synchronized ("));
    assert!(view.text.contains("// smali: monitor-exit p1"));
    let multiple=RECOVERY.replace(".catch Ljava/lang/NumberFormatException;",".catch Ljava/lang/Exception; { :begin .. :finish } :bad\n    .catch Ljava/lang/NumberFormatException;");
    assert!(
        java_view(&multiple)?
            .text
            .contains("// smali: .catch Ljava/lang/Exception;")
    );
    Ok(())
}

#[test]
fn branch_join_and_explicit_monitor_rethrow() -> Result<()> {
    let text = java_view(
        r#".class public Ldemo/Case;
.super Ljava/lang/Object;
.method public static work(Ljava/lang/Runnable;)V
.locals 1
:begin
invoke-interface {p0}, Ljava/lang/Runnable;->run()V
:finish
goto :join
:bad
move-exception v0
invoke-virtual {v0}, Ljava/lang/Throwable;->printStackTrace()V
:join
return-void
.catch Ljava/lang/Throwable; { :begin .. :finish } :bad
.end method
.method public static sync(Ljava/lang/Runnable;)V
.locals 1
monitor-enter p0
:begin
invoke-interface {p0}, Ljava/lang/Runnable;->run()V
monitor-exit p0
return-void
:rethrow
monitor-exit p0
:finish
throw v0
:bad
move-exception v0
goto :rethrow
.catchall { :begin .. :finish } :bad
.end method"#,
    )?
    .text;
    assert!(text.contains("catch (java.lang.Throwable v0)"), "{text}");
    assert!(text.contains("synchronized (arg0)"), "{text}");
    assert!(!text.contains("goto "));
    Ok(())
}

#[test]
fn counter_used_after_loop_stays_in_scope() -> Result<()> {
    let out = java_view(&RECOVERY.replace("return v1", "return v0"))?;
    assert!(out.text.contains("for (v0 = 0;"));
    assert!(!out.text.contains("for (int v0"));
    Ok(())
}

#[test]
fn typed_parameter_reuse_and_literal_boundaries() -> Result<()> {
    let source = r#".class public Ldemo/Test;
.super Ljava/lang/Object;
.method public work(I)V
    .locals 1
    iget-object p1, p0, Ldemo/Test;->arg0:Ldemo/IReceiver;
    if-nez p1, :ok
    new-instance p1, Ldemo/Receiver;
    invoke-direct {p1}, Ldemo/Receiver;-><init>()V
    iput-object p1, p0, Ldemo/Test;->arg0:Ldemo/IReceiver;
    :ok
    invoke-interface {p1}, Ldemo/IReceiver;->get()Ldemo/IBinder;
    move-result-object p1
    const-string v0, "arg0"
    invoke-virtual {p1, v0}, Ldemo/IBinder;->print(Ljava/lang/String;)V
    return-void
.end method"#;
    let view = java_view(source)?;
    for expected in [
        "demo.IReceiver receiver = this.arg0;",
        "if (receiver == null)",
        "this.arg0 = receiver;",
        "demo.IBinder binder = receiver.get();",
        "binder.print(v0);",
        r#"v0 = "arg0";"#,
    ] {
        assert!(view.text.contains(expected), "{expected}\n{}", view.text);
    }
    let line = view
        .text
        .lines()
        .position(|l| l.contains("binder ="))
        .unwrap();
    assert!(
        source
            .lines()
            .nth(view.smali_line(line + 1).unwrap() - 1)
            .unwrap()
            .contains("invoke-interface")
    );
    Ok(())
}

#[test]
fn kotlin_names_respect_debug_info_and_keywords() -> Result<()> {
    let source = r#".class public Ldemo/Test;
.super Ljava/lang/Object;
.method public static run(Ljava/lang/String;)V
    .locals 1
    const-string v0, "title"
    invoke-static {p0, v0}, Lkotlin/jvm/internal/Intrinsics;->checkNotNullParameter(Ljava/lang/Object;Ljava/lang/String;)V
    return-void
.end method"#;
    assert!(java_view(source)?.text.contains("String title)"));
    assert!(
        java_view(&source.replace("title", "class"))?
            .text
            .contains("String arg0)")
    );
    assert!(
        java_view(&source.replace(".locals 1", ".locals 1\n    .param p0, \"original\""))?
            .text
            .contains("String original)")
    );
    Ok(())
}

#[test]
fn shared_exit_and_nested_catches() -> Result<()> {
    let source = r#".class public Ldemo/Test;
.super Ljava/lang/Object;
.method public static run(II)V
    .locals 0
    if-eqz p0, :done
    if-eqz p1, :done
    invoke-static {}, Ldemo/Test;->work()V
    :done
    return-void
.end method"#;
    let text = java_view(source)?.text;
    assert!(
        text.contains("if ((arg0 != 0) && (arg1 != 0))") && !text.contains("goto"),
        "{text}"
    );
    let separate = source.replace(
        "    if-eqz p1",
        "    invoke-static {}, Ldemo/Test;->work()V\n    if-eqz p1",
    );
    assert!(
        java_view(&separate)?
            .text
            .contains("if (arg0 == 0) return;")
    );
    let nested = r#".class public Ldemo/Test;
.super Ljava/lang/Object;
.method public static run()V
    .locals 2
    :outer
    :inner
    invoke-static {}, Ldemo/Test;->work()V
    :stop
    goto :resume
    :first
    move-exception v0
    invoke-static {}, Ldemo/Test;->recover()V
    :resume
    invoke-static {}, Ldemo/Test;->finish()V
    :end
    return-void
    :second
    move-exception v1
    return-void
    .catch Ljava/io/IOException; { :inner .. :stop } :first
    .catch Ljava/lang/Exception; { :outer .. :end } :second
.end method"#;
    let text = java_view(nested)?.text;
    assert_eq!(text.matches("catch (").count(), 2, "{text}");
    assert!(
        java_view(&nested.replace(":outer ..", ":inner .."))?
            .text
            .contains("// smali: .catch")
    );
    Ok(())
}

#[test]
fn ssa_join_and_backedge_preserve_only_agreed_types() -> Result<()> {
    let source = r#".class public Ldemo/Test;
.super Ljava/lang/Object;
.method public static pick(ZLjava/lang/String;)V
    .locals 2
    if-eqz p0, :other
    move-object v0, p1
    goto :join
    :other
    const-string v0, "fallback"
    :join
    move-object v1, v0
    :loop
    if-eqz v1, :stop
    invoke-virtual {v1}, Ljava/lang/String;->trim()Ljava/lang/String;
    move-result-object v1
    goto :loop
    :stop
    return-void
.end method"#;
    let text = java_view(source)?.text;
    assert!(
        text.contains("if (arg0)") && text.contains("while (v1 != null)"),
        "{text}"
    );
    let mixed = source
        .replace("move-object v1, v0", "move v1, v0")
        .replace("const-string v0, \"fallback\"", "const/4 v0, 1");
    let text = java_view(&mixed)?.text;
    assert!(text.contains("while (v1 != 0)"), "{text}");
    Ok(())
}

#[test]
fn optimized_object_constructor_keeps_initialization_target() -> Result<()> {
    let source = r#".class public Ldemo/Test;
.super Ljava/lang/Object;
.method public static create()Ldemo/Box;
    .locals 1
    new-instance v0, Ldemo/Box;
    invoke-direct {v0}, Ljava/lang/Object;-><init>()V
    return-object v0
.end method"#;
    let view = java_view(source)?;
    assert!(
        view.unsupported.is_empty()
            && view
                .text
                .contains("new demo.Box() /* Object.<init> only */")
    );
    let other = java_view(&source.replace("Ljava/lang/Object;->", "Ldemo/Other;->"))?;
    assert_eq!(other.unsupported.len(), 2);
    Ok(())
}

#[test]
fn windows_smali_line_endings_produce_the_same_dex() -> Result<()> {
    let windows = RECOVERY.replace('\n', "\r\n");
    assert_eq!(assemble(&[windows.as_str()])?, assemble(&[RECOVERY])?);
    Ok(())
}
