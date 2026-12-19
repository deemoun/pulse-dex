# PulseDEX 1.2.0 directory build modes

Balanced used 50.3% less peak RSS than Fast with 4.7% more elapsed time
on this sample, based on medians across three runs.

## Method

macOS arm64, Apple M5, release CLI, up to eight workers. Inputs match
the [earlier comparison](1.2.0.md) by SHA-256. All three modes used
the same 26 decoded Smali directories. For each DEX we rotated the first
mode and timed a fresh build process including output writes.
We repeated the corpus three times, shifting the order so each mode ran
first once per DEX. The raw data for [run 1](build-modes-1.2.0.csv),
[run 2](build-modes-1.2.0-run2.csv) and [run 3](build-modes-1.2.0-run3.csv)
include input and output hashes.
No decoding, APK packaging, signing or external validation time is included.

Each cell shows the median total elapsed seconds and median peak RSS in MiB.
For each pass, we summed wall times and took the highest process RSS before
computing the medians. The total is computed independently of the app rows.
The last row aggregates twelve APKs. The largest peak may come from
different apps in different modes.

| App | Fast | Balanced | LowMemory |
| --- | ---: | ---: | ---: |
| F-Droid | 1.97 / 554.27 | 1.96 / 553.98 | 2.50 / 380.17 |
| LocalSend | 0.53 / 326.94 | 0.52 / 325.83 | 0.64 / 232.58 |
| Nextcloud | 5.24 / 655.03 | 5.24 / 656.67 | 6.52 / 474.09 |
| Godot | 0.56 / 375.53 | 0.62 / 376.23 | 0.71 / 277.94 |
| Logseq | 3.52 / 1184.48 | 3.77 / 749.56 | 4.29 / 744.25 |
| Markor | 1.12 / 1156.56 | 1.21 / 506.38 | 1.32 / 477.42 |
| Fossify Calculator | 0.43 / 280.80 | 0.42 / 281.66 | 0.56 / 162.61 |
| NewPipe | 1.45 / 1507.33 | 1.57 / 532.91 | 1.66 / 521.97 |
| Wikipedia | 1.60 / 1494.53 | 1.77 / 666.27 | 1.99 / 485.53 |
| QField | 0.09 / 62.56 | 0.09 / 62.59 | 0.11 / 44.83 |
| Simple Keyboard | 0.02 / 69.16 | 0.02 / 69.05 | 0.02 / 35.95 |
| Ballance | 0.01 / 14.17 | 0.01 / 14.39 | 0.01 / 13.09 |
| Total / highest RSS | 16.52 / 1507.33 | 17.30 / 749.56 | 20.61 / 744.25 |

Fast retains parsed method bodies. Balanced uses the compact path on
the four inputs at or above 96 MiB and Fast on the other 22. LowMemory
always takes the compact path with smaller first-pass batches. Neither
mode enforces a fixed memory ceiling. Tiny build times are affected by
the timer's 0.01 s resolution and process startup.

## Validation

All 234 outputs preserved the checked class and method sets. Each mode per pass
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
for i in 0 1 2; do
  PULSE_BENCH_ROTATION=$i python3 benchmarks/java/build_modes.py target/release/pulse-dex "$DEXDUMP" "$ROOT/apks" "$ROOT/b12" "$ROOT/run$i"
done
python3 benchmarks/java/summarize_modes.py "$ROOT"/run[012]/results.csv
```
