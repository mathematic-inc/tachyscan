//! Measures two parameters of the compiler on the machine that runs it.
//!
//! `cargo run --release -p tachyscan_bench --example tune [skip|packed]`
//!
//! - `skip`: the share of exit bytes at which a jump out of a DFA
//!   self-loop stops paying (`share::SKIP_MAX` in the compiler).
//! - `packed`: the rate of candidates at which the packed search pays for
//!   one more offset (`PACKED_CANDIDATE_COST` and `PACKED_LITERAL_COST` in
//!   the compiler's `prefilter.rs`).
//!
//! With no argument, it measures both.

use std::time::Instant;

mod packed;
mod skip;

/// The bytes of each haystack.
const LEN: u32 = 1 << 20;
/// The runs of each timing: the fastest counts.
const REPS: usize = 31;
/// Bytes that no exit set, literal or offset holds.
const FILL: &[u8] = b"abcdefghijklmnopqrstuvwxyz ";

/// Xorshift32: the same haystacks on each machine.
struct Rng(u32);

impl Rng {
    const fn new(seed: u32) -> Self {
        Self(seed | 1)
    }

    const fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    /// Whether an event of probability `q` happens.
    fn chance(&mut self, q: f64) -> bool {
        f64::from(self.next()) < q * f64::from(u32::MAX)
    }

    const fn pick<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.next() as usize % of.len()]
    }
}

/// The fastest of `REPS` runs of `run`, in nanoseconds for each byte of a
/// haystack of `LEN` bytes.
fn fastest(mut run: impl FnMut()) -> f64 {
    let mut best = f64::MAX;
    for _ in 0..REPS {
        let t = Instant::now();
        run();
        best = best.min(t.elapsed().as_secs_f64());
    }
    best * 1e9 / f64::from(LEN)
}

/// The rate where `diff` changes sign, by a bisection over its logarithm
/// between `lo` and `hi`. `diff(q)` gives the time of the first search
/// less that of the second, and the rate that its haystack holds.
fn crossover(lo: f64, hi: f64, mut diff: impl FnMut(f64) -> (f64, f64)) -> String {
    if diff(lo).0 > 0.0 {
        return format!("below {lo}");
    }
    if diff(hi).0 < 0.0 {
        return format!("above {hi}");
    }
    let (mut lo, mut hi) = (lo.ln(), hi.ln());
    let mut rate = 0.0;
    for _ in 0..14 {
        let mid = f64::midpoint(lo, hi);
        let (d, r) = diff(mid.exp());
        rate = r;
        if d > 0.0 {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    format!("{rate:.2e}")
}

fn main() {
    let arg = std::env::args().nth(1);
    if arg.as_deref().is_none_or(|a| a == "skip") {
        skip::run();
    }
    if arg.as_deref().is_none_or(|a| a == "packed") {
        packed::run();
    }
}
