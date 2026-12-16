# PulseDEX and smali 0.7.0

Measured on Apple M5 (10 logical CPUs, 16 GiB), macOS 27.2.1 arm64,
rustc 1.99.1, PulseAPK-Core checkout b269fa0 (PulseDEX snapshot 1d6b15f). Both builds used release mode, thin LTO,
one codegen unit and the same eight-worker Rayon pool in the CLI.

The driver comes from the current workspace. Stock smali 0.7.0 lacks
smali_at, so its temporary driver substitutes a fallback for show:N.
The timed operations never use show:N. Shared dependencies retain locked
versions. The core uses adler2, while upstream still requires adler 1.0.2.
The historical results above predate the workspace split.
Both drivers parse and render Smali files in parallel. This isolates the
library changes from earlier optimizations in the CLI.

## Method

[Input hashes](inputs.txt) match the previous APK
benchmark. Markor 164 contains two DEX files. Fossify Calculator 10 and
Simple Keyboard 150 each contain one. Extraction, Android resources, ZIP
packaging and signing are outside the measurements.

Each DEX and operation gets a new process. One warmup pair precedes six
measured pairs. Engine order alternates, and app order rotates. Every build
uses the same directory from the upstream warmup. Each decode uses the
original DEX. Output checks after each run compare filenames and SHA-256
hashes of Smali contents including dex-version, or SHA-256 of the rebuilt DEX.
Equality between engines does not establish equivalence to the input APK.

- Core time uses the existing Disassemble and Assemble phase timers. These
  cover to_smali and build_dex_file_bytes including small driver overhead.
- Wall time includes startup, the timing wrapper, parsing, file I/O and the
  CLI's default validation. Output hashing runs outside this timer.
- Peak RSS in MiB comes from macOS /usr/bin/time -l, in bytes, for the whole
  child process. It includes parsing, rendering and verification where applicable.
- For each app and round, sum timings across sequential DEX files and take
  the maximum RSS. Report the median of each metric across measured rounds.
  Speedup divides upstream time by PulseDEX time. RSS change is relative to upstream.

[Raw measurements](runs.csv) include round zero. [Summary](summary.csv)
excludes it.

## Reproduction

From the repository root on macOS, with Python 3.11+, Cargo and all locked
dependencies cached (including the original smali 0.7.0 crate). Set APKDIR
to the directory containing the three named APKs from the input log.

```sh
bench=benchmarks/pulsedex-vs-smali
work=$(mktemp -d)
python3 "$bench/build.py" "$work"
python3 "$bench/run.py" "$work" "$APKDIR" 6
python3 "$bench/summary.py" "$work/runs.csv"
```
