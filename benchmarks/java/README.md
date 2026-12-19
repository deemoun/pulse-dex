# Java-like export in PulseDEX

[PulseDEX 1.2.0 candidate on 12 APKs](1.2.0.md)

[Fast, Balanced and LowMemory](build-modes-1.2.0.md)

## 1.1.0 with SSA expression trees and shared cleanup

[Raw measurements and SHA-256 hashes](comparison-1.1.0-trees.csv).
One timed export of the final candidate and each baseline per input on
Apple M5 macOS arm64, eight workers. Java export includes process startup
and writing files. JADX 1.5.7 ran without resources. Development builds
are excluded. Each cell gives seconds / peak RSS in MiB. The last row
sums times and takes the largest peak. Small differences need repeated runs.

| APK | 1.0.1 | 1.1.0 | JADX |
| --- | ---: | ---: | ---: |
| NewPipe | 1.89 / 145.91 | 2.09 / 149.98 | 11.79 / 3400.27 |
| Wikipedia | 2.32 / 143.83 | 2.34 / 147.39 | 21.88 / 4059.30 |
| Nextcloud | 7.04 / 135.92 | 7.06 / 133.16 | 33.53 / 4150.28 |
| Total / highest RSS | 11.25 / 145.91 | 11.49 / 149.98 | 67.20 / 4150.28 |

| Output pattern | 1.0.1 | Previous 1.1.0 | Current 1.1.0 | JADX |
| --- | ---: | ---: | ---: | ---: |
| Register tokens | 7,287,670 | 5,166,436 | 5,126,147 | 70,427 |
| Register tokens per 1,000 lines | 805.32 | 580.27 | 577.66 | 9.82 |
| Chained calls | 32 | 28,236 | 28,282 | 127,737 |
| StringBuilder constructions | 22,118 | 18,971 | 18,952 | 2,650 |
| Jump lines excluding switch cases | 489,621 | 254,089 | 254,089 | 6,690 |
| Loop headers | 9,619 | 27,378 | 27,378 | 50,835 |
| Retained Smali lines | 93,695 | 75,944 | 75,944 | n/a |

The previous candidate is the shared-exits run below. Layout and class
grouping affect these proxies. The changes reduced temporary register
references by 40,289. Retained instructions and jump counts did not change.

| APK | 1.0.1 files retaining Smali | 1.1.0 files retaining Smali | 1.1.0 methods retaining Smali | JADX errors | JADX stub markers |
| --- | ---: | ---: | ---: | ---: | ---: |
| NewPipe | 2,583 | 1,855 | 3,433 | 156 | 220 |
| Wikipedia | 2,576 | 1,810 | 3,043 | 232 | 294 |
| Nextcloud | 5,724 | 5,045 | 9,609 | 373 | 542 |
| Total | 10,883 | 8,710 | 16,085 | 761 | 1,056 |

PulseDEX returned 0 on all six exports. JADX returned 3 on all three.
JADX errors can overlap stubs and cannot be directly compared to retained
Smali. The target checker resolved all 284,982 explicit jump targets,
including case dispatch. Selected JVM fixtures exercised evaluation order
and five exits from a try with two handlers and a shared finally.
The full APK exports were not checked for semantic equivalence.

[PulseDEX 1.2.0 candidate on 12 APKs](1.2.0.md)

[Fast, Balanced and LowMemory](build-modes-1.2.0.md)

## 1.1.0 with shared exits, SSA forwarding and Kotlin lambdas

[Raw data and input hashes](comparison-1.1.0-branches.csv). One fresh
Java export per APK and engine on macOS arm64 Apple M5, eight workers,
JADX 1.5.7 without resources. Times include startup and writing source.
Cells show seconds / peak RSS in MiB. The final row sums elapsed times
and takes the maximum RSS. Repeat before interpreting small differences.

| APK | 1.0.1 | 1.1.0 | JADX |
| --- | ---: | ---: | ---: |
| NewPipe | 1.97 / 144.70 | 2.49 / 144.53 | 11.39 / 3511.72 |
| Wikipedia | 2.41 / 141.80 | 2.42 / 145.80 | 21.80 / 4051.44 |
| Nextcloud | 7.10 / 134.58 | 7.16 / 135.56 | 35.65 / 4049.39 |
| Total / highest RSS | 11.48 / 144.70 | 12.07 / 145.80 | 68.84 / 4051.44 |

