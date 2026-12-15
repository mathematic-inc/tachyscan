//! A bit-set automaton over the positions of the NFA.
//!
//! A position is a byte-consuming state with one target. The state of a
//! search is the set of live positions: one bit each. A step is
//! `S' = succ(S & MASK[unit])`, where a unit is a byte or a code-point
//! symbol. `succ` is a shift `p -> p + 1` plus a few exception words, so
//! its code grows with the pattern, not with the subset construction.
//!
//! Captures on a known span take two passes. A backward pass marks, at each
//! offset, the positions that reach Match exactly at the end of the span.
//! A forward walk then keeps one position. At each offset it searches the
//! epsilon states depth first, in `regex`'s priority order, and stops at
//! the first live position. That choice is `regex`'s: the walk finds
//! the least accepting path in the priority order, which is the order of
//! the Pike VM's threads. The search skips each alternative that reaches
//! no live position, so it visits few states, and its code has one arm
//! per state.
//!
//! Assertions read the text on each side of an offset. Each side is one of
//! a few classes (edge of the haystack, word, `\n`, `\r`, the line
//! terminator), and each pair of classes is a context. Over bytes, Unicode
//! word assertions decode the scalar value on each side, which adds the
//! classes of a non-ASCII word character and of invalid UTF-8.
//!
//! A byte matcher with a class above ASCII reads bytes and code points
//! together. The class has a position that reads the first byte of a
//! valid UTF-8 sequence by the symbol of its code point, and a position
//! that reads each continuation byte while the offset is inside the
//! sequence. An offset inside a valid sequence is a context of its own.

use regex_automata::util::look::{Look, LookMatcher};

use crate::cp::Alphabet;
use crate::ir::{Nfa, State, is_unicode_word};
use crate::num::narrow;

/// The most positions: eight words of state.
pub(crate) const MAX_POSITIONS: usize = 512;

/// The most contexts: one bit each in a word.
pub(crate) const MAX_CONTEXTS: usize = 64;

/// The positions an epsilon closure reaches, and whether it reaches Match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Reach {
    pub pos: Vec<bool>,
    pub accept: bool,
}

/// The closures of one source in each context.
#[derive(Clone, Debug, Default)]
pub(crate) struct Closures {
    /// The distinct closures.
    pub sets: Vec<Reach>,
    /// The closure of each context `before * nclass + after`.
    pub of_ctx: Vec<usize>,
}

impl Closures {
    fn push(&mut self, r: Reach) {
        let k = if let Some(k) = self.sets.iter().position(|s| *s == r) {
            k
        } else {
            self.sets.push(r);
            self.sets.len() - 1
        };
        self.of_ctx.push(k);
    }

    /// The closure in context `c`.
    #[must_use]
    pub(crate) fn at(&self, c: usize) -> &Reach {
        &self.sets[self.of_ctx[c]]
    }
}

/// A state of the walk.
#[derive(Clone, Debug)]
pub(crate) enum Step {
    /// Reads input at these positions.
    Read(Vec<usize>),
    /// Tries these states in order.
    Alts(Vec<u32>),
    /// Writes the slot with the offset, then goes on.
    Capture {
        slot: u32,
        next: u32,
    },
    /// Goes on in the contexts whose bits are set.
    Look {
        ctx: u64,
        next: u32,
    },
    Match,
    Fail,
}

/// The classes that decoding adds over bytes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Decoded {
    /// A word character that is not ASCII.
    pub word: u8,
    /// A character that is not a word character.
    pub other: u8,
    /// Invalid UTF-8.
    pub invalid: u8,
}

/// The units that the automaton reads.
pub(crate) enum Over<'a> {
    /// Bytes.
    Bytes,
    /// The symbols of an alphabet, whose props bits are given.
    CodePoints(&'a Alphabet, Vec<u8>),
    /// The 256 bytes, then the symbols of an alphabet: the unit at an
    /// offset where a valid UTF-8 sequence of two or more bytes starts is
    /// the symbol of its code point.
    Mixed(&'a Alphabet),
}

impl Over<'_> {
    /// Over code points: the props bits of each symbol.
    fn props(&self) -> Option<&[u8]> {
        match self {
            Over::CodePoints(_, props) => Some(props),
            _ => None,
        }
    }

    /// Over code points: the alphabet of the units.
    const fn alphabet(&self) -> Option<&Alphabet> {
        match self {
            Over::CodePoints(a, _) => Some(a),
            _ => None,
        }
    }

    /// Over bytes and code points: the alphabet of the units from 256.
    const fn lead(&self) -> Option<&Alphabet> {
        match self {
            Over::Mixed(a) => Some(a),
            _ => None,
        }
    }

    /// Number of input units.
    const fn units(&self) -> usize {
        match self {
            Over::Bytes => 256,
            Over::CodePoints(a, _) => a.len(),
            Over::Mixed(a) => 256 + a.len(),
        }
    }
}

