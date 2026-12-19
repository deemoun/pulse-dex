# SPDX-License-Identifier: GPL-3.0-only
"""Single-run macOS DEX pipeline. Each engine needs a fresh output directory."""
import csv
import hashlib
from pathlib import Path
import re
import subprocess
import sys
import zipfile
import struct

label, exe, out, *inputs = sys.argv[1:]
root = Path(out)
root.mkdir()
external = label == "apktool"


def timed(command, log):
    result = subprocess.run(["/usr/bin/time", "-l", *command], stderr=subprocess.STDOUT,
                            stdout=subprocess.PIPE)
    text = result.stdout.decode(errors="replace")
    log.write_text(text)
    return (result.returncode, float(re.search(r"([\d.]+)\s+real\s+", text)[1]),
            int(re.search(r"(\d+)\s+maximum resident set size", text)[1]) / 1048576)


def classes(dex):
    def word(idx):
        return struct.unpack_from("<I", dex, idx)[0]
    def string(idx):
        p = word(word(60) + idx*4)
        while dex[p] >= 128:
            p += 1
        return dex[p+1:dex.index(0, p+1)]
    return sorted(string(word(word(68)+word(word(100)+32*i)*4)) for i in range(word(96)))


def dexes(apk):
    with zipfile.ZipFile(apk) as z:
        return {n: z.read(n) for n in z.namelist() if re.fullmatch(r"classes\d*\.dex", n)}


with (root/"results.csv").open("w") as f:
    w = csv.writer(f, lineterminator="\n")
    w.writerow(["engine","apk","sha256","decode_s","decode_mib","build_s","build_mib","status","classes"])
    for apk in map(Path, inputs):
        name = apk.stem
        project = root/name
        original = dexes(apk)
        output = root/(name+".apk")
        java = ["java", "-jar", exe]
        cmd = java+["d","-r","-p",root/"framework","-o",project,apk] if external else [exe,"decode",apk,project]
        rc, seconds, rss = timed(cmd,root/(name+".decode.log"))
        status = "decode-error" if rc else "ok"
        duration = peak = 0
        built = {}
        if not rc:
            if external:
                rc,duration,peak = timed(java+["b","-p",root/"framework","-o",output,project],root/(name+".build.log"))
                if not rc:
                    built = dexes(output)
            else:
                for key in original:
                    dest = root/(name+"."+key)
                    folder = "smali" if key=="classes.dex" else "smali_"+key[:-4]
                    rc,t,r = timed([exe,"build",project/folder,dest],root/(dest.name+".log"))
                    duration += t
                    peak = max(r,peak)
                    if rc:
                        break
                    built[key] = dest.read_bytes()
            if rc:
                status = "build-error"
            elif set(original)!=set(built) or any(classes(built[k])!=classes(v) for k,v in original.items()):
                status = "class-mismatch"
        w.writerow([label,apk.name,hashlib.sha256(apk.read_bytes()).hexdigest(),seconds,round(rss,2),
                    round(duration,2),round(peak,2),status,sum(len(classes(x)) for x in original.values())])
        f.flush()
