//! DFAs over code points for text patterns with Unicode classes.
//!
//! Over UTF-8 bytes, a Unicode class such as `\w` becomes a tree of byte
//! ranges, and its DFA has hundreds of states. Here the alphabet is the
//! coarsest partition of the code points that refines every class of the
//! pattern (its minterms), so a class is a set of symbols and `\w+` has two
//! states. A search decodes one code point for each step and looks up its
//! symbol.
//!
//! Every assertion depends only on the code points before and after an
//! offset, so the alphabet also separates the code points that the
//! assertions tell apart (word characters, `\n`, `\r`, the line
//! terminator). A Unicode word boundary is then decided like an ASCII one,
//! and the DFA has no quit state.
//!
//! The NFA mirrors the structure that `regex-automata`'s Thompson compiler
//! gives to each HIR node, so that its priority order is the same. The
//! determinizer computes the ordered closure when the next symbol
//! is known, as `tdfa` does for bytes.

use std::collections::{HashMap, VecDeque};

use regex_syntax::hir::{Class, Hir, HirKind, Look};

use crate::dfa::{Dfa, DfaSkip, Direction};
use crate::num::narrow;

/// Most symbols: a symbol is one byte in the generated code.
pub(crate) const MAX_SYMBOLS: usize = 256;

/// Most NFA states before the code-point DFA is not tried.
const MAX_NFA_STATES: usize = 1 << 16;

/// The value above the code points that stands for a byte that does not
/// start valid UTF-8 (`Alphabet::invalid`).
pub(crate) const INVALID: u32 = 0x11_0000;

/// The partition of the code points into symbols.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Alphabet {
    /// The symbol of each ASCII code point.
    pub ascii: [u8; 128],
    /// Ranges `(lo, hi, symbol)` that cover `0x80..=0x10FFFF` in order,
    /// and `INVALID` too when `invalid` is set; adjacent ranges have
    /// different symbols.
    pub ranges: Vec<(u32, u32, u8)>,
    /// One code point of each symbol.
    pub reps: Vec<u32>,
    /// For a haystack of bytes, the symbol of a byte that does not start
    /// valid UTF-8. No class holds it.
    pub invalid: Option<u8>,
}

impl Alphabet {
    /// Number of symbols.
    #[must_use]
    pub(crate) const fn len(&self) -> usize {
        self.reps.len()
    }

    /// Whether every code point from 0x80 is one symbol, in a haystack of
    /// valid UTF-8. A step then reads only the first byte of a code point,
    /// as a byte step does, and steps over the whole code point.
    #[must_use]
    pub(crate) const fn non_ascii_is_one_symbol(&self) -> bool {
        self.invalid.is_none() && self.ranges.len() == 1
    }

    /// The symbols, in order.
    pub(crate) fn symbols(&self) -> impl Iterator<Item = u8> + Clone + use<> {
        (0..=u8::MAX).take(self.len())
    }

    /// The symbol of code point `c`.
    #[must_use]
    pub(crate) fn sym(&self, c: u32) -> u8 {
        if c < 0x80 {
            return self.ascii[c as usize];
        }
        let i = self.ranges.partition_point(|r| r.0 <= c) - 1;
        self.ranges[i].2
    }

    /// The bytes that start a code point of `sym` in UTF-8, and every
    /// byte from 0x80 when `sym` is the symbol of invalid UTF-8: any of
    /// them can start an invalid sequence.
    pub(crate) fn first_bytes(&self, sym: u8) -> impl Iterator<Item = u8> + '_ {
        let ascii = (0..0x80u8).filter(move |&b| self.ascii[usize::from(b)] == sym);
        let lead = |c: u32| -> u8 {
            narrow(match c {
                0..=0x7FF => 0xC0 | c >> 6,
                0x800..=0xFFFF => 0xE0 | c >> 12,
                _ => 0xF0 | c >> 18,
            })
        };
        let rest = self
            .ranges
            .iter()
            .filter(move |r| r.2 == sym)
            .flat_map(move |&(lo, hi, _)| {
                if lo == INVALID {
                    0x80..=0xFF
                } else {
                    lead(lo)..=lead(hi)
                }
            });
        ascii.chain(rest)
    }

    /// True when `set` is a union of symbols: each symbol lies wholly
    /// inside it or wholly outside it.
    fn holds_as_union(&self, set: &[(u32, u32)]) -> bool {
        let mut inside: Vec<Option<bool>> = vec![None; self.len()];
        let mut agree = |sym: u8, lo: u32, hi: u32| -> bool {
            let covered: u32 = set
                .iter()
                .map(|&(a, b)| b.min(hi).saturating_add(1).saturating_sub(a.max(lo)))
                .sum();
            let whole = covered == hi - lo + 1;
            if covered != 0 && !whole {
                return false;
            }
            *inside[sym as usize].get_or_insert(whole) == whole
        };
        (0..128u32).all(|c| agree(self.ascii[c as usize], c, c))
            && self.ranges.iter().all(|&(lo, hi, sym)| agree(sym, lo, hi))
    }

    /// The alphabet of one set of code points, sorted: its members and the
    /// rest. `invalid` is as in `refine`.
    pub(crate) fn of_set(set: &[(u32, u32)], invalid: bool) -> Result<Self, String> {
        Self::refine(&[set.to_vec()], invalid)
    }

    /// Builds the coarsest partition that refines every set in `sets`, and
    /// gives `INVALID` a symbol when `invalid` is set.
    fn refine(sets: &[Vec<(u32, u32)>], invalid: bool) -> Result<Self, String> {
        let mut cuts = vec![0u32, 0x80, INVALID];
        if invalid {
            cuts.push(INVALID + 1);
        }
        for s in sets {
            for &(lo, hi) in s {
                cuts.push(lo);
                cuts.push(hi + 1);
            }
        }
        cuts.sort_unstable();
        cuts.dedup();
        // Each elementary interval gets the list of sets that hold it.
        let contains = |s: &Vec<(u32, u32)>, c: u32| {
            let i = s.partition_point(|r| r.0 <= c);
            i > 0 && s[i - 1].1 >= c
        };
        let mut sig_id: HashMap<Vec<usize>, u8> = HashMap::new();
        let mut reps = Vec::new();
        let mut ascii = [0u8; 128];
        let mut ranges: Vec<(u32, u32, u8)> = Vec::new();
        for w in cuts.windows(2) {
            let (lo, hi) = (w[0], w[1] - 1);
            // An invalid byte is a symbol of its own: a DFA that quits at
            // it must not quit at a code point that no set holds.
            let sig: Vec<usize> = if lo == INVALID {
                vec![usize::MAX]
            } else {
                (0..sets.len())
                    .filter(|&k| contains(&sets[k], lo))
                    .collect()
            };
            let next = sig_id.len();
            let sym = if let Some(&s) = sig_id.get(&sig) {
                s
            } else {
                if next >= MAX_SYMBOLS {
                    return Err(format!("more than {MAX_SYMBOLS} code-point classes"));
                }
                let sym = narrow(next);
                sig_id.insert(sig, sym);
                reps.push(lo);
                sym
            };
            if hi < 0x80 {
                for c in lo..=hi {
                    ascii[c as usize] = sym;
                }
            } else {
                match ranges.last_mut() {
                    Some(r) if r.2 == sym && r.1 + 1 == lo => r.1 = hi,
                    _ => ranges.push((lo, hi, sym)),
                }
            }
        }
        let mut a = Self {
            ascii,
            ranges,
            reps,
            invalid: None,
        };
        a.invalid = invalid.then(|| a.sym(INVALID));
        Ok(a)
    }
}

