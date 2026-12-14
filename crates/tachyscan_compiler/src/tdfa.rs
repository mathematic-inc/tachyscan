//! Tagged DFA (TDFA) capture recovery for patterns that are not one-pass.
//!
//! Captures run after the forward and reverse DFAs have found the
//! leftmost-first span `[start, end)`. The TDFA walks the span once and
//! writes the capture slots of the leftmost-first path, as `regex`'s Pike
//! VM anchored at `start` would.
//!
//! A TDFA state is an ordered list of NFA states, highest priority first,
//! and for each one the register that holds each capture tag. A transition
//! computes the ordered epsilon closure at the current offset,
//! steps over the byte, and assigns registers: a tag written on the path
//! gets the current offset, every other tag keeps the register it had.
//! Registers are numbered in order of first use, so two states that differ
//! only in register names are one state (Laurikari 2000; Trofimov 2017, for
//! the leftmost-greedy order of Perl-style captures).
//!
//! The end is known, so the walk needs no match handling while it runs. At
//! `end`, the first `Match` in closure order is the match that the Pike VM
//! reports: a thread that the Pike VM stops after an earlier, shorter match
//! has lower priority than every thread that survives, so it never comes
//! first in the order and never takes a state from a survivor.
//!
//! The closure is computed when the next byte is known, so an assertion
//! reads the byte before and the byte after the offset. Each state records
//! what the byte before the offset says to the assertions. Over bytes, a
//! Unicode word boundary reads more than one byte, so a TDFA over bytes
//! does not apply to it. A TDFA over the code-point symbols of `cp` reads
//! one symbol on each side and decides every assertion.

use std::collections::HashMap;

use regex_automata::util::look::{Look, LookMatcher};

use crate::ir::{Nfa, State};
use crate::num::narrow;

/// Where a register gets its new value in a transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Src {
    /// The offset of the byte that the transition reads.
    Pos,
    /// The register of this index before the transition.
    Reg(u16),
}

/// The value of one slot at the end of a match.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Out {
    /// The group did not take part.
    Unset,
    /// The end offset.
    Pos,
    /// The value of a register.
    Reg(u16),
}

/// A transition: the next state and its register assignments. The
/// assignments are parallel: each reads the registers before the step.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Trans {
    pub next: u32,
    pub ops: Vec<(u16, Src)>,
}

/// One state.
#[derive(Clone, Debug)]
pub(crate) struct TState {
    /// One entry for each byte class; `None` when no thread survives.
    pub trans: Vec<Option<Trans>>,
    /// Slot values for slots 2.. at the end of the span, for each class of
    /// the byte after it; the last entry is for the end of the haystack.
    /// `None` when no thread matches there.
    pub finals: Vec<Option<Vec<Out>>>,
}

/// A tagged DFA.
#[derive(Clone, Debug)]
pub(crate) struct Tdfa {
    /// Byte classes as inclusive ranges, in order, covering 0..=255.
    pub classes: Vec<(u8, u8)>,
    /// The start state when the span starts at offset 0.
    pub start_none: u32,
    /// The start state for each class of the byte before the span.
    pub start_by_class: Vec<u32>,
    pub states: Vec<TState>,
    /// Registers that the largest state uses.
    pub regs: usize,
    /// Capture slots, group 0 included.
    pub slots: usize,
    /// For a TDFA over code points: the symbols, which the classes then
    /// hold one each.
    pub alphabet: Option<crate::cp::Alphabet>,
}

/// A tag's value inside one state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Val {
    /// No path from this NFA state reads the tag before it writes it.
    Dead,
    Unset,
    Reg(u16),
}

/// A tag's value while a transition is computed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tmp {
    Dead,
    Unset,
    Old(u16),
    Pos,
}

/// An NFA state and the value of each tag in it.
type Config<V> = (u32, Vec<V>);

/// What makes one TDFA state.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    /// A representative of the byte before the offset, or `None` at offset 0.
    before: Option<u8>,
    configs: Vec<Config<Val>>,
}

impl Key {
    /// The number of registers that the configs read.
    fn regs(&self) -> usize {
        self.configs
            .iter()
            .flat_map(|c| &c.1)
            .filter_map(|v| match v {
                Val::Reg(r) => Some(usize::from(*r) + 1),
                _ => None,
            })
            .max()
            .unwrap_or(0)
    }
}

/// The keys of the TDFA states, numbered in order of discovery.
#[derive(Default)]
struct Keys {
    ids: HashMap<Key, u32>,
    keys: Vec<Key>,
}