/// A condition of an epsilon state on the context.
#[derive(Clone, Copy, PartialEq)]
enum Assert {
    Look(Look),
    /// The offset is inside a valid UTF-8 sequence, or it is not.
    Seq(bool),
}

/// The condition of `st` on the context, if `st` is an assertion state.
const fn assert_of(st: &State) -> Option<Assert> {
    match st {
        State::Look { look, .. } => Some(Assert::Look(*look)),
        State::Seq { inside, .. } => Some(Assert::Seq(*inside)),
        _ => None,
    }
}

/// The distinct conditions of the assertion states of `nfa`.
fn asserts(nfa: &Nfa) -> Vec<Assert> {
    let mut asserts: Vec<Assert> = Vec::new();
    for x in nfa.states.iter().filter_map(assert_of) {
        if !asserts.contains(&x) {
            asserts.push(x);
        }
    }
    asserts
}

/// A byte-consuming state with one target, and the units that it reads.
struct Pos {
    state: u32,
    next: u32,
    units: Vec<bool>,
}

/// One position for each byte-consuming state and target.
fn positions(nfa: &Nfa, units: usize) -> Vec<Pos> {
    let mut pos: Vec<Pos> = Vec::new();
    for (i, s) in nfa.states.iter().enumerate() {
        let trans: Vec<(usize, usize, u32)> = match s {
            State::Range { lo, hi, next } => vec![(*lo as usize, *hi as usize, *next)],
            State::Sparse { trans } => trans
                .iter()
                .map(|&(lo, hi, next)| (lo as usize, hi as usize, next))
                .collect(),
            State::Sym { trans } => trans
                .iter()
                .map(|&(lo, hi, next)| (256 + lo as usize, 256 + hi as usize, next))
                .collect(),
            _ => continue,
        };
        let first = pos.len();
        for (lo, hi, next) in trans {
            let p = pos[first..]
                .iter()
                .position(|p| p.next == next)
                .map_or_else(
                    || {
                        pos.push(Pos {
                            state: narrow(i),
                            next,
                            units: vec![false; units],
                        });
                        pos.len() - 1
                    },
                    |k| first + k,
                );
            if lo < units {
                pos[p].units[lo..=hi.min(units - 1)].fill(true);
            }
        }
    }
    pos
}

/// The text that stands for a class before an offset, then after it.
/// `None` is the edge of the haystack.
type Rep = [Option<Vec<u8>>; 2];

/// The classes of a side of an offset as the assertions see it.
struct Classes {
    /// The class of each unit.
    class: Vec<u8>,
    /// The text that stands for each class.
    reps: Vec<Rep>,
    decoded: Option<Decoded>,
    inside: Option<u8>,
}

impl Classes {
    /// One class for a pattern without assertions.
    fn one(units: usize) -> Self {
        Self {
            class: vec![0; units],
            reps: vec![[None, None]],
            decoded: None,
            inside: None,
        }
    }

