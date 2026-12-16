#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# Run from the repository root. Compile only the checked-in synthetic fixture.
set -eu
tmp=$(mktemp -d)
bin=target/release/pulse-dex
"$bin" build tests/api/fixtures "$tmp/fixture.dex"
"$bin" java:0 "$tmp/fixture.dex" "$tmp/Recovery.java"
sh "$1" -r -j 8 -d "$tmp/jadx" "$tmp/fixture.dex"
for src in "$tmp/Recovery.java" "$tmp/jadx/sources/demo/Recovery.java"; do
    echo "$src"
    classes=$(mktemp -d "$tmp/classes.XXXXXX")
    javac -proc:none -d "$classes" "$src" benchmarks/java/Verify.java
    java -cp "$classes" Verify
done