impl Keys {
    /// The number of `k`, which is new when `k` is.
    fn intern(&mut self, k: Key) -> u32 {
        let keys = &mut self.keys;
        *self.ids.entry(k.clone()).or_insert_with(|| {
            keys.push(k);
            narrow::<u32, _>(keys.len()) - 1
        })
    }
}

impl Tdfa {
    /// Builds a TDFA or explains why it does not apply.
    pub(crate) fn build(nfa: &Nfa, max_states: usize, max_ops: usize) -> Result<Self, String> {
        if nfa.has_unicode_word_boundary() {
            return Err("a Unicode word boundary reads more than one byte".into());
        }
        let ntags = nfa.slots.saturating_sub(2);
        let b = Builder::new(nfa, ntags, None);
        b.run(max_states, max_ops)
    }

    /// Builds a TDFA over the symbols of `alphabet` from an NFA whose bytes
    /// are symbols (`cp::CpNfa::to_ir`); `props` holds what each symbol
    /// says to the assertions.
    pub(crate) fn build_symbols(
        nfa: &Nfa,
        alphabet: &crate::cp::Alphabet,
        props: Vec<u8>,
        max_states: usize,
        max_ops: usize,
    ) -> Result<Self, String> {
        if alphabet.invalid.is_some() && nfa.has_unicode_word_boundary() {
            // The DFAs over code points quit there for the same reason
            // (`cp::build`).
            return Err(
                "next to invalid UTF-8, `regex` decodes a Unicode word boundary with `decode_last`, which only the bit-set walk does"
                    .into(),
            );
        }
        let ntags = nfa.slots.saturating_sub(2);
        let b = Builder::new(nfa, ntags, Some(props));
        let mut t = b.run(max_states, max_ops)?;
        t.alphabet = Some(alphabet.clone());
        Ok(t)
    }
}

/// What the assertions of an NFA read in the bytes around an offset.
#[derive(Clone, Copy, Default)]
struct Reads {
    /// An ASCII word boundary reads whether a byte is a word byte.
    word: bool,
    /// `(?m)^` and `(?m)$` read the line terminator.
    lf: bool,
    /// `(?mR)^` and `(?mR)$` read `\r` and `\n`.
    crlf: bool,
}

impl Reads {
    /// `None` when the NFA has no assertion.
    fn of(nfa: &Nfa) -> Option<Self> {
        let mut reads = None;
        for s in &nfa.states {
            if let State::Look { look, .. } = s {
                let r: &mut Self = reads.get_or_insert_default();
                match look {
                    Look::Start | Look::End => {}
                    Look::StartLF | Look::EndLF => r.lf = true,
                    Look::StartCRLF | Look::EndCRLF => r.crlf = true,
                    _ => r.word = true,
                }
            }
        }
        reads
    }
}

struct Builder<'a> {
    nfa: &'a Nfa,
    ntags: usize,
    live: Live,
    reads: Option<Reads>,
    lookm: LookMatcher,
    classes: Vec<(u8, u8)>,
    /// Over symbols: what each symbol says to the assertions.
    props: Option<Vec<u8>>,
}

impl<'a> Builder<'a> {
    fn new(nfa: &'a Nfa, ntags: usize, props: Option<Vec<u8>>) -> Self {
        let reads = Reads::of(nfa);
        let mut lookm = LookMatcher::new();
        lookm.set_line_terminator(nfa.lineterm);
        let mut b = Builder {
            nfa,
            ntags,
            live: liveness(nfa, ntags),
            reads,
            lookm,
            classes: Vec::new(),
            props,
        };
        b.classes = b.byte_classes();
        b
    }

    /// Classes in which every byte has the same NFA transitions and, with
    /// assertions, the same meaning to them before and after an offset.
    fn byte_classes(&self) -> Vec<(u8, u8)> {
        if let Some(p) = &self.props {
            return (0..=u8::MAX).take(p.len()).map(|c| (c, c)).collect();
        }
        let mut cut = [false; 257];
        cut[0] = true;
        cut[256] = true;
        let mut range = |lo: u8, hi: u8| {
            cut[lo as usize] = true;
            cut[hi as usize + 1] = true;
        };
        for s in &self.nfa.states {
            match s {
                State::Range { lo, hi, .. } => range(*lo, *hi),
                State::Sparse { trans } => trans.iter().for_each(|&(lo, hi, _)| range(lo, hi)),
                _ => {}
            }
        }
        let r = self.reads.unwrap_or_default();
        if r.lf {
            range(self.nfa.lineterm, self.nfa.lineterm);
        }
        if r.crlf {
            range(b'\n', b'\n');
            range(b'\r', b'\r');
        }
        if r.word {
            range(b'_', b'_');
            range(b'0', b'9');
            range(b'A', b'Z');
            range(b'a', b'z');
        }
        let mut out = Vec::new();
        let mut lo = 0usize;
        for (i, _) in cut.iter().enumerate().skip(1).filter(|c| *c.1) {
            out.push((narrow(lo), narrow(i - 1)));
            lo = i;
        }
        out
    }

