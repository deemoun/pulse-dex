"""Run upstream fixture tests without adding Android binaries to the workspace."""
from pathlib import Path
import json
import subprocess
import sys

root = Path(__file__).resolve().parents[1]
fixtures = Path(sys.argv[1]).resolve()
if not (fixtures / "tests/rootbeer.dex").is_file():
    sys.exit("Pass the smali source directory containing tests/rootbeer.dex")
messages = subprocess.check_output(
    ["cargo", "test", "-p", "pulse-dex-core", "--lib", "--locked",
     "--all-features", "--no-run", "--message-format=json"],
    cwd=root, text=True,
)
binary, = (m["executable"] for m in map(json.loads, messages.splitlines())
           if m.get("executable") and m["target"]["name"] == "pulse_dex_core")
subprocess.run([binary, "--ignored", "--test-threads=2"], cwd=fixtures, check=True)
