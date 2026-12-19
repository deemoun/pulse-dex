# PulseDEX release checks

PulseDEX ships one GPL-3.0-only package, `pulse-dex`. The engine is part
of the library under `pulse_dex::engine`. Use stable Cargo for publishing.
The minimum supported Rust version is 1.89.

## Local verification

```sh
cargo fmt --all -- --check
PULSE_FUZZ_CASES=5000 cargo test --locked --all-features --test robustness
cargo semver-checks --baseline-version 1.1.0 --all-features
cargo semver-checks --baseline-version 1.1.0 --only-explicit-features
cargo package --list --locked
cargo clippy --workspace --locked --all-features --all-targets -- -D warnings
cargo test --workspace --all-features --locked
cargo test --workspace --no-default-features --locked
cargo +1.89.0 check --workspace --locked --all-targets --all-features
cargo doc --locked --workspace --all-features --no-deps
cargo deny --all-features check advisories licenses sources
cargo publish -p pulse-dex --locked --dry-run
```

The dependency policy in deny.toml checks RustSec advisories, declared
licenses and dependency sources. Install the same cargo-deny version as
the manual publish workflow to reproduce the check.

The core has 16 additional tests requiring external data or Android SDK
dexdump. Use the upstream smali source tree at commit
`2d78c901c0ad18c78db30664c296239d1535ee3d`. Put dexdump on PATH or set
DEXDUMP to its executable path. Run the following from this repository.

```sh
python3 scripts/test-fixtures.py /path/to/smali
```

The script builds the library test binary and runs it with the
fixture tree as its working directory. The manual checks workflow fetches
the pinned fixture archive and verifies its SHA-256 digest. No upstream
APK or DEX fixtures ship in the crate.

## Manual release

Run **PulseDEX checks** on the intended revision for the platform matrix,
feature combinations and external fixtures. **PulseDEX crates.io** is a
separate manual workflow. Leaving its publish checkbox clear runs package
verification without uploading anything.

For a real release, configure the GitHub Actions secret `CARGO_REGISTRY_TOKEN`
with permission to publish `pulse-dex`, including permission to create the
crate for the first release. Select the verified revision and enable the
publish checkbox. Only the upload step receives the token. Check the
registry entry and docs.rs build. A published version cannot be replaced.
