# tachyscan

`tachyscan` compiles Rust regular expressions to Rust code when your
crate builds. A pattern is a type: `#[derive(Regex)]` reads the pattern,
builds its automata and writes the search functions, and a value of the
type holds the groups of a match. rustc compiles the searches with your
code, as it compiles code that a person writes. The pattern language and
the matches are those of `regex` 1.13.2. Nothing is compiled at run time,
and the library has no regex engine.

```rust
use tachyscan::Regex;

#[derive(Regex)]
#[regex(r"(?<y>[0-9]{4})-(?<m>[0-9]{2})-(?<d>[0-9]{2})")]
struct Date<'h> {
    y: &'h str,
    m: &'h str,
    d: &'h str,
}

let date = Date::captures("on 2026-12-07").unwrap();
assert_eq!((date.y, date.m, date.d), ("2026", "12", "07"));
```

A field that names no group is a compile error, and so is a plain field
for a group that can be absent from a match. Groups that no field holds
are not tracked.

## Install

```sh
cargo add tachyscan
```

It needs Rust 1.100 or later. On wasm32, the SIMD searches need the
`simd128` target feature, and `relaxed-simd` makes them faster on x86-64
hosts.

## Results

On an AWS m8g.2xlarge (Neoverse-V2), against `regex` 1.13.2
([`docs/BENCHMARKS.md`](docs/BENCHMARKS.md)):

| Workload | tachyscan vs regex |
|---|---|
| 5-pattern `RegexSet::matches` on each line of 1 MiB of prose | 26.60× faster |
| `\A[A-Z]{2}[0-9]{4}\z` on 10,000 short ids | 13.21× faster |
| `\A([0-9]{4})-([0-9]{2})-([0-9]{2})\z` captures of each date in 256 KiB of prose | 11.79× faster |
| `captures_iter` of a date pattern on 1 MiB | 7.33× faster |
| `(?-u)\b[a-z]+ing\b` matches in 1 MiB | 4.44× faster |
| `(?-u)\b[0-9]{1,3}\.[0-9]{1,3}\b` matches in 1 MiB | 3.88× faster |
| `captures_iter` of `(?m)^([a-z_]+)\s*=\s*(.*?)\s*$` on 1 MiB | 3.50× faster |
| The same 5-pattern set with an ASCII `\b` | 3.43× faster |
| IPv4 validation (`\A…\z`, numbers 0 to 255) on 10,000 addresses | 3.25× faster |
| `\w+` matches in 1 MiB | 2.74× faster |
| JSON strings in 1 MiB of JSON lines | 2.62× faster |
| `(?-u:\w)+` matches in 1 MiB | 2.58× faster |
| `captures_iter` of `(\w+)@(\w+)\.(\w+)` on 1 MiB | 2.40× faster |
| `Holmes\|Watson\|[0-9]{4}-[0-9]{2}-[0-9]{2}` matches in 1 MiB | 2.12× faster |
| `Holmes\|Watson\|Moriarty\|Lestrade` matches in 1 MiB | 1.79× faster |
| `find_iter` of `(\w+)@(\w+)\.(\w+)` on 1 MiB | 1.47× faster |
| `(?-u)\b[a-z]+ing\b` matches in 1 MiB of words that each hold `ing` | 1.47× faster |
| `Sherlock Holmes` matches in 1 MiB | 1.06× faster |

On the short ids, the generated code takes the same time as
hand-written Rust and compiles to the same instructions. IPv4 validation
is 2.22× faster than `str::parse::<Ipv4Addr>` and 1.63× faster than a
hand-written validator. For `Sherlock Holmes`, both libraries run
memchr's `memmem`, and the time of `regex` changes by up to 19% from one
build of the benchmarks to the next.

Against Hyperscan, which reports only the end of each match, tachyscan
is faster in each group on aarch64. On both machines, it is 18.7× to
19.3× faster on full matches of short ids, and 4.30× to 6.17× faster on
IPv4 validation. It is 1.86× to 3.93× faster on `\b[a-z]+ing\b`, 2.02×
to 2.30× faster on a pattern in parts, and 1.70× to 2.20× faster on an
ASCII `RegexSet`. On aarch64, it is also 1.21× to 2.00× faster on
decimal numbers and two literal searches. On x86-64, these three differ
by 13% or less, inside the noise of that machine.

