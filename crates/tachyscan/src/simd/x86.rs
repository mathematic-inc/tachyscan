use core::arch::x86_64::{
    __m128i, __m256i, _mm256_and_si256, _mm256_broadcastsi128_si256, _mm256_cmpeq_epi8,
    _mm256_loadu_si256, _mm256_movemask_epi8, _mm256_or_si256, _mm256_set1_epi8,
    _mm256_setzero_si256, _mm256_shuffle_epi8, _mm256_srli_epi16, _mm256_storeu_si256,
    _mm256_xor_si256, _mm_and_si128, _mm_cmpeq_epi8, _mm_cvtsi128_si32, _mm_loadu_si128,
    _mm_movemask_epi8, _mm_or_si128, _mm_set1_epi8, _mm_setzero_si128, _mm_shuffle_epi8,
    _mm_srli_epi16, _mm_storeu_si128, _mm_xor_si128,
};

use super::{packed_blocks, pair_blocks, BITS};
use crate::byteset::ByteSet;
use crate::packed::Masks;
use crate::pair::Pair;
use crate::shuffle_dfa::ShuffleDfa;

/// The bits of a `movemask` result.
#[inline]
const fn bits(mask: i32) -> u32 {
    u32::from_ne_bytes(mask.to_ne_bytes())
}

#[inline]
fn load(s: &[u8; 16]) -> __m128i {
    // SAFETY: `s` holds 16 bytes, and the load has no alignment
    // requirement.
    unsafe { _mm_loadu_si128(s.as_ptr().cast()) }
}

/// # Safety
///
/// The CPU must have SSSE3.
#[inline]
#[target_feature(enable = "ssse3")]
pub(super) unsafe fn packed_block<const M: usize>(
    blocks: &[&[u8; 16]; M],
    m: &Masks<M>,
) -> [u8; 16] {
    let nib = _mm_set1_epi8(0xF);
    let mut r = _mm_set1_epi8(-1);
    for i in 0..M {
        let c = load(blocks[i]);
        let lo = _mm_shuffle_epi8(load(&m.lo[i]), _mm_and_si128(c, nib));
        let hi = _mm_shuffle_epi8(load(&m.hi[i]), _mm_and_si128(_mm_srli_epi16(c, 4), nib));
        r = _mm_and_si128(r, _mm_and_si128(lo, hi));
    }
    let mut out = [0u8; 16];
    if _mm_movemask_epi8(_mm_cmpeq_epi8(r, _mm_setzero_si128())) != 0xFFFF {
        _mm_storeu_si128(out.as_mut_ptr().cast(), r);
    }
    out
}

/// `packed_scan` in blocks of 16 offsets. The loop is in the function with
/// the CPU feature, so the block kernel inlines into it.
///
/// # Safety
///
/// The CPU must have SSSE3.
#[target_feature(enable = "ssse3")]
pub(super) unsafe fn packed_scan<const M: usize>(
    hay: &[u8],
    mut q: usize,
    m: &Masks<M>,
) -> Result<(usize, [u8; 16]), usize> {
    while let Some(blocks) = packed_blocks::<16, M>(hay, q, m) {
        let lanes = packed_block(&blocks, m);
        if lanes != [0; 16] {
            return Ok((q, lanes));
        }
        q += 16;
    }
    Err(q)
}

/// The byte `b` in each lane.
#[inline]
fn splat(b: u8) -> __m128i {
    // SAFETY: x86-64 always has SSE2.
    unsafe { _mm_set1_epi8(i8::from_ne_bytes([b])) }
}

