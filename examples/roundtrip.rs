// SPDX-License-Identifier: GPL-3.0-only
use pulse_dex::{BuildOptions, DexFile, Result};

const GREETING: &str = r#".class public Ldemo/Greeting;
.super Ljava/lang/Object;

.method public static message()Ljava/lang/String;
    .registers 1
    const-string v0, "Hello"
    return-object v0
.end method
"#;

fn main() -> Result<()> {
    let options = BuildOptions {
        version: Some(39),
        strict: true,
    };
    let original = DexFile::from_bytes(&options.assemble(&[GREETING])?)?;
    let source = original.smali("Ldemo/Greeting;")?;
    let edited = source.replace("\"Hello\"", "\"Hello from PulseDEX\"");
    let rebuilt = DexFile::from_bytes(&options.assemble(&[edited])?)?;
    let result = rebuilt.smali_at(0)?;
    assert!(result.contains("\"Hello from PulseDEX\""));
    println!("{result}");
    Ok(())
}
