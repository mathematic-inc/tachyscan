//! A search for literals with case bits. A byte `h` fits the byte `v` of
//! a literal with mask `m` when `h | m == v`: the mask `0x20` lets both
//! cases of an ASCII letter fit. The SIMD kernels compare two offsets of
//! the literal at 16 haystack offsets at once, or 32 with AVX2, as
//! memchr's packed-pair search does, with one OR for each mask. Hyperscan's
//! search for one literal folds case in the same way.

use crate::simd;

/// Two offsets of a literal, with the byte and the mask of each.
#[derive(Debug)]
pub struct Pair {
    /// The first offset.
    pub i1: usize,
    /// The byte at `i1`, with the bits of `m1` set.
    pub v1: u8,
    /// The bits that the haystack byte at `i1` may differ in.
    pub m1: u8,
    /// The second offset.
    pub i2: usize,
    /// The byte at `i2`, with the bits of `m2` set.
    pub v2: u8,
    /// The bits that the haystack byte at `i2` may differ in.
    pub m2: u8,
}

/// Whether the literal `v` with mask `m` fits the haystack at `p`.
#[inline]
#[must_use]
pub fn fits(hay: &[u8], p: usize, v: &[u8], m: &[u8]) -> bool {
    hay.get(p..p + v.len())
        .is_some_and(|h| h.iter().zip(v).zip(m).all(|((&h, &v), &m)| h | m == v))
}

/// The first offset `p >= at` where `confirm(p)` is true, among the
/// offsets where both bytes of `pair` fit. `len` is the length of the
/// literal: no candidate ends after the haystack.
#[inline]
pub fn find(
    hay: &[u8],
    at: usize,
    pair: &Pair,
    len: usize,
    mut confirm: impl FnMut(usize) -> bool,
) -> Option<usize> {
    let end = (hay.len() + 1).checked_sub(len)?;
    let mut p = at;
    loop {
        match simd::pair_scan(hay, p, pair) {
            Ok((block, mut lanes, width)) => {
                while lanes != 0 {
                    let c = block + (lanes.trailing_zeros() / simd::PAIR_LANE) as usize;
                    if c >= end {
                        return None;
                    }
                    if confirm(c) {
                        return Some(c);
                    }
                    lanes &= lanes - 1;
                }
                p = block + width;
            }
            Err(stop) => {
                p = stop;
                break;
            }
        }
    }
    // The last offsets, one at a time.
    while p < end {
        if hay[p + pair.i1] | pair.m1 == pair.v1
            && hay[p + pair.i2] | pair.m2 == pair.v2
            && confirm(p)
        {
            return Some(p);
        }
        p += 1;
    }
    None
}
