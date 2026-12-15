//! Literal prefilters: a fast search for the offsets where a match can
//! start.
//!
//! Every match of the pattern starts with one of its prefix literals, as
//! `regex-syntax`'s extractor reports them. A search that has no partial
//! match in progress can jump with `memchr` to the next such offset.

use regex_syntax::hir::literal::{ExtractKind, Extractor};
use regex_syntax::hir::{Class, Hir, HirKind};

use crate::plan::Encoding;
use crate::share::{self, KINDS};

/// The packed search has 8 buckets; more literals than this share buckets too much.
pub(crate) const PACKED_MAX_LITERALS: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Prefilter {
    /// One, two or three bytes that start every match.
    Bytes(Vec<u8>),
    /// Four to eight bytes that start every match, found eight haystack
    /// bytes at a time.
    Set(Vec<u8>),
    /// One literal that starts every match. The search looks for its
    /// rarest byte, at offset `rare`, then compares the whole literal.
    Literal { lit: Vec<u8>, rare: usize },
    /// Two to 64 literals of at least two bytes, one of which starts every
    /// match: the packed search looks up the bytes at `offsets` into the literals for
    /// 16 haystack offsets at once, then compares the literals that fit
    /// (`packed_offsets`).
    Packed {
        literals: Vec<Folded>,
        offsets: Vec<usize>,
    },
    /// Literals with case bits that share their first bytes, one of which
    /// starts every match: a SIMD search compares offsets `i1` and `i2` of
    /// the shared bytes, then the literals.
    Pair {
        literals: Vec<Folded>,
        i1: usize,
        i2: usize,
    },
}

/// A literal with case bits: haystack byte `h` fits byte `i` when
/// `h | mask[i] == bytes[i]`. A letter whose two cases differ in one bit,
/// as `s` and `S`, is one byte with that bit in its mask.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Folded {
    pub(crate) bytes: Vec<u8>,
    pub(crate) mask: Vec<u8>,
}

impl Folded {
    pub(crate) fn plain(bytes: &[u8]) -> Self {
        Self {
            bytes: bytes.to_vec(),
            mask: vec![0; bytes.len()],
        }
    }

    pub(crate) const fn len(&self) -> usize {
        self.bytes.len()
    }

    /// Whether a byte of the literal has a case bit.
    pub(crate) fn folds(&self) -> bool {
        self.mask.iter().any(|&m| m != 0)
    }

    /// The bytes that fit offset `i`.
    pub(crate) fn fitting(&self, i: usize) -> impl Iterator<Item = u8> + use<> {
        let (v, m) = (self.bytes[i], self.mask[i]);
        (0..=u8::MAX).filter(move |&h| h | m == v)
    }

    /// The expected share of the bytes that fit offset `i`.
    fn share(&self, i: usize) -> f64 {
        share::expected(share::literal_shares(self.fitting(i)))
    }

    fn extend(&mut self, other: &Self) {
        self.bytes.extend_from_slice(&other.bytes);
        self.mask.extend_from_slice(&other.mask);
    }

    fn truncate(&mut self, n: usize) {
        self.bytes.truncate(n);
        self.mask.truncate(n);
    }

    /// Adds `s` when it differs from the literal in at most one bit of
    /// each byte whose mask is empty, so that two bytes at most fit each
    /// offset: `Ш` and `ш`, not also `И` and `и`.
    fn merge(&mut self, s: &[u8]) -> bool {
        if s.len() != self.len() {
            return false;
        }
        let diff: Vec<u8> = (0..s.len())
            .map(|i| (s[i] | self.mask[i]) ^ self.bytes[i])
            .collect();
        if diff
            .iter()
            .zip(&self.mask)
            .any(|(&d, &m)| d.count_ones() > 1 || (d != 0 && m != 0))
        {
            return false;
        }
        for (i, d) in diff.into_iter().enumerate() {
            self.mask[i] |= d;
            self.bytes[i] |= d;
        }
        true
    }
}

