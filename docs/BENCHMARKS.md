# Benchmarks

## Method

- `scripts/bench.sh` runs `cargo bench -p tachyscan_bench` (criterion)
  and writes `machine.txt`, `criterion.log` and `results.md` under
  `bench/results/<UTC time>/`.
- `cargo run --release -p tachyscan_bench --example tune` measures two
  bounds: the share of exit bytes up to which a jump out of a DFA
  self-loop pays (`skip`), and the rate of candidates at which the packed
  search pays for one more offset (`packed`). Tuning, below, gives their
  results and the constants that the compiler takes from them.
- `bench/rebar/run.sh` measures tachyscan in rebar's curated suite, next
  to 18 other engines (rebar, below).
- Every group computes a checksum with each engine before timing and stops
  when two engines disagree, so no engine is faster by doing less work.
- Inputs are generated with a fixed seed (`bench/src/lib.rs`, `input`): prose
  with dates, names, decimal numbers and non-ASCII words; `key = value` lines;
  prose with addresses; JSON lines; short ids; dotted IPv4 addresses, about 1 in
  5 of them invalid. No downloads.
- Engines: `tachyscan` is the default plan, with derived pattern types (see the
  crate README); `tachyscan-bitset` and `tachyscan-table` force a backend;
  `regex` is regex 1.13.2 with default features; `aot-table` is
  regex-automata's serialized dense DFA; `safe-regex` is safe-regex 0.3;
  `hand` and `hand-memmem` are hand-written Rust; `std-parse` is
  `str::parse::<std::net::Ipv4Addr>`.
- `hyperscan` is Hyperscan, or Vectorscan beyond x86-64, through its C API
  in block mode. It runs only with `BENCH_FEATURES=hyperscan`.
  `HYPERSCAN_LIB_DIR` names the folder of `libhs` when the linker does not
  find it, and on Linux `LD_LIBRARY_PATH` names the folder at run time.
  Hyperscan reports the end of each match and not its start, and
  it has no Unicode `\b`. So it runs only in the groups where the number
  of match ends is the number of matches, and in `set_lines_ascii`, where
  `\b` is ASCII.
- The tables show criterion's median. `results.md` has the 95% interval
  of each median. On aarch64, all intervals but three are within 0.5% of
  their median. The three, all in `full_match_ids`, are within 1.3%. The
  x86-64 machine is a virtual machine on a host that other virtual
  machines share, so it is less quiet. There, the intervals of
  `tachyscan` and `hyperscan` are within 1%, but the medians move more
  from one run to the next, so the ratios against Hyperscan are
  approximate. In three runs of one binary, the median of
  `full_match_ids` was 8.8 µs, 9.8 µs and 14.1 µs.

## Results

A dedicated AWS EC2 m8g.2xlarge (Neoverse-V2, 8 CPUs, Linux 7.0, aarch64),
used for nothing else; load average 0.60 at the start. A run the day
before, on the same instance type and with other builds of the same
engines, gave medians within 3% of these for 33 of the 37 engines that
are not tachyscan, and within 24% for all. rustc 1.100.1. Raw results:
`bench/results/2026-12-11T1902Z/`.

