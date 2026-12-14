#!/usr/bin/env bash
# Runs the benchmarks and stores criterion's estimates with the machine and
# toolchain under bench/results/<UTC time>/. Close other heavy work
# first: the numbers are only as quiet as the machine.
set -euo pipefail
cd "$(dirname "$0")/.."
target=${CARGO_TARGET_DIR:-$PWD/target}
# A build box packs the files without the repository's history: pass the
# commit in BENCH_COMMIT there.
commit=${BENCH_COMMIT:-$(git rev-parse HEAD)$(git diff --quiet || echo ' (dirty)')}
out="bench/results/$(date -u +%Y-%m-%dT%H%MZ)"
mkdir -p "$out"
{
  echo "date: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  echo "commit: $commit"
  echo "rustc: $(rustc -V)"
  echo "os: $(uname -srm)"
  if command -v sysctl >/dev/null && sysctl -n machdep.cpu.brand_string >/dev/null 2>&1; then
    echo "cpu: $(sysctl -n machdep.cpu.brand_string)"
  elif command -v lscpu >/dev/null; then
    echo "cpu: $(lscpu | sed -n 's/^Model name: *//p' | head -1), $(nproc) CPUs"
  fi
  if [ -r /sys/devices/virtual/dmi/id/product_name ]; then echo "machine: $(cat /sys/devices/virtual/dmi/id/product_name)"; fi
  echo "profile: release (opt-level 3, debug 1), features: std ${BENCH_FEATURES:-}"
  if [[ ${BENCH_FEATURES:-} == *hyperscan* ]]; then echo "libhs: $(pkg-config --modversion libhs)"; fi
  echo "load average at start: $(uptime | sed 's/.*load averages*: //')"
} >"$out/machine.txt"
# The table reads every estimate under criterion/: keep only this run's.
rm -rf "$target/criterion"
# BENCH_FEATURES=hyperscan adds Hyperscan to the groups where it gives the
# same answer.
cargo bench -p tachyscan_bench --features "${BENCH_FEATURES:-}" -- "$@" 2>&1 | tee "$out/criterion.log"
python3 -I scripts/bench_table.py "$target/criterion" >"$out/results.md"
cat "$out/results.md"
