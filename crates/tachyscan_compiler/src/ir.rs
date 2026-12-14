//! The semantic IR: a prioritized Thompson NFA with capture slots and
//! look-around, converted from `regex_automata::nfa::thompson::NFA`.

use regex_automata::nfa::thompson::{self, State as RaState};
use regex_automata::util::look::Look;

/// One state. Targets index into [`Nfa::states`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum State {
    Range {
        lo: u8,
        hi: u8,
        next: u32,
    },
    Sparse {
        trans: Vec<(u8, u8, u32)>,
    },
    /// In the bit-set automaton of a byte matcher: reads the first byte of
    /// a valid UTF-8 sequence, by the symbol of its code point.
    Sym {
        trans: Vec<(u8, u8, u32)>,
    },
    Look {
        look: Look,
        next: u32,
    },
    /// In the bit-set automaton of a byte matcher: goes on when the offset
    /// is inside a valid UTF-8 sequence (`inside`), or when it is not.
    Seq {
        inside: bool,
        next: u32,
    },
    Union {
        alts: Vec<u32>,
    },
    Split {
        first: u32,
        second: u32,
    },
    Capture {
        slot: u32,
        next: u32,
    },
    Fail,
    Match,
}

/// A single-pattern program reachable from the anchored start.
#[derive(Clone, Debug)]
pub(crate) struct Nfa {
    pub states: Vec<State>,
    pub start: u32,
    pub slots: usize,
    pub lineterm: u8,
    pub always_anchored: bool,
}

impl Nfa {
    /// Converts the reachable part of a `regex-automata` NFA, numbering
    /// states in depth-first order from the anchored start.
    #[must_use]
    pub(crate) fn from_thompson(nfa: &thompson::NFA, lineterm: u8) -> Self {
        let start = nfa.start_anchored();
        let mut map = vec![u32::MAX; nfa.states().len()];
        let mut order = Vec::new();
        let mut stack = vec![start];
        while let Some(sid) = stack.pop() {
            if map[sid.as_usize()] != u32::MAX {
                continue;
            }
            map[sid.as_usize()] = crate::num::narrow(order.len());
            order.push(sid);
            let mut succ = Vec::new();
            match nfa.state(sid) {
                RaState::ByteRange { trans } => succ.push(trans.next),
                RaState::Sparse(s) => succ.extend(s.transitions.iter().map(|t| t.next)),
                RaState::Dense(d) => {
                    succ.extend(d.transitions.iter().copied().filter(|n| n.as_usize() != 0));
                }
                RaState::Look { next, .. } | RaState::Capture { next, .. } => succ.push(*next),
                RaState::Union { alternates } => succ.extend(alternates.iter().copied()),
                RaState::BinaryUnion { alt1, alt2 } => {
                    succ.push(*alt1);
                    succ.push(*alt2);
                }
                RaState::Fail | RaState::Match { .. } => {}
            }
            for s in succ.into_iter().rev() {
                stack.push(s);
            }
        }
        let m = |s: regex_automata::util::primitives::StateID| map[s.as_usize()];
        let mut states = Vec::with_capacity(order.len());
        for &sid in &order {
            states.push(match nfa.state(sid) {
                RaState::ByteRange { trans } => State::Range {
                    lo: trans.start,
                    hi: trans.end,
                    next: m(trans.next),
                },
                RaState::Sparse(s) => State::Sparse {
                    trans: s
                        .transitions
                        .iter()
                        .map(|t| (t.start, t.end, m(t.next)))
                        .collect(),
                },
                RaState::Dense(d) => {
                    let mut trans: Vec<(u8, u8, u32)> = Vec::new();
                    for (b, n) in (0..=u8::MAX).zip(&d.transitions) {
                        if n.as_usize() == 0 {
                            continue;
                        }
                        match trans.last_mut() {
                            Some(last) if last.2 == m(*n) && last.1 as usize + 1 == b as usize => {
                                last.1 = b;
                            }
                            _ => trans.push((b, b, m(*n))),
                        }
                    }
                    State::Sparse { trans }
                }
                RaState::Look { look, next } => State::Look {
                    look: *look,
                    next: m(*next),
                },
                RaState::Union { alternates } => State::Union {
                    alts: alternates.iter().map(|&a| m(a)).collect(),
                },
                RaState::BinaryUnion { alt1, alt2 } => State::Split {
                    first: m(*alt1),
                    second: m(*alt2),
                },
                RaState::Capture { next, slot, .. } => State::Capture {
                    slot: crate::num::narrow(slot.as_usize()),
                    next: m(*next),
                },
                RaState::Fail => State::Fail,
                RaState::Match { .. } => State::Match,
            });
        }
        Self {
            states,
            start: 0,
            slots: nfa.group_info().slot_len(),
            lineterm,
            always_anchored: nfa.is_always_start_anchored(),
        }
    }

    /// True when a Unicode word-boundary assertion appears.
    #[must_use]
    pub(crate) fn has_unicode_word_boundary(&self) -> bool {
        self.states
            .iter()
            .any(|s| matches!(s, State::Look { look, .. } if is_unicode_word(*look)))
    }
}

/// True for the Unicode word-boundary assertions.
#[must_use]
pub(crate) const fn is_unicode_word(look: Look) -> bool {
    matches!(
        look,
        Look::WordUnicode
            | Look::WordUnicodeNegate
            | Look::WordStartUnicode
            | Look::WordEndUnicode
            | Look::WordStartHalfUnicode
            | Look::WordEndHalfUnicode
    )
}
