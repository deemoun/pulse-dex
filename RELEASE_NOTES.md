# PulseDEX 1.2.0

PulseDEX can now assemble Smali from existing Apktool directories. Use
`ApktoolFolder` to process a directory at a time and export original public
resource IDs for Android's resource linker. No JVM is needed for DEX assembly.

## What changed

- Choose Fast for single-pass builds, LowMemory for smaller working sets,
  or leave Balanced enabled to switch per directory. Both `build` and
  `repack` accept `--mode fast|balanced|low-memory`.
- Keep literal backslash sequences distinct from newlines in rebuilt DEX.
- Restore debug names and parameter annotations to their correct slots
  when Smali omits unnamed arguments.
- Nested annotations in arrays survive a decode and rebuild. The assembler also
  handles declared synchronization, surrogate character literals, negative hex
  constants, infinity and NaN.
- Automatic multidex assembly keeps related classes together within a reference
  budget. Generated files receive checksum, header and class-set checks.
- DEX 040 and standalone 041 output are available. The assembler checks the
  minimum version for modern invoke and method-constant instructions.
- The readable Java view simplifies additional jumps, recovers loop patterns,
  recognizes more Kotlin and functional interfaces, and improves local names.

## Validation

The [three-mode benchmark](benchmarks/java/build-modes-1.2.0.md) covered 26 DEX
files from twelve APKs. All three modes produced byte-identical outputs
for each input across three runs. Median total build times on Apple M5
were 16.52 s for Fast, 17.30 s for Balanced and 20.61 s for LowMemory.
Balanced reduced median peak RSS from 1507 to 750 MiB on this sample.

In the earlier 1.2.0 comparison, Java output had
69,576 fewer explicit goto lines and 1,470 fewer Smali fallback lines.

All twelve Apktool imports preserved the checked class and method sets.
Eleven compatible apps launched on an ARM64 emulator. A 32-bit-only
Unity build was checked offline. This candidate fixes the interface
dispatch crashes observed with imported F-Droid and Logseq builds.

## Upgrading from 1.1.0

Existing callers can keep using `build`. To select a strategy, call
`BuildOptions::build_with_mode` or pass `--mode` to the CLI. In-memory
`assemble` calls are unchanged. LowMemory trades extra parsing for a smaller
working set. It does not guarantee a specific memory ceiling.

## Compatibility

Use the existing single-file API when exact DEX placement matters. Multidex
can change the number of files. Legacy primary-DEX lists, shared-data multi-header
041 containers and complete XML compilation are outside this release.
The Java view remains pseudocode. Keep original Smali for editing.

See the repository's twelve-APK comparison under `benchmarks/java/1.2.0.md`.
