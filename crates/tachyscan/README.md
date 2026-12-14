# tachyscan

Regular expressions compiled to Rust when your crate builds. A pattern is
a type, and a value of the type holds the groups of a match. The pattern
language and the matches are those of `regex` 1.13.2.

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

The derive parses the pattern with `regex-syntax` 0.8.12, builds automata
with `regex-automata` 0.4.19, and writes the search functions as Rust.
rustc compiles them with your code. This crate holds the traits and the
code that does not depend on a pattern, such as UTF-8 decoding; it has no
regex engine, and nothing is compiled at run time. An invalid pattern is
a compile error at the pattern literal, and so is a field that names no
group.

## Derives

| Derive | On | Implements |
|---|---|---|
| `Regex` | a struct | `Regex`, which searches `&str` |
| `bytes::Regex` | a struct | `bytes::Regex`, which searches `&[u8]` |
| `RegexSet` | an enum of unit variants | `RegexSet`, which tells which variants match a `&str` |
| `bytes::RegexSet` | an enum of unit variants | `bytes::RegexSet` |

The methods are associated functions of the trait, such as
`Date::captures(h)`, so the trait must be in scope. Generic code takes
the pattern as a type parameter:

```rust
fn words<'h, R: tachyscan::Regex<'h>>(haystack: &'h str) -> Vec<&'h str> {
    R::find_iter(haystack).map(|m| m.as_str()).collect()
}
```

The pattern is a string literal. There is no `Regex::new`,
`RegexBuilder` or `RegexSetBuilder`: their options go in the attribute.

### Fields

Each field holds one group:

| Field | Group |
|---|---|
| A named field, such as `y` | The group of the same name. `r#type` holds `type`. |
| Tuple field `n` | Group `n + 1`: `struct Pair<'h>(&'h str, &'h str)` holds groups 1 and 2. |
| A field with `#[group(N)]` or `#[group("name")]` | That group. `#[group(0)]` is the whole match. |

| Type | Holds |
|---|---|
| `&'h str` (`&'h [u8]` for bytes) | The text of the group. |
| `Match<'h>` (`bytes::Match<'h>`) | The text and its offsets. |
| `Option` of either | `None` when the group is not in the match. |

A type without `Option` is allowed only on a group that is in every
match. A struct with no fields, such as `struct Word;`, finds matches
with no groups. A group that no field holds becomes non-capturing, so
the search does not track it: `(Holmes)|(Watson)` with no field is a
literal search.

### Sets

```rust
use tachyscan::RegexSet;

#[derive(RegexSet, Debug, PartialEq)]
enum Token {
    #[regex(r"[0-9]+")]
    Number,
    #[regex(r"[a-z]+")]
    Word,
}

let m = Token::matches("x1");
assert_eq!(m.iter().collect::<Vec<_>>(), [Token::Number, Token::Word]);
assert!(m.contains(&Token::Word));
```

Each variant holds one pattern.

## Options

Options follow the pattern after `,`:
`#[regex("HELLO", case_insensitive = true)]`. On a set, they go on the
enum: `#[regex(case_insensitive = true)]`. `crate = "path"` names the
library when your crate renames the dependency.

| Option | Meaning |
|---|---|
| `case_insensitive`/`i`, `multi_line`/`m`, `dot_matches_new_line`/`s`, `crlf`/`R`, `swap_greed`/`U`, `ignore_whitespace`/`x`, `unicode`/`u`, `octal`, `line_terminator = b'\0'`, `nest_limit = N` | As `regex::RegexBuilder`. |
| `size_limit = N` | Admission limit for the NFA, in bytes. Over it, compilation fails, as `RegexBuilder::size_limit`. |
| `dfa_size_limit = N` | DFA budget, in bytes. Over it, the DFA backends are skipped. |
| `dfa_code_max_states`, `dfa_code_max_arms` | Over these, the DFA is a static table, not a `match`. |
| `dfa_stride_max_bytes = N` | Budget of the tables of a forward DFA that reads four bytes for each step, in bytes (16 KiB). Over it, the forward DFA reads one byte for each step. |
| `dfa_stride = 1` or `4` | Bytes that each step of the forward DFA reads. By default, four where no state jumps out of its self-loop and the tables fit the budget. A DFA over code points, or one that a prefilter, an inner literal search or a quit state stops, reads one. |
| `tdfa_max_states`, `tdfa_max_ops` | Budgets of the tagged DFA for captures. Over them, captures use the bit-set walk. |
| `structured`, `tdfa`, `accelerate`, `minimize` | `false` turns that optimization off. |
| `split = "auto" \| "always" \| "never"` | When the branches of an alternation, or the members of a set, get searches of their own. For a set, `auto`: when it has at most 16 members and the search of at most one member alone reads every byte; else one DFA reads the haystack for all members. For an alternation, `auto`: when there are at most 16 branches, each branch alone skips most of the text, and the whole pattern does not skip by a literal. It also splits when a branch matches only at the start or the end of the haystack and the whole does not, as `^a\|b`. A literal alternation stays whole, as `Holmes\|Watson`. `(a\|b)` is the alternation `(a)\|(b)`, and `x(?:a\|b)y` is `xay\|xby` when every match of `x` has one length. |
| `codepoints = "auto" \| "always" \| "never"` | When the DFAs step over code points. `auto`: for a class above ASCII or a Unicode `\b`, in three cases. The forward DFA over bytes is too large for code or quits. Only the DFA over code points gives each start from the forward scan. Or every code point above ASCII is one symbol. A byte matcher steps over code points only when its matches are valid UTF-8 and not empty. |
| `backend = "bitset" \| "dfa-code" \| "dfa-table" \| "structured" \| "tdfa"` | Forces a backend. A forced backend that does not apply is a compile error. `tdfa` forces the tagged DFA as code. |