    /// The representative of `b` as the byte before an offset: the first
    /// byte that every assertion of the NFA treats the same way. With only
    /// `\A` and `\z`, every byte is the same, so a loop keeps its state.
    fn before(&self, b: u8) -> Option<u8> {
        let r = self.reads?;
        if let Some(p) = &self.props {
            return (0..=u8::MAX)
                .take(p.len())
                .find(|&r| p[r as usize] == p[b as usize]);
        }
        let sig = |b: u8| {
            (
                r.word && (b.is_ascii_alphanumeric() || b == b'_'),
                r.crlf && b == b'\n',
                r.crlf && b == b'\r',
                r.lf && b == self.nfa.lineterm,
            )
        };
        (0..=255u8).find(|&r| sig(r) == sig(b))
    }

    fn look(&self, look: Look, before: Option<u8>, after: Option<u8>) -> bool {
        if let Some(p) = &self.props {
            let at = |c: Option<u8>| c.map(|c| p[c as usize]);
            return crate::cp::ir_look_holds(look, at(before), at(after));
        }
        let hay: Vec<u8> = before.into_iter().chain(after).collect();
        self.lookm
            .matches(look, &hay, usize::from(before.is_some()))
    }

    /// The ordered epsilon closure of `configs` at one offset. Returns the
    /// byte-consuming states with their tag values, and the tag values of
    /// the first path that reaches `Match`.
    fn closure(
        &self,
        configs: &[Config<Val>],
        before: Option<u8>,
        after: Option<u8>,
    ) -> (Vec<Config<Tmp>>, Option<Vec<Tmp>>) {
        let mut seen = vec![false; self.nfa.states.len()];
        let mut out = Vec::new();
        let mut matched = None;
        let mut stack: Vec<Config<Tmp>> = Vec::new();
        for (q, vals) in configs {
            let vals = vals
                .iter()
                .map(|v| match v {
                    Val::Dead => Tmp::Dead,
                    Val::Unset => Tmp::Unset,
                    Val::Reg(r) => Tmp::Old(*r),
                })
                .collect();
            stack.push((*q, vals));
            while let Some((s, vals)) = stack.pop() {
                if std::mem::replace(&mut seen[s as usize], true) {
                    continue;
                }
                match &self.nfa.states[s as usize] {
                    State::Range { .. } | State::Sparse { .. } => out.push((s, vals)),
                    State::Look { look, next } => {
                        if self.look(*look, before, after) {
                            stack.push((*next, vals));
                        }
                    }
                    State::Union { alts } => {
                        for &a in alts.iter().rev() {
                            stack.push((a, vals.clone()));
                        }
                    }
                    State::Split { first, second } => {
                        stack.push((*second, vals.clone()));
                        stack.push((*first, vals));
                    }
                    State::Capture { slot, next } => {
                        let mut vals = vals;
                        if let Some(t) = (*slot as usize).checked_sub(2) {
                            vals[t] = Tmp::Pos;
                        }
                        stack.push((*next, vals));
                    }
                    State::Fail => {}
                    State::Sym { .. } | State::Seq { .. } => unreachable!(
                        "only the bit-set automaton of a byte matcher reads code points"
                    ),
                    State::Match => {
                        if matched.is_none() {
                            matched = Some(vals);
                        }
                    }
                }
            }
        }
        (out, matched)
    }

    fn next_of(&self, s: u32, b: u8) -> Option<u32> {
        match &self.nfa.states[s as usize] {
            State::Range { lo, hi, next } => (*lo <= b && b <= *hi).then_some(*next),
            State::Sparse { trans } => trans
                .iter()
                .find(|&&(lo, hi, _)| lo <= b && b <= hi)
                .map(|t| t.2),
            _ => None,
        }
    }