| Group | Workload | tachyscan | regex | tachyscan vs regex |
|---|---|---:|---:|---|
| `set_lines` | 5-pattern `RegexSet::matches` on each line of 1 MiB of prose | 1,385 µs | 36,835 µs | 26.60× faster |
| `full_match_ids` | `\A[A-Z]{2}[0-9]{4}\z` on 10,000 short ids | 15.4 µs | 203.4 µs | 13.21× faster |
| `full_captures_dates` | `\A([0-9]{4})-([0-9]{2})-([0-9]{2})\z` captures of each date in 256 KiB | 2.4 µs | 28.3 µs | 11.79× faster |
| `date_captures` | `captures_iter` of `(?<y>[0-9]{4})-(?<m>[0-9]{2})-(?<d>[0-9]{2})` on 1 MiB | 32.3 µs | 236.6 µs | 7.33× faster |
| `count_ing_words` | `(?-u)\b[a-z]+ing\b` matches in 1 MiB | 500.2 µs | 2,221 µs | 4.44× faster |
| `count_decimals` | `(?-u)\b[0-9]{1,3}\.[0-9]{1,3}\b` matches in 1 MiB | 103.3 µs | 401.1 µs | 3.88× faster |
| `captures_config` | `captures_iter` of `(?m)^([a-z_]+)\s*=\s*(.*?)\s*$` on 1 MiB of lines | 8,119 µs | 28,384 µs | 3.50× faster |
| `set_lines_ascii` | `set_lines` with an ASCII `\b` | 1,321 µs | 4,528 µs | 3.43× faster |
| `ipv4_full_match` | `\A(?:(?:25[0-5]\|2[0-4][0-9]\|1[0-9]{2}\|[1-9]?[0-9])\.){3}(?:25[0-5]\|2[0-4][0-9]\|1[0-9]{2}\|[1-9]?[0-9])\z` on 10,000 IPv4 addresses | 98.1 µs | 318.7 µs | 3.25× faster |
| `count_unicode_word` | `\w+` matches in 1 MiB | 2,450 µs | 6,708 µs | 2.74× faster |
| `count_json_strings` | `"(?:[^"\\\x00-\x1F]\|\\.)*"` matches in 1 MiB of JSON lines | 1,160 µs | 3,039 µs | 2.62× faster |
| `count_ascii_word` | `(?-u:\w)+` matches in 1 MiB | 2,685 µs | 6,926 µs | 2.58× faster |
| `captures_email` | `captures_iter` of `(\w+)@(\w+)\.(\w+)` on 1 MiB | 458.7 µs | 1,100 µs | 2.40× faster |
| `count_names_dates` | `Holmes\|Watson\|[0-9]{4}-[0-9]{2}-[0-9]{2}` matches in 1 MiB | 295.1 µs | 625.0 µs | 2.12× faster |
| `count_alternation` | `Holmes\|Watson\|Moriarty\|Lestrade` matches in 1 MiB | 283.9 µs | 509.0 µs | 1.79× faster |
| `find_email` | `find_iter` of `(\w+)@(\w+)\.(\w+)` on 1 MiB | 330.2 µs | 486.5 µs | 1.47× faster |
| `count_ing_dense` | `(?-u)\b[a-z]+ing\b` matches in 1 MiB of words that each hold `ing` | 2,463 µs | 3,626 µs | 1.47× faster |
| `count_literal` | `Sherlock Holmes` matches in 1 MiB | 53.6 µs | 56.6 µs | 1.06× faster |

Other engines in the same run:

| Group | Engine | Median |
|---|---|---:|
| `full_match_ids` | `hand` | 15.4 µs |
| `full_match_ids` | `safe-regex` | 23.8 µs |
| `full_match_ids` | `aot-table` | 167.1 µs |
| `full_captures_dates` | `safe-regex` | 6.8 µs |
| `date_captures` | `hand` | 762.8 µs |
| `ipv4_full_match` | `hand` | 159.8 µs |
| `ipv4_full_match` | `std-parse` | 217.3 µs |
| `count_literal` | `hand-memmem` | 54.7 µs |
| `count_literal` | `aot-table` | 219.4 µs |
| `count_alternation` | `aot-table` | 2,981 µs |
| `count_names_dates` | `tachyscan-whole` | 556.7 µs |

## Hyperscan

- aarch64: the run above, with Vectorscan 5.4.14, built from its release
  tag with `-DBUILD_SVE2_BITPERM=ON`. The Vectorscan 5.4.9 package of
  Ubuntu 24.04 stops with SIGSEGV in `hs_compile_multi` on the patterns
  of `set_lines_ascii`.
- x86-64: a virtual machine with 3 CPUs of an AMD Ryzen 9 9955HX (AVX2
  and AVX-512), Linux 6.8; load average 0.21 at the start. Hyperscan
  5.4.2, the package of Ubuntu 24.04. The host also runs other virtual
  machines. A run 19 hours earlier gave medians within 10% of these for
  36 of the 37 engines that are not tachyscan, and within 17% for all.
  So only a large difference in the x86-64 columns is a result. Raw
  results: `bench/results/2026-12-11T2030Z/`.

