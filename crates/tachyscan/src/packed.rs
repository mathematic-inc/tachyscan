//! The packed multi-literal search: a SIMD search for the start of one of
//! up to 64 literals.
//!
//! Each literal is in one of 8 buckets. For each of `M` offsets into the
//! literals, two 16-byte tables map the low and the high nibble of a byte
//! to the buckets whose literals can have that byte there. One shuffle for
//! each nibble looks up 16 haystack bytes at once, or 32 with AVX2; the
//! AND over the `M` offsets leaves, at each lane, the buckets of the
//! literals that can start there. The compiler selects the offsets with
//! the rarest bytes, and the generated code builds the tables at compile
//! time and confirms each candidate. This follows Hyperscan (Wang et al.,
//! NSDI 2019) and the `packed` module of `aho-corasick`.

use crate::simd;

/// The nibble tables for `M` offsets into the literals.
#[derive(Debug)]
pub struct Masks<const M: usize> {
    /// `lo[i][n]`: the buckets whose literals have low nibble `n` at
    /// offset `off[i]`.
    pub lo: [[u8; 16]; M],
    /// `hi[i][n]`: the same for the high nibble.
    pub hi: [[u8; 16]; M],
    /// The offsets, each less than 16 and less than the length of every
    /// literal.
    pub off: [usize; M],
    /// The largest of `off`: a lane reads this many bytes after its own.
    pub last: usize,
}

/// The first offset `p >= at` where `confirm(p, buckets)` is true, among
/// the offsets whose bytes fit the tables. Every literal is longer than
/// the largest offset.
#[inline]
pub fn find<const M: usize>(
    hay: &[u8],
    at: usize,
    masks: &Masks<M>,
    mut confirm: impl FnMut(usize, u8) -> bool,
) -> Option<usize> {
    let last = masks.last;
    let mut p = at;
    loop {
        match simd::packed_scan(hay, p, masks) {
            Ok((q, lanes, w)) => {
                if let Some(j) = first(&lanes, w, |j, b| confirm(q + j, b)) {
                    return Some(q + j);
                }
                p = q + w;
            }
            Err(q) => {
                p = q;
                break;
            }
        }
    }
    // The last offsets: the block that ends at the end of the haystack,
    // without the lanes before `p`.
    if simd::available() && p + last < hay.len() && hay.len() >= last + 16 {
        let q = hay.len() - last - 16;
        let lanes = u128::from_le_bytes(simd::packed_block(hay, q, masks)) & (!0 << ((p - q) * 8));
        if lanes == 0 {
            return None;
        }
        return first(&lanes.to_le_bytes(), 16, |j, b| confirm(q + j, b)).map(|j| q + j);
    }
    // A haystack shorter than a block: one block over a copy padded with
    // zeros. A lane that reads padding is dropped: no literal fits there.
    // A short line costs one block, not a lookup of each byte at each
    // offset.
    if simd::available() && p + last < hay.len() {
        let n = hay.len() - p;
        let mut pad = [0u8; 16 + 16];
        pad[..n].copy_from_slice(&hay[p..]);
        let lanes = simd::packed_block(&pad, 0, masks);
        return first(&lanes, n - last, |j, b| confirm(p + j, b)).map(|j| p + j);
    }
    // Without SIMD, the last offsets one at a time.
    while p + last < hay.len() {
        let mut b = 0xFF;
        for (i, &o) in masks.off.iter().enumerate() {
            let x = hay[p + o];
            b &= masks.lo[i][usize::from(x & 0xF)] & masks.hi[i][usize::from(x >> 4)];
        }
        if b != 0 && confirm(p, b) {
            return Some(p);
        }
        p += 1;
    }
    None
}

/// The first lane `j < n` of `lanes` with buckets `b` where
/// `confirm(j, b)` is true. Eight lanes at a time: most lanes have no
/// bucket.
#[inline]
fn first<const N: usize>(
    lanes: &[u8; N],
    n: usize,
    mut confirm: impl FnMut(usize, u8) -> bool,
) -> Option<usize> {
    for (k, word) in lanes
        .as_chunks::<8>()
        .0
        .iter()
        .enumerate()
        .take(n.div_ceil(8))
    {
        let mut set = u64::from_le_bytes(*word);
        let rest = n - k * 8;
        if rest < 8 {
            set &= (1 << (rest * 8)) - 1;
        }
        while set != 0 {
            let i = (set.trailing_zeros() / 8) as usize;
            let j = k * 8 + i;
            if confirm(j, lanes[j]) {
                return Some(j);
            }
            set &= !(0xFF << (i * 8));
        }
    }
    None
}