    /// Kills dead tags, numbers registers in order of first use, and
    /// returns the canonical configs with the assignments that fill them.
    /// Each tag that the step writes gets a register of its own, shared
    /// only by the configs that write that tag. One register for all of
    /// them would make two tags of an empty group share it to the end, and
    /// each group that can be empty would double the states, as in
    /// `([^;]*);([^;]*);([^;]*)`.
    fn canon(&self, raw: Vec<Config<Tmp>>) -> (Vec<Config<Val>>, Vec<(u16, Src)>) {
        let mut srcs: Vec<(Src, Option<usize>)> = Vec::new();
        let mut configs = Vec::with_capacity(raw.len());
        for (q, vals) in raw {
            let vals = vals
                .into_iter()
                .enumerate()
                .map(|(t, v)| {
                    if !self.live.has(q, t) {
                        return Val::Dead;
                    }
                    let src = match v {
                        Tmp::Dead => unreachable!("a live tag reads a dead value"),
                        Tmp::Unset => return Val::Unset,
                        Tmp::Old(r) => (Src::Reg(r), None),
                        Tmp::Pos => (Src::Pos, Some(t)),
                    };
                    let j = srcs.iter().position(|&s| s == src).unwrap_or_else(|| {
                        srcs.push(src);
                        srcs.len() - 1
                    });
                    Val::Reg(narrow(j))
                })
                .collect();
            configs.push((q, vals));
        }
        let ops = srcs
            .into_iter()
            .enumerate()
            .map(|(j, (s, _))| (narrow(j), s))
            .filter(|&(j, s)| s != Src::Reg(j))
            .collect();
        (configs, ops)
    }

    fn out(vals: Vec<Tmp>) -> Vec<Out> {
        vals.into_iter()
            .map(|t| match t {
                Tmp::Unset => Out::Unset,
                Tmp::Pos => Out::Pos,
                Tmp::Old(r) => Out::Reg(r),
                Tmp::Dead => unreachable!("every tag is live at the match"),
            })
            .collect()
    }

    /// The configs of a start state: each live tag unset.
    fn start_configs(&self) -> Vec<Config<Val>> {
        let vals = (0..self.ntags)
            .map(|t| {
                if self.live.has(self.nfa.start, t) {
                    Val::Unset
                } else {
                    Val::Dead
                }
            })
            .collect();
        vec![(self.nfa.start, vals)]
    }

    /// The state of `key`: a transition for each class, and a final output
    /// for each class and for the end of the haystack. `ops` counts the
    /// register assignments of all states.
    fn state(
        &self,
        key: &Key,
        keys: &mut Keys,
        ops: &mut usize,
        max_ops: usize,
    ) -> Result<TState, String> {
        let mut trans = Vec::with_capacity(self.classes.len());
        let mut finals = Vec::with_capacity(self.classes.len() + 1);
        for &(b, _) in &self.classes {
            let (consuming, matched) = self.closure(&key.configs, key.before, Some(b));
            finals.push(matched.map(Self::out));
            let mut seen = vec![false; self.nfa.states.len()];
            let mut raw = Vec::new();
            for (s, vals) in consuming {
                if let Some(n) = self.next_of(s, b) {
                    if !std::mem::replace(&mut seen[n as usize], true) {
                        raw.push((n, vals));
                    }
                }
            }
            if raw.is_empty() {
                trans.push(None);
                continue;
            }
            let (configs, assignments) = self.canon(raw);
            *ops += assignments.len();
            if *ops > max_ops {
                return Err(format!(
                    "more than {max_ops} register assignments (tdfa_max_ops)"
                ));
            }
            let next = keys.intern(Key {
                before: self.before(b),
                configs,
            });
            trans.push(Some(Trans {
                next,
                ops: assignments,
            }));
        }
        finals.push(
            self.closure(&key.configs, key.before, None)
                .1
                .map(Self::out),
        );
        Ok(TState { trans, finals })
    }

    fn run(self, max_states: usize, max_ops: usize) -> Result<Tdfa, String> {
        let mut keys = Keys::default();
        let start_none = keys.intern(Key {
            before: None,
            configs: self.start_configs(),
        });
        let start_by_class = self
            .classes
            .iter()
            .map(|&(lo, _)| {
                keys.intern(Key {
                    before: self.before(lo),
                    configs: self.start_configs(),
                })
            })
            .collect();
        let mut states = Vec::new();
        let (mut ops, mut regs) = (0, 0);
        while let Some(key) = keys.keys.get(states.len()).cloned() {
            if keys.keys.len() > max_states {
                return Err(format!(
                    "more than {max_states} TDFA states (tdfa_max_states)"
                ));
            }
            regs = regs.max(key.regs());
            states.push(self.state(&key, &mut keys, &mut ops, max_ops)?);
        }
        Ok(Tdfa {
            classes: self.classes,
            start_none,
            start_by_class,
            states,
            regs,
            slots: self.nfa.slots,
            alphabet: None,
        })
    }
}

