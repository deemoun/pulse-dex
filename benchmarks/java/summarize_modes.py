# SPDX-License-Identifier: GPL-3.0-only
"""Validate repeated build_modes.py results and print median Markdown rows."""
import csv
from pathlib import Path
from statistics import median
import sys

modes = ("fast", "balanced", "low-memory")
root = Path(__file__).parent
with (root / "roundtrip-1.2.0.csv").open() as f:
    inputs = {r["apk"]: r["sha256"] for r in csv.DictReader(f)}
runs = []
reference = {}
for path in sys.argv[1:]:
    with open(path) as f:
        rows = list(csv.DictReader(f))
    seen = set()
    for row in rows:
        key = row["apk"], row["dex"]
        mode = row["mode"]
        if (key, mode) in seen or mode not in modes or inputs[key[0]] != row["sha256"]:
            sys.exit(f"Unexpected input in {path}: {key} {mode}")
        seen.add((key, mode))
        if any(row[c] != "True" for c in ("same_classes", "same_methods", "sdk_ok")):
            sys.exit(f"Failed verification in {path}: {key} {mode}")
        if reference.setdefault(key, row["dex_sha256"]) != row["dex_sha256"]:
            sys.exit(f"Inconsistent output in {path}: {key} {mode}")
    if len(reference) != 26 or len(seen) != 78 or {k[0] for k in reference} != set(inputs):
        sys.exit(f"Incomplete corpus in {path}")
    runs.append(rows)
if len(runs) < 3:
    sys.exit("Supply at least three results.csv files")


def cell(apk, mode):
    times, peaks = [], []
    for rows in runs:
        group = [r for r in rows if r["mode"] == mode and (not apk or r["apk"] == apk)]
        times.append(sum(float(r["seconds"]) for r in group))
        peaks.append(max(float(r["rss_mib"]) for r in group))
    return f"{median(times):.2f} / {median(peaks):.2f}"


for name in [*inputs, None]:
    cells = [cell(name, mode) for mode in modes]
    print("|", name or "Total / highest RSS", "|", " | ".join(cells), "|")