/// True when a text pattern has a class with a code point above ASCII or a
/// Unicode word assertion: its byte DFAs are large or quit.
pub(crate) fn wanted(hir: &Hir) -> bool {
    match hir.kind() {
        HirKind::Class(Class::Unicode(c)) => c.ranges().iter().any(|r| r.end() as u32 >= 0x80),
        HirKind::Look(l) => is_unicode_word(*l),
        HirKind::Repetition(r) => wanted(&r.sub),
        HirKind::Capture(c) => wanted(&c.sub),
        HirKind::Concat(hs) | HirKind::Alternation(hs) => hs.iter().any(wanted),
        HirKind::Empty | HirKind::Literal(_) | HirKind::Class(Class::Bytes(_)) => false,
    }
}

/// True when a byte pattern steps over code points as a text pattern does:
/// each match is valid UTF-8 and not empty. Then a byte that does not
/// start valid UTF-8 is in no match. With a Unicode word assertion, the
/// DFAs quit at such a byte (`build`).
pub(crate) fn fits_bytes(hir: &Hir) -> bool {
    let p = hir.properties();
    p.is_utf8() && p.minimum_len().is_some_and(|n| n > 0)
}

const fn is_unicode_word(l: Look) -> bool {
    matches!(
        l,
        Look::WordUnicode
            | Look::WordUnicodeNegate
            | Look::WordStartUnicode
            | Look::WordEndUnicode
            | Look::WordStartHalfUnicode
            | Look::WordEndHalfUnicode
    )
}

/// What the assertions read from one code point.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Props(u8);

impl Props {
    const WORD_ASCII: u8 = 1;
    const WORD_UNICODE: u8 = 2;
    const LF: u8 = 4;
    const CR: u8 = 8;
    const LINETERM: u8 = 16;

    fn of(c: u32, lineterm: u8) -> Self {
        let ch = char::from_u32(c);
        let mut p = 0;
        if u8::try_from(c).is_ok_and(|b| b.is_ascii_alphanumeric() || b == b'_') {
            p |= Self::WORD_ASCII;
        }
        if ch.is_some_and(regex_syntax::is_word_character) {
            p |= Self::WORD_UNICODE;
        }
        if c == u32::from(b'\n') {
            p |= Self::LF;
        }
        if c == u32::from(b'\r') {
            p |= Self::CR;
        }
        if c == u32::from(lineterm) {
            p |= Self::LINETERM;
        }
        Self(p)
    }

    const fn has(self, bit: u8) -> bool {
        self.0 & bit != 0
    }
}

/// Decides `look` from the code points before and after the offset; `None`
/// is an end of the haystack.
fn look_holds(look: Look, before: Option<Props>, after: Option<Props>) -> bool {
    let is = |p: Option<Props>, bit| p.is_some_and(|p| p.has(bit));
    let (ascii_word_before, ascii_word_after) =
        (is(before, Props::WORD_ASCII), is(after, Props::WORD_ASCII));
    let (word_before, word_after) = (
        is(before, Props::WORD_UNICODE),
        is(after, Props::WORD_UNICODE),
    );
    match look {
        Look::Start => before.is_none(),
        Look::End => after.is_none(),
        Look::StartLF => before.is_none() || is(before, Props::LINETERM),
        Look::EndLF => after.is_none() || is(after, Props::LINETERM),
        Look::StartCRLF => {
            before.is_none()
                || is(before, Props::LF)
                || (is(before, Props::CR) && !is(after, Props::LF))
        }
        Look::EndCRLF => {
            after.is_none()
                || is(after, Props::CR)
                || (is(after, Props::LF) && !is(before, Props::CR))
        }
        Look::WordAscii => ascii_word_before != ascii_word_after,
        Look::WordAsciiNegate => ascii_word_before == ascii_word_after,
        Look::WordUnicode => word_before != word_after,
        Look::WordUnicodeNegate => word_before == word_after,
        Look::WordStartAscii => !ascii_word_before && ascii_word_after,
        Look::WordEndAscii => ascii_word_before && !ascii_word_after,
        Look::WordStartUnicode => !word_before && word_after,
        Look::WordEndUnicode => word_before && !word_after,
        Look::WordStartHalfAscii => !ascii_word_before,
        Look::WordEndHalfAscii => !ascii_word_after,
        Look::WordStartHalfUnicode => !word_before,
        Look::WordEndHalfUnicode => !word_after,
    }
}

/// `look_holds` for an assertion of the semantic IR, with the props bits of
/// the symbols around the offset.
pub(crate) fn ir_look_holds(
    look: regex_automata::util::look::Look,
    before: Option<u8>,
    after: Option<u8>,
) -> bool {
    use regex_automata::util::look::Look as L;
    let look = match look {
        L::Start => Look::Start,
        L::End => Look::End,
        L::StartLF => Look::StartLF,
        L::EndLF => Look::EndLF,
        L::StartCRLF => Look::StartCRLF,
        L::EndCRLF => Look::EndCRLF,
        L::WordAscii => Look::WordAscii,
        L::WordAsciiNegate => Look::WordAsciiNegate,
        L::WordUnicode => Look::WordUnicode,
        L::WordUnicodeNegate => Look::WordUnicodeNegate,
        L::WordStartAscii => Look::WordStartAscii,
        L::WordEndAscii => Look::WordEndAscii,
        L::WordStartUnicode => Look::WordStartUnicode,
        L::WordEndUnicode => Look::WordEndUnicode,
        L::WordStartHalfAscii => Look::WordStartHalfAscii,
        L::WordEndHalfAscii => Look::WordEndHalfAscii,
        L::WordStartHalfUnicode => Look::WordStartHalfUnicode,
        L::WordEndHalfUnicode => Look::WordEndHalfUnicode,
    };
    look_holds(look, before.map(Props), after.map(Props))
}