    /// A class for each role of a unit. With `decode`, the ASCII bytes
    /// have classes, and decoding adds the rest. With `has_seq`, an offset
    /// inside a valid UTF-8 sequence has a class of its own.
    fn new(nfa: &Nfa, props: Option<&[u8]>, units: usize, decode: bool, has_seq: bool) -> Self {
        let sig: Vec<u32> = props.map_or_else(
            || {
                (0..=255u8)
                    .map(|b| {
                        u32::from(b.is_ascii_alphanumeric() || b == b'_')
                            | u32::from(b == b'\n') << 1
                            | u32::from(b == b'\r') << 2
                            | u32::from(b == nfa.lineterm) << 3
                    })
                    .collect()
            },
            |props| props.iter().map(|&p| u32::from(p)).collect(),
        );
        let classed = if decode { 128 } else { sig.len() };
        let mut seen: Vec<u32> = Vec::new();
        let mut reps = vec![[None, None]];
        let mut class = vec![0u8; units];
        for (u, unit) in (0..classed).zip(0..=u8::MAX) {
            let k = seen.iter().position(|r| *r == sig[u]).unwrap_or_else(|| {
                seen.push(sig[u]);
                reps.push([Some(vec![unit]), Some(vec![unit])]);
                seen.len() - 1
            });
            class[u] = narrow(k + 1);
        }
        let decoded = decode.then(|| {
            // A character that is neither a word character nor a line
            // break: its class is that of such an ASCII byte.
            let other = class[(0..128)
                .find(|&u| sig[u] == 0)
                .expect("an ASCII byte without a role")];
            let e = "é".as_bytes().to_vec();
            reps.push([Some(e.clone()), Some(e)]);
            reps.push([Some(vec![0xFF]), Some(vec![0xFF])]);
            Decoded {
                word: narrow(reps.len() - 2),
                other,
                invalid: narrow(reps.len() - 1),
            }
        });
        let inside = has_seq.then(|| {
            // The two halves of "é".
            reps.push([Some(vec![0xC3]), Some(vec![0xA9])]);
            narrow(reps.len() - 1)
        });
        Self {
            class,
            reps,
            decoded,
            inside,
        }
    }

    /// Merges the classes that no assertion of `asserts` tells apart: the
    /// same result for every assertion against every other side.
    fn merge(&mut self, looks: &Looks<'_>, asserts: &[Assert]) {
        let n = self.reps.len();
        let rows: Vec<Vec<bool>> = (0..n)
            .map(|i| {
                let mut v = Vec::new();
                for &x in asserts {
                    for w in 0..n {
                        v.push(looks.holds(x, self, i, w));
                        v.push(looks.holds(x, self, w, i));
                    }
                }
                v
            })
            .collect();
        let mut kept: Vec<usize> = Vec::new();
        let new_of: Vec<u8> = (0..n)
            .map(|i| {
                let k = kept
                    .iter()
                    .position(|&j| rows[j] == rows[i])
                    .unwrap_or_else(|| {
                        kept.push(i);
                        kept.len() - 1
                    });
                narrow::<u8, _>(k)
            })
            .collect();
        for c in &mut self.class {
            *c = new_of[*c as usize];
        }
        if let Some(d) = &mut self.decoded {
            d.word = new_of[d.word as usize];
            d.other = new_of[d.other as usize];
            d.invalid = new_of[d.invalid as usize];
        }
        self.inside = self.inside.map(|c| new_of[c as usize]);
        self.reps = kept.iter().map(|&i| self.reps[i].clone()).collect();
    }
}

/// Evaluates assertions between two classes.
struct Looks<'a> {
    /// Over code points: the props bits of each symbol.
    props: Option<&'a [u8]>,
    matcher: LookMatcher,
}

impl Looks<'_> {
    /// The contexts where each assertion state of `nfa` holds, one bit
    /// each. Context `c` has the class `c / nclass` before the offset and
    /// the class `c % nclass` after it.
    fn contexts(&self, nfa: &Nfa, classes: &Classes) -> Vec<u64> {
        let nclass = classes.reps.len();
        nfa.states
            .iter()
            .map(|s| {
                assert_of(s).map_or(0, |x| {
                    (0..nclass * nclass)
                        .filter(|&c| self.holds(x, classes, c / nclass, c % nclass))
                        .fold(0u64, |acc, c| acc | 1 << c)
                })
            })
            .collect()
    }

    /// Whether `x` holds between the class `b` before an offset and the
    /// class `a` after it.
    fn holds(&self, x: Assert, classes: &Classes, b: usize, a: usize) -> bool {
        let look = match x {
            Assert::Seq(want) => {
                let ins = classes.inside.map(usize::from);
                return (Some(b) == ins && Some(a) == ins) == want;
            }
            Assert::Look(look) => look,
        };
        let (before, after) = (&classes.reps[b][0], &classes.reps[a][1]);
        self.props.map_or_else(
            || {
                let b = before.as_deref().unwrap_or_default();
                let a = after.as_deref().unwrap_or_default();
                self.matcher.matches(look, &[b, a].concat(), b.len())
            },
            |props| {
                crate::cp::ir_look_holds(
                    look,
                    before.as_ref().map(|u| props[u[0] as usize]),
                    after.as_ref().map(|u| props[u[0] as usize]),
                )
            },
        )
    }
}