/// The most literals of a set with case bits.
const FOLD_MAX_LITERALS: usize = PACKED_MAX_LITERALS;
/// The most bytes of a literal with case bits in a prefilter.
const FOLD_MAX_LEN: usize = 16;
/// The most bytes of a literal with case bits that is a whole match.
const FOLD_MAX_WHOLE_LEN: usize = 64;
/// The most members of a class that becomes literals with case bits.
const FOLD_MAX_CLASS: usize = 4;
const FOLD_MAX_CLASS_U32: u32 = 4;

/// The prefix literals of `hir` with case bits, in no order:
/// `(?i)sherlock` is one literal here, where `regex-syntax`'s extractor
/// gives one literal for each choice of case.
fn folded_prefixes(hir: &Hir) -> Option<Vec<Folded>> {
    if hir.properties().minimum_len().unwrap_or(0) == 0 {
        return None;
    }
    let mut literals: Vec<Folded> = fold(hir, FOLD_MAX_LEN, &mut true)?
        .into_iter()
        .map(|(f, _)| f)
        .collect();
    if literals.iter().any(|f| f.len() == 0) {
        return None;
    }
    literals.sort_unstable();
    literals.dedup();
    Some(literals)
}

/// The literals with case bits that are the matches of `hir`, in
/// preference order, when each is the whole of its match and fits only
/// the strings that its classes hold.
pub(crate) fn exact_folded(hir: &Hir) -> Option<Vec<Folded>> {
    let props = hir.properties();
    if props.explicit_captures_len() != 0
        || !props.look_set().is_empty()
        || props.minimum_len().unwrap_or(0) == 0
    {
        return None;
    }
    let mut exact = true;
    let literals = fold(hir, FOLD_MAX_WHOLE_LEN, &mut exact)?;
    if !exact || literals.iter().any(|(_, whole)| !whole) {
        return None;
    }
    let mut out: Vec<Folded> = Vec::new();
    for (f, _) in literals {
        if !out.contains(&f) {
            out.push(f);
        }
    }
    Some(out)
}

/// The prefixes of `hir` with case bits, of at most `max_len` bytes, each
/// with whether it is the whole of its match: a concatenation goes on
/// only after a whole one.
/// `exact` becomes false where a literal fits more than its class holds,
/// as the merged UTF-8 of `[шШ]` fits four strings.
fn fold(hir: &Hir, max_len: usize, exact: &mut bool) -> Option<Vec<(Folded, bool)>> {
    match hir.kind() {
        // A look-around matches an empty string where it holds.
        HirKind::Empty | HirKind::Look(_) => Some(vec![(Folded::plain(&[]), true)]),
        HirKind::Literal(l) => Some(vec![(Folded::plain(&l.0), true)]),
        HirKind::Class(c) => {
            let (literals, fits_only_members) = fold_class(c)?;
            *exact &= fits_only_members;
            Some(literals.into_iter().map(|f| (f, true)).collect())
        }
        HirKind::Capture(c) => fold(&c.sub, max_len, exact),
        HirKind::Repetition(r) if r.min > 0 => Some(
            fold(&r.sub, max_len, exact)?
                .into_iter()
                .map(|(f, whole)| (f, whole && r.max == Some(1)))
                .collect(),
        ),
        HirKind::Repetition(_) => None,
        HirKind::Concat(subs) => {
            let mut acc = vec![(Folded::plain(&[]), true)];
            for sub in subs {
                let whole = acc.iter().filter(|a| a.1).count();
                if whole == 0 {
                    break;
                }
                let next = fold(sub, max_len, exact)
                    .filter(|next| acc.len() - whole + whole * next.len() <= FOLD_MAX_LITERALS);
                let Some(next) = next else {
                    for a in &mut acc {
                        a.1 = false;
                    }
                    break;
                };
                let mut out = Vec::new();
                for (a, w) in acc {
                    if !w {
                        out.push((a, false));
                        continue;
                    }
                    for (n, nw) in &next {
                        let mut f = a.clone();
                        f.extend(n);
                        let long = f.len() >= max_len;
                        f.truncate(max_len);
                        out.push((f, *nw && !long));
                    }
                }
                acc = out;
            }
            Some(acc)
        }
        HirKind::Alternation(subs) => {
            let mut out = Vec::new();
            for sub in subs {
                out.extend(fold(sub, max_len, exact)?);
            }
            (out.len() <= FOLD_MAX_LITERALS).then_some(out)
        }
    }
}