A budget removes an optimization. Results never depend on the backend.
When no automaton fits the pattern within its budgets, the pattern does
not compile, and the error names the budget and the size. `regex` accepts
such a pattern.

## API

`Regex` and `bytes::Regex`: `PATTERN`, `is_match`, `find`, `find_iter`,
`captures`, `captures_iter`, `shortest_match`, `split`, `splitn`,
`replace`, `replace_all`, `replacen`, and the `_at` forms. `RegexSet` and
`bytes::RegexSet`: `PATTERNS`, `is_match`, `matches` and their `_at`
forms; `SetMatches` gives the variants that match. Each method does what
the method of the same name in `regex` 1.13.2 does, with these
differences:

- `captures` and `captures_iter` give values of the pattern type.
- A replacement is a closure that receives the pattern type and returns
  the text (`AsRef<str>`, or `AsRef<[u8]>` for bytes). `$` in it has no
  special meaning.
- There is no `Captures`, `CaptureLocations`, `Replacer` or `escape`.

Only `replace`, `replace_all`, `replacen` and the set's `matches`
allocate, so the crate needs `alloc`. It is `no_std` with the `std`
feature off. The generated code has no `unsafe` code. In the library,
only the SIMD kernels have `unsafe` code.

## Build speed

The derives run at build time. Build the procedural macros with
optimizations; otherwise a large pattern expands about 15 times slower:

```toml
[profile.dev.build-override]
opt-level = 3
```

## What the derive writes

Run `tachyscan explain PATTERN` to see the backends that the compiler
picked and why, and `tachyscan expand PATTERN` to see the search
functions. For each search, it writes the first of these that applies:

1. Structured code. A fixed-length pattern becomes a length check and one
   byte-range check for each offset. Captures are fixed offsets.
2. A search for runs of one class. A pattern that is one repetition of one
   class above ASCII, as `\w+` or `\p{L}{8,13}`, needs no DFA: a loop
   decodes each code point, and a count of each run of members gives the
   match.
3. A literal search. When the literals of a pattern are its matches, as
   in `Holmes|Watson`, a prefilter finds the first candidate and one
   comparison gives the span. When a pattern has a required literal
   inside it, as in `\w+@\w+`, the search jumps to that literal and a
   reverse DFA finds the start.
4. A forward DFA. When no state jumps out of its self-loop, and no
   prefilter, inner literal search or quit state stops the scan, as in an
   IPv4 pattern, each step reads four bytes and one table entry. A step
   branches only when a match ends or the DFA dies. Else it is code: blocks
   with direct jumps when it has no cycle but self-loops, one byte shuffle
   for each byte when it has at most 16 states and no jump (a shuffle DFA),
   or a `match` on the state.
   A search for the bytes that leave a self-loop skips its run: `memchr` for at
   most three, else a SIMD byte-set search. Over the code budgets, it is a
   static table, whose start states that do not match skip in the same way. Over
   bytes, its match states skip too. A reverse DFA gives the start of a match,
   with two exceptions. Where each match starts where the forward scan last
   leaves its start states (`[a-z]+`, JSON strings) or at the haystack start
   (`^\w+`), that scan gives the start. Where a literal search finds each start
   and a match is at most 64 bytes, the forward DFA runs anchored from each
   candidate. In a text matcher with a class above ASCII or a Unicode `\b`, the
   DFAs step over code points when the DFA over bytes is large: each class of
   the pattern is one symbol, so the DFA of `\w+` has two states. A byte matcher
   does the same when its matches are valid UTF-8 and not empty. A prefilter
   jumps to the candidates: `memchr` for one to three first bytes, an eight-byte
   scan for four to eight, memchr's packed-pair search for a literal prefix, and
   a packed multi-literal search, with SIMD, for 2 to 64 literals. A
   case-insensitive literal is one literal whose bytes hold both cases, found by
   a SIMD search for two of its bytes.
5. Captures: after the DFAs find the span, a tagged DFA walks it once
   and writes the capture slots, as code or as a static table. When every
   match is the whole haystack (`\A` to `\z`), the tagged DFA alone
   walks it.
6. A bit-set automaton over the NFA's positions, up to 512, for each search that
   no DFA answers. It scans forward for a match end. For a match with its
   captures, it also makes a backward pass over a window, which grows only as
   far as the leftmost-first choice needs. In a byte matcher, it reads a class
   above ASCII by code point and the other bytes as bytes.

In a byte matcher whose matches are valid UTF-8, the DFAs step over code
points, and a byte that does not start valid UTF-8 stops them. In another
byte matcher, a Unicode `\b` is compiled into the DFA as an ASCII `\b`, and
a non-ASCII byte next to it stops the DFA. A stopped search runs again on
the bit-set automaton, which decodes the scalar values next to an offset.

A set of at most 16 members, where the search of at most one member alone
reads every byte, runs the search of each member. Another set uses one DFA
for its members, at most 64.
