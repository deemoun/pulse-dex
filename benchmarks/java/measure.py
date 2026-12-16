"""Measure macOS source export. Pass engine, binary, fresh output root, APKs."""
import csv
from hashlib import sha256
import os
from pathlib import Path
import re
import subprocess
import sys

engine, binary, root, *inputs = sys.argv[1:]
if engine not in ('jadx', 'pulse') or not inputs:
    raise SystemExit('measure.py jadx|pulse BINARY NEW_DIR INPUT.apk ...')
root = Path(root)
root.mkdir()
with (root / 'results.csv').open('w', newline='') as csv_file:
    rows = csv.writer(csv_file, lineterminator='\n')
    rows.writerow(['engine', 'apk', 'sha256', 'exit', 'seconds', 'rss_mib',
                   'files', 'bytes', 'files_with_markers', 'reported_errors'])
    for source in map(Path, inputs):
        digest = sha256(source.read_bytes()).hexdigest()
        out = root / source.stem
        if engine == 'jadx':
            command = ['sh', binary, '-r', '-j', '8', '-d', out, source]
        else:
            command = [binary, 'java', source, out]
        run = subprocess.run(['/usr/bin/time', '-l', *command],
                             env=dict(os.environ, JADX_OPTS='-Xmx6g'),
                             stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        log = run.stdout.decode(errors='replace')
        (root / (source.stem + '.log')).write_text(log)
        errors = re.search(r'finished with errors, count: (\d+)', log)
        if run.returncode and not (engine == 'jadx' and run.returncode == 3 and errors):
            raise SystemExit('Export failed for ' + source.name)
        seconds = re.search(r'([\d.]+)\s+real\s+', log)[1]
        rss = int(re.search(r'(\d+)\s+maximum resident set size', log)[1])
        count = size = marked = 0
        for file in out.rglob('*.java'):
            data = file.read_bytes()
            count += 1
            size += len(data)
            if engine == 'jadx':
                marked += b'JADX ERROR' in data or b'Method not decompiled:' in data
            else:
                marked += b'// smali:' in data
        if not count:
            raise SystemExit('Missing source files for ' + source.name)
        rows.writerow([engine, source.name, digest, run.returncode, seconds,
                       round(rss / 2**20, 2), count, size, marked,
                       errors[1] if errors else ''])
        csv_file.flush()
