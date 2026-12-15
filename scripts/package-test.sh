#!/usr/bin/env bash
# Packages the three published crates, unpacks the .crate files, and builds
# and tests a fresh consumer against the unpacked sources only. Nothing is
# uploaded.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# The same toolchain as the workspace.
cp "$root/rust-toolchain.toml" "$work/"
target=${CARGO_TARGET_DIR:-$root/target}

cd "$root"
version=$(cargo pkgid -p tachyscan)
version=${version##*[#@]}
# Verification builds the packaged crates as registry crates of an unchanged
# version, which Cargo never rebuilds: drop their old artifacts first.
cargo clean -q -p tachyscan_compiler -p tachyscan_macros -p tachyscan
cargo package -q -p tachyscan_compiler -p tachyscan_macros -p tachyscan --allow-dirty
for c in tachyscan_compiler tachyscan_macros tachyscan; do
  tar -xzf "$target/package/$c-$version.crate" -C "$work"
done

mkdir -p "$work/consumer/src"
cp "$root/rust-toolchain.toml" "$work/consumer/"
cat >"$work/consumer/Cargo.toml" <<TOML
[package]
name = "consumer"
version = "0.0.0"
edition = "2024"
publish = false

[dependencies]
tachyscan = "=$version"

[patch.crates-io]
tachyscan = { path = "../tachyscan-$version" }
tachyscan_macros = { path = "../tachyscan_macros-$version" }
tachyscan_compiler = { path = "../tachyscan_compiler-$version" }

[workspace]
TOML
cat >"$work/consumer/src/main.rs" <<'RS'
use tachyscan::Regex;

#[derive(Regex)]
#[regex(r"\A(?<site>[A-Z]{2})-(?<seq>[0-9]+)\z")]
struct AssetId<'h> {
    site: &'h str,
    seq: &'h str,
}

#[derive(Regex)]
#[regex(r"\d+")]
struct Number;

fn main() {
    let id = AssetId::captures("US-0042").unwrap();
    assert_eq!((id.site, id.seq), ("US", "0042"));
    assert_eq!(Number::find_iter("1 22 333").count(), 3);
    println!("packaged crates work");
}
RS
cp "$root/Cargo.lock" "$work/consumer/Cargo.lock" 2>/dev/null || true
cd "$work/consumer"
CARGO_TARGET_DIR="$work/target" cargo run -q
