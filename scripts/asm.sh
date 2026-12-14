#!/usr/bin/env bash
# Prints the release assembly of the structured matcher and of the
# hand-written equivalent (bench/src/lib.rs, module `asm`).
set -euo pipefail
cd "$(dirname "$0")/.."
target=${CARGO_TARGET_DIR:-$PWD/target}
cargo rustc -q --release -p tachyscan_bench --lib -- --emit asm -C debuginfo=0 >/dev/null
asm=$(find "$target/release" -name 'tachyscan_bench-*.s' -exec ls -t {} + | head -1)
for f in tachyscan_asset hand_asset; do
  echo "== $f"
  # v0 mangling: `3asm` + length + name.
  awk -v f="3asm${#f}${f}" '
    index($0, f ":") && $0 ~ /:$/ { on = 1 }
    on { print }
    on && /^[[:space:]]*\.cfi_endproc/ { exit }
  ' "$asm" | grep -vE '^\s*(\.cfi|\.p2align|;)'
done