| Group | aarch64: tachyscan | Vectorscan | tachyscan vs Vectorscan | x86-64: tachyscan | Hyperscan | tachyscan vs Hyperscan |
|---|---:|---:|---|---:|---:|---|
| `full_match_ids` | 15.4 µs | 296.9 µs | 19.28× faster | 9.1 µs | 169.7 µs | 18.65× faster |
| `ipv4_full_match` | 98.1 µs | 605.7 µs | 6.17× faster | 60.4 µs | 259.7 µs | 4.30× faster |
| `count_ing_dense` | 2,463 µs | 9,677 µs | 3.93× faster | 1,764 µs | 4,656 µs | 2.64× faster |
| `count_ing_words` | 500.2 µs | 1,368 µs | 2.73× faster | 368.0 µs | 685.3 µs | 1.86× faster |
| `set_lines_ascii` | 1,321 µs | 2,903 µs | 2.20× faster | 1,046 µs | 1,778 µs | 1.70× faster |
| `count_names_dates` | 295.1 µs | 596.7 µs | 2.02× faster | 147.8 µs | 340.4 µs | 2.30× faster |
| `count_alternation` | 283.9 µs | 567.9 µs | 2.00× faster | 197.5 µs | 213.9 µs | 1.08× faster |
| `count_literal` | 53.6 µs | 91.9 µs | 1.71× faster | 18.0 µs | 20.4 µs | 1.13× faster |
| `count_decimals` | 103.3 µs | 125.5 µs | 1.21× faster | 46.5 µs | 46.3 µs | 1.00× slower |

## Reading the results

- `full_match_ids`, `full_captures_dates` and `date_captures` use
  structured code: a length check and one byte-range check for each
  offset. `full_match_ids` takes the same time as the hand-written
  function, and the two compile to the same instructions
  (`docs/evidence/asm-asset-aarch64.s`, from `scripts/asm.sh`).
  `date_captures` adds a byte-set prefilter at a fixed offset; `hand`
  there tries every offset.
- In the workloads with captures, a search writes the groups into the
  fields of a value on the stack and allocates nothing. `regex` allocates the
  slots of each `Captures`. This counts most where a match is short, as
  in `full_captures_dates`.
- `set_lines`: most lines put non-ASCII text next to the Unicode `\b` of
  `\bstreet\b`. `regex` then uses its slower engines for the set.
  tachyscan runs the search of each member as for the pattern alone, and
  the DFA of `\bstreet\b` jumps with the literal search to each `street`.
  With an ASCII `\b` (`set_lines_ascii`), `regex` keeps its DFA, and
  tachyscan is 3.43× faster.
- `ipv4_full_match`: the pattern matches at most 15 bytes, and each match
  ends at `\z`. No state of the forward DFA jumps out of a self-loop, so
  each step reads four bytes and one entry of a 7,945-byte table (25
  states, 8 byte classes, 12 pair classes). The state after the last byte
  decides, and no step branches on the digits. `std-parse` and `hand` read
  each number digit by digit, and branch on the digits: tachyscan is 2.22×
  faster than `std-parse` and 1.63× faster than `hand`.
- `captures_config`: the forward and reverse DFAs find the span, then a
  tagged DFA as code writes the captures in one pass.
- `count_ascii_word`: each match starts where the forward scan leaves its
  start states, so there is no reverse DFA.
- `count_unicode_word`: `\w+` is one repetition of one class over code
  points, so no DFA runs. One loop decodes to the next word character, and
  a second counts the run. A two-stage table gives the symbol of each
  non-ASCII character in two loads.
- `captures_email` and `find_email`: `memchr` finds each `@`, a reverse
  DFA of `\w+` finds the start, and the forward DFA confirms the match
  (the inner literal search).
- `count_ing_words`: the prose has 8,283 matches. In the inner literal
  search, `memchr`'s packed-pair search looks for `i` and `g` two bytes
  apart, the rarer pair in rebar's haystacks. In this prose, a quarter
  of its candidates are the `iag` of `carriage`. At each `ing`, the
  reverse DFA of `\b[a-z]+` finds the start of its word, and the forward
  DFA confirms the match. The forward DFA has 13 states and no state
  that jumps, so a shuffle DFA steps it: one byte shuffle for each byte,
  and no branch on the state.
