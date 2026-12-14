//! The SIMD kernels of the searches. A block kernel reads 16 haystack
//! bytes, or 32 with AVX2, and answers for all its offsets at once. The
//! safe searches in `packed`, `pair` and `byteset` call them, and finish
//! the offsets that do not fill a block one at a time. The shuffle DFA kernel
//! steps a DFA with one shuffle for each byte.
//!
//! On x86, the loop over blocks is in the function that enables the CPU
//! feature. Such a function does not inline into a caller without the
//! feature, so a loop outside it pays a call for each block.
//!
//! This is the only module with `unsafe`: the loads read 16 or 32 bytes
//! from an array of that size, and the x86 kernels run only after
//! `available` or `wide` found their CPU feature, except the SSE2 kernels:
//! every x86-64 CPU has SSE2. On x86-64, `FinderCell` writes its finder
//! once, before the release store that each read loads.
#![allow(
    unsafe_code,
    reason = "the intrinsics are unsafe; the paragraph above gives why each call is sound"
)]

use crate::byteset::ByteSet;
use crate::packed::Masks;
use crate::pair::Pair;
use crate::shuffle_dfa::ShuffleDfa;

#[cfg(target_arch = "x86_64")]
mod cell;
#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
mod neon;
#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
mod wasm;
#[cfg(target_arch = "x86_64")]
mod x86;

#[cfg(target_arch = "x86_64")]
pub use cell::FinderCell;

/// Whether this machine runs the kernels.
#[inline]
#[cfg_attr(
    not(all(target_arch = "x86_64", feature = "std")),
    expect(
        clippy::missing_const_for_fn,
        reason = "x86_64 detects the CPU feature at run time"
    )
)]
pub(crate) fn available() -> bool {
    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    {
        true
    }
    #[cfg(target_arch = "x86_64")]
    {
        #[cfg(feature = "std")]
        {
            std::is_x86_feature_detected!("ssse3")
        }
        #[cfg(not(feature = "std"))]
        {
            cfg!(target_feature = "ssse3")
        }
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        true
    }
    #[cfg(not(any(
        all(target_arch = "aarch64", target_feature = "neon"),
        target_arch = "x86_64",
        all(target_arch = "wasm32", target_feature = "simd128")
    )))]
    {
        false
    }
}

/// Whether this machine runs the x86 kernels for 32 bytes: AVX2.
#[cfg(target_arch = "x86_64")]
#[inline]
#[cfg_attr(
    not(feature = "std"),
    expect(
        clippy::missing_const_for_fn,
        reason = "with `std`, the CPU feature is detected at run time"
    )
)]
fn wide() -> bool {
    #[cfg(feature = "std")]
    {
        std::is_x86_feature_detected!("avx2")
    }
    #[cfg(not(feature = "std"))]
    {
        cfg!(target_feature = "avx2")
    }
}