| Output pattern | 1.0.1 | Previous 1.1.0 | Current 1.1.0 | JADX |
| --- | ---: | ---: | ---: | ---: |
| Jump lines excluding case dispatch | 489,621 | 267,113 | 254,089 | 6,680 |
| Loop headers | 9,619 | 24,588 | 27,378 | 50,856 |
| Register tokens per 1,000 lines | 805.32 | 581.83 | 580.27 | 9.84 |
| Chained calls | 32 | 28,160 | 28,236 | 127,757 |
| Retained Smali lines | 93,695 | 75,944 | 75,944 | n/a |

Lambda annotations rose from 970 to 998 since the previous candidate.
They describe recognized forwarders. The counts depend on layout and
class grouping. They cannot establish equivalence to the original program.

Both PulseDEX builds exited successfully for each input. Retained
instructions occurred in 10,883 baseline files and 8,710 candidate files.
Of 467,478 candidate methods, 16,085 retained Smali and 40,034 had jumps.
These groups overlap. The target checker found no missing labels among
284,982 jumps including case dispatch.

JADX exited with status 3 on each APK. It reported 156, 232 and 373
errors respectively. Stub counts were 221, 294 and 541. Stubs may
overlap errors. PulseDEX fallback counts measure a different condition.

[PulseDEX 1.2.0 candidate on 12 APKs](1.2.0.md)

[Fast, Balanced and LowMemory](build-modes-1.2.0.md)

## 1.1.0 with nested regions and register lifetimes

[Measurements and APK hashes](comparison-1.1.0-wide.csv). One Java export
per input, including startup and file output, on Apple M5 macOS arm64,
eight workers, JADX 1.5.7 without resources. Each cell gives seconds and
peak RSS in MiB. The last row sums time and takes the largest peak.
Small differences need repeated measurements.

| APK | PulseDEX 1.0.1 | PulseDEX 1.1.0 | JADX |
| --- | ---: | ---: | ---: |
| NewPipe | 1.75 / 146.02 | 2.30 / 144.61 | 8.61 / 3231.48 |
| Wikipedia | 2.19 / 141.58 | 2.18 / 143.31 | 20.73 / 3897.97 |
| Nextcloud | 6.59 / 135.41 | 6.50 / 130.19 | 35.10 / 3902.30 |
| Total / highest RSS | 10.53 / 146.02 | 10.98 / 144.61 | 64.44 / 3902.30 |

| Output pattern | 1.0.1 | Previous 1.1.0 | Current 1.1.0 | JADX |
| --- | ---: | ---: | ---: | ---: |
| Jump lines excluding case dispatch | 489,621 | 267,705 | 267,113 | 6,680 |
| Loop headers | 9,619 | 24,575 | 24,588 | 50,858 |
| Register tokens per 1,000 lines | 805.32 | 611.91 | 581.83 | 9.84 |
| Chained calls | 32 | 24,661 | 28,160 | 127,748 |
| Retained Smali lines | 93,695 | 76,140 | 75,944 | n/a |

The previous build is documented below. Both PulseDEX versions exited
successfully on all inputs. Files with retained instructions fell from
10,883 in 1.0.1 to 8,710. In this candidate 16,085 of 467,478 methods
retain instructions and 41,631 have jumps. These groups overlap.
The target checker found no missing labels across 298,034 jumps including
case dispatch. It does not check semantic equivalence.

JADX exited with status 3 on all three inputs and reported 156, 232 and
373 errors respectively. The 219, 295 and 541 stub markers can overlap
with those diagnoses. The engines group classes differently and report
different failures. Output patterns are proxies for readability only.

[PulseDEX 1.2.0 candidate on 12 APKs](1.2.0.md)

[Fast, Balanced and LowMemory](build-modes-1.2.0.md)

## 1.1.0 with primary expressions, liveness and mixed control flow

[Final data and SHA-256 hashes](comparison-1.1.0-live.csv). One export
per tool and APK for the final comparison, including startup and Java file
output. Earlier development runs are excluded. Same macOS arm64 Apple M5
and eight-worker configuration as below. Values are elapsed seconds /
peak RSS in MiB. Small timing differences require repeated runs.

