# PulseDEX 1.1.0

PulseDEX 1.1.0 makes it easier to read Android bytecode and find methods
that still need a closer look in Smali.

## What changed

- **Readable Java view** recovers more loops, switch statements, boolean
  expressions and exception handlers. It also simplifies method chains,
  string concatenation and common Kotlin patterns.
- **Conservative mode** keeps more low-level detail for bytecode review.
  Select it per class or for an entire streamed export.
- **Method reports** identify each method by signature and source line
  and count explicit jumps and retained Smali instructions.
- **CLI export** writes numbered Java files through a bounded queue.
  The CLI runs without a JVM.

## Performance

In one macOS Apple M5 run with eight workers, exporting NewPipe, Wikipedia
and Nextcloud took 11.49 seconds in PulseDEX 1.1.0, 11.25 seconds in 1.0.1
and 67.20 seconds in JADX 1.5.7. Peak RSS was 150, 146 and 4,150 MiB
respectively. The new renderer emitted 48% fewer explicit jump lines
excluding switch cases than 1.0.1. Results depend on the input and machine.

[Measurements, input hashes and limitations](https://github.com/deemoun/pulse-dex/blob/v1.1.0/benchmarks/java/README.md)

## Upgrade

Existing Rust calls and CLI commands continue to work. The default
pseudocode has changed. Refresh output snapshots and use the source
mapping API for navigation. Conservative mode does not reproduce 1.0.1
verbatim. The Java-like view is for inspection. Check the underlying
Smali before editing or rebuilding.

Rust 1.89 or newer is required. Once the crate is available, use
`cargo add pulse-dex@1.1.0` for the library or
`cargo install pulse-dex --version 1.1.0 --locked` for the CLI.

[Full changelog](https://github.com/deemoun/pulse-dex/blob/v1.1.0/CHANGELOG.md)
