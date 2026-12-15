//! The rate of candidates at which the packed search pays for one more
//! offset.
//!
//! Each set has `m` literals of 8 bytes, drawn from the bytes 0xC0 to
//! 0xFF. The haystack holds lowercase letters and spaces. At each offset,
//! with the probability `q`, it holds the first `n` bytes of a literal and
//! then a space: a candidate for a search over the first `n` offsets,
//! which offset `n` rejects. The search over `n` offsets confirms each
//! candidate as the generated code does, and the search over `n + 1`
//! offsets confirms none.
//!
//! An offset costs `c` for each haystack byte, and a candidate costs `v`.
//! So one more offset that rejects a share `1 - g` of the `r` candidates
//! for each byte pays while `v * r * (1 - g) > c`. Here `g` is 0, so a
//! bisection over `q` finds `c / v`: the rate where the two searches take
//! the same time.

use std::hint::black_box;

use tachyscan::__private::packed::{Masks, find};

use crate::{FILL, LEN, Rng, crossover, fastest};

/// The bytes of each literal.
const WIDTH: usize = 8;

type Literal = [u8; WIDTH];

/// `m` literals of bytes from 0xC0, in buckets by their index modulo 8.
fn random_literals(m: usize) -> Vec<Literal> {
    let mut rng = Rng::new(0x5EED);
    (0..m)
        .map(|_| core::array::from_fn(|_| 0xC0 | (rng.next() & 0x3F) as u8))
        .collect()
}

/// The nibble tables for offsets `0..M`, as the generated code builds them.
fn masks<const M: usize>(literals: &[Literal]) -> Masks<M> {
    let (mut lo, mut hi) = ([[0u8; 16]; M], [[0u8; 16]; M]);
    for (j, lit) in literals.iter().enumerate() {
        let bucket = 1u8 << (j % 8);
        for i in 0..M {
            lo[i][usize::from(lit[i] & 0xF)] |= bucket;
            hi[i][usize::from(lit[i] >> 4)] |= bucket;
        }
    }
    Masks {
        lo,
        hi,
        off: core::array::from_fn(|i| i),
        last: M - 1,
    }
}

/// A haystack of `LEN` bytes with candidates of `n` bytes, and the share
/// of its offsets that are candidates.
fn haystack(q: f64, n: usize, literals: &[Literal], seed: u32) -> (Vec<u8>, f64) {
    let mut rng = Rng::new(seed);
    let (mut hay, mut found) = (Vec::with_capacity(LEN as usize), 0u32);
    while hay.len() + n < LEN as usize {
        if rng.chance(q) {
            hay.extend_from_slice(&rng.pick(literals)[..n]);
            hay.push(b' ');
            found += 1;
        } else {
            hay.push(*rng.pick(FILL));
        }
    }
    hay.resize(LEN as usize, b' ');
    (hay, f64::from(found) / f64::from(LEN))
}

/// The time of the search over offsets `0..M`, in nanoseconds for each
/// byte. No literal is in the haystack.
fn time<const M: usize>(hay: &[u8], literals: &[Literal]) -> f64 {
    let masks = masks::<M>(literals);
    fastest(|| {
        let hay = black_box(hay);
        let at = find::<M>(hay, 0, &masks, |p, b| {
            literals
                .iter()
                .enumerate()
                .any(|(j, l)| b & (1 << (j % 8)) != 0 && hay[p..].starts_with(l))
        });
        assert_eq!(at, None, "no literal is in the haystack");
    })
}

/// The times over `n` and over `n + 1` offsets.
fn gain(n: usize, hay: &[u8], literals: &[Literal]) -> (f64, f64) {
    match n {
        2 => (time::<2>(hay, literals), time::<3>(hay, literals)),
        3 => (time::<3>(hay, literals), time::<4>(hay, literals)),
        _ => unreachable!("two or three offsets"),
    }
}

pub(crate) fn run() {
    println!(
        "| literals | offsets | time with q = 1e-4, 1e-3, 1e-2 | with one more offset | candidate rate where they tie (3 runs) |"
    );
    println!("|---|---|---|---|---|");
    for m in [2, 8, 16, 32, 64] {
        let literals = random_literals(m);
        for n in [2, 3] {
            let at: Vec<(f64, f64)> = [1e-4, 1e-3, 1e-2]
                .iter()
                .map(|&q| gain(n, &haystack(q, n, &literals, 7).0, &literals))
                .collect();
            let ties: Vec<String> = (1..=3u32)
                .map(|seed| {
                    crossover(1e-6, 0.05, |q| {
                        let (hay, rate) = haystack(q, n, &literals, seed * 0x9E37_79B9);
                        let (fewer, more) = gain(n, &hay, &literals);
                        (fewer - more, rate)
                    })
                })
                .collect();
            let col = |f: fn(&(f64, f64)) -> f64| {
                at.iter()
                    .map(|t| format!("{:.3}", f(t)))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            println!(
                "| {m} | {n} | {} ns/B | {} ns/B | {} |",
                col(|t| t.0),
                col(|t| t.1),
                ties.join(", "),
            );
        }
    }
}
