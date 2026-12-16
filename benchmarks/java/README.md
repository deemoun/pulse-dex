# Java-like export in PulseDEX

## Readability in 0.15.0

[The 0.14.0 to 0.15.0 comparison](readability-0.15.csv) covers 76,730
classes from the same NewPipe, Wikipedia and Nextcloud APKs. Files with
Smali comments fell from 14,305 to 10,883 and goto lines from 527,061 to
489,621. Assignments to argN rose from 464,155 to 465,185. More instructions
are now rendered as expressions. The new pass also costs time. Single local
exports of all three APKs took 14.43 seconds combined versus 10.05 seconds
previously. These timings are illustrative and include file I/O.

## Readability in 0.14.0

In NewPipe, ResultReceiver.writeToParcel previously reused an integer
parameter for two objects. The view now gives the objects separate names.
The following excerpts omit the intervening initialization block.

    // 0.13.0
    arg1 = this.mReceiver;
    // ...
    arg1 = arg1.asBinder();
    arg0.writeStrongBinder(arg1);

    // 0.14.0
    android.support.v4.os.IResultReceiver resultReceiver = this.mReceiver;
    // ...
    android.os.IBinder binder = resultReceiver.asBinder();
    arg0.writeStrongBinder(binder);

Run measure.py for each version and JADX on the same APKs. Keep the exported
directories alongside their results.csv files, then run from the repo root.

    python3 benchmarks/java/readability.py old-run new-run jadx-run

[Recorded results](readability.csv) use 0.13.0 as baseline and 0.14.0 as
candidate. The script checks input hashes recorded by measure.py and file
counts. Across 76,730 PulseDEX files, lines beginning with an unconditional
or conditional goto fell from 564,210 to 527,061. Lines beginning with an
assignment to argN fell from 563,986 to 464,155. Kotlin parameter naming
also affects this count. Both versions retained Smali markers in 14,305 files.

These are textual indicators. They cannot establish semantic correctness.
JADX uses different parameter names and file grouping, and all three JADX
runs were partial. Compare these counts only between PulseDEX versions.

## Full APK measurements for 0.13.0

Apple M5, 16 GiB, macOS, Rust release profile and Temurin 21.0.13.1.
One timed run per engine and input with an eight-worker limit. Each process
reads an APK and writes sources to a fresh local directory. Times include
startup and file writes. The measurement excludes input hashing and
scanning the output. RSS is the peak resident set size from macOS time -l.
[Raw measurements and input SHA-256 hashes](results.csv) include exit codes.

| APK | PulseDEX s | JADX s | PulseDEX MiB | JADX MiB | PulseDEX files with Smali / total | JADX reported errors |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| NewPipe | 3.24 | 10.71 | 138.27 | 3350.14 | 3334 / 11501 | 156 |
| Wikipedia | 4.01 | 22.94 | 131.00 | 3611.19 | 4057 / 13157 | 232 |
| Nextcloud | 11.73 | 66.23 | 109.62 | 3102.66 | 6914 / 52072 | 373 |

JADX 1.5.7 ran with resource decoding disabled and a 6 GiB heap limit.
It exited with status 3 for **all three** APKs. These times describe partial
exports. PulseDEX finished with status 0 and wrote one pseudocode file per
class. JADX performs additional restructuring and can combine classes.
The measurements describe these two workflows. They do not establish
equivalent output, Java compilability or a general speedup.

The files_with_markers column counts files containing a Smali fallback
comment for PulseDEX or a JADX ERROR or Method not decompiled marker for
JADX. These indicators have different meanings. They are not accuracy
scores. PulseDEX output can still contain labels or registers without a
fallback marker. The APK outputs were not compiled or executed.

## Real APK spot check

In NewPipe, both tools recovered the lock and conditional in
android.support.v4.os.ResultReceiver.writeToParcel (PulseDEX class index 29).
JADX recovered a separate receiver variable and a null check. PulseDEX
reused the integer parameter name for a reference and compared it with
zero. This is one example of why the pseudocode needs review alongside
Smali even when no fallback marker is present in the method.

## Controlled quality check

Both tools processed the same DEX assembled from nine methods in
[Recovery.smali](../../tests/api/fixtures/Recovery.smali). Both classes
compiled with javac. PulseDEX passed [Verify.java](Verify.java), including
NaN, signed zero, all four boolean combinations and exception cleanup.
JADX 1.5.7 failed the first high(Float.NaN, 1f) assertion. The generated
expression returned -1 where cmpg-float requires 1. The script stops on
that comparison failure. These results apply to this fixture only.

Compare [PulseDEX](pulse.java.txt) and [JADX](jadx.java.txt). The local
source path comment was removed from the saved JADX example. Both recovered
the counted loop and the three exception or monitor patterns. JADX also
chained the two calls in stringify and used shorter type names. PulseDEX
kept a named temporary and fully qualified types.

## Reproduce

Run from the repository root on macOS with Python 3, a JDK and the CLI from
[JADX 1.5.7](https://github.com/skylot/jadx/releases/tag/v1.5.7).
The official jadx-1.5.7.zip SHA-256 was
1755e4242ade71a077438723689f404079592ec7764a3a0572f98fef94ebcbf3.
Set JADX to the extracted bin/jadx path. Pass the same three APK paths
in table order and use new output directories.

    cargo build --release --locked --bin pulse-dex
    sh benchmarks/java/verify.sh "$JADX"
    python3 benchmarks/java/measure.py jadx "$JADX" jadx-out NewPipe.apk Wikipedia.apk Nextcloud.apk
    python3 benchmarks/java/measure.py pulse target/release/pulse-dex pulse-out NewPipe.apk Wikipedia.apk Nextcloud.apk

The JDK and JADX are only used for this comparison. PulseDEX runs independently.