/// The epsilon edges of the NFA in each context.
struct Epsilon<'a> {
    nfa: &'a Nfa,
    /// The positions of each state.
    pos_of: Vec<Vec<usize>>,
    /// The contexts where each assertion state holds, one bit each.
    ctx_of: Vec<u64>,
    /// Number of positions.
    m: usize,
}

impl Epsilon<'_> {
    /// The closure of `sid` in context `c`, with position `p` numbered
    /// `id[p]`.
    fn closure(&self, sid: u32, c: usize, id: &[usize]) -> Reach {
        let mut r = Reach {
            pos: vec![false; self.m],
            accept: false,
        };
        let mut seen = vec![false; self.nfa.states.len()];
        let mut stack = vec![sid];
        while let Some(s) = stack.pop() {
            if std::mem::replace(&mut seen[s as usize], true) {
                continue;
            }
            match &self.nfa.states[s as usize] {
                State::Range { .. } | State::Sparse { .. } | State::Sym { .. } => {
                    for &p in &self.pos_of[s as usize] {
                        r.pos[id[p]] = true;
                    }
                }
                State::Look { next, .. } | State::Seq { next, .. } => {
                    if self.ctx_of[s as usize] >> c & 1 == 1 {
                        stack.push(*next);
                    }
                }
                State::Union { alts } => stack.extend(alts),
                State::Split { first, second } => stack.extend([*first, *second]),
                State::Capture { next, .. } => stack.push(*next),
                State::Fail => {}
                State::Match => r.accept = true,
            }
        }
        r
    }

    /// The closures of the start, and of each position after it consumes
    /// its unit, in each of `nctx` contexts.
    fn closures(&self, id: &[usize], next_of: &[u32], nctx: usize) -> (Closures, Vec<Closures>) {
        let mut start = Closures::default();
        let mut after: Vec<Closures> = vec![Closures::default(); self.m];
        for c in 0..nctx {
            start.push(self.closure(self.nfa.start, c, id));
            for (p, &s) in next_of.iter().enumerate() {
                after[p].push(self.closure(s, c, id));
            }
        }
        (start, after)
    }

    /// Position numbers: ascending or descending state order, whichever
    /// gives more edges `p -> p + 1` in context `c`.
    fn numbering(&self, pos: &[Pos], c: usize) -> Vec<usize> {
        let m = self.m;
        let shifts = |id: &[usize]| -> usize {
            (0..m)
                .filter(|&p| id[p] + 1 < m && self.closure(pos[p].next, c, id).pos[id[p] + 1])
                .count()
        };
        let asc: Vec<usize> = (0..m).collect();
        let desc: Vec<usize> = (0..m).map(|p| m - 1 - p).collect();
        if shifts(&desc) > shifts(&asc) {
            desc
        } else {
            asc
        }
    }

    /// The walk: one step for each NFA state. `all` has a bit for each
    /// context.
    fn walk(&self, id: &[usize], all: u64) -> Vec<Step> {
        self.nfa
            .states
            .iter()
            .enumerate()
            .map(|(s, st)| match st {
                State::Range { .. } | State::Sparse { .. } | State::Sym { .. } => {
                    let mut ps: Vec<usize> = self.pos_of[s].iter().map(|&p| id[p]).collect();
                    ps.sort_unstable();
                    Step::Read(ps)
                }
                State::Look { next, .. } | State::Seq { next, .. } => match self.ctx_of[s] {
                    0 => Step::Fail,
                    c if c == all => Step::Alts(vec![*next]),
                    c => Step::Look {
                        ctx: c,
                        next: *next,
                    },
                },
                State::Union { alts } => Step::Alts(alts.clone()),
                State::Split { first, second } => Step::Alts(vec![*first, *second]),
                State::Capture { slot, next } if *slot >= 2 => Step::Capture {
                    slot: *slot,
                    next: *next,
                },
                State::Capture { next, .. } => Step::Alts(vec![*next]),
                State::Fail => Step::Fail,
                State::Match => Step::Match,
            })
            .collect()
    }
}

