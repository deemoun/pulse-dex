# SPDX-License-Identifier: GPL-3.0-only
"""Summarize three matched Java exports. See README.md for limitations."""
import csv
import re
import sys
from pathlib import Path

# Count formatting patterns, not compiler diagnoses. Ignore source comments
# on separate lines and quoted literals when counting register-like tokens.
patterns = {
    "smali_lines": rb"(?m)^[ \t]*// smali:",
    "goto": rb"(?m)^[ \t]*(?:if \(.*?\) )?goto ",
    "loops": rb"(?m)^[ \t]*(?:while \(|for \(|do \{)",
    "chains": rb"\)\.[\w$]+\(",
    "lambda_notes": rb"(?m)^[ \t]*// Lambda: ",
    "imports": rb"(?m)^import ",
    "stubs": rb"Method not decompiled:",
    "builder": rb"new (?:java\.lang\.)?StringBuilder\(",
    "generic_lists": rb"\bList<",
}
patterns = {key: re.compile(value) for key, value in patterns.items()}
temporaries = re.compile(rb'(?m)^[ \t]*(?://|/\*|\*).*|"(?:\\.|[^"\\])*"|(?<![\w$.])([vr]\d+)\b')


def count(folder):
    totals = dict.fromkeys(patterns, 0)
    lines = registers = files = 0
    for file in folder.rglob("*.java"):
        data = file.read_bytes()
        files += 1
        lines += data.count(b"\n") + int(bool(data) and not data.endswith(b"\n"))
        for k, rx in patterns.items():
            totals[k] += len(rx.findall(data))
        registers += sum(bool(x) for x in temporaries.findall(data))
    if not lines:
        raise ValueError(f"No output in {folder}")
    return dict(lines=lines, temp_tokens=registers,
                temp_per_kloc=round(1000 * registers / lines, 2), **totals), files


def main(roots):
    if len(roots) != 3:
        sys.exit("compare.py [--120] BASELINE CANDIDATE JADX")
    writer = None
    baseline = None
    versions = ("1.1.0", "1.2.0") if "--120" in sys.argv else ("1.0.1", "1.1.0")
    for label, root in zip((*versions, "JADX"), roots):
        with (root / "results.csv").open() as stream:
            rows = list(csv.DictReader(stream))
        inputs = {r["apk"]: r["sha256"] for r in rows}
        if not inputs or len(inputs) != len(rows) or baseline and inputs != baseline:
            raise ValueError("APK inputs differ")
        baseline = inputs
        for row in rows:
            if row["engine"] != ("jadx" if label == "JADX" else "pulse"):
                raise ValueError("Unexpected exporter")
            stats, files = count(root / Path(row["apk"]).stem)
            if int(row["files"]) != files:
                raise ValueError("Export size changed")
            result = dict(version=label, **row, **stats)
            if writer is None:
                writer = csv.DictWriter(sys.stdout, result.keys(), lineterminator="\n")
                writer.writeheader()
            writer.writerow(result)
            sys.stdout.flush()


if __name__ == "__main__":
    main([Path(d) for d in sys.argv[1:] if d != "--120"])