| APK | PulseDEX 1.0.1 | PulseDEX 1.1.0 | JADX 1.5.7 |
| --- | ---: | ---: | ---: |
| NewPipe | 1.80 / 146.59 | 2.00 / 146.92 | 9.64 / 3499.34 |
| Wikipedia | 2.22 / 142.91 | 2.20 / 141.44 | 23.18 / 4195.59 |
| Nextcloud | 6.86 / 136.72 | 6.78 / 131.50 | 37.13 / 4497.41 |
| Total / highest RSS | 10.88 / 146.59 | 10.98 / 146.92 | 69.95 / 4497.41 |

| Output pattern | 1.0.1 | Previous candidate | Current candidate | JADX |
| --- | ---: | ---: | ---: | ---: |
| Jump lines without switch cases | 489,621 | 351,516 | 267,705 | 6,658 |
| Loop headers | 9,619 | 21,576 | 24,575 | 50,827 |
| Register tokens per 1,000 lines | 805.32 | 610.61 | 611.91 | 9.78 |
| Chained calls | 32 | 15,278 | 24,661 | 127,725 |
| StringBuilder constructions | 22,118 | 19,007 | 18,973 | 2,650 |
| Retained Smali lines | 93,695 | 76,140 | 76,140 | n/a |

The previous candidate comes from the expression optimization run below.
Raw register tokens fell from 5,553,593 to 5,489,017 but output also
shortened, so token density increased slightly. Pattern counts include
formatting differences and are not correctness measures.

| APK | 1.1.0 methods with Smali | With jumps | Both | JADX errors | Stub markers |
| --- | ---: | ---: | ---: | ---: | ---: |
| NewPipe | 3,441 | 9,155 | 2,697 | 156 | 221 |
| Wikipedia | 3,052 | 10,133 | 2,499 | 232 | 293 |
| Nextcloud | 9,648 | 23,555 | 6,786 | 373 | 542 |
| Total | 16,141 | 42,843 | 11,982 | 761 | 1,056 |

Both PulseDEX builds exited successfully. 10,883 baseline files and
8,733 candidate files retained instructions. All JADX runs returned 3.
Its errors and stub markers may overlap and differ from PulseDEX fallbacks.

Run `python3 benchmarks/java/check_targets.py candidate` after measure.py.
The checker found targets for 75,704 / 94,527 / 134,889 explicit jumps
including switch cases. It checks label presence within a method, not
control-flow equivalence. JVM fixtures covered nested calls, constructors,
field access, array indexing, casts and exceptions. The three full apps
were exported only.

[PulseDEX 1.2.0 candidate on 12 APKs](1.2.0.md)

[Fast, Balanced and LowMemory](build-modes-1.2.0.md)

## 1.1.0 with expression optimization and SSA lowering

[Fresh measurements and input hashes](comparison-1.1.0-opt.csv) for NewPipe
1017, Wikipedia 50622 and Nextcloud. One process per APK and tool on Apple
M5 macOS arm64, including startup and Java file I/O. The reproduction
commands below use eight workers. Each cell gives seconds / peak RSS in
MiB. A single run cannot establish a small performance difference.

| APK | PulseDEX 1.0.1 | PulseDEX 1.1.0 | JADX 1.5.7 |
| --- | ---: | ---: | ---: |
| NewPipe | 1.77 / 146.97 | 2.03 / 148.55 | 8.61 / 3646.28 |
| Wikipedia | 2.18 / 142.47 | 2.11 / 140.91 | 21.21 / 4206.86 |
| Nextcloud | 6.45 / 132.59 | 6.08 / 129.95 | 33.16 / 4375.48 |
| Total / highest RSS | 10.40 / 146.97 | 10.22 / 148.55 | 62.98 / 4375.48 |

| Output pattern | 1.0.1 | Previous candidate | Current candidate | JADX |
| --- | ---: | ---: | ---: | ---: |
| Register tokens per 1,000 lines | 805.32 | 613.85 | 610.61 | 9.81 |
| Jump lines | 489,621 | 359,643 | 351,516 | 6,648 |
| Loop headers | 9,619 | 18,606 | 21,576 | 50,864 |
| Chained calls | 32 | 15,280 | 15,278 | 127,762 |
| StringBuilder constructions | 22,118 | 19,007 | 19,007 | 2,650 |
| Retained Smali lines | 93,695 | 76,140 | 76,140 | n/a |

