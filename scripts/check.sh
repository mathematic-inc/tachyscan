#!/usr/bin/env bash
# Every test. `hk check --all --slow` runs the formatters and linters. Each
# step prints its name; the first failure stops the run.
set -euo pipefail
cd "$(dirname "$0")/.."
step() { printf '\n== %s\n' "$*"; }
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-4}
# The differential shards hold generated code; they build only for their test.
heavy=(--exclude tachyscan_fixture_diff --exclude tachyscan_bench)
for i in 0 1 2 3 4 5 6 7; do heavy+=(--exclude "tachyscan_fixture_diff_s$i"); done

step "unit, acceptance, property, cross-crate, no_std and compile-fail tests"
cargo test -q --workspace "${heavy[@]}"
step "differential tests against regex 1.13.2"
# Each shard's rustc uses up to 5.7 GB. Two at once fit a 16 GB runner.
cargo test -q --release -j 2 -p tachyscan_fixture_diff
step "benchmark checksums (each engine once)"
cargo bench -q -p tachyscan_bench -- --test >/dev/null
step "runtime without default features"
cargo test -q -p tachyscan --no-default-features --test acceptance
step "MSRV 1.83: the library, and the fixtures that use its macros"
# The library's own tests use proptest, whose dependencies need a newer Cargo.
cargo +1.83.0 build -q -p tachyscan
cargo +1.83.0 build -q -p tachyscan --no-default-features
cargo +1.83.0 test -q -p tachyscan_fixture_cross_use -p tachyscan_fixture_no_std
step "core and alloc build for thumbv7em-none-eabihf"
cargo build -q -p tachyscan_fixture_no_std --target thumbv7em-none-eabihf
step "wasm32-unknown-unknown build; wasm32-wasip1 tests under wasmtime"
cargo build -q -p tachyscan_fixture_no_std --target wasm32-unknown-unknown
CARGO_TARGET_WASM32_WASIP1_RUNNER=wasmtime cargo test -q --target wasm32-wasip1 -p tachyscan -p tachyscan_fixture_no_std -p tachyscan_fixture_cross_use
step "wasm32-wasip1 tests with simd128 under wasmtime"
CARGO_TARGET_DIR=target/wasm-simd128 CARGO_TARGET_WASM32_WASIP1_RUSTFLAGS="-C target-feature=+simd128" \
  CARGO_TARGET_WASM32_WASIP1_RUNNER=wasmtime cargo test -q --target wasm32-wasip1 -p tachyscan -p tachyscan_fixture_no_std -p tachyscan_fixture_cross_use
step "assembly script"
scripts/asm.sh >/dev/null
step "packaging"
scripts/package-test.sh
printf '\nall checks passed\n'