#[inline]
pub(super) fn pair_scan(
    hay: &[u8],
    mut q: usize,
    pair: &Pair,
) -> Result<(usize, u64, usize), usize> {
    let (v1, m1, v2, m2) = (
        splat(pair.v1),
        splat(pair.m1),
        splat(pair.v2),
        splat(pair.m2),
    );
    while let Some((a, b)) = pair_blocks::<16>(hay, q, pair) {
        // SAFETY: x86-64 always has SSE2.
        let mask = unsafe {
            let eq = _mm_and_si128(
                _mm_cmpeq_epi8(_mm_or_si128(load(a), m1), v1),
                _mm_cmpeq_epi8(_mm_or_si128(load(b), m2), v2),
            );
            bits(_mm_movemask_epi8(eq))
        };
        if mask != 0 {
            return Ok((q, u64::from(mask), 16));
        }
        q += 16;
    }
    Err(q)
}

/// `pair_scan` for 32 offsets at once.
///
/// # Safety
///
/// The CPU must have AVX2.
#[target_feature(enable = "avx2")]
pub(super) unsafe fn pair_scan32(
    hay: &[u8],
    mut q: usize,
    pair: &Pair,
) -> Result<(usize, u64, usize), usize> {
    let s = |b: u8| _mm256_set1_epi8(i8::from_ne_bytes([b]));
    let (v1, m1, v2, m2) = (s(pair.v1), s(pair.m1), s(pair.v2), s(pair.m2));
    while let Some((a, b)) = pair_blocks::<32>(hay, q, pair) {
        let eq = _mm256_and_si256(
            _mm256_cmpeq_epi8(_mm256_or_si256(load32(a), m1), v1),
            _mm256_cmpeq_epi8(_mm256_or_si256(load32(b), m2), v2),
        );
        let mask = bits(_mm256_movemask_epi8(eq));
        if mask != 0 {
            return Ok((q, u64::from(mask), 32));
        }
        q += 32;
    }
    Err(q)
}

/// # Safety
///
/// The CPU must have SSSE3.
#[inline]
#[target_feature(enable = "ssse3")]
unsafe fn set_first(block: &[u8; 16], set: &ByteSet) -> Option<usize> {
    let c = load(block);
    // `pshufb` gives 0 where the index has its top bit set: the low table
    // answers for bytes below 0x80, and the high table, with the top bit
    // flipped, for the others.
    let entry = _mm_or_si128(
        _mm_shuffle_epi8(load(&set.lo), c),
        _mm_shuffle_epi8(load(&set.hi), _mm_xor_si128(c, _mm_set1_epi8(-128))),
    );
    let high = _mm_and_si128(_mm_srli_epi16(c, 4), _mm_set1_epi8(0xF));
    let bit = _mm_shuffle_epi8(load(&BITS), high);
    let miss = _mm_cmpeq_epi8(_mm_and_si128(entry, bit), _mm_setzero_si128());
    let mask = !bits(_mm_movemask_epi8(miss)) & 0xFFFF;
    (mask != 0).then(|| mask.trailing_zeros() as usize)
}

/// # Safety
///
/// The CPU must have AVX.
#[inline]
#[target_feature(enable = "avx")]
unsafe fn load32(s: &[u8; 32]) -> __m256i {
    // SAFETY: as in `load`, for 32 bytes.
    unsafe { _mm256_loadu_si256(s.as_ptr().cast()) }
}

/// `set_scan` in blocks of 16 bytes, as `packed_scan`.
///
/// # Safety
///
/// The CPU must have SSSE3.
#[target_feature(enable = "ssse3")]
pub(super) unsafe fn set_scan(hay: &[u8], mut q: usize, set: &ByteSet) -> Result<usize, usize> {
    while let Some(block) = hay.get(q..).and_then(<[u8]>::first_chunk::<16>) {
        if let Some(i) = set_first(block, set) {
            return Ok(q + i);
        }
        q += 16;
    }
    Err(q)
}

