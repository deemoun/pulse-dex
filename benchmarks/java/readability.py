# SPDX-License-Identifier: GPL-3.0-only
"""Compare measure.py output directories on identical inputs."""
import csv
import re
import sys
from pathlib import Path


def measure(folder, engine):
    goto = re.compile(rb'^[ \t]*(?:if \(.*?\) )?goto ', re.M)
    args = re.compile(rb'^[ \t]*arg[0-9]+ = ', re.M)
    markers = [b'// smali:'] if engine == 'pulse' else [b'JADX ERROR', b'Method not decompiled:']
    files = flagged = jumps = writes = 0
    for path in folder.rglob('*.java'):
        data = path.read_bytes()
        files += 1
        flagged += any(marker in data for marker in markers)
        jumps += len(goto.findall(data))
        writes += len(args.findall(data))
    return files, flagged, jumps, writes


def main(dirs):
    if len(dirs) != 3:
        raise SystemExit('Expected baseline, candidate and JADX export directories')
    writer = csv.writer(sys.stdout, lineterminator='\n')
    writer.writerow(['run', 'apk', 'sha256', 'exit', 'files', 'flagged', 'goto_lines', 'arg_writes'])
    baseline = None
    for label, root in zip(('baseline', 'candidate', 'jadx'), dirs):
        with (root / 'results.csv').open() as stream:
            rows = list(csv.DictReader(stream))
        inputs = {row['apk']: row['sha256'] for row in rows}
        if not inputs or len(inputs) != len(rows) or baseline is not None and inputs != baseline:
            raise SystemExit('Missing, duplicate or mismatched APK inputs')
        baseline = inputs
        for row in rows:
            engine = 'jadx' if label == 'jadx' else 'pulse'
            if row['engine'] != engine or engine == 'pulse' and row['exit'] != '0':
                raise SystemExit('Unexpected engine or unsuccessful PulseDEX export')
            stats = measure(root / Path(row['apk']).stem, engine)
            if not stats[0] or stats[0] != int(row['files']):
                raise SystemExit('Incomplete export for ' + row['apk'])
            writer.writerow([label, row['apk'], row['sha256'], row['exit'], *stats])


if __name__ == '__main__':
    main(list(map(Path, sys.argv[1:])))