/// The positions, numbered by `id`, that read each unit, and the step
/// after each position.
fn masks(pos: &[Pos], id: &[usize], units: usize, over: &Over<'_>) -> (Vec<Vec<bool>>, Vec<u32>) {
    let m = pos.len();
    let mut masks = vec![vec![false; m]; units];
    let mut next_of = vec![0u32; m];
    for (p, q) in pos.iter().enumerate() {
        for (u, &on) in q.units.iter().enumerate() {
            if on {
                masks[u][id[p]] = true;
            }
        }
        next_of[id[p]] = q.next;
    }
    if let Some(a) = over.lead() {
        // An ASCII byte is its own code point, and the first byte of a
        // longer sequence is read through its symbol, whose code points
        // share that byte when a byte position reads it (`build_bytes`).
        for b in 0..128 {
            let s = 256 + a.ascii[b] as usize;
            for p in 0..m {
                masks[b][p] |= masks[s][p];
            }
        }
        for (s, &c) in a.reps.iter().enumerate() {
            let lb = match c {
                0..=0x7F => continue,
                0x80..=0x7FF => 0xC0 | c >> 6,
                0x800..=0xFFFF => 0xE0 | c >> 12,
                _ => 0xF0 | c >> 18,
            } as usize;
            for p in 0..m {
                masks[256 + s][p] |= masks[lb][p];
            }
        }
    }
    (masks, next_of)
}

/// The positions that each step reaches without input, and whether it
/// reaches Match, assertions ignored. A fixed point over the epsilon
/// edges, because they can form cycles.
fn reach(steps: &[Step], m: usize) -> (Vec<Vec<bool>>, Vec<bool>) {
    let n = steps.len();
    let mut reach = vec![vec![false; m]; n];
    let mut matchable = vec![false; n];
    for (s, st) in steps.iter().enumerate() {
        match st {
            Step::Read(ps) => ps.iter().for_each(|&p| reach[s][p] = true),
            Step::Match => matchable[s] = true,
            _ => {}
        }
    }
    loop {
        let mut changed = false;
        for s in (0..n).rev() {
            let succ: &[u32] = match &steps[s] {
                Step::Alts(a) => a,
                Step::Capture { next, .. } | Step::Look { next, .. } => std::slice::from_ref(next),
                _ => continue,
            };
            for &t in succ {
                let t = t as usize;
                if t == s {
                    continue;
                }
                let src = reach[t].clone();
                for (d, &v) in reach[s].iter_mut().zip(&src) {
                    if v && !*d {
                        *d = true;
                        changed = true;
                    }
                }
                if matchable[t] && !matchable[s] {
                    matchable[s] = true;
                    changed = true;
                }
            }
        }
        if !changed {
            return (reach, matchable);
        }
    }
}

/// A compiled bit-set automaton.
#[derive(Clone, Debug)]
pub(crate) struct BitSet {
    /// Number of positions.
    pub m: usize,
    /// Number of input units: 256 bytes, the symbols of `alphabet`, or
    /// 256 bytes and the symbols of `lead`.
    pub units: usize,
    /// The positions that read each unit.
    pub masks: Vec<Vec<bool>>,
    /// The closure of the start.
    pub start: Closures,
    /// The closure after each position consumes its unit.
    pub after: Vec<Closures>,
    /// Classes per side of an offset; 1 when there are no assertions.
    /// Class 0 is the edge of the haystack.
    pub nclass: usize,
    /// The class of each unit, as the unit before or after an offset. With
    /// `decoded`, only the ASCII bytes have a class here.
    pub class: Vec<u8>,
    /// Over bytes with Unicode word assertions: the classes of a side that
    /// does not end in an ASCII byte come from decoding.
    pub decoded: Option<Decoded>,
    /// The class of an offset inside a valid UTF-8 sequence, on each side.
    pub inside: Option<u8>,
    /// Slots that a capture search tracks, group 0 included.
    pub slots: usize,
    /// Over code points: the alphabet of the units.
    pub alphabet: Option<Alphabet>,
    /// Over bytes and code points: the alphabet of the units from 256.
    pub lead: Option<Alphabet>,
    /// The walk: one step for each NFA state.
    pub steps: Vec<Step>,
    /// The step where a match starts.
    pub entry: u32,
    /// The step after each position consumes its unit.
    pub next_of: Vec<u32>,
    /// The positions each step reaches without input, assertions ignored.
    pub reach: Vec<Vec<bool>>,
    /// Whether each step reaches Match without input, assertions ignored.
    pub matchable: Vec<bool>,
}

