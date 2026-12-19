# PulseDEX

[![crates.io](https://img.shields.io/crates/v/pulse-dex.svg)](https://crates.io/crates/pulse-dex)
[![docs.rs](https://docs.rs/pulse-dex/badge.svg)](https://docs.rs/pulse-dex/)

A standalone Rust library and CLI for assembling, disassembling and browsing Android DEX
files. Open single-DEX and multidex APKs directly. PulseDEX uses a parallel fork of [smali 0.7.0](https://github.com/azw413/smali).
The library, CLI and engine are distributed under [GPL-3.0-only](COPYING).

PulseDEX powers DEX workflows originally developed for
[PulseAPK-Core](https://github.com/deemoun/PulseAPK-Core), a desktop toolkit for Android APKs.
You can use this repository independently.

## PulseDEX 1.2.0 · release candidate

PulseDEX 1.2.0 imports Apktool Smali folders and public IDs, checks generated
DEX files, and supports automatic multidex partitioning. The Java viewer
also recovers additional loops and simplifies jumps to return statements.
Existing directory builds default to Balanced. Choose [Fast or LowMemory](#directory-build-modes)
to prioritize throughput or memory usage. See the [release notes](https://github.com/deemoun/pulse-dex/blob/main/RELEASE_NOTES.md)
and [changes and limitations](CHANGELOG.md).

### Latest published version · 1.1.0

The default Java-like view now recovers more structured control flow and
simplifies expressions. Use the new method reports to locate remaining
Smali instructions and jumps. [Review the upgrade notes](https://github.com/deemoun/pulse-dex/blob/main/CHANGELOG.md).

[Download the CLI and checksums](https://github.com/deemoun/pulse-dex/releases/tag/v1.1.0)
or [use the Rust crate](https://crates.io/crates/pulse-dex/1.1.0).

## Installation

### Rust library

Run this in your Rust project to [add PulseDEX from crates.io](https://crates.io/crates/pulse-dex).

```sh
cargo add pulse-dex@1
```

For DEX and Smali only, use `cargo add pulse-dex@1 --no-default-features`.
See the [Rust API documentation](https://docs.rs/pulse-dex/) and the
[feature table](#choose-a-feature-set).

### CLI with Cargo

Install Rust 1.89 or newer and run the following commands.

```sh
cargo install pulse-dex --locked
pulse-dex --version
pulse-dex --help
```

### Prebuilt CLI

Open [GitHub Releases](https://github.com/deemoun/pulse-dex/releases) and
choose the archive for your operating system and processor. If the release provides `SHA256SUMS`, verify the archive before extracting it.

| System | Archive suffix | After extraction |
| --- | --- | --- |
| Linux | `linux-x64.tar.gz` or `linux-arm64.tar.gz` | Run `./pulse-dex --version` |
| macOS | `macos-arm64.tar.gz` for Apple silicon or `macos-x64.tar.gz` for Intel | Run `./pulse-dex --version` |
| Windows | `windows-x64.zip` | Run `.\pulse-dex.exe --version` in PowerShell |

Run the command inside the extracted folder. Add that folder to your
`PATH` to run `pulse-dex` from any directory. The CLI runs without Java
or the Android SDK.

### Build from source

```sh
git clone https://github.com/deemoun/pulse-dex.git
cd pulse-dex
cargo build --release --locked
cargo run --locked --example roundtrip
```

## Quick start

Replace `app.apk` with a local APK. Choose unused paths for the outputs.

```sh
pulse-dex index app.apk classes.txt
pulse-dex java:0 app.apk First.java
```

## Rust API

Alternatively, add the dependency directly to your Cargo.toml.

```toml
[dependencies]
pulse-dex = "1.1"
```

### Compatibility in 1.x

PulseDEX follows semantic versioning independently of PulseAPK-Core. The
public Rust API includes the low-level `pulse_dex::engine` module. Breaking
API changes require a new major version. Use `pulse_dex::VERSION` to display
the linked version or `pulse-dex --version` to check an installed CLI.

Java-like pseudocode, diagnostic wording and progress messages can change
as the renderer and analysis improve. Use the typed Rust API for integration.

### New in 1.2.0

Run the example from the repository with a fresh destination.

```sh
cargo run --release --example apktool-folder -- decoded output org.example.app
```

`ApktoolFolder::open` reads a directory containing `apktool.yml` and
`smali`, `smali_classes2` or original DEX files. It uses the marker for
format detection. Numeric `sdkInfo.minSdkVersion` values of 24 and above
establish a DEX 037 floor for Smali shards unless a version is specified.
This keeps static interface calls valid even across DEX boundaries. Complete
manifest and compression settings remain the caller's responsibility.
The optional package argument writes `ids.txt` for AAPT2 `--stable-ids`
from `res/values/public.xml`. Use the original APK package.
This example assembles bytecode only. Android resource compilation and
final APK packaging are separate operations.

### Directory build modes

| Rust | CLI | When to use |
| --- | --- | --- |
| `BuildMode::Fast` | `fast` | Parse once and retain all method bodies when RAM is plentiful. |
| `BuildMode::Balanced` | `balanced` | Default. Use Fast below 96 MiB per Smali directory and two passes at or above it. |
| `BuildMode::LowMemory` | `low-memory` | Always reparse a text snapshot in batches. Use smaller batches for indexing. |

```sh
pulse-dex build decoded/smali classes.dex --mode low-memory
pulse-dex repack original.apk decoded signed.apk --debug --mode balanced
```

```rust,no_run
use pulse_dex::{BuildMode, BuildOptions};

BuildOptions::default().build_with_mode(
    "decoded/smali", "classes.dex", BuildMode::Fast,
)?;
# Ok::<(), pulse_dex::Error>(())
```

The threshold counts the bytes of Smali source files for one DEX group.
It is not a hard RSS limit. Both two-pass paths retain text, metadata
and reference pools. Oversized Apktool groups can require extra passes
for multidex planning. All modes perform the same output validation.

Use `build_with_mode_and_progress` for callbacks, `Job::build_with_mode`
for cancellation, or `build_with_mode` on an `ApktoolFolder`. The signing
and incremental rebuild APIs expose `rebuild_with_mode`. Existing callers
use Balanced automatically. In-memory assembly is unchanged.
See the [mode comparison on twelve APKs](benchmarks/java/build-modes-1.2.0.md).

### Multidex and verification

- `BuildOptions::assemble_multidex` packs inheritance families and returns
  ordered DEX byte buffers. Use `assemble_with_limit` for a smaller budget.
  A family that cannot fit returns an error. Apps below API 21 need a
  separate main-DEX policy.
- `ApktoolFolder::build` emits named DEX buffers to a callback. Stage all
  outputs before replacing files. The callback may receive extra shards
  after the first file of each group, so use the supplied names.
- `verify_dex` checks the standalone header, section bounds and checksums.
  Use strict assembly to decode every generated method as well. These
  checks do not establish runtime equivalence.

### Java-like view

Render the same zero-based class position as the Smali browser. The CLI
accepts DEX and multidex APK inputs and requires a fresh destination.

    pulse-dex index app.apk classes.txt
    pulse-dex java:0 app.apk First.java
    pulse-dex java app.apk new-directory
    pulse-dex show:0 app.apk First.smali
    cargo run --release --example java -- app.apk

The java command writes one numbered file per global class index. Use the
index command for the descriptor list. Choose a new directory. An interrupted
export can leave partial files. The example streams every class and reports output line counts and common
fallback instructions. It does not save source files.

    use pulse_dex::{ApkBrowser, Result};

    fn preview(path: &str, index: usize) -> Result<()> {
        let mut browser = ApkBrowser::open(path)?;
        let view = browser.java_at(index)?;
        println!("{}", view.text);
        if let Some(line) = view.smali_line(1) {
            println!("Smali line {line}");
        }
        Ok(())
    }

DexFile and ApkFile expose the same java_at method. For a canonical Smali
buffer use java_view directly. Both smali_line and java_line take one-based
positions. Merged operations share an anchor. A skipped input line can have
no matching output line. The unsupported list contains one-based Smali line
numbers retained as comments. Job::java_views streams classes in index order
with progress and cancellation. Standalone DEX works without default features.

### Choose a rendering style

`JavaStyle::Readable` is the default. It shortens unambiguous type names,
infers local names and recovers common loops, switch cases, boolean
expressions, Kotlin calls and exception handlers. For example, an iterator
loop with adjacent field reads can render as

```java
for (demo.Entry item : arg0.b) {
    this.a.g.add(item.d);
}
```

`JavaStyle::Conservative` skips optional rewrites. Both styles use the
1.1 renderer. Neither guarantees compilable source or identical output
to an earlier version. Compare the original Smali before editing.

```rust
use pulse_dex::{DexFile, JavaStyle, Result};

fn inspect(dex: &DexFile, index: usize) -> Result<()> {
    let view = dex.java_at_with_style(index, JavaStyle::Conservative)?;
    for method in view.method_reports() {
        if method.jumps > 0 || method.unsupported > 0 {
            println!("{} at Smali line {} ({} jumps, {} retained instructions)",
                method.signature, method.smali_line, method.jumps, method.unsupported);
        }
    }
    Ok(())
}
```

The same method is available on `ApkFile` and `ApkBrowser`. Use
`java_view_with_style` for standalone Smali or `Job::java_views_with_style`
for an ordered stream. A DEX provides class hierarchy information that a
standalone snippet may lack. Use `smali_line` and `java_line` to navigate
between views. Lines may merge or move when a catch block is reconstructed.

The renderer uses a control-flow graph and method-wide SSA to track register
values across branches. Analysis has size and work limits. Ambiguous paths
can retain labels, jumps or Smali comments. A method with zero reported
jumps and unsupported instructions can still differ from the original.

[Compare Java export time, memory and output patterns](https://github.com/deemoun/pulse-dex/blob/main/benchmarks/java/README.md).

### Navigate a DEX or multidex APK

Build the index once with Job::navigation and reuse it for editor queries.
The navigation example prints the first twenty matching definitions.

    cargo run --release --example navigation -- app.apk 'Ldemo/'
    pulse-dex nav app.apk def 'Ldemo/Base;->run(I)V' .pulsedex-cache
    pulse-dex nav app.apk uses 'Ldemo/Base;->value:I' .pulsedex-cache
    pulse-dex nav app.apk callers 'Ldemo/Base;->run(I)V'
    pulse-dex nav app.apk callees 'Ldemo/Child;->start()V'
    pulse-dex nav app.apk parents 'Ldemo/Child;'
    pulse-dex nav app.apk children 'Ldemo/Callback;'
    pulse-dex nav app.apk complete 'Ldemo/Base;->'
    pulse-dex check Main.smali

Definition and usage output contains the DEX name, global zero-based class
index, one-based Smali line, owner and enclosing method. Pass the index to
ApkBrowser::smali_at and scroll to that line. For Ctrl+Click, use
symbol_at(owner, line, byte_offset) on a rendered line. The offset is a
zero-based UTF-8 byte offset. Use Navigation::complete(prefix).take(20)
for bounded prefix completion. The hierarchy includes implemented interfaces.
Children are transitive. Parents are direct.

References are static symbols in rendered Smali, excluding quoted literals
and comments. Definitions use exact owners and signatures. External symbols
may have usages without a local definition. The call graph follows explicit
invoke targets. It cannot infer reflection, inherited dispatch or runtime
overrides. Reindex after editing. Duplicate definitions fail indexing.

Job::navigation_cached(input, directory) returns the index and a cache-hit
flag. Supply a private application-controlled directory. Cached files contain
symbol names. The key includes the input digest, filename and crate version.
Removing the directory clears the cache. The CLI writes a cache only when a
directory is supplied. The application controls retention.

### Edit and rebuild

SmaliBuffer::new(text, history_bytes) keeps bounded undo and redo history.
Use replace with UTF-8 byte ranges, then call mark_saved after saving.
diagnose(buffer.text()) checks declarations and reports the first parser
error with one-based line and byte column. Assembly and runtime testing are
still needed to validate bytecode.

With signing enabled, Job::edit_session(input_apk, new_directory) decodes
the APK and records an in-memory baseline. Edit Smali in the decoded tree.
Use session.changed() to inspect changed DEX names and
session.rebuild(&signer, new_apk) to assemble only changed directories.
Each build starts from the original APK. Reverting all edits signs the
original without assembly. Keep the source APK and DEX directory layout
unchanged. Changes to assets and resources are outside this operation.
File hashing still reads all source files. Keep the session alive and avoid
concurrent edits during hashing and assembly.

### Compare code and search Smali

Run these commands with a local DEX or APK. The CLI prints results to stdout.

    pulse-dex diff old.apk new.apk
    pulse-dex search app.apk class 'Ldemo/'
    pulse-dex search app.apk method 'greet(I)V'
    pulse-dex search app.apk string 'Welcome'
    pulse-dex search classes.dex line 'return-object'

Diff compares rendered Smali, including debug metadata present in the rendering.
It uses SHA-256 fingerprints of class headers, fields and individual methods.
Class identity follows the JNI descriptor across DEX files. Moving a class by
itself gives no change. Method identity includes the full signature. A rename
appears as removal and addition. Duplicate class definitions return an error.
Results include old and new APK-wide positions and added, removed or modified
methods. Manifest, resources, signatures and native libraries are outside this
comparison. Memory for fingerprints scales with the class and method counts.

Search is a case-sensitive literal substring match. Class search reads the
descriptor index. Method search checks declarations. String search checks
quoted literals as rendered in Smali, including escape sequences, excluding
source filenames. Line search covers all rendered lines. Each match reports
the DEX filename, zero-based global class index, descriptor, enclosing method
if present, one-based line and matching text. Class hits show the descriptor.
Use the index with ApkBrowser::smali_at on the same input.

### Worker jobs and cancellation

Job::default() provides diff, search, decode and build. For GUI use, create
a CancellationToken and keep a clone for the stop button. Pass the other
handle to Job::new with a progress callback. Run the job on a worker thread.
The callback runs synchronously on that thread. The job example uses a
bounded channel and requests cancellation after five results.

    cargo run --release --example job -- app.apk 'return-object' 5

Progress restarts for each DEX and phase. Search streams hits in class and
line order. A failed sink stops the job. Diff returns a complete report.
Cancellation returns Error::Cancelled at a checkpoint. Reading a DEX,
processing a batch and individual build phases can take time to finish.
A cancelled decode may leave partial files in the new output directory.
Build checks before writing the final file and finishes an active write.
Create a new token after cancellation. Standalone DEX jobs are available
without default features. Enable the apk feature for inputs ending in .apk.

### Browse multiple classes

With the `apk` feature, use `ApkBrowser` for interactive browsing. Open a file,
borrow an APK byte slice with `from_bytes`, or use `read` with any seekable
reader. Keep the input unchanged until the browser is dropped.

```rust
use pulse_dex::{ApkBrowser, Result};

fn preview(path: &str) -> Result<()> {
    let mut apk = ApkBrowser::open(path)?;
    for row in apk.classes().take(3) {
        println!("{} {} #{} {}", row.index, row.dex_name, row.local_index, row.descriptor);
    }
    for index in 0..apk.len().min(3) {
        println!("{}", apk.smali_at(index)?);
    }
    Ok(())
}
```

Global indices follow numeric DEX order. Local indices start at zero in
each DEX. Both follow class definition order within a file. Look up a
position with `location(index)` or render an exact descriptor with
`smali("Ldemo/Main;")`. Duplicate descriptors return `Error::DuplicateClass`
on lookup by name. Use the global index to select a specific definition.

Only the most recently used DEX stays parsed. Switching files evicts it.
`clear_cache()` releases it explicitly while retaining the index. Use
`ApkFile::open` if you frequently jump between DEX files and have memory
for all of them. Indices belong to one APK revision and may change after
rebuilding.

```sh
cargo run --release --example browse -- app.apk
cargo run --release --example browse -- app.apk 0 1
```

### Working with large APKs

Use `ApkFile::index(path)` for descriptors in numeric DEX order and
`ApkFile::smali_at_path(path, index)` for a single zero-based position.
Indexing reads class tables without checking method bodies. Lookup stops
after the target DEX. Use `ApkFile::open` to parse every DEX for repeated
queries. For raw DEX, `DexFile::index(&bytes)` reads descriptors and
`DexFile::from_vec(bytes)` takes ownership of an existing buffer.

`ApkFile::decode(path, output)` processes one DEX at a time. Directory
output decodes up to 256 classes per batch. Large individual methods and
the current DEX still contribute to memory usage. Use a new directory
and discard partial output on error. CLI commands `index`, `show:N` and
`decode` use these paths automatically.

Run `PULSE_FUZZ_CASES=5000 cargo test --locked --test robustness` on Unix
for 5,000 deterministic mutations per input format (APK, DEX, AXML and
ARSC). The default is 512 per format. The manual CI workflow includes
the extended run on Linux. See `benchmarks/apk/` in the repository for
paired timings and peak memory measurements.

### Choose a feature set

The single `pulse-dex` package includes the Rust API, CLI and
[low-level engine](src/engine/README.md). It requires Rust 1.89 or newer.
Use `pulse_dex::DexFile` for browsing and `pulse_dex::engine` for direct
access to DEX structures and the Smali parser.
The default build includes the CLI and all high-level APIs. For just the
DEX library set `default-features = false`. Add features as needed.

| Feature | Functionality |
| --- | --- |
| none | DEX and Smali assembly, disassembly and class browsing |
| `android` | Low-level Android archive and XML helpers in `engine::android` |
| `apk` | ZIP, APK and multidex reading |
| `manifest` | Binary Android manifest editing and `apk` |
| `resources` | Resource tables, translations and `apk` |
| `signing` | Signing, verification, repacking and `manifest` |
| cache | Persistent navigation index |
| cli (default) | Command-line binary, signing, resources and cache |

Enable both `signing` and `resources` for `ApkSigner::edit_resources`.
The low-level crate has a separate opt-in `android` feature for legacy
archive helpers. It is independent of the high-level APK reader.

```toml
[dependencies]
pulse-dex = { version = "1.1", default-features = false, features = ["apk"] }
```

### Browse an APK directly

```rust
use pulse_dex::{ApkFile, Result};

fn main() -> Result<()> {
    let apk = ApkFile::open("app.apk")?;
    for (index, (file, descriptor)) in apk.classes().enumerate() {
        println!("{index} {file} {descriptor}");
    }
    if apk.classes().next().is_some() {
        println!("{}", apk.smali_at(0)?);
    }
    Ok(())
}
```

Use `ApkFile::from_bytes(&bytes)` for memory or `ApkFile::read(reader)` for
a seekable stream. `apk.smali("Ldemo/Greeting;")?` searches all DEX files.
Duplicate descriptors return `Error::DuplicateClass`. Use the global index
or access an individual `DexFile` through `apk.dex_files()` to resolve ambiguity.

PulseDEX requires a root `classes.dex`. It loads subsequent root DEX entries
in numeric order, including gaps, and ignores nested files. Both stored and
deflated entries work. The reader rejects duplicate ZIP names and limits the
combined uncompressed DEX data to 512 MiB. Parsed structures need additional
memory. Use trusted inputs. The reader skips signature verification. Call `verify_apk` separately.

### Inspect resources and edit translations

Read the compiled resource table directly from an APK. The first command
lists resource IDs, package and type names, configurations and values.
The second filters literal strings by key.

```sh
pulse-dex resources original.apk > resources.txt
pulse-dex strings original.apk greeting
pulse-dex set-string original.apk updated.apk signing.pem greeting default "Welcome" greeting ru "Добро пожаловать"
pulse-dex verify updated.apk
```

Each edit takes a key, an exact configuration and a replacement string.
Use `default` for the base value. Copy other qualifiers from `strings`,
for example `ru`, `fr-rCA` or `zh-rTW`. Missing variants return an error.
There is no language fallback when writing. If one edit fails, the CLI
leaves the destination untouched. Use a fresh output path.

```rust
use pulse_dex::{AndroidResources, ApkSigner, Result};

fn main() -> Result<()> {
    let resources = AndroidResources::open("original.apk")?;
    for row in resources.strings(Some("greeting"))? {
        println!("{:#010x} {} {:?}", row.id, row.config, row.text);
    }
    ApkSigner::from_pem("signing.pem")?.edit_resources(
        "original.apk", "updated.apk", |r| {
            r.set_string("greeting", "default", "Welcome")?;
            r.set_string("greeting", "ru", "Добро пожаловать")
        },
    )
}
```

Use `AndroidResources::from_arsc` and `as_arsc()` for standalone binary tables.
`table()` exposes the typed resource view, including references and compound
values. `strings(None)` lists literal text across configurations.
Use `set_string_by_id` when multiple packages share a key. Each replacement
appends a new pool entry and redirects the chosen value. The old text can
remain in the pool, so editing is unsuitable for removing sensitive data.

PulseDEX edits existing plain string variants. It preserves other types
and rejects edits to styled spans, aliases and compound values. Adding keys
or new locales is outside this version. Keep format placeholders compatible
with the app. Resource edits leave the manifest and DEX unchanged. Use
`set-version` separately when an update requires a higher versionCode.

Try the [resource browser](examples/resources.rs) and
[translation editor](examples/localize.rs) with a key that exists in your APK.

```sh
cargo run --locked --example resources -- original.apk greeting
cargo run --locked --example localize -- original.apk updated.apk signing.pem greeting ru "Привет"
```

### Edit AndroidManifest.xml

Read the compiled Android manifest directly from an APK. To create an update,
use a higher versionCode and the same signing identity as the installed build.

```sh
pulse-dex manifest original.apk
pulse-dex set-version original.apk updated.apk 42 "4.2 beta" signing.pem
pulse-dex verify updated.apk
```

The CLI prints readable XML. Edits operate on the binary XML tree, so you
can update an APK without disassembling or rebuilding its DEX files.
The output is aligned, signed and verified. Use a new output path.

```rust
use pulse_dex::{AndroidManifest, ApkSigner, Result};

fn main() -> Result<()> {
    let signer = ApkSigner::from_pem("signing.pem")?;
    signer.edit_manifest("original.apk", "updated.apk", |manifest| {
        manifest.set_version(42, "4.2 beta")?;
        manifest.set_label("Demo Beta")
    })?;
    let updated = AndroidManifest::open("updated.apk")?;
    assert_eq!(updated.version_code(), Some(42));
    Ok(())
}
```

Use `set_version_code` or `set_version_name` to edit just one field. The
version code setter accepts 1 through 2,100,000,000 and leaves versionCodeMajor
alone. The name and label setters write literal text. They replace existing
resource references without changing the resource table. Activity labels
can override the application label.

For standalone binary XML use `AndroidManifest::from_axml` and `to_axml`.
Use `root()` and `root_mut()` with `pulse_dex::manifest::{attr, Element, Value}`
for other typed edits. The encoder checks the decoded tree before publishing.
Unsupported attributes or unresolved resource names can cause an error.
The readable XML view is for inspection. Re-encoding may change string pool
ordering and line numbers.

Run the [manifest reader](examples/manifest.rs) and the
[version increment example](examples/bump_version.rs) from a checkout.

```sh
cargo run --locked --example manifest -- original.apk
cargo run --locked --example bump_version -- original.apk updated.apk "4.2" signing.pem
```

### Rebuild and sign an APK

Use an original APK as the template. PulseDEX replaces existing root DEX entries,
preserves resource and asset contents, aligns stored files, and signs the result
with [rust-apk](https://crates.io/crates/rust-apk). Signing and verification run
in Rust. The manifest SDK levels determine the signing schemes.

```rust
use pulse_dex::{ApkSigner, Result, verify_apk};

fn main() -> Result<()> {
    let signer = ApkSigner::from_pem("signing.pem")?;
    let dex = std::fs::read("modified.dex")?;
    signer.repack("original.apk", "updated.apk", &[("classes2.dex", &dex)])?;
    assert_eq!(verify_apk("updated.apk")?, signer.fingerprint());
    Ok(())
}
```

- `repack` accepts one or more complete DEX replacements. Names must exist in
  the original APK. Other DEX files retain their original contents.
- `rebuild` assembles each supplied `smali` or `smali_classesN` folder. Supply
  the complete class set for each DEX you rebuild. Omit an entire folder to
  copy its DEX unchanged. Keep each folder's `dex-version` marker.
- `sign` creates a signed copy without rebuilding DEX. Every operation checks
  the new signature and certificate before publishing to a fresh output path.
- `from_pem` takes a combined private key and certificate chain. For JKS or
  PKCS#12 use `ApkSigner::from_keystore(path, password, alias, key_password)`.
  Keep credentials and private keys outside the repository.
- `ephemeral()` creates a temporary test identity. Each CLI `--debug` invocation
  uses a fresh key. For updates, reuse the app's signing identity. Verification
  checks signature integrity. Compare the fingerprint with a trusted value to
  confirm who signed the APK.

See [rebuild from Smali](examples/repack.rs) and [replace one DEX](examples/replace_dex.rs).

### Inspect and rebuild in memory

```rust
use pulse_dex::{BuildOptions, DexFile, Result};

fn rebuild(input: &[u8]) -> Result<Vec<u8>> {
    let dex = DexFile::from_bytes(input)?;
    for (index, descriptor) in dex.classes().iter().enumerate() {
        println!("{index} {descriptor}");
    }
    let sources = dex.disassemble()?;
    BuildOptions {
        version: Some(dex.version()),
        strict: true,
    }.assemble(&sources)
}
```

For a single class, call `dex.smali_at(0)?` or `dex.smali("Ldemo/Greeting;")?`.
Indices start at zero and follow the current DEX class table. Use descriptors
across rebuilds because a superclass may move ahead of its subclasses.
`dex.as_bytes()` returns the original bytes. To edit code, change the strings
returned by `disassemble()` and assemble the complete set of classes again.
The shorthand `pulse_dex::assemble(&sources)` defaults to DEX 035.

### Work with files

```rust
fn main() -> pulse_dex::Result<()> {
    pulse_dex::decode("classes.dex", "decoded")?;
    pulse_dex::build("decoded", "rebuilt.dex")?;
    Ok(())
}
```

Use fresh output paths. Folder builds read the version from `dex-version`
unless overridden by `BuildOptions.version`. For progress reporting, use
`decode_with_progress` and `BuildOptions::build_with_progress`. Each calls
your closure synchronously after each phase. Errors use `pulse_dex::Error`,
including `ClassNotFound`, `ClassIndex`, `DuplicateClass` and `Io`.
The library uses the current Rayon pool and leaves thread limits to the caller.

### Try the examples

[Roundtrip](examples/roundtrip.rs) builds a class, edits its greeting and verifies
the new method text in memory. [Inspect](examples/inspect.rs) lists classes or
prints the Smali of one descriptor from your DEX file.

```sh
cargo run --locked --example apk -- app.apk
cargo run --locked --example apk -- app.apk 'Ldemo/Greeting;'
cargo run --locked --example multidex -- app.apk new-output
cargo run --locked --example roundtrip
cargo run --locked --example inspect -- classes.dex
cargo run --locked --example inspect -- classes.dex 'Ldemo/Greeting;'
cargo doc --locked --no-deps --open
```

Replace `Ldemo/Greeting;` with a descriptor from the list.

## Build and run the CLI

Use stable Rust with Cargo. No PulseAPK checkout, JVM or Android SDK is required.
Pass a DEX file or a path ending in `.apk` to index, show:N or decode.
The [APK example](examples/apk.rs) includes the originating filename for each
class. The CLI index writes one descriptor per line with the same zero-based
global ordering as show:N.

```sh
pulse-dex index app.apk names.txt
pulse-dex show:0 app.apk first.smali
pulse-dex decode app.apk decoded
pulse-dex build decoded/smali classes.dex
pulse-dex build decoded/smali_classes2 classes2.dex
```

For APKs, `apk.disassemble_to("decoded")?` creates the same directories as
the CLI. Build each directory separately to preserve DEX boundaries and
versions. The [multidex example](examples/multidex.rs) automates this for
all entries. Its outputs are standalone DEX files.

To produce an APK directly, edit the decoded Smali and run the following
commands. The second command uses the original APK as a template.

```sh
pulse-dex decode original.apk work
# Edit the Smali files under work before continuing.
pulse-dex repack original.apk work updated.apk signing.pem
pulse-dex verify updated.apk
```

For a one-off local test, use `--debug` in place of the PEM path. To sign
an existing file without editing its DEX entries, use
`pulse-dex sign original.apk signed.apk signing.pem`.

For standalone DEX files use the original commands below.

```sh
cargo build --locked --release
./target/release/pulse-dex index classes.dex names.txt
./target/release/pulse-dex show:0 classes.dex first.smali
./target/release/pulse-dex decode classes.dex decoded
./target/release/pulse-dex build decoded rebuilt.dex
```

Use fresh output paths. On Windows the executable is `target/release/pulse-dex.exe`.
Preserve the `dex-version` file and numeric filename prefixes to retain class order.
Use trusted inputs. PulseDEX assembles DEX 035 and 037 through 041. Version 041 supports a single header only.
Specialized opcodes, annotations and debug metadata have limited testing.

The CLI renders and parses class files on up to eight workers. Sorted
input paths preserve assembly order. The default build reparses the output
and checks the DEX version, class count and complete set of descriptors.
Set `PULSE_DEX_STRICT=1` to also disassemble the output, including method bodies.
Neither check proves identical behavior. Set `PULSE_DEX_PROFILE=1` for phase
timings on stderr. Unset these variables to disable the options.

Run `cargo test --locked` in this directory to exercise deterministic assembly,
strict read-back, malformed input and protection of existing output files.

## Assembly

PulseDEX uses a local GPL-3.0-only fork of
[smali 0.7.0](https://github.com/azw413/smali), kept under src/engine.
The CLI was extracted from [PulseAPK-Core](https://github.com/deemoun/PulseAPK-Core/tree/b269fa0/tools/pulse-dex).
Development here is independent of the desktop release cycle.

Changes on 2026-12-15 in src/engine/dex/builder.rs deduplicate strings before
sorting in DEX UTF-16 order. Classes share immutable index pools. Workers
assemble local chunks, then the writer combines them in topological order
and rebases code and debug references before computing final offsets.
The parallel path uses additional temporary storage for pending chunks.

## Disassembly

The 2026-12-15 change to src/engine/dex/dex_file.rs uses the same
bounded Rayon pool to decode classes against shared immutable tables.
Indexed collection preserves the original class order. The regression test
compares output from one and four workers including debug line information.

For read-only browsing, run `pulse-dex index input.dex names.txt` to write
one descriptor per line in DEX class definition order. Use
`pulse-dex show:N input.dex output.smali` with the zero-based position N
from that same file to disassemble one class. For example, `show:0` opens
the first class.

Build also accepts nested package directories. Without a `dex-version`
file, plain Smali starts at DEX 035 and upgrades for newer method instructions. Keep the file from native decompilation
to preserve the original version. Links and special files are rejected.

## Benchmarks

[1.2.0 local comparison on twelve APKs](benchmarks/java/1.2.0.md)

On an Apple M5, the initial comparison against stock smali 0.7.0 measured
2.28–3.44× faster disassembly and 1.48–1.74× faster assembly in the core
phases across three apps. Peak process RSS changed by −0.90% to +3.52%.
See the [methodology and raw results](benchmarks/pulsedex-vs-smali/README.md)
for full CLI timings, input hashes and reproduction steps.