const fn ir_look(look: Look) -> regex_automata::util::look::Look {
    use regex_automata::util::look::Look as L;
    match look {
        Look::Start => L::Start,
        Look::End => L::End,
        Look::StartLF => L::StartLF,
        Look::EndLF => L::EndLF,
        Look::StartCRLF => L::StartCRLF,
        Look::EndCRLF => L::EndCRLF,
        Look::WordAscii => L::WordAscii,
        Look::WordAsciiNegate => L::WordAsciiNegate,
        Look::WordUnicode => L::WordUnicode,
        Look::WordUnicodeNegate => L::WordUnicodeNegate,
        Look::WordStartAscii => L::WordStartAscii,
        Look::WordEndAscii => L::WordEndAscii,
        Look::WordStartUnicode => L::WordStartUnicode,
        Look::WordEndUnicode => L::WordEndUnicode,
        Look::WordStartHalfAscii => L::WordStartHalfAscii,
        Look::WordEndHalfAscii => L::WordEndHalfAscii,
        Look::WordStartHalfUnicode => L::WordStartHalfUnicode,
        Look::WordEndHalfUnicode => L::WordEndHalfUnicode,
    }
}

/// A set of symbols.
type Syms = [u64; 4];

const fn syms_has(s: &Syms, c: u8) -> bool {
    s[c as usize / 64] >> (c % 64) & 1 == 1
}

/// One NFA state over symbols. Targets index into [`CpNfa::states`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CState {
    Sym {
        set: Syms,
        next: u32,
    },
    /// A byte matcher's byte class.
    Bytes {
        ranges: Vec<(u8, u8)>,
        next: u32,
    },
    Look {
        look: Look,
        next: u32,
    },
    /// A byte matcher's test of whether the offset is inside a valid UTF-8
    /// sequence.
    Seq {
        inside: bool,
        next: u32,
    },
    /// Alternatives, highest priority first.
    Union(Vec<u32>),
    Capture {
        slot: u32,
        next: u32,
    },
    Fail,
    /// A match of the pattern with this index.
    Match(u16),
}

/// A prioritized Thompson NFA over the symbols of an alphabet.
#[derive(Clone, Debug)]
pub(crate) struct CpNfa {
    pub states: Vec<CState>,
    pub start: u32,
    pub alphabet: Alphabet,
    pub lineterm: u8,
    pub has_looks: bool,
    /// A byte matcher: `Sym` reads the code point that a valid UTF-8
    /// sequence starts, and `Bytes` reads one byte.
    pub bytes: bool,
}

/// The code-point sets that a pattern reads: its classes, its literal
/// characters, and the sets that its assertions tell apart.
fn collect_sets(hir: &Hir, out: &mut Vec<Vec<(u32, u32)>>, looks: &mut bool) -> Result<(), String> {
    match hir.kind() {
        HirKind::Empty => {}
        HirKind::Literal(l) => {
            let s = std::str::from_utf8(&l.0).map_err(|_| "a literal is not UTF-8".to_string())?;
            for ch in s.chars() {
                out.push(vec![(ch as u32, ch as u32)]);
            }
        }
        HirKind::Class(c) => out.push(class_ranges(c)?),
        HirKind::Look(_) => *looks = true,
        HirKind::Repetition(r) => collect_sets(&r.sub, out, looks)?,
        HirKind::Capture(c) => collect_sets(&c.sub, out, looks)?,
        HirKind::Concat(hs) | HirKind::Alternation(hs) => {
            for h in hs {
                collect_sets(h, out, looks)?;
            }
        }
    }
    Ok(())
}

/// The classes of a byte matcher that hold a code point above ASCII, and
/// the bytes from 0xC0 that its literals and byte classes read.
fn unicode_sets(hir: &Hir, out: &mut Vec<Vec<(u32, u32)>>, leads: &mut [bool; 256]) {
    match hir.kind() {
        HirKind::Class(Class::Unicode(u)) if u.ranges().iter().any(|r| r.end() >= '\u{80}') => out
            .push(
                u.ranges()
                    .iter()
                    .map(|r| (r.start() as u32, r.end() as u32))
                    .collect(),
            ),
        HirKind::Class(Class::Bytes(b)) => {
            for r in b.ranges() {
                (r.start().max(0xC0)..=r.end()).for_each(|b| leads[b as usize] = true);
            }
        }
        HirKind::Literal(l) => l.0.iter().for_each(|&b| leads[b as usize] |= b >= 0xC0),
        HirKind::Repetition(r) => unicode_sets(&r.sub, out, leads),
        HirKind::Capture(c) => unicode_sets(&c.sub, out, leads),
        HirKind::Concat(hs) | HirKind::Alternation(hs) => {
            for h in hs {
                unicode_sets(h, out, leads);
            }
        }
        _ => {}
    }
}

/// The code points whose UTF-8 encoding starts with byte `b`.
#[must_use]
pub(crate) fn lead_range(b: u8) -> Option<(u32, u32)> {
    let lo = match b {
        0xC2..=0xDF => (u32::from(b) & 0x1F) << 6,
        0xE0..=0xEF => (u32::from(b) & 0x0F) << 12,
        0xF0..=0xF4 => (u32::from(b) & 0x07) << 18,
        _ => return None,
    };
    let hi = match b {
        0xC2..=0xDF => lo + 0x3F,
        0xE0..=0xEF => lo + 0xFFF,
        _ => (lo + 0x3_FFFF).min(0x10_FFFF),
    };
    let lo = match b {
        0xE0 => 0x800,
        0xF0 => 0x1_0000,
        _ => lo,
    };
    Some((lo, hi))
}

fn class_ranges(c: &Class) -> Result<Vec<(u32, u32)>, String> {
    match c {
        Class::Unicode(u) => Ok(u
            .ranges()
            .iter()
            .map(|r| (r.start() as u32, r.end() as u32))
            .collect()),
        Class::Bytes(b) => {
            if b.ranges().iter().any(|r| r.end() >= 0x80) {
                return Err("a byte class matches a byte above ASCII".into());
            }
            Ok(b.ranges()
                .iter()
                .map(|r| (u32::from(r.start()), u32::from(r.end())))
                .collect())
        }
    }
}

impl CpNfa {
    /// Builds the NFA of a text pattern; `reverse` builds the NFA of the
    /// reversed language, without capture states. `invalid`: the haystack
    /// is bytes, and its alphabet has `Alphabet::invalid`.
    pub(crate) fn build(
        hir: &Hir,
        lineterm: u8,
        reverse: bool,
        invalid: bool,
    ) -> Result<Self, String> {
        Self::build_many(&[hir], lineterm, reverse, invalid, None)
    }

    /// As `build`, over `alphabet` when one is given: it must refine every
    /// class of `hir`, as the alphabet of a pattern refines the classes of
    /// each of its parts. Searches over one alphabet share their decoders.
    pub(crate) fn build_over(
        hir: &Hir,
        lineterm: u8,
        reverse: bool,
        alphabet: Option<&Alphabet>,
    ) -> Result<Self, String> {
        Self::build_many(&[hir], lineterm, reverse, false, alphabet)
    }

