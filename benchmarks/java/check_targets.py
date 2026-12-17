# SPDX-License-Identifier: GPL-3.0-only
"""Check explicit jump targets within each PulseDEX method after export."""
import csv
from pathlib import Path
import re
import sys

JUMP = re.compile(rb"(?m)^[ \t]*(?:if \(.*?\) |case [^:]+: |default: )?goto ([\w$]+);")
LABEL = re.compile(rb"(?m)^[ \t]*([\w$]+):[ \t]*$")


def audit(root):
    failures = 0
    with (root / "results.csv").open() as stream:
        for row in csv.DictReader(stream):
            if row["engine"] != "pulse":
                raise ValueError("Use a PulseDEX export")
            total = files = 0
            for path in (root / Path(row["apk"]).stem).rglob("*.java"):
                files += 1
                data = path.read_bytes()
                if b"goto " not in data:
                    continue
                for body in data.split(b"\n    }\n"):
                    if b"goto " not in body:
                        continue
                    jumps = JUMP.findall(body)
                    if jumps:
                        total += len(jumps)
                        missing = set(jumps) - set(LABEL.findall(body))
                        if missing:
                            failures += 1
                            print(path, body.splitlines()[0][:140], sorted(missing))
            if files != int(row["files"]):
                raise ValueError("Incomplete export")
            print(row["apk"], total, "jumps including switch cases")
    print(failures, "methods with missing jump targets")
    return int(bool(failures))


if __name__ == "__main__":
    sys.exit(audit(Path(sys.argv[1])))
