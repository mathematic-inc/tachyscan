//! Structural lowering of fixed-length patterns.
//!
//! A pattern lowers when it is a concatenation, with fixed repetition
//! counts, of bytes, of ASCII classes and of single characters, and it may
//! start with `\A` and end with `\z`. Every match then has the same length
//! `len`, each offset in the match has one byte set, and each group starts
//! and ends at a fixed offset. A search checks the length, then the byte
//! sets; captures need no automaton.
//!
//! Leftmost-first and earliest semantics agree with this: all matches have
//! one length, so the leftmost start gives both the leftmost-first match and
//! the earliest end.

use regex_syntax::hir::{Class, Hir, HirKind, Look};

use crate::options::Options;

/// Longest match that lowers. Longer fixed patterns use the DFA.
pub(crate) const MAX_LEN: usize = 256;

/// A structurally lowered pattern.
#[derive(Clone, Debug)]
pub(crate) struct Structured {
    /// The byte ranges allowed at each offset of a match.
    pub sets: Vec<Vec<(u8, u8)>>,
    /// The match must start at offset 0 of the input.
    pub anchor_start: bool,
    /// The match must end at the end of the input.
    pub anchor_end: bool,
    /// For each slot, its offset from the match start, or `None` when the
    /// group does not participate. Slots 0 and 1 are `0` and `len`.
    pub slots: Vec<Option<usize>>,
}

impl Structured {
    /// Analyzes `hir`. `nslots` is the slot count of the program.
    pub(crate) fn analyze(hir: &Hir, nslots: usize, _opts: &Options) -> Result<Self, String> {
        let mut b = Builder {
            sets: Vec::new(),
            anchor_start: false,
            anchor_end: false,
            slots: vec![None; nslots],
        };
        b.walk(hir)?;
        if b.sets.is_empty() {
            return Err("the pattern matches only the empty string".into());
        }
        if nslots >= 2 {
            b.slots[0] = Some(0);
            b.slots[1] = Some(b.sets.len());
        }
        Ok(Self {
            sets: b.sets,
            anchor_start: b.anchor_start,
            anchor_end: b.anchor_end,
            slots: b.slots,
        })
    }

    /// The offset whose byte set a jump finds at the lowest cost
    /// (`share::cost`), with its bytes, when that set has one to three
    /// bytes and a search for them skips (`share::skips`).
    #[must_use]
    pub(crate) fn rare_offset(&self) -> Option<(usize, Vec<u8>)> {
        self.sets
            .iter()
            .enumerate()
            .filter_map(|(k, set)| {
                let bytes: Vec<u8> = set.iter().flat_map(|&(lo, hi)| lo..=hi).collect();
                if bytes.is_empty() || bytes.len() > 3 {
                    return None;
                }
                let cost = crate::share::cost(bytes.iter().copied());
                (cost <= 1.0).then_some((cost, k, bytes))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map(|(_, k, bytes)| (k, bytes))
    }

    /// Match length in bytes; never 0.
    #[must_use]
    pub(crate) const fn match_len(&self) -> usize {
        self.sets.len()
    }

    /// One-line description.
    pub(crate) fn describe(&self) -> String {
        format!(
            "fixed length {} bytes{}{}, {} byte-range checks",
            self.match_len(),
            if self.anchor_start {
                ", start-anchored"
            } else {
                ""
            },
            if self.anchor_end {
                ", end-anchored"
            } else {
                ""
            },
            self.sets.iter().map(Vec::len).sum::<usize>()
        )
    }
}

struct Builder {
    sets: Vec<Vec<(u8, u8)>>,
    anchor_start: bool,
    anchor_end: bool,
    slots: Vec<Option<usize>>,
}

impl Builder {
    fn push(&mut self, set: Vec<(u8, u8)>) -> Result<(), String> {
        if set.is_empty() {
            return Err("an empty class never matches".into());
        }
        if self.anchor_end {
            return Err("bytes follow `\\z`".into());
        }
        if self.sets.len() == MAX_LEN {
            return Err(format!("longer than {MAX_LEN} bytes"));
        }
        self.sets.push(set);
        Ok(())
    }

    fn walk(&mut self, hir: &Hir) -> Result<(), String> {
        match hir.kind() {
            HirKind::Empty => Ok(()),
            HirKind::Literal(lit) => lit.0.iter().try_for_each(|&b| self.push(vec![(b, b)])),
            HirKind::Class(Class::Bytes(c)) => {
                self.push(c.ranges().iter().map(|r| (r.start(), r.end())).collect())
            }
            HirKind::Class(Class::Unicode(c)) => {
                let ranges = c.ranges();
                if ranges.iter().all(|r| r.end() <= '\x7f') {
                    self.push(
                        ranges
                            .iter()
                            .map(|r| (r.start() as u8, r.end() as u8))
                            .collect(),
                    )
                } else if ranges.len() == 1 && ranges[0].start() == ranges[0].end() {
                    let mut buf = [0u8; 4];
                    let bytes = ranges[0].start().encode_utf8(&mut buf).as_bytes().to_vec();
                    bytes.into_iter().try_for_each(|b| self.push(vec![(b, b)]))
                } else {
                    Err("a class with non-ASCII characters has variable width".into())
                }
            }
            HirKind::Look(Look::Start) if self.sets.is_empty() && !self.anchor_end => {
                self.anchor_start = true;
                Ok(())
            }
            HirKind::Look(Look::End) => {
                self.anchor_end = true;
                Ok(())
            }
            HirKind::Look(l) => Err(format!("assertion {l:?} is not at a fixed place")),
            HirKind::Repetition(r) => {
                if r.max != Some(r.min) {
                    return Err("a repetition has no fixed count".into());
                }
                for _ in 0..r.min {
                    self.walk(&r.sub)?;
                    if self.sets.len() > MAX_LEN {
                        return Err(format!("longer than {MAX_LEN} bytes"));
                    }
                }
                Ok(())
            }
            HirKind::Capture(c) => {
                let g = c.index as usize;
                let start = self.sets.len();
                self.walk(&c.sub)?;
                // A repeated group reports its last iteration, so later
                // writes replace earlier ones.
                if 2 * g + 1 < self.slots.len() {
                    self.slots[2 * g] = Some(start);
                    self.slots[2 * g + 1] = Some(self.sets.len());
                }
                Ok(())
            }
            HirKind::Concat(subs) => subs.iter().try_for_each(|s| self.walk(s)),
            HirKind::Alternation(_) => Err("an alternation has more than one shape".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::{Kind, Options};

    fn st(p: &str) -> Result<Structured, String> {
        let opts = Options::new(Kind::Text);
        let hir = crate::parse::parse(p, &opts).map_err(|e| e.message)?;
        Structured::analyze(&hir, 8, &opts)
    }

    #[test]
    fn lowers_fixed_shapes() {
        let s = st(r"\A(?<a>[A-Z]{2})(?<b>[0-9]{4})\z").unwrap();
        assert_eq!(
            (s.match_len(), s.anchor_start, s.anchor_end),
            (6, true, true)
        );
        assert_eq!(
            &s.slots[..6],
            &[Some(0), Some(6), Some(0), Some(2), Some(2), Some(6)]
        );
        assert_eq!(st("é[a-c]").unwrap().match_len(), 3);
    }

    #[test]
    fn rejects_variable_shapes() {
        assert!(st("a+").is_err());
        assert!(st("ab|cd").is_err());
        assert!(st(r"\w").is_err());
        assert!(st("(?i)k").is_err());
        assert!(st(r"a\b").is_err());
        assert!(st("").is_err());
    }
}