    /// As `build_over`, for several patterns: the match state of pattern
    /// `i` is `Match(i)`, and the start is the union of the patterns.
    /// `invalid` is as in `build`, for a new alphabet.
    pub(crate) fn build_many(
        hirs: &[&Hir],
        lineterm: u8,
        reverse: bool,
        invalid: bool,
        alphabet: Option<&Alphabet>,
    ) -> Result<Self, String> {
        if lineterm >= 0x80 {
            return Err("the line terminator is not ASCII".into());
        }
        let mut sets = Vec::new();
        let mut has_looks = false;
        for hir in hirs {
            collect_sets(hir, &mut sets, &mut has_looks)?;
        }
        if has_looks {
            let word: Vec<(u32, u32)> = vec![
                (u32::from(b'0'), u32::from(b'9')),
                (u32::from(b'A'), u32::from(b'Z')),
                (u32::from(b'_'), u32::from(b'_')),
                (u32::from(b'a'), u32::from(b'z')),
            ];
            sets.push(word);
            sets.push(perl_word());
            sets.push(vec![(u32::from(b'\n'), u32::from(b'\n'))]);
            sets.push(vec![(u32::from(b'\r'), u32::from(b'\r'))]);
            sets.push(vec![(u32::from(lineterm), u32::from(lineterm))]);
        }
        for s in &mut sets {
            s.sort_unstable();
        }
        let alphabet = match alphabet {
            Some(a) if sets.iter().all(|s| a.holds_as_union(s)) => a.clone(),
            Some(_) => return Err("the alphabet does not refine every class".into()),
            None => Alphabet::refine(&sets, invalid)?,
        };
        let mut c = Compiler {
            states: Vec::new(),
            alphabet: &alphabet,
            reverse,
            bytes: false,
        };
        let mut starts = Vec::new();
        for (i, hir) in hirs.iter().enumerate() {
            let m = c.push(CState::Match(narrow(i)))?;
            starts.push(c.c(hir, m)?);
        }
        let start = match starts[..] {
            [one] => one,
            _ => c.push(CState::Union(starts))?,
        };
        Ok(Self {
            states: c.states,
            start,
            alphabet,
            lineterm,
            has_looks,
            bytes: false,
        })
    }

    /// Builds the NFA of a byte matcher for the bit-set automaton. A class
    /// with a code point above ASCII reads the first byte of a valid UTF-8
    /// sequence by its symbol, then the rest of the sequence. A UTF-8 class
    /// over bytes is a tree of hundreds of byte ranges; this is two
    /// positions. Every other class and literal reads bytes. The symbol of
    /// a code point at or above 0x80 tells its first byte when a byte
    /// position reads that byte.
    pub(crate) fn build_bytes(hir: &Hir, lineterm: u8) -> Result<Self, String> {
        let mut sets = Vec::new();
        let mut leads = [false; 256];
        unicode_sets(hir, &mut sets, &mut leads);
        if sets.is_empty() {
            return Err("no class above ASCII".into());
        }
        // A byte position that reads the first byte of a sequence reads it
        // through the symbol of the code point: each such byte gets
        // symbols of its own.
        sets.extend(
            (0..=255u8)
                .filter(|&b| leads[b as usize])
                .filter_map(|b| Some(vec![lead_range(b)?])),
        );
        for s in &mut sets {
            s.sort_unstable();
        }
        let alphabet = Alphabet::refine(&sets, false)?;
        let mut c = Compiler {
            states: Vec::new(),
            alphabet: &alphabet,
            reverse: false,
            bytes: true,
        };
        let m = c.push(CState::Match(0))?;
        let start = c.c(hir, m)?;
        let has_looks = c.states.iter().any(|s| matches!(s, CState::Look { .. }));
        Ok(Self {
            states: c.states,
            start,
            alphabet,
            lineterm,
            has_looks,
            bytes: true,
        })
    }

    /// The props bits of each symbol, for `ir_look_holds`.
    #[must_use]
    pub(crate) fn sym_props(&self) -> Vec<u8> {
        self.alphabet.symbols().map(|c| self.props(c).0).collect()
    }

    /// The forward NFA as semantic IR whose bytes are symbols, for the
    /// tagged DFA. `slots` counts group 0.
    #[must_use]
    pub(crate) fn to_ir(&self, slots: usize) -> crate::ir::Nfa {
        use crate::ir::State;
        let states = self
            .states
            .iter()
            .map(|s| match s {
                CState::Sym { set, next } => {
                    let syms: Vec<u8> = self
                        .alphabet
                        .symbols()
                        .filter(|&c| syms_has(set, c))
                        .collect();
                    let mut trans: Vec<(u8, u8, u32)> = Vec::new();
                    for c in syms {
                        match trans.last_mut() {
                            Some(t) if t.1 + 1 == c => t.1 = c,
                            _ => trans.push((c, c, *next)),
                        }
                    }
                    if self.bytes {
                        State::Sym { trans }
                    } else {
                        State::Sparse { trans }
                    }
                }
                CState::Bytes { ranges, next } => State::Sparse {
                    trans: ranges.iter().map(|&(lo, hi)| (lo, hi, *next)).collect(),
                },
                CState::Seq { inside, next } => State::Seq {
                    inside: *inside,
                    next: *next,
                },
                CState::Look { look, next } => State::Look {
                    look: ir_look(*look),
                    next: *next,
                },
                CState::Union(alts) => State::Union { alts: alts.clone() },
                CState::Capture { slot, next } => State::Capture {
                    slot: *slot,
                    next: *next,
                },
                CState::Fail => State::Fail,
                CState::Match(_) => State::Match,
            })
            .collect();
        crate::ir::Nfa {
            states,
            start: self.start,
            slots,
            lineterm: self.lineterm,
            always_anchored: false,
        }
    }

    fn props(&self, sym: u8) -> Props {
        Props::of(self.alphabet.reps[sym as usize], self.lineterm)
    }
}

/// Compiles HIR right to left: each call gets the state that follows the
/// node and returns the node's first state.
struct Compiler<'a> {
    states: Vec<CState>,
    alphabet: &'a Alphabet,
    reverse: bool,
    /// As `CpNfa::bytes`.
    bytes: bool,
}