/// `packed::find`: from `p`, the first block of offsets with a candidate.
/// `Ok((q, lanes, w))`: lane `j < w` of `lanes` holds the buckets whose
/// literals can start at `q + j`. `Err(q)`: no block from `p` to `q` has a
/// candidate, and the block at `q` would read past `hay`. NEON takes two
/// blocks of 16 offsets with one reduction, as AVX2 takes 32.
#[inline]
pub(crate) fn packed_scan<const M: usize>(
    hay: &[u8],
    mut p: usize,
    masks: &Masks<M>,
) -> Result<(usize, [u8; 32], usize), usize> {
    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    while let Some(blocks) = packed_blocks::<32, M>(hay, p, masks) {
        if let Some(lanes) = neon::packed_block32(&blocks, masks) {
            return Ok((p, lanes, 32));
        }
        p += 32;
    }
    #[cfg(target_arch = "x86_64")]
    {
        if wide() {
            // SAFETY: `wide` found AVX2.
            match unsafe { x86::packed_scan32(hay, p, masks) } {
                Ok((q, lanes)) => return Ok((q, lanes, 32)),
                Err(q) => p = q,
            }
        }
        if available() {
            // SAFETY: `available` found SSSE3.
            let (q, lanes) = unsafe { x86::packed_scan(hay, p, masks) }?;
            let mut out = [0; 32];
            out[..16].copy_from_slice(&lanes);
            return Ok((q, out, 16));
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    while available() && p + masks.last + 16 <= hay.len() {
        let lanes = packed_block(hay, p, masks);
        if lanes != [0; 16] {
            let mut out = [0; 32];
            out[..16].copy_from_slice(&lanes);
            return Ok((p, out, 16));
        }
        p += 16;
    }
    Err(p)
}

/// The blocks of `W` bytes at `q` plus each offset of `masks`, when they
/// are inside `hay`.
#[cfg(any(
    all(target_arch = "aarch64", target_feature = "neon"),
    target_arch = "x86_64"
))]
#[inline]
fn packed_blocks<'h, const W: usize, const M: usize>(
    hay: &'h [u8],
    q: usize,
    masks: &Masks<M>,
) -> Option<[&'h [u8; W]; M]> {
    (q + masks.last + W <= hay.len()).then(|| {
        core::array::from_fn(|i| {
            let s = q + masks.off[i];
            hay[s..s + W].try_into().expect("W bytes")
        })
    })
}

/// The packed search: the bucket bits of the 16 offsets from `p`. `hay` holds
/// `p + masks.last + 16` bytes.
#[inline]
pub(crate) fn packed_block<const M: usize>(hay: &[u8], p: usize, masks: &Masks<M>) -> [u8; 16] {
    let blocks: [&[u8; 16]; M] = core::array::from_fn(|i| {
        let q = p + masks.off[i];
        hay[q..q + 16].try_into().expect("16 bytes")
    });
    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    {
        neon::packed_block(&blocks, masks)
    }
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: the searches call a kernel only after `available`
        // returned true, so the CPU has SSSE3.
        unsafe { x86::packed_block(&blocks, masks) }
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        wasm::packed_block(&blocks, masks)
    }
    #[cfg(not(any(
        all(target_arch = "aarch64", target_feature = "neon"),
        target_arch = "x86_64",
        all(target_arch = "wasm32", target_feature = "simd128")
    )))]
    {
        let _ = (blocks, masks);
        unreachable!("kernels run only where `available` is true")
    }
}

/// `byteset::find` over whole blocks from `p`. `Ok`: the first offset whose
/// byte is in `set`. `Err(q)`: no byte from `p` to `q` is in it, and fewer
/// than 16 bytes follow `q`.
#[inline]
#[cfg_attr(
    not(any(
        all(target_arch = "aarch64", target_feature = "neon"),
        target_arch = "x86_64",
        all(target_arch = "wasm32", target_feature = "simd128")
    )),
    expect(clippy::missing_const_for_fn, reason = "the other targets read `hay`")
)]
pub(crate) fn set_scan(hay: &[u8], p: usize, set: &ByteSet) -> Result<usize, usize> {
    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    {
        neon::set_scan(hay, p, set)
    }
    #[cfg(target_arch = "x86_64")]
    {
        let p = if wide() {
            // SAFETY: `wide` found AVX2.
            match unsafe { x86::set_scan32(hay, p, set) } {
                Ok(i) => return Ok(i),
                Err(q) => q,
            }
        } else {
            p
        };
        if available() {
            // SAFETY: `available` found SSSE3.
            return unsafe { x86::set_scan(hay, p, set) };
        }
        Err(p)
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        wasm::set_scan(hay, p, set)
    }
    #[cfg(not(any(
        all(target_arch = "aarch64", target_feature = "neon"),
        target_arch = "x86_64",
        all(target_arch = "wasm32", target_feature = "simd128")
    )))]
    {
        let _ = (hay, set);
        Err(p)
    }
}

