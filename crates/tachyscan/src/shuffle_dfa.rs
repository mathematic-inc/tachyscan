//! The shuffle DFA: the forward scan of a DFA of at most 16 states, one byte
//! shuffle for each byte. The state is a byte in a vector register, and
//! the row of a byte's class maps each state to the next one. So a step
//! waits on one shuffle and on no load, and it has no branch that depends
//! on the data. This follows Hyperscan (Wang et al., NSDI 2019).

use crate::simd;

/// The steps of a DFA of at most 16 states. State 0 is dead.
#[derive(Debug)]
pub struct ShuffleDfa<const N: usize> {
    /// The class of each byte.
    pub classes: [u8; 256],
    /// `rows[c][s]`: the state after state `s` reads a byte of class `c`.
    pub rows: [[u8; 16]; N],
}

/// The forward scan of DFA code from state `s` at `at`, where states
/// `1..=max_match` match.
///
/// It stops at the dead state, at the first match
/// when `earliest`, or at the end of `hay`. It returns where it stopped,
/// the state there, and the end of the last match.
#[inline]
#[must_use]
pub fn scan<const N: usize>(
    hay: &[u8],
    at: usize,
    t: &ShuffleDfa<N>,
    s: u8,
    max_match: u8,
    earliest: bool,
) -> (usize, u8, Option<usize>) {
    if simd::available() {
        return simd::shuffle_dfa(hay, at, t, s, max_match, earliest);
    }
    let (mut at, mut s, mut mat) = (at, s, None);
    while at < hay.len() {
        s = t.rows[usize::from(t.classes[usize::from(hay[at])])][usize::from(s)];
        if s <= max_match {
            if s == 0 {
                return (at, s, mat);
            }
            mat = Some(at);
            if earliest {
                return (at, s, mat);
            }
        }
        at += 1;
    }
    (at, s, mat)
}
