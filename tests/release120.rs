use pulse_dex::{BuildOptions, DexFile, assemble, verify_dex};

const CLASS: &str = r#".class public LDemo;
.super Ljava/lang/Object;

.annotation runtime LGroup;
    my_values = {
        .subannotation LChild;
            name = "one,two"
            keys = {"a", "b"}
        .end subannotation,
        .subannotation LChild;
            name = "three"
        .end subannotation
    }
    val = Infinity
    other = NaNf
.end annotation

.field public static final HIGH:C = '\udbff'

.method public static declared-synchronized preload()V
    .locals 0
    return-void
.end method
"#;

#[test]
fn annotation_arrays_and_method_flags() {
    let bytes = assemble(&[CLASS]).unwrap();
    let first = DexFile::from_bytes(&bytes).unwrap().smali_at(0).unwrap();
    for token in [
        "declared-synchronized preload()",
        "one,two",
        "three",
        "my_values",
        "Infinity",
        "NaN",
        "keys",
    ] {
        assert!(first.contains(token), "{first}");
    }
    let second = assemble(&[first.as_str()]).unwrap();
    assert_eq!(
        first,
        DexFile::from_vec(second).unwrap().smali_at(0).unwrap()
    );
}

#[test]
fn standalone_versions() {
    for version in [35, 37, 38, 39, 40, 41] {
        let mut b = BuildOptions {
            version: Some(version),
            strict: true,
        }
        .assemble(&[CLASS])
        .unwrap();
        verify_dex(&b).unwrap();
        assert_eq!(DexFile::from_bytes(&b).unwrap().version(), version);
        if version == 41 {
            assert_eq!(b[112..116], (b.len() as u32).to_le_bytes());
            assert_eq!(b[116..120], [0; 4]);
        }
        *b.last_mut().unwrap() ^= 1;
        assert!(verify_dex(&b).is_err());
    }
}

#[test]
fn partition_is_lossless() {
    let src: Vec<_> = (0..18)
        .map(|n| format!(".class public LTest{n};\n.super Ljava/lang/Object;\n"))
        .collect();
    let shards = BuildOptions::default()
        .assemble_with_limit(&src, 6)
        .unwrap();
    assert!(shards.len() > 1);
    let mut classes = std::collections::HashSet::new();
    for bytes in shards {
        for name in DexFile::index(&bytes).unwrap() {
            assert!(classes.insert(name));
        }
    }
    assert_eq!(classes.len(), 18);
}

#[cfg(feature = "apk")]
#[test]
fn ids_and_folder() {
    use pulse_dex::{ApktoolFolder, ResourceIds};
    use std::fs;
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    let xml = r#"<resources><public type="drawable" name="$avd" id="0x7f080001"/></resources>"#;
    fs::create_dir_all(p.join("res/values")).unwrap();
    fs::write(p.join("res/values/public.xml"), xml).unwrap();
    fs::write(p.join("apktool.yml"), "version: 3.0.2").unwrap();
    fs::create_dir(p.join("smali")).unwrap();
    fs::write(p.join("smali/A.smali"), CLASS).unwrap();
    let folder = ApktoolFolder::open(p).unwrap();
    assert_eq!(
        folder.resource_ids().stable_ids("org.demo").unwrap(),
        "org.demo:drawable/$avd = 0x7f080001\n"
    );
    let mut count = 0;
    folder
        .build(BuildOptions::default(), |name, data| {
            assert_eq!(name, "classes.dex");
            count += 1;
            verify_dex(data)
        })
        .unwrap();
    assert_eq!(count, 1);
    assert!(
        ResourceIds::parse(&xml.replace(
            "</resources>",
            r#"<public name="other" type="drawable" id="0x7f080001"/></resources>"#
        ))
        .is_err()
    );
}

#[test]
fn opcodes_require_correct_versions() {
    let source = r#".class public LModern;
.super Ljava/lang/Object;
.method public static type()Ljava/lang/invoke/MethodType;
.locals 1
const-method-type v0, (I)V
return-object v0
.end method
"#;
    let bytes = assemble(&[source]).unwrap();
    assert_eq!(DexFile::from_bytes(&bytes).unwrap().version(), 39);
    assert!(
        BuildOptions {
            version: Some(38),
            strict: false
        }
        .assemble(&[source])
        .is_err()
    );
    for version in [39, 40, 41] {
        let dex = BuildOptions {
            version: Some(version),
            strict: true,
        }
        .assemble(&[source])
        .unwrap();
        assert!(
            DexFile::from_vec(dex)
                .unwrap()
                .smali_at(0)
                .unwrap()
                .contains("const-method-type")
        );
    }
}

#[test]
fn kotlin_only_exact_overload() {
    let src = r#".class public LDemo;
.super Ljava/lang/Object;
.method static test(III)I
.locals 1
invoke-static {p0, p1, p2}, Lkotlin/ranges/RangesKt;->coerceIn(III)I
move-result v0
return v0
.end method
"#;
    let view = pulse_dex::java_view(src).unwrap();
    assert!(
        view.text.contains("coerceIn(arg0, arg1, arg2)"),
        "{}",
        view.text
    );
    assert!((1..=view.text.lines().count()).all(|i| view.smali_line(i).is_some()));
    assert!(
        !pulse_dex::java_view(&src.replace("Lkotlin/ranges/", "Lother/"))
            .unwrap()
            .text
            .contains("kotlin.ranges.coerceIn")
    );
}

