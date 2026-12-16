# APK browsing and disassembly on macOS

PulseDEX 0.7.0 (bf5e01e) and 0.8.0, Apple M5, Rust 1.99.1, default release builds. Times include process startup and output writes. Each cell shows the median of three measured runs after one warm-up per binary, with alternating execution order. Some runs overlapped local builds. Treat small timing differences as noise.

The runner checks SHA-256 digests of the output files and relative paths after each run. All outputs matched. The CSV includes input hashes and individual measurements. Nextcloud.apk is com.nextcloud.client_350010090.apk. Full decode is skipped above 30 MiB of aggregate DEX data to limit temporary disk usage. RSS is the process peak reported by macOS /usr/bin/time -l.

| APK | Operation | 0.7 ms | 0.8 ms | 0.7 MiB | 0.8 MiB |
| --- | --- | ---: | ---: | ---: | ---: |
| Nextcloud.apk | index | 197.07 | 18.31 | 326.95 | 21.89 |
| Nextcloud.apk | show:0 | 211.21 | 34.44 | 327.38 | 60.34 |
| org.schabi.newpipe_1017.apk | index | 75.1 | 30.05 | 81.69 | 16.38 |
| org.schabi.newpipe_1017.apk | show:0 | 75.67 | 60.91 | 82.41 | 62.52 |
| org.schabi.newpipe_1017.apk | decode | 1450.49 | 1145.92 | 1215.84 | 176.44 |
| org.wikipedia_50622.apk | index | 83.3 | 33.39 | 89.36 | 18.58 |
| org.wikipedia_50622.apk | show:0 | 82.74 | 26.16 | 89.95 | 25.36 |
| org.wikipedia_50622.apk | decode | 1622.82 | 1559.99 | 1285.62 | 179.77 |
| net.gsantner.markor_164.apk | index | 128.89 | 46.46 | 70.42 | 14.8 |
| net.gsantner.markor_164.apk | show:0 | 193.85 | 149.65 | 71.08 | 56.66 |
| net.gsantner.markor_164.apk | decode | 1397.51 | 1652.5 | 944.62 | 174.83 |
| org.fossify.math_10.apk | index | 40.04 | 21.96 | 32.08 | 8.36 |
| org.fossify.math_10.apk | show:0 | 37.91 | 39.39 | 32.19 | 27.12 |
| org.fossify.math_10.apk | decode | 628.3 | 561.96 | 221.3 | 48.45 |
| rkr.simplekeyboard.inputmethod_150.apk | index | 11.13 | 8.65 | 5.05 | 3.41 |
| rkr.simplekeyboard.inputmethod_150.apk | show:0 | 13.64 | 13.91 | 6.91 | 6.86 |
| rkr.simplekeyboard.inputmethod_150.apk | decode | 53.5 | 50.0 | 62.64 | 62.56 |

Build each revision with cargo build --release --workspace --locked and keep a copy of each pulse-dex binary. Run from the repository root on macOS. Supply the six APK files listed above.

    python3 benchmarks/apk/run.py /path/to/old /path/to/new /path/to/apks/*.apk > results.csv

## Markor repeat

The first Markor run overlapped compilation. A separate repeat after the build finished is recorded in markor-repeat.csv. Medians for 0.7.0 and 0.8.0 follow.

- index took 58.84 ms and 22.88 ms.
- show:0 took 59.51 ms and 50.54 ms.
- decode took 961.24 ms and 934.64 ms.

## Repeated lookups in 0.9.0

Both paths use the same release binary on Apple M5. Each measurement
includes indexing and rendering the final ten classes in ascending order.
Independent calls use ApkFile::index followed by ten smali_at_path calls.
The browser opens once per measurement and caches the last parsed DEX.
This workload favors nearby classes. Alternating DEX files can evict the
cache on every call. Times exclude printing, signature checks and GUI work.

| APK | Independent calls (ms) | Browser (ms) |
| --- | ---: | ---: |
| Nextcloud | 290.00 | 49.24 |
| NewPipe | 273.01 | 27.01 |
| Wikipedia | 304.11 | 30.27 |
| Markor | 213.45 | 22.50 |

Run the command below with the corresponding APKs identified by SHA-256
in results.csv. The example alternates order, discards one warm-up pair,
reports medians of three pairs, and checks every rendered string for equality.

    cargo run --locked --release --example browse_bench -- /path/to/*.apk

## Navigation index in 0.11.0

One local smoke measurement per mode on Apple M5 with the default release
binary. The first process built and persisted an index in an empty cache.
The next process loaded that index. Both printed completions for the same
prefix to files, which matched byte for byte. These timings include process
startup, input hashing, query and output. They do not measure GUI startup.

| APK | Build and save | Load | Matching definitions |
| --- | ---: | ---: | ---: |
| NewPipe | 1.49 s | 0.06 s | 1774 |
| Wikipedia | 1.64 s | 0.10 s | 2496 |
| Nextcloud | 3.68 s | 0.28 s | 11731 |

Reproduce on macOS using the APK hashes from results.csv and a fresh directory.

    cargo build --release --locked
    dir=$(mktemp -d)
    for run in first repeat; do
        /usr/bin/time -l target/release/pulse-dex nav app.apk complete 'Landroidx/core/' "$dir" > "$dir/$run"
    done
    cmp "$dir/first" "$dir/repeat"

## Java-like views in 0.12.0

One local release run per APK on Apple M5. The java example renders all
classes in numeric DEX order, checks output map lengths, counts retained
Smali comments and discards each view. Times include startup and reporting.
They exclude file export and GUI work. A successful render checks coverage
and stability only. Even a class with no retained Smali can contain labels,
register names or approximations of the original program.

| APK | Classes | With Smali comments | Output lines | Wall time | Peak RSS (MiB) |
| --- | ---: | ---: | ---: | ---: | ---: |
| NewPipe | 11,501 | 3,424 | 1,650,239 | 1.20 s | 136.4 |
| Wikipedia | 13,157 | 4,133 | 1,963,670 | 1.33 s | 127.7 |
| Nextcloud | 52,072 | 7,721 | 5,521,033 | 3.17 s | 111.2 |

Use the APK hashes in results.csv. On macOS run the following for each input.

    cargo build --locked --release --example java
    /usr/bin/time -l target/release/examples/java app.apk
