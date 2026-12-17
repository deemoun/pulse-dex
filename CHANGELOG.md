# PulseDEX changelog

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