#[test]
fn private_retry_loop() {
    let src = r#".class public LRetry;
.super Ljava/lang/Object;
.method static run()V
.locals 0
:retry
invoke-static {}, LRetry;->tick()V
goto :retry
.end method
"#;
    let code = pulse_dex::java_view(src).unwrap().text;
    assert!(
        code.contains("while (true)") && !code.contains("goto "),
        "{code}"
    );
    assert_eq!(code.matches(".tick()").count(), 1);
}

#[test]
fn range_constructor_uses_proven_copy_only() {
    let src = r#".class public LChild;
.super LParent;
.method public constructor <init>()V
.locals 2
move-object v0, p0
const/4 v1, 0x1
invoke-direct/range {v0 .. v1}, LParent;-><init>(I)V
return-void
.end method
"#;
    let view = pulse_dex::java_view(src).unwrap();
    assert!(
        view.text.contains("super(") && view.unsupported.is_empty(),
        "{}",
        view.text
    );
    let invalid = src.replace("const/4 v1", "const/4 v0, 0x0\nconst/4 v1");
    assert!(
        !pulse_dex::java_view(&invalid)
            .unwrap()
            .unsupported
            .is_empty()
    );
}

#[test]
fn static_interface_requires_037() {
    let src = ".class public abstract interface LI;\n.super Ljava/lang/Object;\n.method public static call()V\n.locals 0\nreturn-void\n.end method\n";
    assert_eq!(&assemble(&[src]).unwrap()[..8], b"dex\n037\0");
    assert!(
        BuildOptions {
            version: Some(35),
            strict: true
        }
        .assemble(&[src])
        .is_err()
    );
}

#[cfg(feature = "apk")]
#[test]
fn apktool_interface_floor_reaches_other_dex_files() {
    use std::fs;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(
        root.join("apktool.yml"),
        "sdkInfo:\n  minSdkVersion: '25'\n",
    )
    .unwrap();
    for (name, id) in [("smali", "A"), ("smali_classes2", "B")] {
        fs::create_dir(root.join(name)).unwrap();
        fs::write(
            root.join(name).join("test.smali"),
            format!(".class public L{id};\n.super Ljava/lang/Object;\n"),
        )
        .unwrap();
    }
    let mut n = 0;
    pulse_dex::ApktoolFolder::open(root)
        .unwrap()
        .build(BuildOptions::default(), |_, data| {
            assert_eq!(&data[..8], b"dex\n037\0");
            n += 1;
            Ok(())
        })
        .unwrap();
    assert_eq!(n, 2);
}

#[test]
fn modes_preserve_sparse_parameters_and_never_overwrite() {
    use pulse_dex::BuildMode;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let src = r#".class public LParams;
.super Ljava/lang/Object;
.method public test(JILjava/lang/String;)V
    .locals 0
    .param p4, "message"
        .annotation runtime LLabel;
        .end annotation
    .end param
    .line 17
    return-void
.end method
"#;
    std::fs::write(root.join("Params.smali"), src).unwrap();
    let opts = BuildOptions {
        strict: true,
        version: Some(38),
    };
    let expected = opts.assemble(&[src]).unwrap();
    let smali = DexFile::from_bytes(&expected).unwrap().smali_at(0).unwrap();
    assert!(smali.contains(".param p4, \"message\""), "{smali}");
    assert!(smali.contains(".annotation runtime LLabel;"));
    assert_eq!(BuildMode::default(), BuildMode::Balanced);
    for mode in [BuildMode::Fast, BuildMode::Balanced, BuildMode::LowMemory] {
        let dest = root.join(format!("{mode:?}.dex"));
        let mut phases = Vec::new();
        opts.build_with_mode_and_progress(root, &dest, mode, |p| phases.push(p))
            .unwrap();
        assert_eq!(
            phases,
            ["Index", "Read and parse", "Assemble", "Verify", "Write DEX"]
        );
        assert!(opts.build_with_mode(root, &dest, mode).is_err());
        assert_eq!(std::fs::read(dest).unwrap(), expected);
    }
}

#[cfg(feature = "cli")]
#[test]
fn cli_modes_and_invalid_selection() {
    use std::process::Command;
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("Demo.smali"), CLASS).unwrap();
    let mut baseline = None;
    for mode in ["fast", "balanced", "low-memory", "LowMemory", "unknown"] {
        let dest = tmp.path().join(format!("{mode}.dex"));
        let r = Command::new(env!("CARGO_BIN_EXE_pulse-dex"))
            .arg("build")
            .arg(tmp.path())
            .arg(&dest)
            .args(["--mode", mode])
            .output()
            .unwrap();
        if mode == "unknown" {
            assert!(!r.status.success() && !dest.exists());
            continue;
        }
        assert!(r.status.success(), "{:?}", r.stderr);
        let bytes = std::fs::read(dest).unwrap();
        assert_eq!(baseline.get_or_insert_with(|| bytes.clone()), &bytes);
    }
}

#[test]
fn escaped_spellings_do_not_shadow_real_strings() {
    let src = r#".class public LEscapes;
.super Ljava/lang/Object;
.method public static run()V
.locals 1
const-string v0, "\n"
const-string v0, "\\n"
const-string/jumbo v0, "\\\\n"
return-void
.end method
"#;
    let data = assemble(&[src]).unwrap();
    let smali = DexFile::from_bytes(&data).unwrap().smali_at(0).unwrap();
    for line in src.lines().filter(|s| s.starts_with("const-string")) {
        assert!(smali.contains(line), "{line} missing in {smali}");
    }
}
