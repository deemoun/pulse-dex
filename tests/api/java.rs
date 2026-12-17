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
        "implements Runnable",
        "public Test()",
        "super();",
        "return arg2[Util.read(arg0, arg1)].length();",
        "Item item = new Item(text);",
        r#"String text = "a, b";"#,
        "this.name = text;",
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
        "catch (NumberFormatException v1)",
        "return Integer.parseInt(arg0);",
        "} finally {",
        "synchronized (arg0) {",
        "int v1 = 0;",
        "for (int index = 0; index < arg0; index++)",
        "return Integer.toString(arg0).trim();",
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
    assert!(text.contains("catch (Throwable v0)"), "{text}");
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
        "IReceiver receiver = this.arg0;",
        "if (receiver == null)",
        "this.arg0 = receiver;",
        "IBinder binder = receiver.get();",
        r#"binder.print("arg0");"#,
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
        text.contains(r#"String text = (arg0) ? arg1 : "fallback";"#)
            && text.contains("String text1;")
            && text.contains("while (text1 != null)")
            && text.contains("text1 = text1.trim();"),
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
        view.unsupported.is_empty() && view.text.contains("new Box() /* Object.<init> only */")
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

const WALK: &str = r#".class public Ldemo/Walk;
.super Ljava/lang/Object;
.method public walk(Ldemo/Input;)V
    .locals 3
    iget-object v0, p1, Ldemo/Input;->b:Ljava/util/List;
    invoke-interface {v0}, Ljava/util/List;->iterator()Ljava/util/Iterator;
    move-result-object v0
    :top
    invoke-interface {v0}, Ljava/util/Iterator;->hasNext()Z
    move-result v1
    if-eqz v1, :done
    invoke-interface {v0}, Ljava/util/Iterator;->next()Ljava/lang/Object;
    move-result-object v1
    check-cast v1, Ldemo/Entry;
    iget-object v2, p0, Ldemo/Walk;->a:Ldemo/Output;
    iget-object v2, v2, Ldemo/Output;->g:Ljava/util/List;
    iget-object v1, v1, Ldemo/Entry;->d:Ljava/lang/Object;
    invoke-interface {v2, v1}, Ljava/util/List;->add(Ljava/lang/Object;)Z
    goto :top
    :done
    return-void
.end method
"#;

#[test]
fn enhanced_loop_and_checked_iterator_keep_mapping() -> Result<()> {
    for checked in [false, true] {
        let src = if checked {
            WALK.replace("    :top", "    check-cast v0, Ldemo/Cursor;\n    :top")
        } else {
            WALK.into()
        };
        let dex = DexFile::from_vec(assemble(&[&src])?)?;
        for s in [src, dex.smali_at(0)?] {
            let v = java_view(&s)?;
            assert!(
                v.unsupported.is_empty() && !v.text.contains("goto "),
                "{}",
                v.text
            );
            if checked {
                assert!(
                    v.text
                        .contains("Cursor iterator = (Cursor) arg0.b.iterator();")
                        && v.text.contains("while (iterator.hasNext())")
                        && v.text.contains("Entry item = (Entry) iterator.next();"),
                    "{}",
                    v.text
                );
            } else {
                assert!(v.text.contains("for (Entry item : arg0.b)"), "{}", v.text);
            }
            assert!(v.text.contains("this.a.g.add(item.d);"), "{}", v.text);
            let mut prev = 0;
            for (i, line) in v.text.lines().enumerate() {
                let n = v.smali_line(i + 1).unwrap();
                assert!(n >= prev);
                prev = n;
                if line.contains("for (") || line.contains("while (") {
                    assert!(s.lines().nth(n - 1).unwrap().contains("if-eqz"));
                }
            }
        }
    }
    Ok(())
}
#[test]
fn live_registers_and_nonstandard_iteration_keep_explicit_operations() -> Result<()> {
    for s in [
        WALK.replace(
            "return-void",
            "invoke-static {v1}, Ldemo/Log;->flag(Z)V\n    return-void",
        ),
        WALK.replace(
            "    goto :top",
            "    invoke-interface {v0}, Ljava/util/Iterator;->remove()V\n    goto :top",
        ),
        WALK.replace("next()Ljava/lang/Object;", "next()Ldemo/Entry;"),
    ] {
        let text = java_view(&s)?.text;
        assert!(
            !text.contains("for (") && text.contains(".next()") && text.contains(".hasNext()"),
            "{text}"
        );
    }
    Ok(())
}
#[test]
fn branch_to_head_does_not_execute_counter_step() -> Result<()> {
    let src = COUNT.replace(
        "    add-int/2addr",
        "    if-eqz v1, :again\n    if-ltz v1, :done\n    add-int/2addr",
    );
    let text = java_view(&src)?.text;
    assert!(
        text.contains("continue;")
            && text.contains("break;")
            && !text.contains("goto ")
            && !text.contains("for ("),
        "{text}"
    );
    Ok(())
}

#[test]
fn loop_variants_and_debug_keyword_fallback() -> Result<()> {
    let stride = RECOVERY.replace("v0, v0, 1", "v0, v0, 0x2");
    let s = java_view(&stride)?.text;
    assert!(
        s.contains("for (int index = 0; index < arg0; index += 2)") && s.contains("v1 += index;"),
        "{s}"
    );
    let reversed = COUNT.replace(
        "if-ge v0, p0, :done",
        "if-lt v0, p0, :body\n    goto :done\n    :body",
    );
    assert_eq!(java_view(&reversed)?.text, java_view(COUNT)?.text);
    let post = r#".class public Ldemo/Test;
.super Ljava/lang/Object;
.method public static poll(Ljava/util/Iterator;)V
    .locals 1
    .param p0, "switch"
    :again
    invoke-interface {p0}, Ljava/util/Iterator;->next()Ljava/lang/Object;
    invoke-interface {p0}, Ljava/util/Iterator;->hasNext()Z
    move-result v0
    if-nez v0, :again
    return-void
.end method"#;
    let s = java_view(post)?.text;
    assert!(
        s.contains("do {") && s.contains("} while (arg0.hasNext());"),
        "{s}"
    );
    let live = post.replace(
        "return-void",
        "invoke-static {v0}, Ldemo/Log;->flag(Z)V\n    return-void",
    );
    assert!(java_view(&live)?.text.contains("v0 = arg0.hasNext();"));
    Ok(())
}

#[test]
fn generated_names_do_not_shadow_debug_names_or_change_literals() -> Result<()> {
    let source = WALK
        .replace(".locals 3", ".locals 3\n    .param p1, \"item\"")
        .replace(
            "    goto :top",
            "    const-string v2, \"v1.item\"\n    goto :top",
        );
    let s = java_view(&source)?.text;
    assert!(
        s.contains("for (Entry item2 : item.b)")
            && s.contains("item2.d")
            && s.contains("\"v1.item\""),
        "{s}"
    );
    Ok(())
}

#[test]
fn raw_list_traversal_and_static_factory_are_distinct() -> Result<()> {
    let src = include_str!("Traversal.smali");
    let dex = DexFile::from_vec(assemble(&[src])?)?;
    let text = dex.java_at(0)?.text;
    assert!(
        text.contains("for (Object item : arg0)") && text.contains("arg1.add(item);"),
        "{text}"
    );
    let factory = src.replace(
        "invoke-interface {p0}, Ljava/util/List;->iterator",
        "invoke-static {}, Ldemo/Factory;->iterator",
    );
    let s = java_view(&factory)?.text;
    assert!(
        !s.contains("for (") && s.contains("Factory.iterator()"),
        "{s}"
    );
    Ok(())
}

// Public API regressions for the second 1.1 readability pass.
fn snippet(body: &str) -> Result<pulse_dex::JavaView> {
    let src = format!(
        ".class public Ldemo/Example;\n.super Ljava/lang/Object;\n.method public static run(I)V\n.locals 5\n{body}\n.end method"
    );
    let view = java_view(&src)?;
    let mut prev = 0;
    for i in 1..=view.text.lines().count() {
        let n = view.smali_line(i).unwrap();
        assert!(n >= prev && n <= src.lines().count(), "{}", view.text);
        prev = n;
    }
    Ok(view)
}

#[test]
fn ordered_catches_and_shared_cleanup_join() -> Result<()> {
    let block = r#":a
invoke-static {}, Ldemo/Test;->work()V
:b
goto :done
:first
move-exception v0
invoke-static {v0}, Ldemo/Test;->log(Ljava/lang/Throwable;)V
goto :done
:second
move-exception v1
throw v1
:done
return-void
.catch Ljava/io/IOException; { :a .. :b } :first
.catch Ljava/lang/IllegalStateException; { :a .. :b } :second"#;
    let v = snippet(block)?;
    assert!(
        v.unsupported.is_empty()
            && v.text.contains("catch (IOException v0)")
            && v.text.contains("catch (IllegalStateException v1)"),
        "{}",
        v.text
    );
    let shared = block
        .replace("goto :done\n:second\nmove-exception v1\nthrow v1\n", "")
        .replace("} :second", "} :first");
    assert!(
        snippet(&shared)?
            .text
            .contains("catch (IOException | IllegalStateException v0)")
    );
    let cleanup = r#":a
invoke-static {}, Ldemo/Test;->work()V
:b
invoke-static {}, Ldemo/Test;->clean()V
goto :done
:bad
move-exception v0
invoke-static {}, Ldemo/Test;->clean()V
throw v0
:done
invoke-static {}, Ldemo/Test;->after()V
return-void
.catchall { :a .. :b } :bad"#;
    let v = snippet(cleanup)?;
    assert!(
        v.text.contains("finally {")
            && v.text.matches("clean();").count() == 1
            && v.text.contains("after();"),
        "{}",
        v.text
    );
    assert!(
        !snippet(&cleanup.replacen("clean", "other", 1))?
            .text
            .contains("finally {")
    );
    let ignored = snippet(
        ":a\ninvoke-static {}, Ldemo/X;->run()V\n:b\nreturn-void\n.catch Ljava/io/IOException; { :a .. :b } :b",
    )?;
    assert!(ignored.text.contains("catch (IOException ignored)"));
    Ok(())
}

#[test]
fn guarded_monitor_release_and_early_returns() -> Result<()> {
    let body = r#"const-class v0, Ldemo/Lock;
monitor-enter v0
:a
invoke-static {}, Ldemo/Test;->run()V
monitor-exit v0
:b
return-void
:release
monitor-exit v0
:c
throw v1
:bad
move-exception v1
goto :release
.catchall { :a .. :b } :bad
.catchall { :release .. :c } :bad"#;
    for source in [
        body.to_owned(),
        body.replace(":b\nreturn-void", "return-void")
            .replace(
                "invoke-static {}, Ldemo/Test;->run()V",
                "if-eqz p0, :other\nmonitor-exit v0\nreturn-void\n:other\nconst/4 v2, 1",
            )
            .replace(":b } :bad\n.catchall { :release .. :c", ":c"),
    ] {
        let v = snippet(&source)?;
        assert!(
            v.unsupported.is_empty() && v.text.contains("synchronized (v0)"),
            "{}",
            v.text
        );
        for broken in [
            source.replacen("monitor-exit v0", "monitor-exit v2", 1),
            source.replace(":a\n", ":a\nmove-object v0, v3\n"),
        ] {
            assert!(
                !snippet(&broken)?.text.contains("synchronized ("),
                "{broken}"
            );
        }
    }
    Ok(())
}

#[test]
fn private_switch_blocks_shared_keys_and_join() -> Result<()> {
    let body = r#"sparse-switch p0, :table
const/4 v0, 0
goto :done
:a
const/4 v0, 1
goto :done
:b
const/4 v0, 2
:done
return-void
:table
.sparse-switch
-3 -> :a
2 -> :a
7 -> :b
.end sparse-switch"#;
    let v = snippet(body)?;
    for label in ["case -3:", "case 2:", "case 7:", "default:", "break;"] {
        assert!(v.text.contains(label), "{}", v.text)
    }
    assert!(!v.text.contains("goto "));
    let foreign = snippet(&format!("if-eqz p0, :a\n{body}"))?;
    assert!(foreign.text.contains("case -3: goto a;"));
    let packed = snippet(
        "packed-switch p0, :t\nreturn-void\n:x\nreturn-void\n:t\n.packed-switch 1\n:x\n.end packed-switch",
    )?;
    assert!(packed.text.contains("case 1:") && !packed.text.contains("goto "));
    Ok(())
}

#[test]
fn types_conditional_and_kotlin_calls() -> Result<()> {
    let src = r#".class public Ldemo/Example;
.super Ljava/lang/Object;
.method public static run([Ljava/lang/String;I)V
.locals 5
move-object v0, p0
aget-object v1, v0, p1
invoke-static {v1, v1}, Lkotlin/jvm/internal/Intrinsics;->areEqual(Ljava/lang/Object;Ljava/lang/Object;)Z
move-result v2
if-eqz v2, :other
const-string v3, "yes"
goto :done
:other
const-string v3, "no"
:done
invoke-static {v1, v3}, Lkotlin/jvm/internal/Intrinsics;->stringPlus(Ljava/lang/String;Ljava/lang/Object;)Ljava/lang/String;
move-result-object v4
return-void
.end method"#;
    let text = java_view(src)?.text;
    for expected in [
        "String text = arg0[arg1];",
        r#"String text2 = (java.util.Objects.equals(text, text)) ? "yes" : "no";"#,
        "String.valueOf((Object) text) + text2",
    ] {
        assert!(text.contains(expected), "{text}")
    }
    let other = src.replace(
        "Ljava/lang/Object;Ljava/lang/Object;",
        "Ljava/lang/Float;Ljava/lang/Float;",
    );
    assert!(java_view(&other)?.text.contains("Intrinsics.areEqual"));
    assert!(
        !java_view(&src.replace("const-string v3, \"yes\"", "const-string v4, \"yes\""))?
            .text
            .contains(" ? ")
    );
    Ok(())
}

#[test]
fn constructors_use_verified_ancestry_and_range_operands() -> Result<()> {
    let src = r#".class public Ldemo/Factory;
.super Ljava/lang/Object;
.method public static make()Ldemo/Child;
.locals 4
new-instance v1, Ldemo/Child;
invoke-static/range {v2 .. v3}, Ldemo/Factory;->prepare(II)V
invoke-direct {v1}, Ldemo/Base;-><init>()V
return-object v1
.end method"#;
    let child = ".class public Ldemo/Child;\n.super Ldemo/Base;\n";
    let dex = DexFile::from_vec(assemble(&[src, child])?)?;
    let i = dex
        .classes()
        .iter()
        .position(|c| c == "Ldemo/Factory;")
        .unwrap();
    let v = dex.java_at(i)?;
    assert!(
        v.text.contains("new Child() /* demo.Base.<init> only */"),
        "{}",
        v.text
    );
    assert!(!java_view(src)?.unsupported.is_empty());
    let same = src.replace("Ldemo/Base;", "Ldemo/Child;");
    assert!(java_view(&same)?.unsupported.is_empty());
    assert!(
        !java_view(
            &same
                .replace("v2 .. v3", "v0 .. v2")
                .replace("prepare(II)", "prepare(III)")
        )?
        .unsupported
        .is_empty()
    );
    Ok(())
}

#[test]
fn typed_finally_requires_identical_cleanup_on_all_paths() -> Result<()> {
    let body = r#":a
invoke-static {}, Ldemo/X;->work()V
:b
invoke-static {}, Ldemo/X;->cleanup()V
goto :done
:handler
move-exception v0
:start
invoke-static {v0}, Ldemo/X;->log(Ljava/lang/Throwable;)V
:end
invoke-static {}, Ldemo/X;->cleanup()V
goto :done
:finally
move-exception v1
invoke-static {}, Ldemo/X;->cleanup()V
throw v1
:done
return-void
.catch Ljava/io/IOException; { :a .. :b } :handler
.catchall { :a .. :b } :finally
.catchall { :start .. :end } :finally"#;
    let v = snippet(body)?;
    assert!(
        v.unsupported.is_empty()
            && v.text.contains("catch (IOException v0)")
            && v.text.contains("finally {")
            && v.text.matches("cleanup();").count() == 1,
        "{}",
        v.text
    );
    for broken in [
        body.replacen("cleanup()", "different()", 1),
        body.replace("throw v1", "throw v0"),
        body.replace(":start .. :end", ":a .. :end"),
    ] {
        let v = snippet(&broken)?;
        assert!(
            !v.text.contains("finally {") && !v.unsupported.is_empty(),
            "{}",
            v.text
        );
    }
    Ok(())
}

#[test]
fn kotlin_check_keeps_live_message_and_exact_helper() -> Result<()> {
    let src = r#"const-string v0, "name"
invoke-static {p0, v0}, Lkotlin/jvm/internal/Intrinsics;->checkNotNullExpressionValue(Ljava/lang/Object;Ljava/lang/String;)V
return-void"#;
    let v = snippet(src)?;
    assert!(
        v.text
            .contains(r#"Intrinsics.checkNotNullExpressionValue(arg0, "name");"#),
        "{}",
        v.text
    );
    let live = snippet(&src.replace(
        "return-void",
        "invoke-static {v0}, Ldemo/X;->use(Ljava/lang/String;)V\nreturn-void",
    ))?;
    assert!(
        live.text
            .contains("checkNotNullExpressionValue(arg0, text);")
    );
    Ok(())
}

// Readability transformations must preserve origin links and evaluation order.
#[test]
fn imports_generics_and_conservative_view() -> Result<()> {
    use pulse_dex::{JavaStyle, java_view_with_style};
    let src = r#".class public Ldemo/Names;
.super Ljava/lang/Object;
.annotation system Ldalvik/annotation/Signature;
 value = {"<T:Ljava/lang/Object;>Ljava/lang/Object;"}
.end annotation
.field public names:Ljava/util/List;
.annotation system Ldalvik/annotation/Signature;
 value = {"Ljava/util/List<", "Ljava/lang/String;", ">;"}
.end annotation
.end field
.field public a:Lone/Key;
.field public b:Ltwo/Key;
.method public abstract map(Ljava/util/List;)Ljava/util/List;
.annotation system Ldalvik/annotation/Signature;
 value = {"<U:Ljava/lang/Number;>(Ljava/util/List<+TU;>;)Ljava/util/List<TU;>;"}
.end annotation
.end method
.method public static literal()Ljava/lang/String;
.locals 1
const-string v0, "java.util.List"
return-object v0
.end method"#;
    let v = java_view(src)?;
    for part in [
        "class Names<T>",
        "import java.util.List;",
        "List<String> names;",
        "one.Key a;",
        "two.Key b;",
        "<U extends Number> List<U> map(List<? extends U> arg0)",
        r#"return "java.util.List";"#,
    ] {
        assert!(v.text.contains(part), "missing {part}\n{}", v.text);
    }
    assert!(!v.text.contains("import one.Key"));
    let line = v.text.lines().position(|s| s.contains(" map(")).unwrap() + 1;
    let n = v.smali_line(line).unwrap();
    assert!(src.lines().nth(n - 1).unwrap().starts_with(".method"));
    assert_eq!(v.java_line(n), Some(line));
    let compact = java_view_with_style(src, JavaStyle::Conservative)?;
    assert!(compact.text.contains("java.util.List names;") && !compact.text.contains("import "));
    let bad = src.replace("Ljava/util/List<\",", "Ljava/util/Set<\",");
    assert!(java_view(&bad)?.text.contains("List names;"));
    Ok(())
}
#[test]
fn chain_and_concat_do_not_duplicate_calls() -> Result<()> {
    let src = r#".class public Ldemo/Test;
.super Ljava/lang/Object;
.method public static chain(Ldemo/User;)Ljava/lang/String;
.locals 1
invoke-virtual {p0}, Ldemo/User;->getProfile()Ldemo/Profile;
move-result-object v0
invoke-virtual {v0}, Ldemo/Profile;->getName()Ljava/lang/String;
move-result-object v0
return-object v0
.end method
.method public static greet(Ljava/lang/String;)Ljava/lang/String;
.locals 2
new-instance v0, Ljava/lang/StringBuilder;
invoke-direct {v0}, Ljava/lang/StringBuilder;-><init>()V
const-string v1, "Hello "
invoke-virtual {v0, v1}, Ljava/lang/StringBuilder;->append(Ljava/lang/String;)Ljava/lang/StringBuilder;
move-result-object v0
invoke-virtual {v0, p0}, Ljava/lang/StringBuilder;->append(Ljava/lang/String;)Ljava/lang/StringBuilder;
invoke-virtual {v0}, Ljava/lang/StringBuilder;->toString()Ljava/lang/String;
move-result-object v0
return-object v0
.end method"#;
    for v in [
        java_view(src)?,
        DexFile::from_vec(assemble(&[src])?)?.java_at(0)?,
    ] {
        assert!(
            v.text.contains("return arg0.getProfile().getName();")
                && v.text.contains(r#"return "Hello " + arg0;"#),
            "{}",
            v.text
        );
        assert_eq!(v.text.matches("getProfile()").count(), 1);
    }
    let sink=src.replace("greet(Ljava/lang/String;)Ljava/lang/String;","greet(Ljava/lang/String;)V")
       .replace("->toString()Ljava/lang/String;\nmove-result-object v0\nreturn-object v0","->toString()Ljava/lang/String;\nmove-result-object v0\ninvoke-static {v0}, Ldemo/Out;->print(Ljava/lang/String;)V\nreturn-void");
    let out = java_view(&sink)?;
    assert!(
        !out.text.contains("new StringBuilder(")
            && out.text.contains(r#""Hello " + arg0"#)
            && out.text.matches("print(").count() == 1,
        "{}",
        out.text
    );
    let chained = sink.replace(
        "invoke-virtual {v0}, Ljava/lang/StringBuilder;->toString()",
        "move-result-object v0\ninvoke-virtual {v0}, Ljava/lang/StringBuilder;->toString()",
    );
    let view = java_view(&chained)?;
    assert!(
        view.text.contains(r#""Hello " + arg0"#) && !view.text.contains("new StringBuilder("),
        "{}",
        view.text
    );
    let keep = src.replace("append(Ljava/lang/String;)", "append([C)");
    assert!(java_view(&keep)?.text.contains(".append("));
    Ok(())
}
#[test]
fn forward_guards_early_return_and_boolean_type() -> Result<()> {
    let src = r#".class public Ldemo/Check;
.super Ljava/lang/Object;
.method public static check(Z)V
.locals 0
if-eqz p0, :end
invoke-static {}, Ldemo/T;->one()V
invoke-static {}, Ldemo/T;->two()V
invoke-static {}, Ldemo/T;->three()V
:end
return-void
.end method
.method public static truth()Z
.locals 1
const/4 v0, 1
return v0
.end method"#;
    let v = java_view(src)?;
    assert!(
        v.text.contains("return true;") && v.text.contains("if (!(arg0)) return;"),
        "{}",
        v.text
    );
    let multi = src.replace("->two()V", "->two()V\nif-eqz p0, :end");
    let v = java_view(&multi)?;
    assert!(!v.text.contains("goto "), "{}", v.text);
    assert!(
        java_view(&src.replace("truth()Z", "truth()I"))?
            .text
            .contains("return 1;")
    );
    Ok(())
}
#[test]
fn lambda_forwarder_requires_a_single_matching_sam() -> Result<()> {
    let src = r#".class public final synthetic Ldemo/Task$$ExternalSyntheticLambda0;
.super Ljava/lang/Object;
.implements Ljava/lang/Runnable;
.method public final run()V
.locals 0
invoke-static {}, Ldemo/Target;->go()V
return-void
.end method"#;
    let v = java_view(src)?;
    assert!(
        v.text.contains("// Lambda: () -> demo.Target.go()"),
        "{}",
        v.text
    );
    let captured = src.replace("invoke-static {}, Ldemo/Target;->go()V",
        "iget-object p0, p0, Ldemo/Task$$ExternalSyntheticLambda0;->f$0:Ljava/lang/Object;\ninvoke-static {p0}, Ldemo/Target;->go(Ljava/lang/Object;)V");
    let v = java_view(&captured)?;
    assert!(
        v.text.contains("// Lambda: () -> demo.Target.go(this.f$0)"),
        "{}",
        v.text
    );
    assert!(
        !java_view(&src.replace("Runnable", "Comparable"))?
            .text
            .contains("// Lambda:")
    );
    Ok(())
}
#[test]
fn local_versions_and_ordered_expressions() -> Result<()> {
    let src = r#".class public Ldemo/Values;
.super Ljava/lang/Object;
.method public static calc(II)I
.locals 1
add-int v0, p0, p1
mul-int v0, v0, p0
sub-int v0, v0, p1
return v0
.end method
.method public static repeat()V
.locals 1
invoke-static {}, Ldemo/T;->first()I
move-result v0
invoke-static {v0}, Ldemo/T;->use(I)V
invoke-static {}, Ldemo/T;->second()I
move-result v0
invoke-static {v0}, Ldemo/T;->use(I)V
return-void
.end method"#;
    let view = java_view(src)?;
    assert!(
        view.text.contains("(arg0 + arg1) * arg0") && view.text.contains("use(number)"),
        "{}",
        view.text
    );
    assert_eq!(view.method_reports().len(), 2);
    assert_eq!(view.method_reports()[0].signature, "calc(II)I");
    assert_eq!(view.method_reports()[1].unsupported, 0);
    let raw = java_view(&src.replace("add-int v0, p0, p1", "unknown-op v0"))?;
    assert_eq!(raw.method_reports()[0].unsupported, 1);
    assert_eq!(raw.method_reports()[1].unsupported, 0);
    Ok(())
}

#[test]
fn capacity_builder_requires_nonnegative_capacity() -> Result<()> {
    let src = r#".class public Ldemo/Strings;
.super Ljava/lang/Object;
.method public static make(I)Ljava/lang/String;
.locals 2
new-instance v0, Ljava/lang/StringBuilder;
const/16 v1, 16
invoke-direct {v0, v1}, Ljava/lang/StringBuilder;-><init>(I)V
invoke-virtual {v0, p0}, Ljava/lang/StringBuilder;->append(I)Ljava/lang/StringBuilder;
invoke-virtual {v0}, Ljava/lang/StringBuilder;->toString()Ljava/lang/String;
move-result-object v0
return-object v0
.end method"#;
    let view = java_view(src)?;
    assert!(view.text.contains("\"\" + arg0"), "{}", view.text);
    assert!(
        java_view(&src.replace("v1, 16", "v1, -1"))?
            .text
            .contains("new StringBuilder")
    );
    Ok(())
}
#[test]
fn detached_catch_preserves_source_links_and_normal_tail() -> Result<()> {
    let src = r#".class public Ldemo/T;
.super Ljava/lang/Object;
.method public static f()V
.locals 1
:a
invoke-static {}, Ldemo/T;->work()V
:b
invoke-static {}, Ldemo/T;->after()V
return-void
:h
move-exception v0
invoke-static {v0}, Ldemo/T;->report(Ljava/lang/Exception;)V
return-void
.catch Ljava/lang/Exception; {:a .. :b} :h
.end method"#;
    let v = java_view(src)?;
    assert!(
        v.text.contains("catch (Exception v0)") && v.text.find("report(") < v.text.find("after()"),
        "{}",
        v.text
    );
    for line in [6, 8, 12] {
        let i = v.java_line(line).unwrap();
        assert_eq!(v.smali_line(i), Some(line));
    }
    let cleanup = src
        .replace(
            "invoke-static {v0}, Ldemo/T;->report(Ljava/lang/Exception;)V\nreturn-void",
            "invoke-static {}, Ldemo/T;->close()V\nthrow v0",
        )
        .replace(".catch Ljava/lang/Exception;", ".catchall")
        .replace(":b\n", ":b\ninvoke-static {}, Ldemo/T;->close()V\n");
    let v = java_view(&cleanup)?;
    assert!(
        v.text.contains("finally") && v.text.matches("close()").count() == 1,
        "{}",
        v.text
    );
    assert!(
        !java_view(&cleanup.replacen("close()", "other()", 1))?
            .text
            .contains("finally")
    );
    Ok(())
}

#[test]
fn split_synchronized_early_return() -> Result<()> {
    let body = r#"const-class v0, Ldemo/Lock;
monitor-enter v0
:a
invoke-static {}, Ldemo/T;->work()V
:b
if-eqz p0, :again
monitor-exit v0
return-void
:again
invoke-static {}, Ldemo/T;->next()V
:c
monitor-exit v0
return-void
:release
monitor-exit v0
:end
throw v1
:bad
move-exception v1
goto :release
.catchall { :a .. :b } :bad
.catchall { :again .. :c } :bad
.catchall { :release .. :end } :bad"#;
    let v = snippet(body)?;
    assert!(
        v.text.contains("synchronized") && v.unsupported.is_empty(),
        "{}",
        v.text
    );
    assert!(
        !snippet(&body.replacen("monitor-exit v0", "monitor-exit v2", 1))?
            .text
            .contains("synchronized")
    );
    Ok(())
}
#[test]
fn shared_predicate_value_must_survive_both_edges() -> Result<()> {
    let src = r#".class public Ldemo/Flags;
.super Ljava/lang/Object;
.method public static ready()Z
.locals 1
invoke-static {}, Ldemo/T;->check()Z
move-result v0
if-eqz v0, :done
invoke-static {v0}, Ldemo/T;->record(Z)V
:done
return v0
.end method"#;
    for view in [
        java_view(src)?,
        DexFile::from_vec(assemble(&[src])?)?.java_at(0)?,
    ] {
        assert_eq!(view.text.matches("check()").count(), 1);
        assert!(
            view.text.contains(" = T.check();")
                && view.text.contains("T.record(flag);")
                && view.text.contains("return flag;"),
            "{}",
            view.text
        );
    }
    Ok(())
}

#[test]
fn negative_constant_shared_exit_is_still_structured() -> Result<()> {
    let src = r#".class public Ldemo/Number;
.super Ljava/lang/Object;
.method public static sign(II)I
.locals 1
const/4 v0, -1
if-ltz p0, :negative
invoke-static {}, Ldemo/T;->notifySecond()V
if-ltz p1, :negative
const/4 v0, 1
return v0
:negative
return v0
.end method"#;
    let view = java_view(src)?;
    assert!(
        view.text.contains("return -1;") && !view.text.contains("goto "),
        "{}",
        view.text
    );
    Ok(())
}
#[test]
fn folded_expression_keeps_observable_operations() -> Result<()> {
    let src = r#".class public Ldemo/Calc;
.super Ljava/lang/Object;
.method public static run(I)I
.locals 5
const/4 v0, 3
const/4 v1, 4
mul-int v2, v0, v1
not-int v2, v2
neg-int v2, v2
move v3, v2
const/4 v4, 7
div-int v4, v4, p0
invoke-static {}, Ldemo/Hook;->tick()V
add-int/lit8 v3, v3, 2
return v3
.end method"#;
    for v in [
        java_view(src)?,
        DexFile::from_vec(assemble(&[src])?)?.java_at(0)?,
    ] {
        assert!(
            v.text.contains("return 15;")
                && v.text.contains("7 / arg0")
                && !v.text.contains("v0 = ")
                && v.text.matches("tick()").count() == 1,
            "{}",
            v.text
        );
    }
    let alias = src.replace("move v3, v2", "move v3, p0\nconst/4 p0, 5");
    let text = java_view(&alias)?.text;
    assert!(
        !text.contains("return 7;") && !text.contains("arg0 + 2"),
        "{text}"
    );
    Ok(())
}

#[test]
fn external_guard_preserves_target_after_monitor() -> Result<()> {
    let body = r#"if-eqz p0, :done
const-class v0, Ldemo/Lock;
monitor-enter v0
:a
invoke-static {}, Ldemo/Test;->run()V
monitor-exit v0
:b
if-nez p0, :done
invoke-static {}, Ldemo/Test;->other()V
if-eqz p0, :done
invoke-static {}, Ldemo/Test;->more()V
:done
return-void
:release
monitor-exit v0
:c
throw v1
:bad
move-exception v1
goto :release
.catchall { :a .. :b } :bad
.catchall { :release .. :c } :bad"#;
    let view = snippet(body)?;
    assert!(
        view.text.contains("synchronized (v0)")
            && (!view.text.contains("goto done;") || view.text.contains("done:")),
        "{}",
        view.text
    );
    Ok(())
}

#[test]
fn nested_switches_keep_external_entries() -> Result<()> {
    let body = r#"sparse-switch p0, :outerTable
goto :end
:outer
packed-switch p0, :innerTable
goto :resume
:inner
invoke-static {}, Ldemo/Test;->work()V
goto :resume
:resume
invoke-static {}, Ldemo/Test;->after()V
goto :end
:end
return-void
:innerTable
.packed-switch 0x1
:inner
.end packed-switch
:outerTable
.sparse-switch
0x1 -> :outer
.end sparse-switch"#;
    let t = snippet(body)?.text;
    assert!(
        t.matches("switch (").count() == 2 && !t.contains("goto "),
        "{t}"
    );
    let t = snippet(&format!("if-eqz p0, :inner\n{body}"))?.text;
    assert!(t.contains("inner:"), "{t}");
    Ok(())
}
#[test]
fn kotlin_long_comparison() -> Result<()> {
    let t = java_view(
        r#".class public Ldemo/Types;
.super Ljava/lang/Object;
.method public static cmp(JJ)I
.locals 1
invoke-static {p0,p1,p2,p3}, Lkotlin/jvm/internal/Intrinsics;->compare(JJ)I
move-result v0
return v0
.end method"#,
    )?
    .text;
    assert!(t.contains("Long.compare(arg0, arg1)"), "{t}");
    Ok(())
}
#[test]
fn nested_three_handlers() -> Result<()> {
    let t = snippet(
        r#":a
invoke-static {}, Ldemo/Test;->before()V
:b
invoke-static {}, Ldemo/Test;->start()V
:c
invoke-static {}, Ldemo/Test;->work()V
:ce
invoke-static {}, Ldemo/Test;->cleanup()V
goto :cr
:ch
move-exception v0
invoke-static {}, Ldemo/Test;->cleanup()V
throw v0
:cr
invoke-static {}, Ldemo/Test;->finish()V
:be
goto :br
:bh
move-exception v1
invoke-static {}, Ldemo/Test;->middle()V
:br
invoke-static {}, Ldemo/Test;->after()V
:ae
goto :ar
:ah
move-exception v2
invoke-static {}, Ldemo/Test;->outer()V
:ar
return-void
.catchall { :c .. :ce } :ch
.catch Ljava/io/IOException; { :b .. :be } :bh
.catch Ljava/lang/Exception; { :a .. :ae } :ah"#,
    )?
    .text;
    assert!(
        t.contains("finally")
            && t.matches("catch (").count() == 2
            && t.matches("cleanup()").count() == 1,
        "{t}"
    );
    Ok(())
}

#[test]
fn kotlin_lambda_ignores_erased_bridge() -> Result<()> {
    let t = java_view(
        r#".class public final Ldemo/Example$1;
.super Lkotlin/jvm/internal/Lambda;
.implements Lkotlin/jvm/functions/Function1;
.method public final invoke(Ljava/lang/String;)V
.locals 0
invoke-static {p1}, Ldemo/Test;->take(Ljava/lang/String;)V
return-void
.end method
.method public bridge synthetic invoke(Ljava/lang/Object;)Ljava/lang/Object;
.locals 0
return-object p1
.end method"#,
    )?
    .text;
    assert!(
        t.contains("// Lambda: (arg0) -> demo.Test.take(arg0)"),
        "{t}"
    );
    Ok(())
}

#[test]
fn kotlin_list_exact_overload() -> Result<()> {
    let t=snippet("const-string v0, \"x\"\ninvoke-static {v0}, Lkotlin/collections/CollectionsKt;->listOf(Ljava/lang/Object;)Ljava/util/List;\nreturn-void")?.text;
    assert!(t.contains("kotlin.collections.listOf("), "{t}");
    Ok(())
}

#[test]
fn two_typed_handlers_share_a_finally() -> Result<()> {
    let body = r#":a
invoke-static {}, Ldemo/X;->work()V
:b
invoke-static {}, Ldemo/X;->cleanup()V
goto :done
:handler
move-exception v0
:start
invoke-static {v0}, Ldemo/X;->log(Ljava/lang/Throwable;)V
:end
invoke-static {}, Ldemo/X;->cleanup()V
goto :done
:other
move-exception v2
:begin
invoke-static {v2}, Ldemo/X;->report(Ljava/lang/Throwable;)V
:stop
invoke-static {}, Ldemo/X;->cleanup()V
goto :done
:finally
move-exception v1
invoke-static {}, Ldemo/X;->cleanup()V
throw v1
:done
return-void
.catch Ljava/io/IOException; { :a .. :b } :handler
.catch Ljava/lang/RuntimeException; { :a .. :b } :other
.catchall { :a .. :b } :finally
.catchall { :start .. :end } :finally
.catchall { :begin .. :stop } :finally"#;
    let t = snippet(body)?.text;
    assert!(
        t.matches("catch (").count() == 2
            && t.contains("finally {")
            && t.matches("cleanup();").count() == 1,
        "{t}"
    );
    for changed in [
        body.replace(
            ":stop\ninvoke-static {}, Ldemo/X;->cleanup",
            ":stop\ninvoke-static {}, Ldemo/X;->different",
        ),
        body.replace(":begin .. :stop", ":start .. :end"),
        body.replace("throw v1", "throw v0"),
        body.replace("Ljava/io/IOException;", "Ljava/lang/Throwable;"),
    ] {
        assert!(!snippet(&changed)?.text.contains("finally {"));
    }
    Ok(())
}

#[test]
fn kotlin_prefix_and_numeric_builder_overloads() -> Result<()> {
    let t=java_view(r#".class public Ldemo/T;
.super Ljava/lang/Object;
.method public static render(Ljava/lang/Object;)Ljava/lang/String;
.locals 2
const-string v0, "value="
invoke-static {v0, p0}, Lkotlin/jvm/internal/Intrinsics;->stringPlus(Ljava/lang/String;Ljava/lang/Object;)Ljava/lang/String;
move-result-object v0
return-object v0
.end method
.method public static builder()Ljava/lang/String;
.locals 2
new-instance v0, Ljava/lang/StringBuilder;
invoke-direct {v0}, Ljava/lang/StringBuilder;-><init>()V
const/16 v1, 65
invoke-virtual {v0, v1}, Ljava/lang/StringBuilder;->append(C)Ljava/lang/StringBuilder;
const/4 v1, 1
invoke-virtual {v0, v1}, Ljava/lang/StringBuilder;->append(Z)Ljava/lang/StringBuilder;
invoke-virtual {v0}, Ljava/lang/StringBuilder;->toString()Ljava/lang/String;
move-result-object v0
return-object v0
.end method"#)?.text;
    assert!(
        t.contains("\"value=\" + arg0") && t.contains("(char) 65 + true"),
        "{t}"
    );
    Ok(())
}