impl BitSet {
    /// Builds the automaton of `nfa` over the units of `over`. `max_arms`
    /// bounds the arms of the walk and the rows of context-dependent
    /// exceptions.
    pub(crate) fn build(nfa: &Nfa, over: &Over<'_>, max_arms: usize) -> Result<Self, String> {
        let props = over.props();
        let units = over.units();
        let has_seq = nfa.states.iter().any(|s| matches!(s, State::Seq { .. }));
        let has_looks = has_seq || nfa.states.iter().any(|s| matches!(s, State::Look { .. }));
        let decode = props.is_none()
            && nfa
                .states
                .iter()
                .any(|s| matches!(s, State::Look { look, .. } if is_unicode_word(*look)));
        if (decode || has_seq) && !nfa.lineterm.is_ascii() {
            return Err(
                "a Unicode class or word boundary over bytes with a line terminator that is not ASCII"
                    .into(),
            );
        }

        let pos = positions(nfa, units);
        let m = pos.len();
        if m > MAX_POSITIONS {
            return Err(format!("{m} positions; the limit is {MAX_POSITIONS}"));
        }
        let mut pos_of: Vec<Vec<usize>> = vec![Vec::new(); nfa.states.len()];
        for (p, q) in pos.iter().enumerate() {
            pos_of[q.state as usize].push(p);
        }

        let mut classes = if has_looks {
            Classes::new(nfa, props, units, decode, has_seq)
        } else {
            Classes::one(units)
        };
        let mut matcher = LookMatcher::new();
        matcher.set_line_terminator(nfa.lineterm);
        let looks = Looks { props, matcher };
        classes.merge(&looks, &asserts(nfa));
        let nclass = classes.reps.len();
        let nctx = nclass * nclass;
        if nctx > MAX_CONTEXTS {
            return Err(format!("{nctx} contexts; the limit is {MAX_CONTEXTS}"));
        }
        let eps = Epsilon {
            nfa,
            pos_of,
            ctx_of: looks.contexts(nfa, &classes),
            m,
        };
        let id = eps.numbering(&pos, nctx - 1);
        let (masks, next_of) = masks(&pos, &id, units, over);
        let (start, after) = eps.closures(&id, &next_of, nctx);
        let rows: usize = after
            .iter()
            .filter(|a| a.sets.len() > 1)
            .map(|a| a.sets.len())
            .sum();
        if rows > max_arms {
            return Err(format!(
                "{rows} context-dependent closures; the limit is {max_arms} (dfa_code_max_arms)"
            ));
        }

        let all = if nctx == 64 {
            u64::MAX
        } else {
            (1u64 << nctx) - 1
        };
        let steps = eps.walk(&id, all);
        let arms = steps.iter().filter(|s| !matches!(s, Step::Fail)).count();
        if arms > max_arms {
            return Err(format!(
                "the walk has {arms} states; the limit is {max_arms} (dfa_code_max_arms)"
            ));
        }
        let (reach, matchable) = reach(&steps, m);
        let Classes {
            class,
            decoded,
            inside,
            ..
        } = classes;
        Ok(Self {
            m,
            units,
            masks,
            start,
            after,
            nclass,
            class,
            decoded,
            inside,
            slots: nfa.slots,
            alphabet: over.alphabet().cloned(),
            lead: over.lead().cloned(),
            steps,
            entry: nfa.start,
            next_of,
            reach,
            matchable,
        })
    }

    /// Words of state: one or more, for a pattern that reads no input.
    #[must_use]
    pub(crate) fn words(&self) -> usize {
        self.m.div_ceil(64).max(1)
    }

    /// Number of contexts.
    #[must_use]
    pub(crate) const fn contexts(&self) -> usize {
        self.nclass * self.nclass
    }

    /// One line for `explain`.
    #[must_use]
    pub(crate) fn describe(&self) -> String {
        let dep = self.after.iter().filter(|c| c.sets.len() > 1).count();
        format!(
            "{} positions over {}, {} contexts, {} positions whose closure depends on the context",
            self.m,
            match (&self.alphabet, &self.lead, &self.decoded) {
                (Some(_), _, _) => "code points",
                (None, Some(_), Some(_)) => "bytes and code points with decoded word boundaries",
                (None, Some(_), None) => "bytes and code points",
                (None, None, Some(_)) => "bytes with decoded word boundaries",
                (None, None, None) => "bytes",
            },
            self.contexts(),
            dep
        )
    }
}