In rebar, a benchmark of regex engines by the author of `regex`,
tachyscan is the fastest in 27 of its 34 benchmarks on each of two
machines, next to 18 other engines. Its geometric mean of time over the
fastest time is 1.03 on aarch64 and 1.15 on x86-64. For RE#, it is 3.70
and 3.85, and for `regex`, 5.34 and 5.96
([`docs/BENCHMARKS.md`](docs/BENCHMARKS.md#rebar)).

## How it works

Each search gets the smallest automaton that answers it:

- **Structured code.** A fixed-length pattern becomes a length check and
  one byte-range check for each offset. Its captures are fixed offsets.
- **Literal searches.** `memchr`, memchr's packed-pair search and a packed
  multi-literal search, a SIMD search for 2 to 64 literals, find the
  candidates. They look up the rarest bytes of the literals, by the share
  of each byte in four kinds of haystack. The packed search adds an
  offset while the candidates that it removes cost more than the offset,
  by a cost measured on both machines. In a case-insensitive literal,
  each byte holds both cases with a mask, so `(?i)sherlock` is one
  literal for a SIMD pair search, not 256. When the literals of a
  pattern are its matches, one comparison gives the span.
  When a pattern has a required literal inside it, the search jumps to
  the literal and a reverse DFA finds the start. When only common bytes
  start a match but every match holds a rarer literal, each search first
  looks for that literal, and ends where none follows.
- **DFAs as code.** `regex-automata` builds the forward and reverse DFAs.
  Each one becomes a `match` on the state or a static table. When no state
  of a forward DFA over bytes jumps out of a self-loop, as in IPv4
  validation, each step reads four bytes and one table entry. A step
  branches only when a match ends or the DFA dies. Otherwise, a forward DFA
  with no cycle steps through blocks with direct jumps. A DFA with at most
  16 states steps with one byte shuffle for each byte (a shuffle DFA). A
  search for the bytes that leave a self-loop skips its run: `memchr`, or a
  SIMD byte-set search. It runs where those bytes are rare, by a cost
  measured on both machines and the share of each byte in four kinds of
  haystack ([`docs/BENCHMARKS.md`](docs/BENCHMARKS.md), Tuning). Where each
  match starts where the forward scan last leaves its start states, as in
  `[a-z]+` or JSON strings, or at the start of the haystack, as in `^\w+`,
  the forward scan gives the start and there is no reverse DFA. Where a
  literal search finds each start and a match is at most 64 bytes, as in
  `(?i)Шерлок Холмс`, the forward DFA runs anchored from each candidate, and
  there is no reverse DFA either. With a large Unicode class, the DFAs step
  over code points: each class is one symbol, so the forward DFA of
  `(\w+)@(\w+)\.com` has 17 states where a DFA over UTF-8 bytes has 1,277.
  One repetition of one
  such class, as `\w+` or `\p{L}{8,13}`, needs no DFA: a count of each run
  of members gives the match.
- **Parts.** An alternation can be searched in parts, as
  `\b(?:street|[0-9]{4}-[0-9]{2}-[0-9]{2})\b`. Each part gets its own
  automata, and the leftmost-first match is the match of the part that
  starts first. A pattern splits when each branch alone skips most of the
  text and the whole pattern does not skip by a literal. A set of at most
  16 members, where at most one member alone reads every byte, runs the
  search of each member in place of one DFA for all of them.
- **Tagged DFAs** write the capture slots in one pass over the span. When
  every match is the whole haystack (`\A` to `\z`), the tagged DFA alone
  finds the match.
- **A bit-set automaton** answers each search that no DFA answers within
  its budget. Its state is one bit for each position of the pattern's
  Glushkov automaton, up to 512, and a step is a few shifts and masks. A
  backward pass and a walk over a window give the leftmost-first match and
  its captures; the window grows only as far as the leftmost-first choice
  needs. No search keeps a list of threads, and no search backtracks.

A pattern that no automaton fits within its budgets is a compile error
that names the budget and the size.

[`crates/tachyscan/README.md`](crates/tachyscan/README.md) tells how to
use the derives, the fields and the options.
[`docs/BENCHMARKS.md`](docs/BENCHMARKS.md) gives the method, the
machines, all the results and the measurements behind each cost.

## Correctness

`fixtures/diff` compiles 1,577 patterns through the public derives: each
single-pattern, leftmost-first test of the `regex` 1.13.2 test corpus, a
hand-written corpus and 400 seeded random patterns. Each pattern compiles
with the default plan and with forced backends, into a type that holds
every group and one that holds only some, alone and in sets. Each search
is compared with the same search of `regex` 1.13.2, over text or over
bytes as the case states. One run makes 40,110,872 comparisons, and no
result differs. Each corpus pattern that `regex` rejects is also a
compile error here.

`scripts/check.sh` runs these tests and these checks:

- property tests against `regex` on random text, start offsets and sets;
- tests built to break each technique, as a reverse search or a jump
  out of a self-loop (`crates/tachyscan/tests/challenges.rs`);
- the compile errors, at the pattern and with its line and column;
- builds without `std` for `thumbv7em-none-eabihf`, `wasm32-unknown-unknown`
  and `wasm32v1-none`, and tests on `wasm32-wasip3` with no SIMD, with
  `simd128`, and with `simd128` and `relaxed-simd`;
- a crate that uses only the packaged crates.

Two fuzz targets in `fuzz/` compare random haystacks and random patterns
with `regex`. The generated code has no `unsafe` code. In the library,
only the SIMD kernels have `unsafe` code.

## Limits

- The pattern is a string literal. There is no `Regex::new`. A build
  script can write the derives for patterns that it reads from a file.
- `regex` accepts some patterns that no automaton here fits, for example
  `[ab]*a[ab]{600}`: it has no DFA within the budget and 602 positions.
  Such a pattern does not compile.
- One set DFA holds at most 64 members. A larger set uses each member's
  own search.

## Repository

| Path | Contents |
|---|---|
| `crates/tachyscan` | The library: the traits and the search code that does not depend on a pattern |
| `crates/tachyscan_macros` | The derive macros |
| `crates/tachyscan_compiler` | Parsing, analyses, the choice of automata, and code generation |
| `crates/tachyscan_cli` | `tachyscan explain` and `tachyscan expand` |
| `fixtures/` | Differential, compile-error, cross-crate and `no_std` tests |
| `fuzz/` | Fuzz targets |
| `bench/` | Benchmarks against `regex`, `regex-automata`, `safe-regex`, Hyperscan and hand-written code; `bench/rebar` runs tachyscan in rebar |
| `corpus/` | The test corpus of `regex` 1.13.2 and hand-written patterns |
| `.sampo/` | The release settings of [Sampo](https://github.com/bruits/sampo). A change to a published crate adds a changeset (`sampo add`) |

## Prior work

- `regex` and `regex-automata` 1.13.2 and 0.4.19 give the syntax, the
  matches, the DFAs, and the reverse and inner literal searches.
- Hyperscan (Wang et al., NSDI 2019) gives the packed literal search, case
  folding with a mask, the search for required literals, and the shuffle
  DFA. `memchr` gives the searches for one to three bytes and for byte
  pairs. The packed search follows the `packed` module of `aho-corasick`.
- re2c (Bumbulis and Cowan, 1993) writes DFAs as code.
- Brodie, Taylor and Cytron (ISCA 2006) step a DFA over several bytes.
- Laurikari (2000) and Trofimov (2017) define tagged DFAs.
- Kearns (1991) and Frisch and Cardelli (ICALP 2004) find a leftmost-first
  parse in two passes: a backward pass marks the states that can still
  reach a match, and a forward pass takes the first choice that can.
  Grathwohl, Henglein and Rasmussen (ICTAC 2014) decide each choice with
  the least lookahead.
- Navarro and Raffinot (WAE 2001) step a Glushkov automaton with bit
  sets.
- Veanes, Hooimeijer and Bjørner (2010) step automata over classes of
  code points.

## Citation

[`CITATION.cff`](CITATION.cff) holds the same data, for GitHub's "Cite
this repository" and other tools.

```bibtex
@software{tachyscan,
  title   = {tachyscan: Regular Expressions Compiled to Rust at Build Time},
  author  = {{Mathematic, Inc.}},
  year    = {2026},
  url     = {https://github.com/mathematic-inc/tachyscan},
  license = {MIT OR Apache-2.0}
}
```

## License

MIT OR Apache-2.0 ([`LICENSE-MIT`](LICENSE-MIT),
[`LICENSE-APACHE`](LICENSE-APACHE)), copyright 2026 Mathematic, Inc.
Parts of the library and its documentation are adapted from `regex`
1.13.2 and `regex-automata` 0.4.19 (MIT OR Apache-2.0).