/// `literals` with the ones that differ in one bit of each byte merged.
fn merge(literals: &[Vec<u8>]) -> Vec<Folded> {
    let mut out: Vec<Folded> = Vec::new();
    for l in literals {
        if !out.iter_mut().any(|f| f.merge(l)) {
            out.push(Folded::plain(l));
        }
    }
    out
}

/// The literals with case bits of a class of at most `FOLD_MAX_CLASS`
/// members: the members of one length that differ in one bit of each
/// byte merge, as `[sS]` or the UTF-8 of `[шШ]`. With whether they fit
/// only the members: a literal with `k` masked bytes fits `2^k` strings.
fn fold_class(c: &Class) -> Option<(Vec<Folded>, bool)> {
    let members: Vec<Vec<u8>> = match c {
        Class::Bytes(b) => {
            let n: usize = b
                .ranges()
                .iter()
                .map(|r| usize::from(r.end() - r.start()) + 1)
                .sum();
            if n > FOLD_MAX_CLASS {
                return None;
            }
            b.ranges()
                .iter()
                .flat_map(|r| r.start()..=r.end())
                .map(|x| vec![x])
                .collect()
        }
        Class::Unicode(u) => {
            let n: u32 = u
                .ranges()
                .iter()
                .map(|r| u32::from(r.end()) - u32::from(r.start()) + 1)
                .sum();
            if n > FOLD_MAX_CLASS_U32 {
                return None;
            }
            u.ranges()
                .iter()
                .flat_map(|r| r.start()..=r.end())
                .map(|ch| ch.to_string().into_bytes())
                .collect()
        }
    };
    let literals = merge(&members);
    let fits: usize = literals
        .iter()
        .map(|f| 1 << f.mask.iter().filter(|&&m| m != 0).count())
        .sum();
    Some((literals, fits == members.len()))
}

impl Prefilter {
    /// Whether the search skips most bytes of text: the bytes that it
    /// looks for are rare (`share::skips`), or it compares a literal of at
    /// least two bytes at each candidate.
    pub(crate) fn skips(&self) -> bool {
        match self {
            Self::Bytes(bytes) | Self::Set(bytes) => {
                share::skips(bytes.iter().copied(), Encoding::Code)
            }
            Self::Literal { .. } | Self::Packed { .. } | Self::Pair { .. } => true,
        }
    }
}

/// The prefix literals of `hir` in preference order, and whether they are
/// exact: every match is one of them, whole.
fn prefixes(hir: &Hir) -> Option<(Vec<Vec<u8>>, bool)> {
    if hir.properties().minimum_len().unwrap_or(0) == 0 {
        return None;
    }
    let mut seq = Extractor::new().kind(ExtractKind::Prefix).extract(hir);
    seq.optimize_for_prefix_by_preference();
    let literals = seq
        .literals()?
        .iter()
        .map(|l| l.as_bytes().to_vec())
        .collect();
    Some((literals, seq.is_exact()))
}

/// The literals that are the matches of `hir`, in preference order, as
/// `regex-automata` 0.4.19's `meta::strategy::Pre::from_prefixes` requires:
/// an exact prefix set, no capture groups, and no look-around, which the
/// extractor treats as matching every empty string. At the leftmost offset
/// where one of them starts, the first one that matches there is the
/// leftmost-first match.
#[must_use]
pub(crate) fn exact_literals(hir: &Hir) -> Option<Vec<Vec<u8>>> {
    let props = hir.properties();
    if props.explicit_captures_len() != 0 || !props.look_set().is_empty() {
        return None;
    }
    let (literals, exact) = prefixes(hir)?;
    exact.then_some(literals)
}

