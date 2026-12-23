#!/usr/bin/env bash
# Keep coverage instrumentation and reporting identical in CI and local runs.
set -euo pipefail
cd "$(dirname "$0")/../.."
rust=1.99.0
cov=0.9.4
tools="$PWD/target/coverage-tools"

if ! rustup run "$rust" rustc -V >/dev/null 2>&1; then
    rustup toolchain install "$rust" --profile minimal --component llvm-tools-preview --no-self-update
elif ! rustup component list --toolchain "$rust" --installed | grep '^llvm-tools' >/dev/null; then
    rustup component add llvm-tools-preview --toolchain "$rust"
fi

if [[ "$("$tools/bin/cargo-llvm-cov" llvm-cov --version 2>/dev/null || true)" != "cargo-llvm-cov $cov" ]]; then
    cargo +"$rust" install cargo-llvm-cov --version "=$cov" --locked --root "$tools"
fi
export PATH="$tools/bin:$PATH"
rustc +"$rust" -Vv
cargo +"$rust" llvm-cov --version
cargo +"$rust" llvm-cov -p ozaru-engine --fail-under-lines 90 --summary-only
