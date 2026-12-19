# SPDX-License-Identifier: GPL-3.0-only
"""macOS build comparison on the pinned 1.2.0 APK corpus. See 1.2.0.md."""
import csv
import hashlib
import os
from pathlib import Path
import re
import subprocess
import sys
import zipfile

from check120 import definitions, descriptors

binary, sdk, apks, decoded, out = map(Path, sys.argv[1:])
modes = ["fast", "balanced", "low-memory"]
with Path(__file__).with_name("roundtrip-1.2.0.csv").open() as stream:
    inputs = {r["apk"]: r["sha256"] for r in csv.DictReader(stream)}
assert len(inputs) == 12
out.mkdir()
env = dict(os.environ)
env.pop("PULSE_DEX_STRICT", None)
env.pop("PULSE_DEX_PROFILE", None)
jobs = []
for apk, digest in inputs.items():
    file = apks / apk
    if hashlib.sha256(file.read_bytes()).hexdigest() != digest:
        sys.exit(f"Input mismatch: {apk}")
    with zipfile.ZipFile(file) as z:
        for dex in sorted(z.namelist()):
            if not re.fullmatch(r"classes\d*\.dex", dex):
                continue
            name = "smali" if dex == "classes.dex" else "smali_" + dex[:-4]
            src = decoded / file.stem / name
            paths = list(src.rglob("*.smali"))
            if not paths:
                sys.exit(f"No sources in {src}")
            jobs.append((file, dex, src, sum(p.stat().st_size for p in paths)))

results = {}
for i, (file, dex, src, size) in enumerate(jobs):
    # Rotate first position to spread the effects of warm filesystem caches.
    k = (i + int(env.get("PULSE_BENCH_ROTATION", "0"))) % len(modes)
    for mode in modes[k:] + modes[:k]:
        dest = out / mode / (file.stem + "." + dex)
        dest.parent.mkdir(exist_ok=True)
        command = ["/usr/bin/time", "-l", binary, "build", src, dest, "--mode", mode]
        log = subprocess.run(command, check=True, stderr=subprocess.PIPE, env=env).stderr
        seconds = float(re.search(rb"([\d.]+)\s+real\s+", log)[1])
        rss = int(re.search(rb"(\d+)\s+maximum resident set size", log)[1]) / 2**20
        results[file, dex, mode] = (dest, seconds, rss)
    print(file.name, dex, flush=True)

failed = False
with (out / "results.csv").open("w") as f:
    w = csv.writer(f, lineterminator="\n")
    w.writerow(["apk", "sha256", "dex", "smali_bytes", "mode", "seconds", "rss_mib",
                "classes", "methods", "same_classes", "same_methods", "sdk_ok", "dex_sha256"])
    for file, dex, src, size in jobs:
        with zipfile.ZipFile(file) as z:
            original = z.read(dex)
        classes = sorted(descriptors(original))
        methods = definitions(original)
        reference = None
        for mode in modes:
            dest, seconds, rss = results[file, dex, mode]
            data = dest.read_bytes()
            sdk_run = subprocess.run([sdk, "-f", dest], stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
            if sdk_run.stderr:
                print(dest.name, sdk_run.stderr[:400], file=sys.stderr)
            checks = (sorted(descriptors(data)) == classes, definitions(data) == methods,
                      sdk_run.returncode == 0 and not sdk_run.stderr.strip())
            if reference is None:
                reference = data
            elif data != reference:
                print(file.name, dex, mode, "differs from fast", file=sys.stderr)
                failed = True
            failed |= not all(checks)
            w.writerow([file.name, inputs[file.name], dex, size, mode, seconds, round(rss, 2),
                        len(classes), len(methods), *checks, hashlib.sha256(data).hexdigest()])
            f.flush()
sys.exit(int(failed))
