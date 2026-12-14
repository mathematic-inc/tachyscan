//! A search for the first byte of a set. A DFA state that loops on most
//! bytes jumps with it to the next byte that leaves the state.

use crate::simd;

/// A set of bytes in two tables of 16 bytes, as in Hyperscan (Wang et al., NSDI 2019).
///
/// Entry `n` of `lo` has bit `h` set when the byte `h << 4 | n` is in the
/// set; `hi` does the same for the byte `0x80 | h << 4 | n`. The low
/// nibble picks the entry and the high nibble picks the bit, so one
/// shuffle for each table looks up 16 bytes at once.
#[derive(Debug)]
pub struct ByteSet {
    /// The bytes below 0x80.
    pub lo: [u8; 16],
    /// The bytes from 0x80.
    pub hi: [u8; 16],
}

impl ByteSet {
    /// Whether `b` is in the set.
    #[inline]
    #[must_use]
    pub const fn contains(&self, b: u8) -> bool {
        let t = if b < 0x80 { &self.lo } else { &self.hi };
        t[(b & 0xF) as usize] >> ((b >> 4) & 7) & 1 != 0
    }
}

/// The first offset `p >= at` whose byte is in `set`, or `hay.len()`.
#[inline]
#[must_use]
pub fn find(hay: &[u8], at: usize, set: &ByteSet) -> usize {
    let mut p = match simd::set_scan(hay, at, set) {
        Ok(i) => return i,
        Err(q) => q,
    };
    while p < hay.len() && !set.contains(hay[p]) {
        p += 1;
    }
    p
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    fn set_of(f: impl Fn(u8) -> bool) -> ByteSet {
        let mut s = ByteSet {
            lo: [0; 16],
            hi: [0; 16],
        };
        for b in 0..=255u8 {
            if f(b) {
                let t = if b < 0x80 { &mut s.lo } else { &mut s.hi };
                t[(b & 0xF) as usize] |= 1 << ((b >> 4) & 7);
            }
        }
        s
    }

    #[test]
    fn finds_the_first_byte_of_the_set_at_each_offset() {
        let sets = [
            set_of(|b| b == b'\n'),
            set_of(|b| !b.is_ascii_alphanumeric() && b != b'_'),
            set_of(|b| b >= 0x80 || b.is_ascii_whitespace()),
            set_of(|b| b % 7 == 3),
            set_of(|_| false),
        ];
        let hay: Vec<u8> = (0..300u32)
            .map(|i| u8::try_from(i * 89 % 256).expect("below 256"))
            .collect();
        for set in &sets {
            for at in 0..=hay.len() {
                let want = (at..hay.len())
                    .find(|&p| set.contains(hay[p]))
                    .unwrap_or(hay.len());
                assert_eq!(find(&hay, at, set), want, "{set:?} from {at}");
            }
        }
    }
}