impl Compiler<'_> {
    fn push(&mut self, s: CState) -> Result<u32, String> {
        if self.states.len() >= MAX_NFA_STATES {
            return Err(format!(
                "the code-point NFA has more than {MAX_NFA_STATES} states"
            ));
        }
        self.states.push(s);
        Ok(narrow::<u32, _>(self.states.len()) - 1)
    }

    fn set_of(&self, ranges: &[(u32, u32)]) -> Syms {
        let mut set = [0u64; 4];
        for (k, &rep) in self.alphabet.reps.iter().enumerate() {
            let i = ranges.partition_point(|r| r.0 <= rep);
            if i > 0 && ranges[i - 1].1 >= rep {
                set[k / 64] |= 1 << (k % 64);
            }
        }
        set
    }

    /// A union whose alternatives are filled in later.
    fn hole(&mut self) -> Result<u32, String> {
        self.push(CState::Union(Vec::new()))
    }

    fn fill(&mut self, u: u32, alts: Vec<u32>) {
        self.states[u as usize] = CState::Union(alts);
    }

    /// `[body, exit]` when greedy, `[exit, body]` when lazy.
    fn pick(greedy: bool, body: u32, exit: u32) -> Vec<u32> {
        if greedy {
            vec![body, exit]
        } else {
            vec![exit, body]
        }
    }

    fn c(&mut self, hir: &Hir, next: u32) -> Result<u32, String> {
        match hir.kind() {
            HirKind::Empty => Ok(next),
            HirKind::Literal(l) if self.bytes => {
                let mut n = next;
                for &b in l.0.iter().rev() {
                    n = self.push(CState::Bytes {
                        ranges: vec![(b, b)],
                        next: n,
                    })?;
                }
                Ok(n)
            }
            HirKind::Class(cl) if self.bytes => self.byte_class(cl, next),
            HirKind::Literal(l) => {
                let s =
                    std::str::from_utf8(&l.0).map_err(|_| "a literal is not UTF-8".to_string())?;
                let chars: Vec<char> = s.chars().collect();
                let mut n = next;
                let order: Box<dyn Iterator<Item = &char>> = if self.reverse {
                    Box::new(chars.iter())
                } else {
                    Box::new(chars.iter().rev())
                };
                for &ch in order {
                    let set = self.set_of(&[(ch as u32, ch as u32)]);
                    n = self.push(CState::Sym { set, next: n })?;
                }
                Ok(n)
            }
            HirKind::Class(cl) => {
                let r = class_ranges(cl)?;
                if r.is_empty() {
                    return self.push(CState::Fail);
                }
                let set = self.set_of(&r);
                self.push(CState::Sym { set, next })
            }
            // A reverse NFA keeps each assertion as written; the reverse
            // determinizer reads the haystack in its own order.
            HirKind::Look(l) => self.push(CState::Look { look: *l, next }),
            HirKind::Capture(cap) => {
                if self.reverse {
                    return self.c(&cap.sub, next);
                }
                let slot = cap.index * 2;
                let end = self.push(CState::Capture {
                    slot: slot + 1,
                    next,
                })?;
                let body = self.c(&cap.sub, end)?;
                self.push(CState::Capture { slot, next: body })
            }
            HirKind::Concat(hs) => {
                let mut n = next;
                if self.reverse {
                    for h in hs {
                        n = self.c(h, n)?;
                    }
                } else {
                    for h in hs.iter().rev() {
                        n = self.c(h, n)?;
                    }
                }
                Ok(n)
            }
            HirKind::Alternation(hs) => {
                let alts = hs
                    .iter()
                    .map(|h| self.c(h, next))
                    .collect::<Result<Vec<_>, _>>()?;
                self.push(CState::Union(alts))
            }
            HirKind::Repetition(r) => self.repetition(&r.sub, r.min, r.max, r.greedy, next),
        }
    }

    /// A class of a byte matcher. A class above ASCII reads the first byte
    /// of a sequence by its symbol, then each continuation byte while the
    /// offset is inside the sequence.
    fn byte_class(&mut self, cl: &Class, next: u32) -> Result<u32, String> {
        let ranges: Vec<(u8, u8)> = match cl {
            Class::Bytes(b) => b.ranges().iter().map(|r| (r.start(), r.end())).collect(),
            Class::Unicode(u) if u.ranges().iter().all(|r| r.end() < '\u{80}') => u
                .ranges()
                .iter()
                .map(|r| (r.start() as u8, r.end() as u8))
                .collect(),
            Class::Unicode(_) => {
                let tail = self.hole()?;
                let end = self.push(CState::Seq {
                    inside: false,
                    next,
                })?;
                let cont = self.push(CState::Bytes {
                    ranges: vec![(0x80, 0xBF)],
                    next: tail,
                })?;
                let more = self.push(CState::Seq {
                    inside: true,
                    next: cont,
                })?;
                self.fill(tail, vec![end, more]);
                let set = self.set_of(&class_ranges(cl)?);
                return self.push(CState::Sym { set, next: tail });
            }
        };
        if ranges.is_empty() {
            return self.push(CState::Fail);
        }
        self.push(CState::Bytes { ranges, next })
    }

    fn exactly(&mut self, sub: &Hir, n: u32, next: u32) -> Result<u32, String> {
        let mut s = next;
        for _ in 0..n {
            s = self.c(sub, s)?;
        }
        Ok(s)
    }

    /// The shapes of `regex-automata`'s `c_repetition`.
    fn repetition(
        &mut self,
        sub: &Hir,
        min: u32,
        max: Option<u32>,
        greedy: bool,
        next: u32,
    ) -> Result<u32, String> {
        match (min, max) {
            (0, Some(1)) => {
                let body = self.c(sub, next)?;
                self.push(CState::Union(Self::pick(greedy, body, next)))
            }
            (0, None) => {
                if sub.properties().minimum_len().is_some_and(|l| l > 0) {
                    let u = self.hole()?;
                    let body = self.c(sub, u)?;
                    self.fill(u, Self::pick(greedy, body, next));
                    Ok(u)
                } else {
                    // `x*` as `(x+)?` when `x` can match the empty string
                    // (rust-lang/regex#779).
                    let plus = self.hole()?;
                    let body = self.c(sub, plus)?;
                    self.fill(plus, Self::pick(greedy, body, next));
                    self.push(CState::Union(Self::pick(greedy, body, next)))
                }
            }
            (n, None) => {
                let u = self.hole()?;
                let last = self.c(sub, u)?;
                self.fill(u, Self::pick(greedy, last, next));
                self.exactly(sub, n - 1, last)
            }
            (n, Some(m)) if n == m => self.exactly(sub, n, next),
            (n, Some(m)) => {
                // `x{n}` then `m - n` optional copies that each exit to the
                // end, built from the last copy back.
                let mut tail = next;
                for _ in n..m {
                    let body = self.c(sub, tail)?;
                    tail = self.push(CState::Union(Self::pick(greedy, body, next)))?;
                }
                self.exactly(sub, n, tail)
            }
        }
    }
}

/// The key of a DFA state.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    /// The patterns whose match ends at the offset before the last symbol
    /// read, a bit for each.
    matched: u64,
    /// What the symbol last read says to the assertions, or `None` at the
    /// end of the haystack that the search starts from.
    before: Option<Props>,
    /// NFA states to continue from, highest priority first.
    kernel: Vec<u32>,
}

