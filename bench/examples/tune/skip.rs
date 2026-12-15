//! The share of exit bytes at which a jump out of a DFA self-loop stops
//! paying.
//!
//! Each pattern is `\A(?:[^E]|E[^E])*` for an exit set `E` of 1, 2, 3 or 8
//! bytes. Its forward DFA loops in one state on each byte outside `E`. The
//! haystack holds lowercase letters and spaces, and a byte is in `E` with
//! the probability `q`, never two in a row, so the match is the whole
//! haystack. With the jump, the loop state calls `memchr`, `memchr2`,
//! `memchr3` or the byte-set search. Without it, the planner steps the DFA
//! with the four-byte table, a shuffle DFA or a `match` loop. A static
//! table steps it with the jump and without it.
//!
//! The jump costs `u` for each byte that it skips and `s` more than a step
//! for each exit, and a plain step costs `t`. So it pays while
//! `q * s <= (t - u) * (1 - q)`. For each exit set and each form, a
//! bisection over `q` finds the point where the two take the same time.

use std::hint::black_box;

use tachyscan::bytes::Regex;

use crate::{FILL, LEN, Rng, crossover, fastest};

#[derive(Regex)]
#[regex(r"(?-u)\A(?:[^E]|E[^E])*")]
struct Skip1;
#[derive(Regex)]
#[regex(r"(?-u)\A(?:[^E]|E[^E])*", accelerate = false)]
struct Stride1;
#[derive(Regex)]
#[regex(r"(?-u)\A(?:[^E]|E[^E])*", accelerate = false, dfa_stride = 1)]
struct Shuffle1;
#[derive(Regex)]
#[regex(r"(?-u)\A(?:[^E]|E[^E])*", accelerate = false, backend = "dfa-code")]
struct Loop1;

#[derive(Regex)]
#[regex(r"(?-u)\A(?:[^E]|E[^E])*", backend = "dfa-table")]
struct SkipTable1;
#[derive(Regex)]
#[regex(r"(?-u)\A(?:[^E]|E[^E])*", accelerate = false, backend = "dfa-table")]
struct Table1;

#[derive(Regex)]
#[regex(r"(?-u)\A(?:[^EF]|[EF][^EF])*")]
struct Skip2;
#[derive(Regex)]
#[regex(r"(?-u)\A(?:[^EF]|[EF][^EF])*", accelerate = false)]
struct Stride2;
#[derive(Regex)]
#[regex(r"(?-u)\A(?:[^EF]|[EF][^EF])*", accelerate = false, dfa_stride = 1)]
struct Shuffle2;
#[derive(Regex)]
#[regex(
    r"(?-u)\A(?:[^EF]|[EF][^EF])*",
    accelerate = false,
    backend = "dfa-code"
)]
struct Loop2;

#[derive(Regex)]
#[regex(r"(?-u)\A(?:[^EF]|[EF][^EF])*", backend = "dfa-table")]
struct SkipTable2;
#[derive(Regex)]
#[regex(
    r"(?-u)\A(?:[^EF]|[EF][^EF])*",
    accelerate = false,
    backend = "dfa-table"
)]
struct Table2;

#[derive(Regex)]
#[regex(r"(?-u)\A(?:[^EFG]|[EFG][^EFG])*")]
struct Skip3;
#[derive(Regex)]
#[regex(r"(?-u)\A(?:[^EFG]|[EFG][^EFG])*", accelerate = false)]
struct Stride3;
#[derive(Regex)]
#[regex(r"(?-u)\A(?:[^EFG]|[EFG][^EFG])*", accelerate = false, dfa_stride = 1)]
struct Shuffle3;
#[derive(Regex)]
#[regex(
    r"(?-u)\A(?:[^EFG]|[EFG][^EFG])*",
    accelerate = false,
    backend = "dfa-code"
)]
struct Loop3;

#[derive(Regex)]
#[regex(r"(?-u)\A(?:[^EFG]|[EFG][^EFG])*", backend = "dfa-table")]
struct SkipTable3;
#[derive(Regex)]
#[regex(
    r"(?-u)\A(?:[^EFG]|[EFG][^EFG])*",
    accelerate = false,
    backend = "dfa-table"
)]
struct Table3;

#[derive(Regex)]
#[regex(r"(?-u)\A(?:[^A-H]|[A-H][^A-H])*")]
struct Skip8;
#[derive(Regex)]
#[regex(r"(?-u)\A(?:[^A-H]|[A-H][^A-H])*", accelerate = false)]
struct Stride8;
#[derive(Regex)]
#[regex(r"(?-u)\A(?:[^A-H]|[A-H][^A-H])*", accelerate = false, dfa_stride = 1)]
struct Shuffle8;
#[derive(Regex)]
#[regex(
    r"(?-u)\A(?:[^A-H]|[A-H][^A-H])*",
    accelerate = false,
    backend = "dfa-code"
)]
struct Loop8;

