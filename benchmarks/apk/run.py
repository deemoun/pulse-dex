"""Run paired CLI benchmarks on macOS. Arguments: old_binary new_binary APK..."""
import csv
import hashlib
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time
import zipfile


def digest(path):
    result = hashlib.sha256()
    for file in sorted(path.rglob('*')) if path.is_dir() else [path]:
        if file.is_file():
            if file != path:
                result.update(file.relative_to(path).as_posix().encode() + b'\0')
            result.update(hashlib.sha256(file.read_bytes()).digest())
    return result.hexdigest()


def run(binary, mode, apk):
    with tempfile.TemporaryDirectory() as folder:
        target = Path(folder) / 'out'
        start = time.perf_counter_ns()
        proc = subprocess.run(['/usr/bin/time', '-l', binary, mode, apk, target],
                              capture_output=True, text=True, check=False)
        elapsed = (time.perf_counter_ns() - start) / 1e6
        if proc.returncode:
            raise RuntimeError(proc.stderr)
        rss = int(re.search(r'(\d+)\s+maximum resident set size', proc.stderr)[1])
        return round(elapsed, 2), round(rss / 2**20, 2), digest(target)


writer = csv.writer(sys.stdout, lineterminator='\n')
writer.writerow(['apk', 'sha256', 'mode', 'pair', 'binary', 'ms', 'rss_mib', 'output_digest'])
for apk in map(Path, sys.argv[3:]):
    sha = hashlib.sha256(apk.read_bytes()).hexdigest()
    with zipfile.ZipFile(apk) as archive:
        size = sum(i.file_size for i in archive.infolist() if i.filename.endswith('.dex'))
    for mode in ['index', 'show:0'] + (['decode'] if size <= 30 * 2**20 else []):
        expected = None
        for pair in range(4):
            for i in ([1, 2] if pair % 2 == 0 else [2, 1]):
                ms, rss, output = run(sys.argv[i], mode, apk)
                if expected is not None and expected != output:
                    raise ValueError(f'{apk.name} {mode} output mismatch')
                expected = output
                if pair:
                    writer.writerow([apk.name, sha, mode, pair, ['old', 'new'][i-1], ms, rss, output])
                    sys.stdout.flush()