Loop headers include explicit while (true) loops with breaks. Register names,
formatting and diagnostics vary by exporter. These counts measure output
patterns and cannot guarantee source equivalence. The previous candidate
comes from the preceding basic-block IR run.

| APK | 1.1.0 methods with Smali | With jumps | Both | JADX errors | Stub markers |
| --- | ---: | ---: | ---: | ---: | ---: |
| NewPipe | 3,441 | 9,485 | 2,859 | 156 | 219 |
| Wikipedia | 3,052 | 10,486 | 2,698 | 232 | 292 |
| Nextcloud | 9,648 | 24,936 | 7,616 | 373 | 541 |
| Total | 16,141 | 44,907 | 13,173 | 761 | 1,052 |

Both PulseDEX versions exited successfully on all inputs. Files with
retained instructions fell from 10,883 to 8,733. JADX exited with status 3
for each input and wrote partial output. Its reported errors and stub markers
can overlap. Neither is directly comparable with retained Smali.

The expression tree covers a subset of integer arithmetic. Propagation
and dead assignment removal stop at block boundaries. SSA lowering
coalesces compatible versions when exact types agree. Ambiguous or
unstructured cases keep their existing representation. JVM checks covered
both sides of a typed join and preservation of an unused division that
can throw. The three full applications were only exported.

[PulseDEX 1.2.0 candidate on 12 APKs](1.2.0.md)

[Fast, Balanced and LowMemory](build-modes-1.2.0.md)

## 1.1.0 with basic-block IR, statement AST and global SSA

[Fresh measurements and SHA-256 hashes](comparison-1.1.0-ir.csv). One
sequential run per tool and APK on the same macOS arm64 Apple M5. Times
include startup and Java output. See reproduction commands below. Each
cell shows elapsed seconds / peak RSS in MiB. The previous candidate
was measured separately.

| APK | PulseDEX 1.0.1 | PulseDEX 1.1.0 | JADX 1.5.7 |
| --- | ---: | ---: | ---: |
| NewPipe | 1.87 / 145.14 | 2.19 / 143.77 | 11.36 / 3085.95 |
| Wikipedia | 2.29 / 143.81 | 2.01 / 138.61 | 23.04 / 4203.45 |
| Nextcloud | 6.67 / 133.94 | 5.95 / 133.19 | 44.03 / 4169.47 |
| Total / highest RSS | 10.83 / 145.14 | 10.10 / 143.77 | 78.43 / 4203.45 |

| Output pattern | 1.0.1 | Previous candidate | Current candidate | JADX |
| --- | ---: | ---: | ---: | ---: |
| Register tokens per 1,000 lines | 805.32 | 618.40 | 613.85 | 9.81 |
| Jump lines | 489,621 | 359,643 | 359,643 | 6,680 |
| Loop headers | 9,619 | 18,606 | 18,606 | 50,810 |
| Chained calls | 32 | 15,342 | 15,280 | 127,703 |
| StringBuilder constructions | 22,118 | 19,007 | 19,007 | 2,650 |
| Retained Smali lines | 93,695 | 76,140 | 76,140 | n/a |

Comparing same-index Java files to the previous candidate, 1,489 / 1,577 /
5,283 files differed by content. Changes include single-use predicate calls
and merging nested guards. Output differences do not prove improved fidelity.
The AST represents structured statements with textual expressions. Methods
with unresolved jumps use the linear renderer. Method-wide SSA tracks types
and selected scalar facts within work limits. No full APK was recompiled.

Both PulseDEX versions exported all inputs successfully. 10,883 / 8,733
files retained Smali. The candidate reports 3,441 / 3,052 / 9,648 methods
with retained instructions and 10,122 / 11,003 / 27,246 with explicit jumps.
JADX exited with status 3 on all inputs and reported 156 / 232 / 373 errors.
The 221 / 296 / 543 stub markers may overlap with those errors. These are
different diagnostics and should not be combined or directly ranked.