struct Det<'a> {
    nfa: &'a CpNfa,
    dir: Direction,
    /// Props bits that some assertion reads.
    mask: u8,
}

impl Det<'_> {
    fn canon(&self, mut k: Key) -> Key {
        if k.kernel.is_empty() || !self.nfa.has_looks {
            k.before = None;
        } else {
            // `None` stays apart from every symbol: `\A` and `\z` read it.
            k.before = k.before.map(|p| Props(p.0 & self.mask));
        }
        if self.dir != Direction::Forward {
            k.kernel.sort_unstable();
        }
        k
    }

    /// The ordered closure of `kernel` at an offset with `before` and
    /// `after` around it: the symbol and match states it reaches.
    fn closure(&self, kernel: &[u32], before: Option<Props>, after: Option<Props>) -> Vec<u32> {
        let mut seen = vec![false; self.nfa.states.len()];
        let mut out = Vec::new();
        let mut stack: Vec<u32> = kernel.iter().rev().copied().collect();
        while let Some(s) = stack.pop() {
            if std::mem::replace(&mut seen[s as usize], true) {
                continue;
            }
            match &self.nfa.states[s as usize] {
                CState::Sym { .. } | CState::Match(_) => out.push(s),
                CState::Look { look, next } => {
                    // A reverse scan reads the code point after the offset
                    // first.
                    let holds = if self.dir == Direction::Reverse {
                        look_holds(*look, after, before)
                    } else {
                        look_holds(*look, before, after)
                    };
                    if holds {
                        stack.push(*next);
                    }
                }
                CState::Union(alts) => stack.extend(alts.iter().rev()),
                CState::Capture { next, .. } => stack.push(*next),
                CState::Fail => {}
                CState::Bytes { .. } | CState::Seq { .. } => {
                    unreachable!("a byte matcher's NFA has no code-point DFA")
                }
            }
        }
        out
    }

    /// The next key from `k` on symbol `c`, or at the end with `None`.
    fn step(&self, c: Option<u8>, closed: &[u32]) -> Key {
        let mut matched = 0u64;
        let mut kernel = Vec::new();
        for &s in closed {
            match &self.nfa.states[s as usize] {
                CState::Match(p) => {
                    matched |= 1 << p;
                    if self.dir == Direction::Forward {
                        break;
                    }
                }
                CState::Sym { set, next } => {
                    if let Some(c) = c
                        && syms_has(set, c)
                        && !kernel.contains(next)
                    {
                        kernel.push(*next);
                    }
                }
                _ => unreachable!("closures hold symbol and match states"),
            }
        }
        self.canon(Key {
            matched,
            before: c.map(|c| self.nfa.props(c)),
            kernel,
        })
    }
}

/// The props bits that the assertions of `nfa` read.
fn look_mask(nfa: &CpNfa) -> u8 {
    let mut mask = 0u8;
    for s in &nfa.states {
        if let CState::Look { look, .. } = s {
            mask |= match look {
                Look::Start | Look::End => 0,
                Look::StartLF | Look::EndLF => Props::LINETERM,
                Look::StartCRLF | Look::EndCRLF => Props::LF | Props::CR,
                Look::WordAscii
                | Look::WordAsciiNegate
                | Look::WordStartAscii
                | Look::WordEndAscii
                | Look::WordStartHalfAscii
                | Look::WordEndHalfAscii => Props::WORD_ASCII,
                _ => Props::WORD_UNICODE,
            };
        }
    }
    mask
}

/// `nfa` with an unanchored start: `(?s:.)*?` before the pattern, at the
/// lowest priority. Returns the NFA and its unanchored start state.
fn with_unanchored_start(nfa: &CpNfa) -> (CpNfa, u32) {
    let mut states = nfa.states.clone();
    let unanchored: u32 = narrow(states.len());
    states.push(CState::Union(vec![nfa.start, unanchored + 1]));
    states.push(CState::Sym {
        set: [u64::MAX; 4],
        next: unanchored,
    });
    let full = CpNfa {
        states,
        start: nfa.start,
        alphabet: nfa.alphabet.clone(),
        lineterm: nfa.lineterm,
        has_looks: nfa.has_looks,
        bytes: nfa.bytes,
    };
    (full, unanchored)
}

/// The states of a subset construction, numbered in order of discovery.
/// State 0 is dead.
struct Subsets {
    ids: HashMap<Key, u32>,
    keys: Vec<Key>,
    /// The states whose transitions are not known yet.
    queue: VecDeque<u32>,
    max_states: usize,
}

impl Subsets {
    fn new(max_states: usize) -> Result<Self, DfaSkip> {
        let mut subsets = Self {
            ids: HashMap::new(),
            keys: Vec::new(),
            queue: VecDeque::new(),
            max_states,
        };
        subsets.intern(Key {
            matched: 0,
            before: None,
            kernel: Vec::new(),
        })?;
        Ok(subsets)
    }

    /// The number of `k`, which is new when `k` is. A key with no match
    /// and no kernel is the dead state.
    fn intern(&mut self, k: Key) -> Result<u32, DfaSkip> {
        let k = if k.matched == 0 && k.kernel.is_empty() {
            Key {
                matched: 0,
                before: None,
                kernel: Vec::new(),
            }
        } else {
            k
        };
        if let Some(&i) = self.ids.get(&k) {
            return Ok(i);
        }
        if self.keys.len() >= self.max_states {
            return Err(DfaSkip::Budget(format!(
                "the code-point DFA needs more than {} states",
                self.max_states
            )));
        }
        let i: u32 = narrow(self.keys.len());
        self.ids.insert(k.clone(), i);
        self.keys.push(k);
        self.queue.push_back(i);
        Ok(i)
    }
}

/// The transitions and the end-of-input transitions of each state of
/// `subsets`, which this adds the states that they reach to.
fn transitions(det: &Det<'_>, subsets: &mut Subsets) -> Result<(Vec<Vec<u32>>, Vec<u32>), DfaSkip> {
    let nfa = det.nfa;
    // Symbols grouped by what they say to the assertions: one closure for
    // each group.
    let mut groups: Vec<(Props, Vec<u8>)> = Vec::new();
    for c in nfa.alphabet.symbols() {
        let p = Props(nfa.props(c).0 & det.mask);
        match groups.iter_mut().find(|g| g.0 == p) {
            Some(g) => g.1.push(c),
            None => groups.push((p, vec![c])),
        }
    }
    let mut trans: Vec<Vec<u32>> = Vec::new();
    let mut eoi: Vec<u32> = Vec::new();
    while let Some(i) = subsets.queue.pop_front() {
        let k = subsets.keys[i as usize].clone();
        let mut row = vec![0u32; nfa.alphabet.len()];
        let end = if i == 0 {
            0
        } else {
            for (_, syms) in &groups {
                let after = nfa.props(syms[0]);
                let closed = det.closure(&k.kernel, k.before, Some(after));
                for &c in syms {
                    row[c as usize] = subsets.intern(det.step(Some(c), &closed))?;
                }
            }
            let closed = det.closure(&k.kernel, k.before, None);
            let fin = det.step(None, &closed);
            if fin.matched != 0 {
                subsets.intern(Key {
                    matched: fin.matched,
                    before: None,
                    kernel: Vec::new(),
                })?
            } else {
                0
            }
        };
        if trans.len() <= i as usize {
            trans.resize(i as usize + 1, Vec::new());
            eoi.resize(i as usize + 1, 0);
        }
        trans[i as usize] = row;
        eoi[i as usize] = end;
    }
    Ok((trans, eoi))
}