impl Prefilter {
    /// The literals with case bits when they are fewer than the prefix
    /// literals, else the prefix literals. Of two sets with case bits, the
    /// one with fewer literals, then with longer ones; up to one literal
    /// for each of the 8 buckets of the packed search counts as few.
    #[must_use]
    pub(crate) fn build(hir: &Hir) -> Option<Self> {
        let plain = prefixes(hir).map(|p| p.0);
        let shortest = |f: &Vec<Folded>| f.iter().map(Folded::len).min().unwrap_or(0);
        let folded = [plain.as_deref().map(merge), folded_prefixes(hir)]
            .into_iter()
            .flatten()
            .filter(|f| f.iter().any(Folded::folds))
            .min_by_key(|f| (f.len().max(8), core::cmp::Reverse(shortest(f))));
        match (plain, folded) {
            (Some(p), Some(f)) if f.len() < p.len() => Self::from_folded(f),
            (None, Some(f)) => Self::from_folded(f),
            (p, _) => Self::from_literals(&p?),
        }
    }

    /// A search for the offsets where one of `literals` can start, for
    /// literals with case bits. Where they share their first three bytes,
    /// and at least as many as the packed search would look up, a pair search over the
    /// two rarest of those.
    fn from_folded(literals: Vec<Folded>) -> Option<Self> {
        let min = literals.iter().map(Folded::len).min()?;
        let shared = (0..min)
            .take_while(|&i| {
                literals
                    .iter()
                    .all(|f| f.bytes[i] == literals[0].bytes[i] && f.mask[i] == literals[0].mask[i])
            })
            .count();
        let offsets = packed_offsets(&literals, min);
        if shared >= 2 && shared >= offsets.len().max(3) {
            let l = &literals[0];
            let (i1, i2) = rarest_pair(
                shared,
                |i| l.share(i),
                |i, j| (l.bytes[i], l.mask[i]) == (l.bytes[j], l.mask[j]),
            );
            return Some(Self::Pair { literals, i1, i2 });
        }
        (min >= 2 && literals.len() <= PACKED_MAX_LITERALS)
            .then_some(Self::Packed { literals, offsets })
    }

    /// A search for the offsets where one of `literals` can start.
    pub(crate) fn from_literals(literals: &[Vec<u8>]) -> Option<Self> {
        if literals.is_empty() || literals.iter().any(std::vec::Vec::is_empty) {
            return None;
        }
        if let [lit] = literals {
            let lit = lit.clone();
            if lit.len() == 1 {
                return Some(Self::Bytes(lit));
            }
            let cost = |i: usize| share::jump_cost(share::literal_shares([lit[i]]));
            let rare = (0..lit.len())
                .min_by(|&a, &b| cost(a).total_cmp(&cost(b)).then(a.cmp(&b)))
                .expect("a literal of two bytes or more");
            return Some(Self::Literal { lit, rare });
        }
        let min = literals.iter().map(Vec::len).min().unwrap_or(0);
        if min >= 2 && literals.len() <= PACKED_MAX_LITERALS {
            let literals: Vec<Folded> = literals.iter().map(|l| Folded::plain(l)).collect();
            return Some(Self::Packed {
                offsets: packed_offsets(&literals, min),
                literals,
            });
        }
        let mut first: Vec<u8> = literals.iter().map(|l| l[0]).collect();
        first.sort_unstable();
        first.dedup();
        match first.len() {
            0..=3 => Some(Self::Bytes(first)),
            4..=8 => Some(Self::Set(first)),
            _ => None,
        }
    }

    #[must_use]
    pub(crate) fn describe(&self) -> String {
        match self {
            Self::Bytes(b) => format!(
                "memchr for the first bytes {:?}",
                String::from_utf8_lossy(b)
            ),
            Self::Set(b) => format!(
                "a scan eight bytes at a time for the first bytes {:?}",
                String::from_utf8_lossy(b)
            ),
            Self::Packed { literals, offsets } => format!(
                "a packed search over bytes {offsets:?} of {} literals{}, then a comparison",
                literals.len(),
                if literals.iter().any(Folded::folds) {
                    " with case bits"
                } else {
                    ""
                }
            ),
            Self::Pair { literals, i1, i2 } => format!(
                "a SIMD search for bytes {i1} and {i2} of {} literals with case bits, then a comparison",
                literals.len()
            ),
            Self::Literal { lit, rare } => format!(
                "memchr for byte {:?} of the literal {:?}, then a comparison",
                lit[*rare] as char,
                String::from_utf8_lossy(lit)
            ),
        }
    }
}

