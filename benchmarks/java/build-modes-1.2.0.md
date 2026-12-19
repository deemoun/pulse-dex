# PulseDEX 1.2.0 directory build modes

Balanced used 50.0% less peak RSS than Fast on the twelve-APK sample.
The observed total wall times were 19.20 seconds for Fast, 20.15 for Balanced and
24.48 for LowMemory. A single run cannot resolve small differences reliably.

## Method

macOS arm64, Apple M5, release CLI, up to eight workers. Inputs match
the [earlier comparison](1.2.0.md) by SHA-256. All three modes used
the same 26 decoded Smali directories. For each DEX we rotated the first
mode and timed a fresh build process including output writes. The
[raw CSV](build-modes-1.2.0.csv) contains every input and output hash.
No decoding, APK packaging, signing or external validation time is included.

Each cell gives total elapsed seconds / highest process RSS in MiB.
The last row aggregates twelve APKs. The largest peak may come from
different apps in different modes.

| App | Fast | Balanced | LowMemory |
| --- | ---: | ---: | ---: |
| F-Droid | 2.36 / 556.75 | 2.44 / 554.62 | 2.87 / 382.09 |
| LocalSend | 0.65 / 326.31 | 0.58 / 328.16 | 0.73 / 232.83 |
| Nextcloud | 5.76 / 654.23 | 5.95 / 658.05 | 7.37 / 475.52 |
| Godot | 0.63 / 376.33 | 0.76 / 375.94 | 0.80 / 279.91 |
| Logseq | 4.11 / 1187.02 | 4.48 / 754.83 | 5.24 / 746.03 |
| Markor | 1.30 / 1154.08 | 1.44 / 506.30 | 1.85 / 477.17 |
| Fossify Calculator | 0.55 / 280.27 | 0.61 / 279.83 | 0.66 / 161.05 |
| NewPipe | 1.63 / 1510.53 | 1.77 / 529.25 | 2.34 / 526.16 |
| Wikipedia | 2.08 / 1488.11 | 1.99 / 665.66 | 2.42 / 482.83 |
| QField | 0.10 / 62.55 | 0.10 / 62.70 | 0.15 / 43.95 |
| Simple Keyboard | 0.02 / 69.39 | 0.02 / 68.70 | 0.03 / 35.94 |
| Ballance | 0.01 / 14.39 | 0.01 / 13.98 | 0.02 / 13.23 |
| Total / highest RSS | 19.20 / 1510.53 | 20.15 / 754.83 | 24.48 / 746.03 |

Fast retains parsed method bodies. Balanced uses the compact path on
the four inputs at or above 96 MiB and Fast on the other 22. LowMemory
always takes the compact path with smaller first-pass batches. Neither
mode enforces a fixed memory ceiling. Tiny build times are affected by
the timer's 0.01 s resolution and process startup.

## Validation

All 78 outputs preserved the checked class and method sets. Each mode
covered 158,199 classes and 927,782 methods. For every DEX the output
was byte-identical across modes. Each passed Android SDK 37 dexdump -f
with empty stderr. The method check includes the declaring class, name,
prototype, direct or virtual category and presence of a code item.
These checks cannot prove behavioral equivalence to the original APK.

Separately, rebuilding Apktool projects for F-Droid (3 output DEX files)
and Nextcloud (10) produced matching output hashes across modes, including
automatic shard splitting. The APK launch tests in the earlier report
predate this comparison. No per-mode emulator tests were run.

## Reproduction

Use the decoded 1.2.0 input tree from the [twelve-APK benchmark](1.2.0.md).
The last argument must be a new directory. Run from the repository root.

```sh
cargo build --release --locked --bin pulse-dex
python3 benchmarks/java/build_modes.py target/release/pulse-dex "$DEXDUMP" "$ROOT/apks" "$ROOT/b12" "$ROOT/modes"
```