/// The block of each state after partition refinement (Moore): blocks by
/// match mask, then by the blocks of the targets. The dead state starts in
/// the block of the states that do not match, so a state that cannot
/// reach a match becomes dead. Without `minimize`, each state is a block.
fn blocks(matched: &[u64], trans: &[Vec<u32>], eoi: &[u32], minimize: bool) -> Vec<u32> {
    let n = matched.len();
    if !minimize {
        return (0..narrow(n)).collect();
    }
    let mut first_block: HashMap<u64, u32> = HashMap::new();
    let mut block: Vec<u32> = matched
        .iter()
        .map(|&m| {
            let l: u32 = narrow(first_block.len());
            *first_block.entry(m).or_insert(l)
        })
        .collect();
    loop {
        let mut sig_id: HashMap<(u32, Vec<u32>, u32), u32> = HashMap::new();
        let mut next = vec![0u32; n];
        for s in 0..n {
            let sig = (
                block[s],
                trans[s].iter().map(|&t| block[t as usize]).collect(),
                block[eoi[s] as usize],
            );
            let l: u32 = narrow(sig_id.len());
            next[s] = *sig_id.entry(sig).or_insert(l);
        }
        let stable = sig_id.len() == block.iter().collect::<std::collections::HashSet<_>>().len();
        block = next;
        if stable {
            return block;
        }
    }
}

/// The DFA state of each block: the dead block 0, then the blocks that
/// match, then the rest, in order of first state. Returns the numbers and
/// the highest match state.
fn number_blocks(block: &[u32], matched: &[u64]) -> (HashMap<u32, u32>, u32) {
    let dead_block = block[0];
    let mut order: Vec<u32> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for pass in [true, false] {
        for (&b, &m) in block.iter().zip(matched) {
            if b != dead_block && (m != 0) == pass && seen.insert(b) {
                order.push(b);
            }
        }
    }
    let max_match: u32 = narrow(
        order
            .iter()
            .filter(|&&b| matched[block.iter().position(|&x| x == b).unwrap()] != 0)
            .count(),
    );
    let mut id_of = HashMap::new();
    id_of.insert(dead_block, 0u32);
    for (k, &b) in order.iter().enumerate() {
        id_of.insert(b, narrow::<u32, _>(k) + 1);
    }
    (id_of, max_match)
}

/// Builds a forward (leftmost-first), reverse (all matches) or set
/// (unanchored, all matches of all patterns) DFA from the NFA of that
/// direction, within `limit` bytes of transitions.
pub(crate) fn build(
    nfa: &CpNfa,
    dir: Direction,
    limit: usize,
    minimize: bool,
) -> Result<Dfa, DfaSkip> {
    let nsym = nfa.alphabet.len();
    let (full, unanchored) = with_unanchored_start(nfa);
    let det = Det {
        nfa: &full,
        dir,
        mask: look_mask(nfa),
    };
    let mut subsets = Subsets::new((limit / (4 * (nsym + 1))).max(2))?;
    let start_key = |root: u32, before: Option<u8>| -> Key {
        det.canon(Key {
            matched: 0,
            before: before.map(|c| nfa.props(c)),
            kernel: vec![root],
        })
    };
    let mut start_u = Vec::new();
    let mut start_a = Vec::new();
    for b in nfa.alphabet.symbols().map(Some).chain([None]) {
        if dir != Direction::Reverse {
            start_u.push(subsets.intern(start_key(unanchored, b))?);
        }
        start_a.push(subsets.intern(start_key(nfa.start, b))?);
    }
    let (trans, eoi) = transitions(&det, &mut subsets)?;
    let matched: Vec<u64> = subsets.keys.iter().map(|k| k.matched).collect();
    let block = blocks(&matched, &trans, &eoi, minimize);
    let (id_of, max_match) = number_blocks(&block, &matched);
    let len = id_of.len();
    let map = |s: u32| id_of[&block[s as usize]];
    let mut t = vec![0u32; len * nsym];
    let mut e = vec![0u32; len];
    let mut masks = vec![0u64; len];
    for s in 0..matched.len() {
        let new = map(narrow(s)) as usize;
        if new == 0 {
            continue;
        }
        for c in 0..nsym {
            t[new * nsym + c] = map(trans[s][c]);
        }
        e[new] = map(eoi[s]);
        masks[new] = matched[s];
    }
    let mut su: Vec<u32> = start_u.iter().map(|&s| map(s)).collect();
    let mut sa: Vec<u32> = start_a.iter().map(|&s| map(s)).collect();
    let mut quit = None;
    if let (Some(inv), true) = (
        nfa.alphabet.invalid,
        look_mask(nfa) & Props::WORD_UNICODE != 0,
    ) {
        // `regex` decides a Unicode word assertion next to invalid UTF-8
        // with `util::utf8::decode_last`, which can take a code point that
        // ends before the offset. Each step to or from such a byte goes to
        // the quit state, `max_match + 1`, and the bit-set automaton,
        // which decodes as `regex` does, decides.
        let q = max_match + 1;
        let up = |s: u32| if s > max_match { s + 1 } else { s };
        let inv = usize::from(inv);
        let mut t2 = vec![0u32; (len + 1) * nsym];
        let mut e2 = vec![0u32; len + 1];
        let mut m2 = vec![0u64; len + 1];
        for s in 1..len {
            let new = up(narrow(s)) as usize;
            for c in 0..nsym {
                t2[new * nsym + c] = up(t[s * nsym + c]);
            }
            t2[new * nsym + inv] = q;
            e2[new] = up(e[s]);
            m2[new] = masks[s];
        }
        for starts in [&mut su, &mut sa] {
            for s in starts.iter_mut() {
                *s = up(*s);
            }
            if let Some(s) = starts.get_mut(inv) {
                *s = q;
            }
        }
        (t, e, masks, quit) = (t2, e2, m2, Some(q));
    }
    Ok(Dfa {
        classes: [0; 256],
        stride: nsym,
        trans: t,
        eoi: e,
        start_unanchored: if dir == Direction::Reverse {
            sa.clone()
        } else {
            su
        },
        start_anchored: sa,
        max_match,
        quit,
        match_masks: masks,
        alphabet: Some(nfa.alphabet.clone()),
        utf8: false,
    })
}