/// The most offsets into the literals that the packed search looks up.
const PACKED_MAX_OFFSETS: usize = 4;

/// The cost of a candidate of the packed search, less the cost that each
/// literal adds (`PACKED_LITERAL_COST`), in units of the cost of one more
/// offset for each haystack byte. `bench/examples/tune/packed.rs`
/// measures the two costs: 326 and 14.4 on Graviton4, 1,326 and 42.5 on a
/// Ryzen 9 9955HX. Each constant is the geometric mean of the two
/// machines.
const PACKED_CANDIDATE_COST: f64 = 660.0;

/// The cost that each literal adds to a candidate: a candidate tests the
/// bucket bit of each literal, and compares the literals of its buckets.
const PACKED_LITERAL_COST: f64 = 25.0;

/// The offsets into the literals that the packed search looks up, among
/// those below 16 and below `min`, the length of the shortest literal.
/// Each step adds the offset that leaves the fewest expected candidates
/// for each haystack offset. It takes two offsets, then one more while
/// the candidates that it removes cost more than the offset. So the
/// offsets avoid the UTF-8 lead
/// byte of each Cyrillic letter and the first bytes of common words.
fn packed_offsets(literals: &[Folded], min: usize) -> Vec<usize> {
    let n = min.min(16);
    let m = f64::from(u32::try_from(literals.len()).unwrap_or(u32::MAX));
    let candidate = m.mul_add(PACKED_LITERAL_COST, PACKED_CANDIDATE_COST);
    // For each of the 8 buckets, at each offset: the share of the bytes
    // that fit one of its literals, in each kind of haystack.
    let buckets: Vec<Vec<[f64; KINDS]>> = (0..8)
        .map(|k| {
            (0..n)
                .map(|o| {
                    let mut fit = [false; 256];
                    for l in literals.iter().skip(k).step_by(8) {
                        for b in l.fitting(o) {
                            fit[usize::from(b)] = true;
                        }
                    }
                    share::literal_shares((0..=u8::MAX).filter(|&b| fit[usize::from(b)]))
                })
                .collect()
        })
        .collect();
    let candidates = |offsets: &[usize]| -> f64 {
        let mut per_kind = [0.0; KINDS];
        for fit in &buckets {
            for (kind, r) in per_kind.iter_mut().enumerate() {
                *r += offsets.iter().map(|&o| fit[o][kind]).product::<f64>();
            }
        }
        share::expected(per_kind)
    };
    let mut offsets: Vec<usize> = Vec::new();
    while offsets.len() < n.min(PACKED_MAX_OFFSETS) {
        let with = |i: usize| candidates(&[&offsets[..], &[i]].concat());
        let best = (0..n)
            .filter(|i| !offsets.contains(i))
            .min_by(|&a, &b| with(a).total_cmp(&with(b)).then(a.cmp(&b)))
            .expect("an offset is left");
        if offsets.len() >= 2 && (candidates(&offsets) - with(best)) * candidate <= 1.0 {
            break;
        }
        offsets.push(best);
    }
    offsets.sort_unstable();
    offsets
}

/// The two offsets of `lit` for memchr's packed-pair search, the rarer
/// first (`rarest_pair`); `None` when `lit` is too short or too long for
/// its `u8` offsets.
#[must_use]
pub(crate) fn rare_pair(lit: &[u8]) -> Option<(u8, u8)> {
    if lit.len() < 2 || lit.len() > 256 {
        return None;
    }
    let (i1, i2) = rarest_pair(
        lit.len(),
        |i| share::expected(share::literal_shares([lit[i]])),
        |i, j| lit[i] == lit[j],
    );
    Some((u8::try_from(i1).ok()?, u8::try_from(i2).ok()?))
}