#[derive(Regex)]
#[regex(r"(?-u)\A(?:[^A-H]|[A-H][^A-H])*", backend = "dfa-table")]
struct SkipTable8;
#[derive(Regex)]
#[regex(
    r"(?-u)\A(?:[^A-H]|[A-H][^A-H])*",
    accelerate = false,
    backend = "dfa-table"
)]
struct Table8;

/// A search: the end of the match.
type Search = fn(&[u8]) -> usize;

/// The searches of one exit set: with the jump, then each form without it,
/// and a static table with the jump and without it.
struct ExitSet {
    exits: &'static [u8],
    jump: &'static str,
    skip: Search,
    plain: [(&'static str, Search); 3],
    table: (Search, Search),
}

macro_rules! end {
    ($t:ty) => {
        |h: &[u8]| <$t>::find(h).map_or(0, |m| m.end())
    };
}

const SETS: [ExitSet; 4] = [
    ExitSet {
        exits: b"E",
        jump: "memchr",
        skip: end!(Skip1),
        plain: [
            ("stride", end!(Stride1)),
            ("shuffle", end!(Shuffle1)),
            ("loop", end!(Loop1)),
        ],
        table: (end!(SkipTable1), end!(Table1)),
    },
    ExitSet {
        exits: b"EF",
        jump: "memchr2",
        skip: end!(Skip2),
        plain: [
            ("stride", end!(Stride2)),
            ("shuffle", end!(Shuffle2)),
            ("loop", end!(Loop2)),
        ],
        table: (end!(SkipTable2), end!(Table2)),
    },
    ExitSet {
        exits: b"EFG",
        jump: "memchr3",
        skip: end!(Skip3),
        plain: [
            ("stride", end!(Stride3)),
            ("shuffle", end!(Shuffle3)),
            ("loop", end!(Loop3)),
        ],
        table: (end!(SkipTable3), end!(Table3)),
    },
    ExitSet {
        exits: b"ABCDEFGH",
        jump: "byte set",
        skip: end!(Skip8),
        plain: [
            ("stride", end!(Stride8)),
            ("shuffle", end!(Shuffle8)),
            ("loop", end!(Loop8)),
        ],
        table: (end!(SkipTable8), end!(Table8)),
    },
];

/// A haystack of `LEN` bytes, and the share of its bytes in `exits`.
fn haystack(q: f64, exits: &[u8], seed: u32) -> (Vec<u8>, f64) {
    let mut rng = Rng::new(seed);
    let (mut hay, mut n, mut last) = (Vec::new(), 0u32, false);
    for _ in 0..LEN {
        last = !last && rng.chance(q);
        if last {
            hay.push(*rng.pick(exits));
            n += 1;
        } else {
            hay.push(*rng.pick(FILL));
        }
    }
    // An exit byte must be followed by another byte.
    if let (true, Some(b)) = (last, hay.last_mut()) {
        *b = b'a';
        n -= 1;
    }
    (hay, f64::from(n) / f64::from(LEN))
}

/// The time of `search` over `hay`, in nanoseconds for each byte.
fn time(search: Search, hay: &[u8]) -> f64 {
    fastest(|| {
        let end = search(black_box(hay));
        assert_eq!(end, hay.len(), "the match is the whole haystack");
    })
}

pub(crate) fn run() {
    println!(
        "| exit set | jump | form without it | time with q = 0.001, 0.01, 0.1: jump | form | exit share where they tie (3 runs) |"
    );
    println!("|---|---|---|---|---|---|");
    for set in &SETS {
        let rows = set
            .plain
            .iter()
            .map(|&(form, plain)| (set.skip, form, plain))
            .chain([(set.table.0, "static table", set.table.1)]);
        for (skip, form, plain) in rows {
            let at = |q: f64, search: Search| {
                let (hay, _) = haystack(q, set.exits, 7);
                format!("{:.3}", time(search, &hay))
            };
            let qs = [0.001, 0.01, 0.1];
            let jump: Vec<String> = qs.iter().map(|&q| at(q, skip)).collect();
            let other: Vec<String> = qs.iter().map(|&q| at(q, plain)).collect();
            let ties: Vec<String> = (1..=3u32)
                .map(|seed| {
                    crossover(1e-4, 0.5, |q| {
                        let (hay, share) = haystack(q, set.exits, seed * 0x9E37_79B9);
                        (time(skip, &hay) - time(plain, &hay), share)
                    })
                })
                .collect();
            println!(
                "| `{}` | {} | {form} | {} ns/B | {} ns/B | {} |",
                String::from_utf8_lossy(set.exits),
                set.jump,
                jump.join(", "),
                other.join(", "),
                ties.join(", "),
            );
        }
    }
}