/// The bits of each offset in a lane mask of `pair_scan`: NEON narrows
/// each lane to four bits.
#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
pub(crate) const PAIR_LANE: u32 = 4;
/// The bits of each offset in a lane mask of `pair_scan`.
#[cfg(not(all(target_arch = "aarch64", target_feature = "neon")))]
pub(crate) const PAIR_LANE: u32 = 1;

/// `pair::find`: from `p`, the first block of offsets where both bytes of
/// `pair` fit. `Ok((q, lanes, w))`: bit `j * PAIR_LANE` of `lanes` marks
/// offset `q + j`, for `j < w`. `Err(q)`: no block from `p` to `q` has a
/// candidate, and the block at `q` would read past `hay`.
#[inline]
#[cfg_attr(
    not(any(
        all(target_arch = "aarch64", target_feature = "neon"),
        target_arch = "x86_64",
        all(target_arch = "wasm32", target_feature = "simd128")
    )),
    expect(clippy::missing_const_for_fn, reason = "the other targets read `hay`")
)]
pub(crate) fn pair_scan(hay: &[u8], p: usize, pair: &Pair) -> Result<(usize, u64, usize), usize> {
    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    {
        neon::pair_scan(hay, p, pair)
    }
    #[cfg(target_arch = "x86_64")]
    {
        let p = if wide() {
            // SAFETY: `wide` found AVX2.
            match unsafe { x86::pair_scan32(hay, p, pair) } {
                Ok(hit) => return Ok(hit),
                Err(q) => q,
            }
        } else {
            p
        };
        x86::pair_scan(hay, p, pair)
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        wasm::pair_scan(hay, p, pair)
    }
    #[cfg(not(any(
        all(target_arch = "aarch64", target_feature = "neon"),
        target_arch = "x86_64",
        all(target_arch = "wasm32", target_feature = "simd128")
    )))]
    {
        let _ = (hay, pair);
        Err(p)
    }
}

/// The two blocks of `pair_scan` at `q`, of `W` bytes from each offset
/// of the pair, when they are inside `hay`.
#[cfg(any(
    all(target_arch = "aarch64", target_feature = "neon"),
    target_arch = "x86_64",
    all(target_arch = "wasm32", target_feature = "simd128")
))]
#[inline]
fn pair_blocks<'h, const W: usize>(
    hay: &'h [u8],
    q: usize,
    pair: &Pair,
) -> Option<(&'h [u8; W], &'h [u8; W])> {
    let a = hay.get(q + pair.i1..q + pair.i1 + W)?;
    let b = hay.get(q + pair.i2..q + pair.i2 + W)?;
    Some((a.try_into().ok()?, b.try_into().ok()?))
}

/// `shuffle_dfa::scan`, with one shuffle for each byte.
#[inline]
pub(crate) fn shuffle_dfa<const N: usize>(
    hay: &[u8],
    at: usize,
    t: &ShuffleDfa<N>,
    s: u8,
    max_match: u8,
    earliest: bool,
) -> (usize, u8, Option<usize>) {
    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    {
        neon::shuffle_dfa(hay, at, t, s, max_match, earliest)
    }
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: as in `packed_block`.
        unsafe { x86::shuffle_dfa(hay, at, t, s, max_match, earliest) }
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        wasm::shuffle_dfa(hay, at, t, s, max_match, earliest)
    }
    #[cfg(not(any(
        all(target_arch = "aarch64", target_feature = "neon"),
        target_arch = "x86_64",
        all(target_arch = "wasm32", target_feature = "simd128")
    )))]
    {
        let _ = (hay, at, t, s, max_match, earliest);
        unreachable!("kernels run only where `available` is true")
    }
}

/// `BITS[h]` is the bit of high nibble `h` in a `ByteSet` table entry.
#[cfg(any(
    all(target_arch = "aarch64", target_feature = "neon"),
    target_arch = "x86_64",
    all(target_arch = "wasm32", target_feature = "simd128")
))]
const BITS: [u8; 16] = [1, 2, 4, 8, 16, 32, 64, 128, 1, 2, 4, 8, 16, 32, 64, 128];
