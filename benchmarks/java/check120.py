# SPDX-License-Identifier: GPL-3.0-only
"""Check SDK parsing, classes and defined methods on trusted benchmark inputs.

Run check120.py ROOT /path/to/dexdump. See 1.2.0.md for the input layout.
The method comparison includes return and parameter descriptors, dispatch
category (direct or virtual), and whether each method has a code item.
"""
import csv
from pathlib import Path
import subprocess
import sys
import tempfile
import zipfile
import re
import struct



def definitions(data):
    """Names, method descriptors and presence of a code item, independent of Rust."""
    def word(i):
        return struct.unpack_from("<I", data, i)[0]

    def string(i):
        p = word(word(60) + i * 4)
        while data[p] & 128:
            p += 1
        return data[p + 1:data.index(0, p + 1)]

    def read():
        nonlocal pos
        v = 0
        for shift in range(0, 35, 7):
            b = data[pos]
            pos += 1
            v |= (b & 127) << shift
            if b < 128:
                return v
        raise ValueError("invalid ULEB128")

    types = [string(word(word(68) + i * 4)) for i in range(word(64))]
    protos = []
    for i in range(word(72)):
        p = word(76) + i * 12
        params = word(p + 8)
        args = struct.unpack_from("<%dH" % word(params), data, params + 4) if params else ()
        protos.append((tuple(types[a] for a in args), types[word(p + 4)]))
    methods = set()
    for i in range(word(96)):
        entry = word(100) + i * 32
        pos = word(entry + 24)
        if not pos:
            continue
        static, instance, direct, virtual = read(), read(), read(), read()
        for _ in range(2 * (static + instance)):
            read()
        for category, count in enumerate((direct, virtual)):
            index = 0
            for _ in range(count):
                index += read()
                _access_flags, code = read(), read()
                owner, proto, name = struct.unpack_from("<HHI", data, word(92) + 8 * index)
                if owner != word(entry):
                    raise ValueError("wrong owner")
                key = (types[owner], string(name), protos[proto], category, bool(code))
                if key in methods:
                    raise ValueError("duplicate method")
                methods.add(key)
    return methods


def descriptors(data):
    def word(i):
        return struct.unpack_from("<I", data, i)[0]
    names = []
    for i in range(word(96)):
        string = word(word(68)+word(word(100)+32*i)*4)
        p = word(word(60)+string*4)
        while data[p] >= 128:
            p += 1
        names.append(data[p+1:data.index(0, p+1)])
    return names

def read_apk(path):
    with zipfile.ZipFile(path) as z:
        return [z.read(n) for n in z.namelist() if re.fullmatch(r"classes\d*\.dex", n)]

if __name__ == "__main__":
    root, sdk = map(Path, sys.argv[1:])
    inputs = sorted((root / "apks").glob("*.apk"))
    if not inputs:
        sys.exit("No APK inputs")
    failed = False
    w = csv.writer(sys.stdout, lineterminator="\n")
    w.writerow(["apk","engine","dex","classes","same_classes","sdk_failures","methods","missing","extra"])
    with tempfile.TemporaryDirectory() as tmp:
        file = Path(tmp)/"classes.dex"
        for apk in inputs:
            expected = sorted(n for data in read_apk(apk) for n in descriptors(data))
            original = set().union(*(definitions(d) for d in read_apk(apk)))
            for engine in ("b11","b12","bapk","import"):
                folder = root/engine
                if engine == "bapk":
                    files = read_apk(folder/apk.name)
                else:
                    paths = (folder/apk.stem).glob("classes*.dex") if engine=="import" else folder.glob(apk.stem+".classes*.dex")
                    files = [p.read_bytes() for p in paths]
                actual = []
                methods = set()
                bad = 0
                for data in files:
                    file.write_bytes(data)
                    run = subprocess.run([sdk, "-f", file],stdout=subprocess.DEVNULL,stderr=subprocess.PIPE)
                    if run.returncode:
                        print(apk.name,engine,run.stderr[:256],file=sys.stderr)
                        bad += 1
                    actual.extend(descriptors(data))
                    methods.update(definitions(data))
                same = sorted(actual) == expected
                failed |= not files or not same or bool(bad) or original != methods
                w.writerow([apk.name, engine, len(files), len(actual), same, bad,
                            len(methods), len(original - methods), len(methods - original)])
                sys.stdout.flush()

    sys.exit(int(failed))
