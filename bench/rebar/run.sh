#!/usr/bin/env bash
# Measures tachyscan in rebar (https://github.com/BurntSushi/rebar) next to
# each general regex engine that rebar runs on Linux. It needs Ubuntu 24.04,
# mise and passwordless sudo. It installs each toolchain under ~/rebar-tools,
# and stores the results under bench/results/rebar/<UTC time>-<arch>/. With
# CLEAN=1, it then removes all that it put in $HOME.
#
# SUITE names the suite (curated by default), FILTER is a regex over the
# names of the benchmarks, and ENGINES is a regex over the names of the
# engines. A build box packs the files without the repository's history:
# pass the commit in BENCH_COMMIT there.
set -euo pipefail
cd "$(dirname "$0")/../.."
T=$PWD
suite=${SUITE:-curated}
filter=${FILTER:-^$suite/}
engines=${ENGINES:-'^(tachyscan|rust/regex|rust/regex/lite|regress|resharp|re2|pcre2|pcre2/jit|hyperscan|icu|go/regexp|java/hotspot|javascript/v8|dotnet|dotnet/compiled|dotnet/nobacktrack|perl|python/re|python/regex|d/ldc/std-regex)$'}
commit=${BENCH_COMMIT:-$(git rev-parse HEAD)$(git diff --quiet || echo ' (dirty)')}
# The fork of RE#'s authors adds a runner for RE#. The commit of upstream
# brings the fork up to date.
FORK_COMMIT=f6e6f569cc847c16eb654d8349ca8fcb28fe2012
UPSTREAM_COMMIT=463d00f31887e84c38467805b9e3122c314b9521
R=$HOME/rebar
TOOLS=$HOME/rebar-tools
P=$TOOLS/prefix
OUT=$T/bench/results/rebar/$(date -u +%Y-%m-%dT%H%MZ)-$(uname -m)
LOGS=$OUT/logs
mkdir -p "$LOGS" "$TOOLS/bin" "$P"
J=$(nproc)
case $(uname -m) in
x86_64) node_arch=x64 go_arch=amd64 jdk_arch=x64 ldc_arch=x86_64 ;;
aarch64) node_arch=arm64 go_arch=arm64 jdk_arch=aarch64 ldc_arch=aarch64 ;;
*)
  echo "run.sh: no toolchains for $(uname -m)" >&2; exit 1
  ;;
esac
PY=$(mise which python)
RUSTUP_TOOLCHAIN=$(sed -n 's/^channel = "\(.*\)"$/\1/p' rust-toolchain.toml)
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
PATH=$TOOLS/bin:$TOOLS/node/bin:$TOOLS/go/bin:$TOOLS/jdk/bin:$TOOLS/ldc/bin:$TOOLS/dotnet:$(dirname "$PY"):$HOME/.cargo/bin:$PATH
export RUSTUP_TOOLCHAIN PATH
export DOTNET_ROOT=$TOOLS/dotnet DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1
export PKG_CONFIG_PATH=$P/lib/pkgconfig:$P/lib64/pkgconfig
export LD_LIBRARY_PATH=$P/lib:$P/lib64
# rebar's re2 runner compiles RE2 with only `-I upstream`, so Abseil must be
# on the default paths of the compiler.
export CPLUS_INCLUDE_PATH=$P/include LIBRARY_PATH=$P/lib
export GOPATH=$TOOLS/gopath GOCACHE=$TOOLS/gocache NUGET_PACKAGES=$TOOLS/nuget DUB_HOME=$TOOLS/dub PIP_NO_CACHE_DIR=1
log=$LOGS/setup.log
: >"$log"
fetch() { curl -fsSL --retry 3 "$@"; }

{
  sudo -n apt-get update -q
  sudo -n DEBIAN_FRONTEND=noninteractive apt-get install -y -q --no-install-recommends cmake ragel libboost-dev g++ pkg-config libclang-dev xz-utils
} >>"$log" 2>&1

