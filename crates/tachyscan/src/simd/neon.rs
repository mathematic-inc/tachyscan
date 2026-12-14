use core::arch::aarch64::{
    uint8x16_t, vandq_u8, vbslq_u8, vceqq_u8, vcltzq_s8, vdupq_n_u8, vget_lane_u64, vgetq_lane_u8,
    vld1q_u8, vmaxvq_u8, vorrq_u8, vqtbl1q_u8, vreinterpret_u64_u8, vreinterpretq_s8_u8,
    vreinterpretq_u16_u8, vshrn_n_u16, vshrq_n_u8, vst1q_u8, vtstq_u8,
};

use super::{pair_blocks, BITS};
use crate::byteset::ByteSet;
use crate::packed::Masks;
use crate::pair::Pair;
use crate::shuffle_dfa::ShuffleDfa;

#[inline]
fn load(s: &[u8; 16]) -> uint8x16_t {
    // SAFETY: `s` holds 16 bytes.
    unsafe { vld1q_u8(s.as_ptr()) }
}

#[inline]
pub(super) fn packed_block<const M: usize>(blocks: &[&[u8; 16]; M], m: &Masks<M>) -> [u8; 16] {
    // SAFETY: NEON is enabled for this target; the store writes a 16-byte
    // array.
    unsafe {
        let nib = vdupq_n_u8(0xF);
        let mut r = vdupq_n_u8(0xFF);
        for i in 0..M {
            let c = load(blocks[i]);
            let lo = vqtbl1q_u8(load(&m.lo[i]), vandq_u8(c, nib));
            let hi = vqtbl1q_u8(load(&m.hi[i]), vshrq_n_u8::<4>(c));
            r = vandq_u8(r, vandq_u8(lo, hi));
        }
        let mut out = [0u8; 16];
        if vmaxvq_u8(r) != 0 {
            vst1q_u8(out.as_mut_ptr(), r);
        }
        out
    }
}

/// `packed_block` for 32 offsets, as two blocks of 16 with one reduction;
/// `None` when no lane has a bucket.
#[inline]
pub(super) fn packed_block32<const M: usize>(
    blocks: &[&[u8; 32]; M],
    m: &Masks<M>,
) -> Option<[u8; 32]> {
    // SAFETY: NEON is enabled for this target; each load reads 16 bytes
    // at offset 0 or 16 of a 32-byte array, and each store writes 16
    // bytes at offset 0 or 16 of a 32-byte array.
    unsafe {
        let nib = vdupq_n_u8(0xF);
        let (mut a, mut b) = (vdupq_n_u8(0xFF), vdupq_n_u8(0xFF));
        for i in 0..M {
            let (lo, hi) = (load(&m.lo[i]), load(&m.hi[i]));
            let ca = vld1q_u8(blocks[i].as_ptr());
            let cb = vld1q_u8(blocks[i].as_ptr().add(16));
            a = vandq_u8(
                a,
                vandq_u8(
                    vqtbl1q_u8(lo, vandq_u8(ca, nib)),
                    vqtbl1q_u8(hi, vshrq_n_u8::<4>(ca)),
                ),
            );
            b = vandq_u8(
                b,
                vandq_u8(
                    vqtbl1q_u8(lo, vandq_u8(cb, nib)),
                    vqtbl1q_u8(hi, vshrq_n_u8::<4>(cb)),
                ),
            );
        }
        if vmaxvq_u8(vorrq_u8(a, b)) == 0 {
            return None;
        }
        let mut out = [0u8; 32];
        vst1q_u8(out.as_mut_ptr(), a);
        vst1q_u8(out.as_mut_ptr().add(16), b);
        Some(out)
    }
}

/// Four bits for each lane that is all ones: the narrowing shift of
/// memchr's NEON search.
#[inline]
fn lane_mask(v: uint8x16_t) -> u64 {
    // SAFETY: NEON is enabled for this target.
    unsafe {
        vget_lane_u64::<0>(vreinterpret_u64_u8(vshrn_n_u16::<4>(vreinterpretq_u16_u8(
            v,
        ))))
    }
}

#[inline]
pub(super) fn pair_scan(
    hay: &[u8],
    mut q: usize,
    pair: &Pair,
) -> Result<(usize, u64, usize), usize> {
    // SAFETY: NEON is enabled for this target; each load reads 16 bytes at
    // offset 0, 16, 32 or 48 of a 64-byte array, or at offset 0 of a
    // 16-byte array.
    unsafe {
        let (v1, m1) = (vdupq_n_u8(pair.v1), vdupq_n_u8(pair.m1));
        let (v2, m2) = (vdupq_n_u8(pair.v2), vdupq_n_u8(pair.m2));
        let fit = |a: uint8x16_t, b: uint8x16_t| {
            vandq_u8(vceqq_u8(vorrq_u8(a, m1), v1), vceqq_u8(vorrq_u8(b, m2), v2))
        };
        // Four blocks of 16 for each reduction: most blocks have no
        // candidate.
        while let Some((a, b)) = pair_blocks::<64>(hay, q, pair) {
            let eq: [uint8x16_t; 4] = core::array::from_fn(|k| {
                fit(
                    vld1q_u8(a.as_ptr().add(16 * k)),
                    vld1q_u8(b.as_ptr().add(16 * k)),
                )
            });
            let any = vorrq_u8(vorrq_u8(eq[0], eq[1]), vorrq_u8(eq[2], eq[3]));
            if vmaxvq_u8(any) != 0 {
                let k = eq
                    .iter()
                    .position(|&e| vmaxvq_u8(e) != 0)
                    .expect("a block with a candidate");
                return Ok((q + 16 * k, lane_mask(eq[k]) & 0x8888_8888_8888_8888, 16));
            }
            q += 64;
        }
        while let Some((a, b)) = pair_blocks::<16>(hay, q, pair) {
            let eq = fit(load(a), load(b));
            if vmaxvq_u8(eq) != 0 {
                return Ok((q, lane_mask(eq) & 0x8888_8888_8888_8888, 16));
            }
            q += 16;
        }
    }
    Err(q)
}

#[inline]
fn set_first(block: &[u8; 16], set: &ByteSet) -> Option<usize> {
    // SAFETY: NEON is enabled for this target.
    unsafe {
        let c = load(block);
        let low = vandq_u8(c, vdupq_n_u8(0xF));
        // `tbl` gives 0 for an index of 16 or more, so both tables take the
        // low nibble, and the top bit picks one.
        let top = vcltzq_s8(vreinterpretq_s8_u8(c));
        let entry = vbslq_u8(
            top,
            vqtbl1q_u8(load(&set.hi), low),
            vqtbl1q_u8(load(&set.lo), low),
        );
        let bit = vqtbl1q_u8(load(&BITS), vshrq_n_u8::<4>(c));
        let mask = lane_mask(vtstq_u8(entry, bit));
        (mask != 0).then(|| mask.trailing_zeros() as usize / 4)
    }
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
    // SAFETY: NEON is enabled for this target.
    unsafe {
        let mut v = vdupq_n_u8(s);
        while at < hay.len() {
            v = vqtbl1q_u8(
                load(&t.rows[usize::from(t.classes[usize::from(hay[at])])]),
                v,
            );
            let s = vgetq_lane_u8::<0>(v);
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
        (at, vgetq_lane_u8::<0>(v), mat)
    }
}
