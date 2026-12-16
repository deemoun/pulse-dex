"""Build two identical CLI drivers with the same locked dependency versions."""
from pathlib import Path
import os
import re
import subprocess
import sys
import tomllib

TOOL = Path(__file__).resolve().parents[2]
CHECKSUM = "fb388562656e39a62fcd1ebfb9fdfe1074f643eef95d7c7f59d734161681420a"


def build(work):
    manifest = (TOOL / "Cargo.toml").read_text()
    # Each driver is an isolated workspace without the examples or test targets.
    manifest = manifest.split("[[example]]", 1)[0]
    original = (TOOL / "Cargo.lock").read_text()
    pinned = {(p["name"], p["version"]) for p in tomllib.loads(original)["package"]}
    for engine in ("upstream", "pulse"):
        dest = work / engine
        (dest / "src").mkdir(exist_ok=True, parents=True)
        for source in (TOOL / "src").rglob("*.rs"):
            if engine == "upstream" and "engine" in source.relative_to(TOOL).parts:
                continue
            code = source.read_text()
            if source.name == "lib.rs":
                # Use one full batch and borrowed parsing for both engines.
                code = code.replace("RawDex::from_vec(bytes)?", "RawDex::from_bytes(&bytes)?")
                code = re.sub(r"let batches = self[^;]+smali_batches[^;]+;",
                              "let _ = size; let batches = std::iter::once(self.inner.to_smali());", code)
            if engine == "upstream" and source.name == "lib.rs":
                code = code.replace("pub mod engine;", "pub extern crate smali as engine;")
                code = code.replace("RawDex::class_descriptors(bytes)?", "Self::from_bytes(bytes)?.classes")
                # Stock smali lacks single-class access. The timed decode/build
                # paths never call this fallback, which only serves show:N.
                call = "self.inner.smali_at(index)?"
                assert code.count(call) == 1
                code = code.replace(call, "self.inner.to_smali()?.remove(index)")
            target = dest / source.relative_to(TOOL)
            target.parent.mkdir(exist_ok=True, parents=True)
            target.write_text(code)
        driver = manifest
        if engine == "upstream":
            driver = driver.replace("[dependencies]", '[dependencies]\nsmali = "=0.7.0"')
        (dest / "Cargo.toml").write_text(driver)
        (dest / "Cargo.lock").write_text(original)
        # Let Cargo reconcile the two different engines, enforcing the locked
        # versions for all shared dependencies and the original crate checksum.
        subprocess.run(["cargo", "metadata", "--format-version=1", "--offline"],
                       cwd=dest, stdout=subprocess.DEVNULL, check=True)
        packages = tomllib.loads((dest / "Cargo.lock").read_text())["package"]
        # Only the isolated stock driver needs the original XML and ZIP stack.
        allowed = pinned.copy()
        if engine == "upstream":
            allowed.update({("smali", "0.7.0"), ("adler", "1.0.2"),
                            ("zip", "0.6.6"), ("byteorder", "1.5.1"), ("quick-xml", "0.32.0")})
        for package in packages:
            pair = (package["name"], package["version"])
            if pair not in allowed:
                raise ValueError(f"Unexpected benchmark dependency {pair}")
        if engine == "upstream":
            stock = next(p for p in packages if p["name"] == "smali")
            if stock["checksum"] != CHECKSUM:
                raise ValueError("Unexpected smali checksum")
        subprocess.run(["cargo", "build", "--release", "--locked", "--offline"], cwd=dest,
                       env=dict(os.environ, CARGO_TARGET_DIR=str(dest / "target")), check=True)


if __name__ == "__main__":
    build(Path(sys.argv[1]).resolve())