[PulseDEX 1.2.0 candidate on 12 APKs](1.2.0.md)

[Fast, Balanced and LowMemory](build-modes-1.2.0.md)

## 1.1.0 with dominance analysis and asynchronous file output

[Raw results and input hashes](comparison-1.1.0-cfg.csv). One fresh process
per tool and APK, macOS arm64 on Apple M5. The commands below include startup
and Java file output. Eight Rayon workers and one bounded sequential writer
were used for the candidate. JADX 1.5.7 used eight workers with resources
disabled. The previous candidate was timed separately. These are illustrative
wall times, not estimates of isolated renderer throughput.

| APK | 1.0.1 seconds / MiB | 1.1.0 seconds / MiB | JADX seconds / MiB |
| --- | ---: | ---: | ---: |
| NewPipe | 1.80 / 145.09 | 1.92 / 148.52 | 10.28 / 3412.86 |
| Wikipedia | 2.30 / 141.03 | 2.14 / 145.17 | 22.78 / 3686.33 |
| Nextcloud | 6.80 / 135.02 | 6.22 / 131.06 | 41.22 / 3787.83 |
| Total / highest RSS | 10.90 / 145.09 | 10.28 / 148.52 | 74.28 / 3787.83 |

| Output pattern | 1.0.1 | Previous candidate | Current candidate | JADX |
| --- | ---: | ---: | ---: | ---: |
| Jump lines | 489,621 | 363,523 | 359,643 | 6,680 |
| Loop headers | 9,619 | 17,865 | 18,606 | 50,849 |
| Register tokens per 1,000 lines | 805.32 | 618.57 | 618.40 | 9.84 |
| Chained calls | 32 | 15,341 | 15,342 | 127,754 |
| StringBuilder constructions | 22,118 | 19,005 | 19,007 | 2,650 |
| Retained Smali lines | 93,695 | 77,616 | 76,140 | n/a |

The Java example counted 3,840 try blocks, 3,206 catches, 634 finally blocks
and 1,724 synchronized blocks, up from 3,140 / 2,595 / 545 / 1,696.
Control-flow analysis is bounded and targets shared exits. Complex exception
graphs and irreducible control flow may retain low-level instructions.

| APK | 1.1.0 methods with Smali | With jumps | Both | JADX errors | JADX stubs |
| --- | ---: | ---: | ---: | ---: | ---: |
| NewPipe | 3,441 | 10,122 | 2,859 | 156 | 222 |
| Wikipedia | 3,052 | 11,003 | 2,698 | 232 | 294 |
| Nextcloud | 9,648 | 27,246 | 7,616 | 373 | 541 |
| Total | 16,141 | 48,371 | 13,173 | 761 | 1,057 |

Both PulseDEX builds exited successfully on all inputs. 10,883 baseline
files and 8,733 candidate files retained Smali. JADX produced partial output
with status 3 on each APK. Its errors and stub markers can overlap. These
metrics are distinct from PulseDEX fallback counts. Output patterns are
heuristics and do not verify equivalent behavior or compilation.

[PulseDEX 1.2.0 candidate on 12 APKs](1.2.0.md)

[Fast, Balanced and LowMemory](build-modes-1.2.0.md)

## 1.1.0 with control-flow regions and method reports

[Fresh exports and SHA-256 hashes](comparison-1.1.0-regions.csv) use the
same inputs and commands as the previous run below. Each cell shows elapsed
seconds / peak RSS in MiB for one fresh process including file I/O.
The two PulseDEX builds completed all exports. JADX 1.5.7 exited with
code 3 on all inputs and still wrote partial output.

| APK | PulseDEX 1.0.1 | PulseDEX 1.1.0 | JADX |
| --- | ---: | ---: | ---: |
| NewPipe | 1.78 / 147.70 | 2.68 / 147.59 | 10.63 / 3289.31 |
| Wikipedia | 2.18 / 141.14 | 2.81 / 146.39 | 21.78 / 3510.41 |
| Nextcloud | 6.79 / 133.97 | 8.33 / 135.44 | 39.03 / 3602.02 |
| Total seconds / highest RSS | 10.75 / 147.70 | 13.82 / 147.59 | 71.44 / 3602.02 |

