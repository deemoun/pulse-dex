# PulseDEX changelog

## 1.2.0 · Unreleased

- Select Fast, Balanced (default), or LowMemory per build with the Rust API
  or the CLI. Balanced uses two passes starting at 96 MiB of Smali per group.
- Keep escaped backslashes distinct from decoded string literals in the DEX pool.
- Preserve sparse parameter names and annotations at their descriptor positions,
  including methods with wide parameters and implicit receivers.

- Keep Android 7 interface dispatch semantics across Apktool DEX shards.
  Add regression coverage for static interface methods and cross-DEX callers.
- Bound instruction memory for large directory builds through two-pass assembly.
- Recover guards with shared exits and range constructors using a proven copy of
  the receiver. Infer conditional result types and name short register lifetimes.

- Assemble nested annotation arrays, preserve declared synchronization and handle
  UTF-16 character literals, special floating-point values and negative hex integers.
- Import standard Apktool folders with `ApktoolFolder` and emit AAPT2 stable ID maps
  with `ResourceIds` under the `apk` feature. See the folder example.
- Split owned classes by reference budget without duplicating their parsed method
  bodies. Verify generated DEX checksums, section bounds and class sets.
- Write standalone DEX 040 and single-header 041. Infer minimum instruction versions
  for invoke-custom, invoke-polymorphic and method constants.
- Improve Java-like rendering of residual terminal branches, loop anchors, arrays,
  Kotlin calls, functional interfaces, obfuscated locals and shared cleanup.
- Batch class emission and strict validation. See the twelve-APK comparison for
  scope, measurements and limits.

## [1.1.0](https://github.com/deemoun/pulse-dex/releases/tag/v1.1.0) — 2026-12-17

### Java-like view

- Render shorter type names, inferred locals, generic signatures and selected
  Kotlin expressions. Preserve Smali comments for unsupported operations.
- Recover more loops, conditions, switch arms, synchronized blocks and shared
  cleanup paths. Preserve explicit jumps where structured output is ambiguous.
- Use method-wide SSA and liveness to fold expressions and eliminate temporary
  copies when the value and evaluation order can be preserved.
- Stream CLI directory exports through a bounded writer queue.

### Rust API

- Added `JavaStyle::{Readable, Conservative}` and `java_view_with_style`.
- Added `java_at_with_style` on `DexFile`, `ApkFile` and `ApkBrowser`, plus
  `Job::java_views_with_style` for ordered streaming.
- Added `JavaView::method_reports()` and `JavaMethodReport` with the Smali
  signature, declaration line, retained instruction count and explicit jump count.

### Upgrading from 1.0.1

Existing entry points use Readable by default. Review snapshots and code that
parses generated text. Conservative mode still uses the 1.1 renderer. Output
lines can move or merge. Use the line mapping API and verify edits in Smali.
The minimum Rust version remains 1.89. Feature names and defaults are unchanged.

## 1.0.1

- Bound annotation allocations by DEX input size and accept Windows line
  endings in Smali input.
