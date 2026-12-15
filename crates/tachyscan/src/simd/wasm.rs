use core::arch::wasm32::{
    i8x16_lt, i8x16_splat, u8x16_bitmask, u8x16_eq, u8x16_extract_lane, u8x16_shr, u8x16_splat,
    v128, v128_and, v128_bitselect, v128_load, v128_not, v128_or,
};
// Every lookup index is below 16. There the relaxed swizzle gives the same
// lanes, and Wasmtime makes it one `pshufb` on x86-64 in place of two
// instructions.
#[cfg(target_feature = "relaxed-simd")]
use core::arch::wasm32::u8x16_relaxed_swizzle as lookup;
#[cfg(not(target_feature = "relaxed-simd"))]
use core::arch::wasm32::u8x16_swizzle as lookup;

use super::{BITS, pair_blocks};
use crate::byteset::ByteSet;
use crate::packed::Masks;
use crate::pair::Pair;
use crate::shuffle_dfa::ShuffleDfa;

#[inline]
fn load(s: &[u8; 16]) -> v128 {
    // SAFETY: `s` holds 16 bytes, and the load has no alignment
    // requirement.
    unsafe { v128_load(s.as_ptr().cast()) }
}

#[inline]
pub(super) fn packed_block<const M: usize>(blocks: &[&[u8; 16]; M], m: &Masks<M>) -> [u8; 16] {
    let nib = u8x16_splat(0xF);
    let mut r = u8x16_splat(0xFF);
    for i in 0..M {
        let c = load(blocks[i]);
        let lo = lookup(load(&m.lo[i]), v128_and(c, nib));
        let hi = lookup(load(&m.hi[i]), u8x16_shr(c, 4));
        r = v128_and(r, v128_and(lo, hi));
    }
    let mut out = [0u8; 16];
    // SAFETY: `v128` and `[u8; 16]` have the same size, and every bit
    // pattern is a valid `[u8; 16]`.
    out.copy_from_slice(&unsafe { core::mem::transmute::<v128, [u8; 16]>(r) });
    out
}

#[inline]
pub(super) fn pair_scan(
    hay: &[u8],
    mut q: usize,
    pair: &Pair,
) -> Result<(usize, u64, usize), usize> {
    let (v1, m1) = (u8x16_splat(pair.v1), u8x16_splat(pair.m1));
    let (v2, m2) = (u8x16_splat(pair.v2), u8x16_splat(pair.m2));
    while let Some((a, b)) = pair_blocks::<16>(hay, q, pair) {
        let eq = v128_and(
            u8x16_eq(v128_or(load(a), m1), v1),
            u8x16_eq(v128_or(load(b), m2), v2),
        );
        let mask = u8x16_bitmask(eq);
        if mask != 0 {
            return Ok((q, u64::from(mask), 16));
        }
        q += 16;
    }
    Err(q)
}

#[inline]
fn set_first(block: &[u8; 16], set: &ByteSet) -> Option<usize> {
    let c = load(block);
    // `lookup` takes indices below 16, so both tables take the low nibble,
    // and the top bit picks one.
    let low = v128_and(c, u8x16_splat(0xF));
    let top = i8x16_lt(c, i8x16_splat(0));
    let entry = v128_bitselect(lookup(load(&set.hi), low), lookup(load(&set.lo), low), top);
    let bit = lookup(load(&BITS), u8x16_shr(c, 4));
    let mask = u8x16_bitmask(v128_not(u8x16_eq(v128_and(entry, bit), u8x16_splat(0))));
    (mask != 0).then(|| mask.trailing_zeros() as usize)
}

/// `set_scan` in blocks of 16 bytes.
#[inline]
pub(super) fn set_scan(hay: &[u8], mut q: usize, set: &ByteSet) -> Result<usize, usize> {
    while let Some(block) = hay.get(q..).and_then(<[u8]>::first_chunk::<16>) {
        if let Some(i) = set_first(block, set) {
            return Ok(q + i);
        }
        q += 16;
    }
    Err(q)
}

#[inline]
pub(super) fn shuffle_dfa<const N: usize>(
    hay: &[u8],
    mut at: usize,
    t: &ShuffleDfa<N>,
    s: u8,
    max_match: u8,
    earliest: bool,
) -> (usize, u8, Option<usize>) {
    let mut mat = None;
    let mut v = u8x16_splat(s);
    while at < hay.len() {
        v = lookup(
            load(&t.rows[usize::from(t.classes[usize::from(hay[at])])]),
            v,
        );
        let s = u8x16_extract_lane::<0>(v);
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
    (at, u8x16_extract_lane::<0>(v), mat)
}