| Output pattern | 1.0.1 | Earlier 1.1.0 | Current 1.1.0 | JADX |
| --- | ---: | ---: | ---: | ---: |
| Explicit jump lines | 489,621 | 427,435 | 363,523 | 6,664 |
| Register tokens per 1,000 lines | 805.32 | 745.14 | 618.57 | 9.80 |
| Chained calls | 32 | 9,582 | 15,341 | 127,706 |
| StringBuilder constructions | 22,118 | 21,838 | 19,005 | 2,650 |
| Loop headers | 9,619 | 17,865 | 17,865 | 50,816 |

### Diagnostics

| APK | 1.0.1 methods retaining Smali | 1.1.0 methods retaining Smali | 1.1.0 methods with jumps | JADX reported errors | JADX stub markers |
| --- | ---: | ---: | ---: | ---: | ---: |
| NewPipe | 4,786 | 3,545 | 10,264 | 156 | 221 |
| Wikipedia | 4,301 | 3,133 | 11,129 | 232 | 295 |
| Nextcloud | 11,480 | 10,191 | 27,709 | 373 | 541 |
| Total | 20,567 | 16,869 | 49,102 | 761 | 1,057 |

Run `cargo run --release --example java -- app.apk` for method reports.
The renderer counted 467,478 declarations including native and abstract
methods, with 13,590 methods in both diagnostic categories. The 1.0.1
estimate splits each Java file on closing braces at four spaces of indent
and counts sections containing a Smali marker. This matched the API on all
three 1.1.0 exports. Retained lines stayed at 77,616 since the previous
candidate. The categories overlap and are distinct from JADX errors.
The 100,000 jump goal remains unmet. Local SSA splitting stops at control
flow boundaries. Ambiguous scopes, unknown builder arguments and complex
handlers may remain explicit. No full APK recompilation was attempted.

## Previous 1.1.0 release candidate vs 1.0.1 and JADX 1.5.7

[Raw data including SHA-256 hashes](comparison-1.1.0.csv) for a single
export per APK and tool on an Apple M5, macOS arm64. Each cell gives
elapsed seconds and peak RSS in MiB. This includes process startup and
writing Java files. Inputs were read for hashing before the timed runs.
Small timing differences may be noise.

| APK | PulseDEX 1.0.1 | PulseDEX 1.1.0 | JADX |
| --- | ---: | ---: | ---: |
| NewPipe 1017 | 1.85 / 146.55 | 1.93 / 148.64 | 10.28 / 3108.22 |
| Wikipedia 50622 | 2.24 / 141.89 | 2.37 / 145.98 | 20.64 / 3151.42 |
| Nextcloud | 6.84 / 136.17 | 7.22 / 135.73 | 31.57 / 3938.44 |
| Total seconds / highest RSS | 10.93 / 146.55 | 11.52 / 148.64 | 62.49 / 3938.44 |

| Output pattern | 1.0.1 | 1.1.0 | JADX |
| --- | ---: | ---: | ---: |
| Java files | 76,730 | 76,730 | 39,461 |
| vN or rN tokens per 1,000 lines | 805.32 | 745.14 | 9.79 |
| Explicit goto lines | 489,621 | 427,435 | 6,664 |
| Loop headers | 9,619 | 17,865 | 50,819 |
| Chained calls | 32 | 9,582 | 127,720 |
| Generic List references | 60 | 10,081 | 13,403 |
| StringBuilder constructions | 22,118 | 21,838 | 2,650 |

The patterns approximate readability. File grouping, names and formatting
differ. Matches can include diagnostic text, particularly jumps in JADX
dumps. PulseDEX emits one file per class. It still uses many register names
and explicit jumps. 1.1.0 also annotated 970 lambda forwarders while keeping
the underlying code. Builder rewrites remain limited.

Both PulseDEX versions exited successfully for all three inputs. Files
containing retained Smali fell from 10,883 to 8,975 and retained lines
from 93,695 to 77,616. PulseDEX has no comparable per-method error count.
JADX produced partial output with exit code 3 for each APK, reporting 155,
232 and 373 errors respectively. Across the three exports 765 files had
error or stub markers and there were 1,058 occurrences of
`Method not decompiled:`. These counts overlap. None of these metrics
establishes semantic equivalence or whole-APK compilability.