- `count_ing_dense`: words that each hold `ing`, with a candidate about
  every 7 bytes; half the words do not match. A candidate costs a reverse
  and a forward scan of its word, more than the forward DFA alone takes to
  read 7 bytes. So after 64 candidates, the iteration uses the plain DFAs,
  and it tries the literal search again after every 64 KiB.
- `count_decimals`: the prose has 443 matches. The packed search finds each of the
  literals `.0` to `.9`, and the reverse DFA of `\b[0-9]{1,3}` finds the
  start.
- `count_json_strings`: every code point above ASCII is one symbol, so the
  forward DFA steps over code points: 9 states, where bytes need 23.
  `memchr` finds each `"`. Inside a string, the state loops on each code
  point but `"`, `\` and the control characters, so a byte-set search
  jumps to the next of those: two nibble shuffles for every 16 bytes.
  Each match starts where the forward DFA last leaves its start states,
  so there is no reverse DFA. On x86-64, tachyscan is 2.70× faster than
  `regex`.
- `count_literal` and `count_alternation`: the literals are the matches,
  so the prefilter (memchr's `memmem`, and the packed search for the four
  names) and one comparison give each span. `regex` uses the same searches. In
  `count_literal`, the median of `regex` changes by up to 19% from one
  build of the benchmarks to the next with no change to its code, so the
  group shows no difference between the engines.
- `count_names_dates`: the pattern runs in three parts (`split`, in the
  crate README). Each part searches the haystack on its own, and the
  earliest match wins. `memchr` finds each `H` and each `W`, and a
  comparison confirms the name. `memchr` finds each `-`, and structured
  code checks the date around it. As one search (`tachyscan-whole`), the
  forward DFA stops at each digit and at each `H` and `W`: 1.89× the time
  on aarch64.
- Hyperscan, `full_match_ids` and `ipv4_full_match`: each string is one
  call. A call to Hyperscan takes about 30 ns on aarch64 and 17 ns on
  x86-64. A call to tachyscan takes 1.5 ns and 0.9 ns for an id.

The read rates of the literal searches against Hyperscan, in GB/s:

| Group | aarch64: tachyscan | Vectorscan | x86-64: tachyscan | Hyperscan |
|---|---:|---:|---:|---:|
| `count_ing_words` | 2.10 | 0.77 | 2.85 | 1.53 |
| `count_ing_dense` | 0.43 | 0.11 | 0.59 | 0.23 |
| `count_decimals` | 10.15 | 8.36 | 22.57 | 22.63 |

## rebar

[rebar](https://github.com/BurntSushi/rebar) is a benchmark of regex
engines by the author of `regex`. `bench/rebar/run.sh` measures
tachyscan in its curated suite, next to each general engine that rebar
runs on Linux.

- The script uses the fork of rebar by one of the authors of RE#, which
  adds the runner `resharp`, and merges the later commits of rebar into
  it. It installs the toolchains under `~/rebar-tools`. Abseil and
  Vectorscan come from fixed release tags, and .NET 10 from its install
  script. ICU, Node, Go, Java and LDC come at their newest release, each
  checked against its published checksum.
- rebar gives the pattern to a runner at run time, and tachyscan compiles
  each pattern when a crate builds. So `bench/rebar/check` compiles each
  pattern of the suite first, and writes one derive for each pattern that
  compiles. The runner in `bench/rebar/engine` finds the derive for the
  pattern and the flags that rebar sends. The time of a search includes
  no compilation, and tachyscan runs no `compile` benchmark.
- tachyscan runs 34 of the 38 search benchmarks of the suite. The other
  four, in `12-dictionary` and `13-noseyparker`, need a DFA larger than
  2 MiB or a bit-set automaton with more than 512 positions.
  `skipped.tsv` gives the error for each. rebar checks the count of each
  search, and the 34 counts are correct.
- aarch64: an AWS m8g.2xlarge (Neoverse-V2, 8 CPUs, Linux 7.0). RE2 and
  ICU ran one hour after the other engines, on the same instance type.
  Raw results: `bench/results/rebar/2026-12-14T0203Z-aarch64/` and
  `bench/results/rebar/2026-12-14T0302Z-aarch64/`.
- x86-64: a virtual machine with 3 CPUs of an AMD Ryzen 9 9955HX, Linux
  6.8, on a host that other virtual machines share. In two runs of the
  same code there, single benchmarks moved by up to 40%. On aarch64, they
  moved by up to 7%. Raw results:
  `bench/results/rebar/2026-12-14T0302Z-x86_64/`.
- Versions: rustc 1.100.1; `rust/regex` 1.12.4 and `rust/regex/lite`
  0.1.9, as rebar pins them; `resharp` 0.8.0; `regress` 0.9.1; PCRE2
  10.47; RE2 2025-11-05 with Abseil 20260817; Vectorscan 5.4.14 as
  `hyperscan`; ICU 79.1, for which the runner gives the version of its
  own crate, 72.1.0; .NET 10.0.16; Node 26.15.0 for V8; Go 1.27.5;
  Temurin 27.0.1.1 for HotSpot; LDC 1.43.0 for D 2.113; Perl 5.38.2;
  Python 3.15.2 with `regex` 2026.12.10.

`rebar rank` gives each engine the geometric mean of its time over the
fastest time, over the benchmarks that the engine runs:

| Engine | aarch64 | x86-64 | Benchmarks |
|---|---:|---:|---:|
| `tachyscan` | 1.03 | 1.15 | 34 |
| `resharp` | 3.70 | 3.85 | 34 |
| `rust/regex` | 5.34 | 5.96 | 52 |
| `pcre2/jit` | 6.71 | 7.80 | 45 |
| `dotnet/compiled` | 8.35 | 7.74 | 44 |
| `hyperscan` | 10.58 | 12.56 | 35 |
| `dotnet/nobacktrack` | 13.60 | 14.54 | 35 |
| `re2` | 13.75 | 15.35 | 41 |
| `javascript/v8` | 16.34 | 16.66 | 32 |
| `regress` | 21.61 | 26.25 | 41 |
| `d/ldc/std-regex` | 26.76 | 39.31 | 31 |
| `icu` | 29.58 | 38.82 | 45 |
| `go/regexp` | 42.45 | 49.76 | 41 |
| `pcre2` | 46.08 | 58.43 | 43 |
| `python/re` | 46.13 | 53.26 | 44 |
| `perl` | 53.80 | 63.68 | 33 |
| `rust/regex/lite` | 60.08 | 80.19 | 38 |
| `java/hotspot` | 62.01 | 62.73 | 34 |
| `python/regex` | 63.39 | 78.76 | 45 |

Engines that run different benchmarks are not fully comparable by this
mean. Over the benchmarks that tachyscan and one other engine both run,
the geometric mean of the time of the other engine over the time of
tachyscan is:

| Engine | aarch64 | x86-64 | Benchmarks |
|---|---:|---:|---:|
| `resharp` | 2.02 | 1.85 | 27 |
| `rust/regex` | 3.65 | 3.52 | 34 |
| `hyperscan` | 4.50 | 4.96 | 25 |
| `pcre2/jit` | 6.84 | 6.76 | 33 |

tachyscan is the fastest in 27 of its 34 benchmarks on each machine. In
the other benchmarks, the fastest engine and the time of tachyscan over
its time:

| Benchmark | aarch64 | x86-64 |
|---|---|---|
| `01-literal/sherlock-en` | `rust/regex`, 1.01 | `resharp`, 1.11 |
| `01-literal/sherlock-ru` | `javascript/v8`, 1.16 | `resharp`, 1.08 |
| `01-literal/sherlock-zh` | `dotnet/nobacktrack`, 1.10 | `resharp`, 1.11 |
| `02-literal-alternate/sherlock-zh` | `dotnet/compiled`, 1.21 | `dotnet/compiled`, 1.39 |
| `06-cloud-flare-redos/simplified-short` | `tachyscan` | `dotnet/compiled`, 30 |
| `08-words/long-english` | `d/ldc/std-regex`, 1.09 | `tachyscan` |
| `10-bounded-repeat/capitals` | `resharp`, 1.05 | `resharp`, 1.09 |
| `11-unstructured-to-json/extract` | `pcre2/jit`, 1.54 | `pcre2/jit`, 1.83 |

- `simplified-short`: rebar's .NET runner reads the time in steps of
  100 ns, and it gives 1 ns for this search. tachyscan takes 30 ns.
- `capitals`, `(?:[A-Z][a-z]+\s*){10,100}`: the forward DFA is a static
  table of 423 states. Its start state jumps to the next capital letter
  with the byte-set search (`SKIP_MAX_TABLE`, in Tuning).
- `extract` takes five groups of each log line, and has three lazy
  repetitions.

To measure, on Ubuntu 24.04 with mise and `sudo` without a password:

```sh
bench/rebar/run.sh
```

`ENGINES` and `FILTER` are regexes over the names of the engines and of
the benchmarks. The script installs `rebar`, and `rebar rank` and
`rebar cmp` take one or more `results.csv`:

```sh
rebar rank bench/results/rebar/2026-12-14T0203Z-aarch64/results.csv bench/results/rebar/2026-12-14T0302Z-aarch64/results.csv
```

## Tuning

`tune -- skip` times a jump out of a DFA self-loop against each form that
steps the same loop. The haystack holds the bytes that leave the loop at a
known share, and a bisection finds the share where the jump and the steps
take the same time. Each value is the median of three bisections:

| Exit set | Graviton4: four-byte table | code | static table | Ryzen 9 9955HX: four-byte table | code | static table |
|---|---:|---:|---:|---:|---:|---:|
| 1 byte (`memchr`) | 5.0% | 4.1% | over 50% | 8.7% | over 50% | over 50% |
| 2 bytes (`memchr2`) | 4.4% | 3.8% | over 50% | 8.2% | over 50% | over 50% |
| 3 bytes (`memchr3`) | 4.1% | 3.1% | 32% | 7.9% | over 50% | over 50% |
| 8 bytes (byte-set search) | 4.3% | 3.8% | 31% | 7.0% | 26% | over 50% |

Against the shuffle DFA, a jump pays at each share up to 50% on both
machines. A static table waits on the load of each entry, so it steps
2.6 times as slowly as the four-byte table on Graviton4, and 2.4 times on
the Ryzen. The compiler takes 6% against code and the four-byte table
(`SKIP_MAX` in `crates/tachyscan_compiler/src/share.rs`): there, the two
machines lose about the same share of their time to the wrong choice. It
takes 30% against a static table (`SKIP_MAX_TABLE`), below the bound of
both machines.

Between shares of 1% and 10%, the cost of a jump grows as the share to
the power 0.66 to 0.74 on Graviton4, and 0.75 to 0.84 on the Ryzen: for
each exit, a jump costs less where exits are close. The compiler takes
the power 3/4. It holds the share of each byte in four kinds of haystack
from rebar (`SHARE_PPM`): English text, source code, text in other
scripts, and logs and tables. A jump pays when the mean of
`(q / bound)^(3/4)` over the four shares `q` of its bytes is at most 1.
So a jump to bytes that are common in one kind only, as digits in logs,
can pay.

`tune -- packed` searches literals of rare bytes in a haystack with
candidates that fit the first `n` offsets of a literal, and that offset
`n` rejects. A bisection finds the rate of candidates where `n` and
`n + 1` offsets take the same time:

| Literals | Graviton4 | Ryzen 9 9955HX |
|---:|---:|---:|
| 2 | 2.9e-3 | 7.5e-4 |
| 8 | 2.2e-3 | 6.2e-4 |
| 16 | 1.8e-3 | 4.9e-4 |
| 32 | 1.3e-3 | 3.5e-4 |
| 64 | 8.0e-4 | 2.5e-4 |

Each value is the mean of six bisections: from two to three offsets and
from three to four, three times. The unit of cost is one more offset for
each byte. A candidate tests the bucket bit of each literal, so its cost
grows with the number of literals `m`: `326 + 14.4 m` on Graviton4 and
`1326 + 42.5 m` on the Ryzen, within 5% of each value.
The compiler takes the geometric mean of the two machines, `660 + 25 m`
(`PACKED_CANDIDATE_COST` and `PACKED_LITERAL_COST` in
`crates/tachyscan_compiler/src/prefilter.rs`). It adds the next offset
while the candidates that it removes, in each kind of haystack of
`SHARE_PPM`, cost more than the offset.