/// For each NFA state, the tags (slots 2.., one bit each) that some path
/// to `Match` reads before it writes them.
struct Live {
    /// Words for each state.
    words: usize,
    bits: Vec<u64>,
}

impl Live {
    fn has(&self, q: u32, t: usize) -> bool {
        self.bits[q as usize * self.words + t / 64] >> (t % 64) & 1 == 1
    }
}

fn liveness(nfa: &Nfa, ntags: usize) -> Live {
    let words = ntags.div_ceil(64).max(1);
    let all: Vec<u64> = (0..words)
        .map(|w| match ntags.saturating_sub(w * 64) {
            0 => 0,
            n if n >= 64 => u64::MAX,
            n => u64::MAX >> (64 - n),
        })
        .collect();
    let mut bits = vec![0u64; nfa.states.len() * words];
    let mut v = vec![0u64; words];
    loop {
        let mut changed = false;
        for (i, s) in nfa.states.iter().enumerate() {
            v.fill(0);
            let mut or = |n: &u32| {
                let n = *n as usize * words;
                for (x, y) in v.iter_mut().zip(&bits[n..n + words]) {
                    *x |= y;
                }
            };
            match s {
                State::Match => v.copy_from_slice(&all),
                State::Fail => {}
                State::Sym { .. } | State::Seq { .. } => {
                    unreachable!("only the bit-set automaton of a byte matcher reads code points")
                }
                State::Range { next, .. } | State::Look { next, .. } => or(next),
                State::Sparse { trans } => trans.iter().for_each(|t| or(&t.2)),
                State::Union { alts } => alts.iter().for_each(&mut or),
                State::Split { first, second } => {
                    or(first);
                    or(second);
                }
                State::Capture { slot, next } => {
                    or(next);
                    if let Some(t) = (*slot as usize).checked_sub(2) {
                        v[t / 64] &= !(1u64 << (t % 64));
                    }
                }
            }
            let row = &mut bits[i * words..(i + 1) * words];
            if row != v.as_slice() {
                row.copy_from_slice(&v);
                changed = true;
            }
        }
        if !changed {
            return Live { words, bits };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::{Kind, Options};

    fn tdfa(p: &str) -> Result<Tdfa, String> {
        let c = crate::plan::compile(p, &Options::new(Kind::Text)).map_err(|e| e.message)?;
        Tdfa::build(&c.main.nfa, 1024, 1 << 16)
    }

    #[test]
    fn builds_for_ambiguous_patterns() {
        for p in [
            r"(a*)(a*)",
            r"(a|ab)(c|bcd)(d*)",
            r"(?-u:(\w+)@(\w+)\.com)",
            r"(?m)^([a-z_]+)\s*=\s*(.*?)\s*$",
        ] {
            let t = tdfa(p).unwrap();
            assert!(t.states.len() < 64, "{p}: {} states", t.states.len());
        }
        // Unicode classes give one state for each node of their UTF-8 trie.
        assert!(tdfa(r"(\w+)@(\w+)\.com").unwrap().states.len() < 1024);
    }

    #[test]
    fn groups_that_can_be_empty_add_states_one_by_one() {
        // Two tags of an empty group in one register would make 2^n states
        // for n such groups.
        let fields = |n: usize| format!("^([YN]){}$", ";([a-z]*)".repeat(n));
        let (four, eight) = (tdfa(&fields(4)).unwrap(), tdfa(&fields(8)).unwrap());
        assert!(
            eight.states.len() < 2 * four.states.len(),
            "{} and {} states",
            four.states.len(),
            eight.states.len()
        );
    }

    #[test]
    fn tracks_more_than_64_tags() {
        let p: Vec<String> = (0..40).map(|i| format!("(x{i}+)(y)?")).collect();
        let t = tdfa(&p.join("|")).unwrap();
        assert_eq!(t.slots, 162);
    }

    #[test]
    fn rejects_unicode_word_boundaries() {
        assert!(tdfa(r"\b(\w+)\b").is_err());
    }
}