### Reproduce on macOS

Build each PulseDEX revision with `cargo build --locked --release --bin pulse-dex`
and keep separate binaries. The baseline was 8f51276. Use JDK 21 for JADX.
The script sets a 6 GiB Java heap limit and disables resource decoding.
Set the binary paths and pass the three APK paths as positional arguments.

```sh
export RAYON_NUM_THREADS=8
python3 benchmarks/java/measure.py pulse "$PULSE101" base "$@"
python3 benchmarks/java/measure.py pulse "$PULSE110" candidate "$@"
python3 benchmarks/java/measure.py jadx "$JADX" jadx-export "$@"
python3 benchmarks/java/compare.py base candidate jadx-export > comparison.csv
```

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

## Java view in 1.1.0

The same instrumented `examples/java.rs` ran against the 1.0.1 library
(8f51276) and the first local 1.1.0 candidate. Run
`cargo run --locked --release --example java -- INPUT.apk` once per input.
The example counts lines starting with a jump or a conditional jump,
and loop headers starting with `while (`, `do {` or `for (`. Enhanced
loops are included in the loop totals. Switch arms are excluded from
the jump count. These are output shape metrics, not semantic equivalence
tests or timing results.

| APK | Classes | Jumps 1.0.1 → 1.1.0 | Loops 1.0.1 → 1.1.0 | Enhanced for | Retained Smali lines in both |
| --- | ---: | ---: | ---: | ---: | ---: |
| NewPipe 1017 | 11,501 | 109,836 → 107,437 | 1,289 → 2,317 | 47 | 22,962 |
| Wikipedia 50622 | 13,157 | 146,453 → 143,809 | 1,197 → 2,279 | 46 | 22,842 |
| Nextcloud | 52,072 | 233,332 → 220,029 | 7,133 → 12,973 | 204 | 47,891 |

Input SHA-256 digests

```text
576228432fd261ab3d34b30ea9d5a23b3d53022e18c98f5b5e2e18b885988f05  org.schabi.newpipe_1017.apk
16741bce50de62cd50dee015d4ff1d48708aabd5233760d36b3601903e37212f  org.wikipedia_50622.apk
6c6ccd4e2a91b25ad0a2e2e64a87c8906179778ad511f30cbb5332ead048c57e  Nextcloud.apk
```

### Second 1.1.0 pass

The same APK digests and release-mode example were used before and
after the changes to exception handling, monitor recovery, constructor
resolution, switch arms, conditionals, type propagation and Kotlin calls.
The first column of each comparison is the first 1.1.0 candidate above.

| APK | Retained Smali lines | Classes with retained Smali | Explicit jumps | Structured loops | New case labels |
| --- | ---: | ---: | ---: | ---: | ---: |
| NewPipe | 22,962 → 17,576 | 2,583 → 1,894 | 107,437 → 105,501 | 2,317 → 2,396 | 3,047 |
| Wikipedia | 22,842 → 16,878 | 2,576 → 1,859 | 143,809 → 141,357 | 2,279 → 2,351 | 4,743 |
| Nextcloud | 47,891 → 43,162 | 5,724 → 5,222 | 220,029 → 216,451 | 12,973 → 13,118 | 2,321 |
| Total | 93,695 → 77,616 | 10,883 → 8,975 | 471,275 → 463,309 | 17,569 → 17,865 | 10,111 |

| Rendered lines | First pass | Second pass |
| --- | ---: | ---: |
| Enhanced for | 297 | 303 |
| try | 2,839 | 3,140 |
| catch | 2,294 | 2,595 |
| finally | 545 | 545 |
| synchronized | 1,355 | 1,696 |
| case labels without goto | 0 | 10,111 |
| Lines containing a ternary expression | 10,443 | 31,171 |

The switch counter counts labels, including shared keys. The ternary
counter also includes expressions that were already present for numeric
comparisons. The Intrinsics counter only matches fully qualified names.
A shorter helper name can reduce it without removing a runtime check.
The finally count was unchanged on these inputs. The new combined
try/catch/finally and matching cleanup paths have synthetic regression
tests. No APK was rebuilt or run for this comparison.