/// Unicode `\w` (UTS#18) as sorted inclusive ranges, from the pinned
/// `regex-syntax`.
fn perl_word() -> Vec<(u32, u32)> {
    let hir = regex_syntax::ParserBuilder::new()
        .build()
        .parse(r"\w")
        .expect("\\w parses");
    match hir.kind() {
        regex_syntax::hir::HirKind::Class(regex_syntax::hir::Class::Unicode(c)) => c
            .ranges()
            .iter()
            .map(|r| (r.start() as u32, r.end() as u32))
            .collect(),
        k => unreachable!("\\w is a Unicode class, not {k:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dfa(p: &str, dir: Direction) -> Dfa {
        let hir = regex_syntax::parse(p).unwrap();
        let nfa = CpNfa::build(&hir, b'\n', dir == Direction::Reverse, false).unwrap();
        build(&nfa, dir, 1 << 20, true).unwrap()
    }

    fn sym_at(d: &Dfa, hay: &str, at: usize) -> (u8, usize) {
        let ch = hay[at..].chars().next().unwrap();
        (d.alphabet.as_ref().unwrap().sym(ch as u32), ch.len_utf8())
    }

    fn sym_back(d: &Dfa, hay: &str, end: usize) -> (u8, usize) {
        let ch = hay[..end].chars().next_back().unwrap();
        (d.alphabet.as_ref().unwrap().sym(ch as u32), ch.len_utf8())
    }

    /// What the generated forward search computes.
    fn fwd(d: &Dfa, hay: &str, mut at: usize) -> Option<usize> {
        while !hay.is_char_boundary(at) {
            at += 1;
        }
        let nsym = d.stride;
        let lb = if at == 0 {
            nsym
        } else {
            sym_back(d, hay, at).0 as usize
        };
        let mut s = d.start_unanchored[lb];
        let mut mat = None;
        while at < hay.len() {
            let (c, n) = sym_at(d, hay, at);
            s = d.next(s, c);
            if s <= d.max_match {
                if s == 0 {
                    return mat;
                }
                mat = Some(at);
            }
            at += n;
        }
        s = d.eoi[s as usize];
        if s != 0 && s <= d.max_match {
            mat = Some(hay.len());
        }
        mat
    }

    /// What the generated reverse search computes.
    fn rev(d: &Dfa, hay: &str, start: usize, end: usize) -> Option<usize> {
        let mut lo = start;
        while lo < end && !hay.is_char_boundary(lo) {
            lo += 1;
        }
        let nsym = d.stride;
        let lb = if end == hay.len() {
            nsym
        } else {
            sym_at(d, hay, end).0 as usize
        };
        let mut s = d.start_anchored[lb];
        let mut mat = None;
        let mut at = end;
        while at > lo {
            let (c, n) = sym_back(d, hay, at);
            s = d.next(s, c);
            if s <= d.max_match {
                if s == 0 {
                    return mat;
                }
                mat = Some(at);
            }
            at -= n;
        }
        s = if lo > 0 {
            d.next(s, sym_back(d, hay, lo).0)
        } else {
            d.eoi[s as usize]
        };
        if s != 0 && s <= d.max_match {
            mat = Some(lo);
        }
        mat
    }

    fn agrees(p: &str, hay: &str) {
        let f = dfa(p, Direction::Forward);
        let r = dfa(p, Direction::Reverse);
        let re = regex::Regex::new(p).unwrap();
        for start in 0..=hay.len() {
            let want = re.find_at(hay, start).map(|m| (m.start(), m.end()));
            let got = fwd(&f, hay, start).map(|e| (rev(&r, hay, start, e).expect("a start"), e));
            assert_eq!(got, want, "{p:?} on {hay:?} from {start}");
        }
    }

    #[test]
    fn searches_agree_with_regex() {
        for (p, h) in [
            ("^", "abc"),
            ("$", "abc"),
            (r"\Aa\z|b", "a"),
            ("(?mR:$)", "ab ba\r\nab"),
            ("(?mR:^)", "ab ba\r\nab"),
            (r"(?mR:$)é?|(?mR:^)", "ab ba\r\nab"),
            (r"\b\w+\b", "héllo wörld"),
            (r"\w+", "ab, cé"),
            (r"(a*)+$", "b"),
            (r"a$b|é", "a ab\nbé"),
            (r"a$b", "a ab\nb"),
            (r"c.*d\z", "ababcd"),
            (
                r"(?U:(?m:^)(?<n2>(?m:^)(?<n1>\s\b{end}\B+|(?mR:$)é?)(?s:\A|\b{end}(?m:$)|)?|(?U:\b{end}(?mR:$))*?(?U:|^*[^a]*a*|)*?)|(?mR:$)([^a]*(?<n3>b)*?)?(?:(?:.*?|a*[^a]$*?){1,2}?(?mR:^))?){1,2}?",
                "ab ba\r\nab",
            ),
            (
                r"(?i:^(?:(\b+\b{end}|a*\b{end}(?m:$)){1,2}?[ab]*||(?U:\b\Aa|(?mR:^)(?mR:$)+|)?(?s:[^a]\b{end}$|){0,2}){1,2}?b|)+(?s:|(?mR:^)(?U:(?s:\b{start}\w+[ab]*?|b*?$*|b*?$){1,2}?\A(?U:)?|(?U:(?mR:$)+[^a]*)(?i:é)*?|(?U:$+|a(?mR:$)*a+)*?(?s:b^\B+)*?)*?){2}(?mR:^)",
                "ab ba\r\nab",
            ),
        ] {
            agrees(p, h);
        }
    }

    #[test]
    fn unicode_classes_are_symbols() {
        let d = dfa(r"\w+", Direction::Forward);
        assert!(d.len() <= 6, "{} states", d.len());
        let d = dfa(r"(\w+)@(\w+)\.com", Direction::Forward);
        assert!(d.len() <= 24, "{} states", d.len());
    }

    #[test]
    fn states_that_cannot_match_are_dead() {
        for dir in [Direction::Forward, Direction::Reverse] {
            let d = dfa(r"a$b", dir);
            assert_eq!(d.len(), 1, "{dir:?}");
        }
    }

    #[test]
    fn unicode_word_boundaries_need_no_quit() {
        let d = dfa(r"\b\w+\b", Direction::Forward);
        assert!(d.quit.is_none());
        let d = dfa(r"\b\w+\b", Direction::Reverse);
        assert!(d.quit.is_none());
    }
}