/// The two of `n` offsets that a pair search looks up, as memchr's
/// packed-pair search picks them: the offset with the least share of its
/// bytes (`share_at`), then the least of those that do not fit the same
/// bytes (`same`). A pair with the least product of the shares, as if
/// the bytes were independent, is often a common pair, as `Ex` in
/// `Exception`.
fn rarest_pair(
    n: usize,
    share_at: impl Fn(usize) -> f64,
    same: impl Fn(usize, usize) -> bool,
) -> (usize, usize) {
    let rarer = |a: &usize, b: &usize| share_at(*a).total_cmp(&share_at(*b)).then(a.cmp(b));
    let i1 = (0..n).min_by(rarer).expect("two offsets");
    let i2 = (0..n)
        .filter(|&i| i != i1 && !same(i, i1))
        .min_by(rarer)
        .or_else(|| (0..n).filter(|&i| i != i1).min_by(rarer))
        .expect("two offsets");
    (i1, i2)
}

#[cfg(test)]
mod tests {
    use super::{Folded, Prefilter, merge};

    fn build(pattern: &str) -> Prefilter {
        let hir = regex_syntax::ParserBuilder::new()
            .build()
            .parse(pattern)
            .unwrap();
        Prefilter::build(&hir).unwrap()
    }

    fn folded(bytes: &[u8], mask: &[u8]) -> Folded {
        Folded {
            bytes: bytes.to_vec(),
            mask: mask.to_vec(),
        }
    }

    #[test]
    fn case_variants_become_one_literal_with_case_bits() {
        // One literal: a pair search over its rarest bytes, `k` and `c`.
        let Prefilter::Pair { literals, i1, i2 } = build("(?i-u)sherlock") else {
            panic!("a pair search");
        };
        assert_eq!(literals, [folded(b"sherlock", &[0x20; 8])]);
        assert_eq!((i1, i2), (7, 6));
        // `[sS]` is one byte with a case bit; `ſ` is a literal of its own.
        let Prefilter::Packed { literals, .. } = build("(?i)sam") else {
            panic!("Packed");
        };
        assert_eq!(
            literals,
            [
                folded(b"sam", &[0x20; 3]),
                folded("\u{17F}am".as_bytes(), &[0, 0, 0x20, 0x20]),
            ]
        );
        // Each name is one literal, where the prefix literals hold each
        // choice of case of its first three bytes.
        let Prefilter::Packed { literals, .. } = build("(?i-u)holmes|watson") else {
            panic!("Packed");
        };
        assert_eq!(literals.len(), 2);
    }

    #[test]
    fn packed_search_looks_up_the_rarest_offsets() {
        // Each Cyrillic letter is a lead byte, D0 or D1, then a byte that
        // tells the letters apart; a space is the most frequent byte.
        let Prefilter::Packed { literals, offsets } = build("Шерлок Холмс|Джон Уотсон")
        else {
            panic!("Packed");
        };
        assert_eq!(offsets.len(), 2);
        for l in &literals {
            assert!(
                offsets.iter().all(|&o| (0x80..0xC0).contains(&l.bytes[o])),
                "{offsets:?}"
            );
        }
        // With case bits, the first letters of English names fit common
        // letters: a third offset.
        let names = "(?i-u)Sherlock Holmes|John Watson|Irene Adler|Inspector Lestrade";
        let Prefilter::Packed { offsets, .. } = build(names) else {
            panic!("Packed");
        };
        assert_eq!(offsets.len(), 3);
        // Two-byte literals: every offset.
        let Prefilter::Packed { offsets, .. } = build("ab|cd|ef") else {
            panic!("Packed");
        };
        assert_eq!(offsets, [0, 1]);
    }

    #[test]
    fn a_merge_fits_two_bytes_at_most_at_each_offset() {
        let m = merge(&[b"ab".to_vec(), b"AB".to_vec(), b"aB".to_vec()]);
        assert_eq!(m, [folded(b"ab", &[0x20, 0x20])]);
        // `Ш` (D0 A8) and `ш` (D1 88) merge; `И` (D0 98) would add a
        // second bit to the second byte.
        let m = merge(&["Ш".into(), "ш".into(), "И".into()]);
        assert_eq!(
            m,
            [
                folded(&[0xD1, 0xA8], &[0x01, 0x20]),
                folded(&[0xD0, 0x98], &[0, 0])
            ]
        );
    }
}
