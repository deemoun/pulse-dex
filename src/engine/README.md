# PulseDEX engine

Low-level DEX reader, parallel assembler and Smali parser used by PulseDEX.
The `pulse-dex` package includes this module alongside its high-level API and CLI.

```rust
use pulse_dex::engine::{dex::DexFile, types::SmaliClass};

let class = SmaliClass::from_smali(".class public LExample;\n.super Ljava/lang/Object;\n").unwrap();
let dex = DexFile::from_smali(&[class]).unwrap();
assert_eq!(dex.smali_at(0).unwrap().name.as_jni_type(), "LExample;");
```

Rust 1.89 or newer. DEX and Smali work with default features disabled. The optional
`android` feature includes the upstream Android archive and XML helpers.
Use trusted inputs. The public engine API follows the version of the pulse-dex package.

This GPL-3.0-only fork is based on
[smali 0.7.0](https://github.com/azw413/smali/tree/2d78c901c0ad18c78db30664c296239d1535ee3d).
PulseDEX adds parallel class processing, indexed disassembly and DEX
ordering fixes. The full license is in LICENSE.