# The RE2 of the re2 runner needs `absl/log`, which the Abseil of Ubuntu
# 24.04 (20220623) does not have.
if [ "$(pkg-config --modversion absl_base 2>/dev/null)" != 20260817 ]; then
  [ -d ~/abseil ] || git clone -q -c advice.detachedHead=false --depth 1 --branch 20260817.0 https://github.com/abseil/abseil-cpp ~/abseil
  {
    cmake -S ~/abseil -B ~/abseil/build -DCMAKE_BUILD_TYPE=Release -DCMAKE_CXX_STANDARD=17 -DABSL_PROPAGATE_CXX_STD=ON -DABSL_ENABLE_INSTALL=ON -DABSL_BUILD_TESTING=OFF -DBUILD_SHARED_LIBS=ON -DCMAKE_INSTALL_PREFIX="$P" -DCMAKE_INSTALL_LIBDIR=lib
    cmake --build ~/abseil/build -j"$J"
    cmake --install ~/abseil/build
  } >>"$log" 2>&1
fi
# Vectorscan, the port of Hyperscan beyond x86-64, on both machines.
if [ "$(pkg-config --modversion libhs 2>/dev/null)" != 5.4.14 ]; then
  [ -d ~/vectorscan ] || git clone -q -c advice.detachedHead=false --depth 1 --branch vectorscan/5.4.14 https://github.com/VectorCamp/vectorscan ~/vectorscan
  sve=()
  if [ "$(uname -m)" = aarch64 ]; then sve=(-DBUILD_SVE2_BITPERM=ON); fi
  {
    cmake -S ~/vectorscan -B ~/vectorscan/build -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=ON -DBUILD_STATIC_LIBS=OFF "${sve[@]}" -DBUILD_UNIT=OFF -DBUILD_TOOLS=OFF -DBUILD_DOC=OFF -DBUILD_EXAMPLES=OFF -DBUILD_BENCHMARKS=OFF -DFAT_RUNTIME=OFF -DCMAKE_INSTALL_PREFIX="$P" -DCMAKE_INSTALL_LIBDIR=lib
    cmake --build ~/vectorscan/build -j"$J"
    cmake --install ~/vectorscan/build
  } >>"$log" 2>&1
