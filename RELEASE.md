# PulseDEX release checks

The workspace ships two GPL-3.0-only packages. Keep their versions and
the exact core requirement in the root Cargo.toml in sync. Use a current
stable Cargo for workspace publishing. Rust 1.89 is the minimum compiler
for consumers of this release.

## Local verification

```sh
cargo fmt --all -- --check
cargo clippy --workspace --locked --all-features --all-targets -- -D warnings
cargo test --workspace --all-features --locked
cargo test --workspace --no-default-features --locked
cargo +1.89.0 check --workspace --locked --all-targets --all-features
cargo doc --locked --workspace --all-features --no-deps
cargo deny --all-features check advisories licenses sources
cargo publish --workspace --locked --dry-run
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

The script builds this workspace's test binary and runs it with the
fixture tree as its working directory. The manual checks workflow fetches
the pinned fixture archive and verifies its SHA-256 digest. No upstream
APK or DEX fixtures ship in the crates.

## Manual release

Run **PulseDEX checks** on the intended revision for the platform matrix,
feature combinations and external fixtures. **PulseDEX crates.io** is a
separate manual workflow. Leaving its publish checkbox clear runs package
verification without uploading anything. Cargo stages both crates in a
temporary registry so the high-level package can resolve its unpublished core.

For a real release, configure the GitHub Actions secret `CARGO_REGISTRY_TOKEN`
with permission to publish both packages, including new crates on the first
release. Select the same revision and enable the publish checkbox. Only the
upload step receives the token. Cargo publishes the core first. Check both
registry entries and docs.rs builds. A published version cannot be replaced.