/// `packed_block` for 32 offsets: `vpshufb` looks up each 128-bit half in
/// the same 16-byte table.
///
/// # Safety
///
/// The CPU must have AVX2.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn packed_block32<const M: usize>(blocks: &[&[u8; 32]; M], m: &Masks<M>) -> [u8; 32] {
    let nib = _mm256_set1_epi8(0xF);
    let mut r = _mm256_set1_epi8(-1);
    for i in 0..M {
        let c = load32(blocks[i]);
        let lo_t = _mm256_broadcastsi128_si256(load(&m.lo[i]));
        let hi_t = _mm256_broadcastsi128_si256(load(&m.hi[i]));
        let lo = _mm256_shuffle_epi8(lo_t, _mm256_and_si256(c, nib));
        let hi = _mm256_shuffle_epi8(hi_t, _mm256_and_si256(_mm256_srli_epi16(c, 4), nib));
        r = _mm256_and_si256(r, _mm256_and_si256(lo, hi));
    }
    let mut out = [0u8; 32];
    if _mm256_movemask_epi8(_mm256_cmpeq_epi8(r, _mm256_setzero_si256())) != -1 {
        _mm256_storeu_si256(out.as_mut_ptr().cast(), r);
    }
    out
}

/// `packed_scan` in blocks of 32 offsets.
///
/// # Safety
///
/// The CPU must have AVX2.
#[target_feature(enable = "avx2")]
pub(super) unsafe fn packed_scan32<const M: usize>(
    hay: &[u8],
    mut q: usize,
    m: &Masks<M>,
) -> Result<(usize, [u8; 32]), usize> {
    while let Some(blocks) = packed_blocks::<32, M>(hay, q, m) {
        let lanes = packed_block32(&blocks, m);
        if lanes != [0; 32] {
            return Ok((q, lanes));
        }
        q += 32;
    }
    Err(q)
}

/// `set_first` for 32 bytes.
///
/// # Safety
///
/// The CPU must have AVX2.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn set_first32(block: &[u8; 32], set: &ByteSet) -> Option<usize> {
    let c = load32(block);
    let entry = _mm256_or_si256(
        _mm256_shuffle_epi8(_mm256_broadcastsi128_si256(load(&set.lo)), c),
        _mm256_shuffle_epi8(
            _mm256_broadcastsi128_si256(load(&set.hi)),
            _mm256_xor_si256(c, _mm256_set1_epi8(-128)),
        ),
    );
    let high = _mm256_and_si256(_mm256_srli_epi16(c, 4), _mm256_set1_epi8(0xF));
    let bit = _mm256_shuffle_epi8(_mm256_broadcastsi128_si256(load(&BITS)), high);
    let miss = _mm256_cmpeq_epi8(_mm256_and_si256(entry, bit), _mm256_setzero_si256());
    let mask = !bits(_mm256_movemask_epi8(miss));
    (mask != 0).then(|| mask.trailing_zeros() as usize)
}

/// `set_scan` in blocks of 32 bytes.
///
/// # Safety
///
/// The CPU must have AVX2.
#[target_feature(enable = "avx2")]
pub(super) unsafe fn set_scan32(hay: &[u8], mut q: usize, set: &ByteSet) -> Result<usize, usize> {
    while let Some(block) = hay.get(q..).and_then(<[u8]>::first_chunk::<32>) {
        if let Some(i) = set_first32(block, set) {
            return Ok(q + i);
        }
        q += 32;
    }
    Err(q)
}

/// # Safety
///
/// The CPU must have SSSE3.
#[target_feature(enable = "ssse3")]
pub(super) unsafe fn shuffle_dfa<const N: usize>(
    hay: &[u8],
    mut at: usize,
    t: &ShuffleDfa<N>,
    s: u8,
    max_match: u8,
    earliest: bool,
) -> (usize, u8, Option<usize>) {
    let mut mat = None;
    let mut v = _mm_set1_epi8(i8::from_ne_bytes([s]));
    while at < hay.len() {
        v = _mm_shuffle_epi8(
            load(&t.rows[usize::from(t.classes[usize::from(hay[at])])]),
            v,
        );
        let s = _mm_cvtsi128_si32(v).to_le_bytes()[0];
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
    (at, _mm_cvtsi128_si32(v).to_le_bytes()[0], mat)
}