fi
# ICU: the newest release, checked against its SHA-512 list.
if [ ! -f "$P/lib/pkgconfig/icu-uc.pc" ]; then
  read -r tag f < <(fetch https://api.github.com/repos/unicode-org/icu/releases/latest | "$PY" -I -c 'import json,re,sys; r=json.load(sys.stdin); print(r["tag_name"], next(a["name"] for a in r["assets"] if re.fullmatch(r"icu4c-.*-(src|sources)\.tgz", a["name"])))')
  fetch -o "$TOOLS/$f" "https://github.com/unicode-org/icu/releases/download/$tag/$f"
  (cd "$TOOLS" && fetch "https://github.com/unicode-org/icu/releases/download/$tag/SHASUM512.txt" | grep " \*\?$f\$" | sed 's/ \*/  /' | sha512sum -c -) >>"$log"
  mkdir -p "$TOOLS/icu" && tar -xzf "$TOOLS/$f" -C "$TOOLS/icu" --strip-components=1
  (cd "$TOOLS/icu/source" && ./configure --prefix="$P" --disable-tests --disable-samples >>"$log" 2>&1 && make -j"$J" >>"$log" 2>&1 && make install >>"$log" 2>&1)
fi
# Node: the newest LTS release, checked against SHASUMS256.txt.
if [ ! -x "$TOOLS/node/bin/node" ]; then
  v=$(fetch https://nodejs.org/dist/index.json | "$PY" -I -c 'import json,sys; print(next(r["version"] for r in json.load(sys.stdin) if r["lts"]))')
  f=node-$v-linux-$node_arch.tar.xz
  fetch -o "$TOOLS/$f" "https://nodejs.org/dist/$v/$f"
  (cd "$TOOLS" && fetch "https://nodejs.org/dist/$v/SHASUMS256.txt" | grep " $f\$" | sha256sum -c -) >>"$log"
  mkdir -p "$TOOLS/node" && tar -xJf "$TOOLS/$f" -C "$TOOLS/node" --strip-components=1
fi
# Go: the newest stable release, checked against its SHA-256.
if [ ! -x "$TOOLS/go/bin/go" ]; then
  read -r f sum < <(fetch 'https://go.dev/dl/?mode=json' | "$PY" -I -c "import json,sys; r=json.load(sys.stdin)[0]; f=next(x for x in r['files'] if x['os']=='linux' and x['arch']=='$go_arch' and x['kind']=='archive'); print(f['filename'], f['sha256'])")
  fetch -o "$TOOLS/$f" "https://go.dev/dl/$f"
  echo "$sum  $TOOLS/$f" | sha256sum -c - >>"$log"
  tar -xzf "$TOOLS/$f" -C "$TOOLS"
fi
# Java: the newest Temurin feature release, a HotSpot JVM, checked against
# its SHA-256.
if [ ! -x "$TOOLS/jdk/bin/java" ]; then
  fv=$(fetch https://api.adoptium.net/v3/info/available_releases | "$PY" -I -c 'import json,sys; print(json.load(sys.stdin)["most_recent_feature_release"])')
  read -r link sum < <(fetch "https://api.adoptium.net/v3/assets/latest/$fv/hotspot?architecture=$jdk_arch&image_type=jdk&os=linux&vendor=eclipse" | "$PY" -I -c 'import json,sys; p=json.load(sys.stdin)[0]["binary"]["package"]; print(p["link"], p["checksum"])')
  fetch -o "$TOOLS/jdk.tar.gz" "$link"
  echo "$sum  $TOOLS/jdk.tar.gz" | sha256sum -c - >>"$log"
  mkdir -p "$TOOLS/jdk" && tar -xzf "$TOOLS/jdk.tar.gz" -C "$TOOLS/jdk" --strip-components=1
fi
# LDC and dub: the newest release, checked against its SHA-256 list.
if [ ! -x "$TOOLS/ldc/bin/ldc2" ]; then
  tag=$(fetch https://api.github.com/repos/ldc-developers/ldc/releases/latest | "$PY" -I -c 'import json,sys; print(json.load(sys.stdin)["tag_name"])')
  v=${tag#v}
  f=ldc2-$v-linux-$ldc_arch.tar.xz
  fetch -o "$TOOLS/$f" "https://github.com/ldc-developers/ldc/releases/download/$tag/$f"
  (cd "$TOOLS" && fetch "https://github.com/ldc-developers/ldc/releases/download/$tag/ldc2-$v.sha256sums.txt" | grep " $f\$" | sha256sum -c -) >>"$log"
  mkdir -p "$TOOLS/ldc" && tar -xJf "$TOOLS/$f" -C "$TOOLS/ldc" --strip-components=1
fi
# rebar runs `ldc --version` and `dub build --compiler ldc`.
ln -sf "$TOOLS/ldc/bin/ldc2" "$TOOLS/bin/ldc"
# .NET 10, as the dotnet runner targets net10.0.
if [ ! -x "$TOOLS/dotnet/dotnet" ]; then
  fetch -o "$TOOLS/dotnet-install.sh" https://dot.net/v1/dotnet-install.sh
  bash "$TOOLS/dotnet-install.sh" --channel 10.0 --install-dir "$TOOLS/dotnet" >>"$log" 2>&1
fi
# rebar checks `python --version` and runs `virtualenv ve`.
ln -sf "$PY" "$TOOLS/bin/python"
cat >"$TOOLS/bin/virtualenv" <<SH
#!/bin/sh
[ "\$1" = --version ] && { echo "virtualenv 0 (python -m venv)"; exit 0; }
exec "$PY" -m venv "\$@"
SH
chmod +x "$TOOLS/bin/virtualenv"

if [ ! -d "$R/.git" ]; then
  git clone -q https://github.com/ieviev/rebar.git "$R"
  git -C "$R" remote add upstream https://github.com/BurntSushi/rebar.git
fi
git -C "$R" fetch -q origin
git -C "$R" fetch -q upstream
git -C "$R" merge --abort 2>/dev/null || true
git -C "$R" checkout -q -f --detach "$FORK_COMMIT"
git -C "$R" clean -q -fdx -e engines/python/ve
git -C "$R" -c user.name=rebar -c user.email=rebar@localhost merge -q --no-commit --no-ff "$UPSTREAM_COMMIT" >/dev/null
cargo install -q --locked --path "$R" 2>&1 | tail -3
# Temurin's JVM names itself OpenJDK, and rebar's version pattern expects
# the name of Oracle's build of the same HotSpot JVM.
sed -i "s/regex = '^Java HotSpot.\*VM /regex = '^(?:Java HotSpot|OpenJDK).*VM /" "$R/benchmarks/engines.toml"
# rebar's check for ICU expects the two libraries first and in one order,
# as for an ICU of the system.
sed -i 's/(?m)^\\s\*-licui18n -licuuc/(?m)-licu(?:i18n|uc)/' "$R/benchmarks/engines.toml"
# rebar's icu runner calls the symbols of ICU 78, whose names end in the
# major version of ICU.
sed -i "s/_78\b/_$(pkg-config --modversion icu-uc | cut -d. -f1)/g" "$R/engines/icu/ffi.rs"

mkdir -p "$R/engines/tachyscan"
cp bench/rebar/engine/main.rs "$R/engines/tachyscan/"
cat >"$R/engines/tachyscan/Cargo.toml" <<TOML
[package]
name = "main"
version = "$version"
edition = "2021"
publish = false

[[bin]]
name = "main"
path = "main.rs"

[dependencies]
anyhow = "1.0.69"
bstr = { version = "1.2.0", default-features = false, features = ["std"] }
klv = { path = "../../shared/klv" }
lexopt = "0.3.0"
tachyscan = { path = "$T/crates/tachyscan" }
timer = { path = "../../shared/timer" }

# rebar builds the runner in its own checkout, outside any workspace.
[workspace]

[profile.release]
debug = true
lto = "fat"
codegen-units = 1

# The derives compile each pattern when the runner builds.
[profile.release.build-override]
opt-level = 3
TOML
cat >>"$R/benchmarks/engines.toml" <<'TOML'

# tachyscan compiles each pattern when its runner builds.
[[engine]]
  name = "tachyscan"
  cwd = "../engines/tachyscan"
  [engine.version]
    bin = "./target/release/main"
    args = ["--version"]
  [engine.run]
    bin = "./target/release/main"
  [[engine.build]]
    bin = "cargo"
    args = ["build", "--release"]
  [[engine.clean]]
    bin = "cargo"
    args = ["clean"]
TOML
"$PY" -I bench/rebar/benches.py "$R" "$suite/" "$LOGS/benches.tsv"
cargo run -q --release -p tachyscan_rebar_check -- "$LOGS/benches.tsv" "$R/engines/tachyscan" 2>"$LOGS/check.log"
"$PY" -I bench/rebar/add_engine.py "$R" "$R/engines/tachyscan/accepted.txt"
cp "$R/engines/tachyscan/accepted.txt" "$R/engines/tachyscan/skipped.tsv" "$OUT/"

cd "$R"
start=$(date +%s)
rebar build -e "$engines" >"$LOGS/build.log" 2>&1 || echo "rebar build: exit $?"
echo "build: $(($(date +%s) - start)) s"
grep -i "build failed" "$LOGS/build.log" || true
# Let the machine settle after the build.
sleep 120
{
  echo "date: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  echo "tachyscan: $commit"
  echo "os: $(uname -srm)"
  echo "cpu: $(lscpu | sed -n 's/^Model name: *//p'), $(nproc) CPUs"
  echo "machine: $(cat /sys/devices/virtual/dmi/id/product_name 2>/dev/null)"
  echo "rustc: $(rustc --version)"
  echo "libhs: $(pkg-config --modversion libhs)"
  echo "abseil: $(pkg-config --modversion absl_base)"
  echo "icu: $(pkg-config --modversion icu-uc)"
  echo "node: $(node --version)"
  echo "go: $(go version)"
  echo "java: $(java -version 2>&1 | head -1)"
  echo "dotnet: $(dotnet --version)"
  echo "ldc: $(ldc2 --version | head -1)"
  echo "perl: $(perl -e 'print $^V')"
  echo "python: $("$PY" --version)"
  echo "rebar: ieviev/rebar $FORK_COMMIT with BurntSushi/rebar $UPSTREAM_COMMIT merged"
  echo "load average at start: $(cut -d' ' -f1-3 /proc/loadavg)"
} >"$OUT/machine.txt"
rebar measure -e "$engines" -f "$filter" >"$OUT/results.csv" 2>"$LOGS/measure.log" || echo "rebar measure: exit $?"
echo "load average at end: $(cut -d' ' -f1-3 /proc/loadavg)" >>"$OUT/machine.txt"
rebar rank "$OUT/results.csv" >"$OUT/rank.txt" 2>"$LOGS/rank.log" || true
rebar cmp "$OUT/results.csv" >"$OUT/cmp.txt" 2>"$LOGS/cmp.log" || true
echo "results: ${OUT#"$T"/}"
if [ "${CLEAN:-0}" = 1 ]; then
  cd "$T"
  rm -rf "$R" "$TOOLS" ~/abseil ~/vectorscan ~/.cargo/bin/rebar
fi
