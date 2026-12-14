//! DFAs over bytes.

use super::{
    cp_start_match, format_ident, limit_guards, limit_tokens, quote, runs, stop_tokens, BTreeSet,
    Block, Dfa, Encoding, FwdForm, Ident, Literal, ToTokens, TokenStream,
};
use crate::num::narrow;

/// What a forward search does besides its walk.
pub(super) struct FwdSearch<'a> {
    /// Jump out of self-loops (`accel`).
    pub(super) accelerate: bool,
    /// The prefilter for unanchored searches from a start state.
    pub(super) pre: Option<&'a Ident>,
    /// How the DFA steps (`Program::fwd_form`).
    pub(super) form: FwdForm,
    /// The parameters that the search takes and writes.
    pub(super) writes: Writes,
}

/// The parameters that a forward search takes and writes.
#[derive(Clone, Copy)]
pub(super) struct Writes {
    /// Take `stop: &mut usize` and write where the search stopped.
    pub(super) stop: bool,
    /// Take `left: &mut usize` and write where the scan left its start
    /// states: the start of the match (`Dfa::starts_where_scan_leaves`).
    pub(super) left: bool,
    /// Take `memo: &mut SearchState` and skip the path of its last loop
    /// (`SearchState::repeats`). Only the loop over DFA code reads it.
    pub(super) memo: bool,
}

/// The parameter and the store of `FwdSearch::left`.
pub(super) fn left_tokens(left: bool) -> (TokenStream, Option<TokenStream>) {
    if left {
        (quote!(, left: &mut usize), Some(quote!(*left = at;)))
    } else {
        (quote!(), None)
    }
}

/// The parameter, the start and the store of `Writes::memo`: the loop
/// that the scan left last, which the iterator keeps.
fn memo_tokens(k: &TokenStream, memo: bool) -> (TokenStream, TokenStream, TokenStream) {
    if !memo {
        return (quote!(), quote!(), quote!());
    }
    (
        quote!(, memo: &mut #k::__private::imp::SearchState),
        quote!(let mut rec: (u32, usize, usize) = (u32::MAX, 0, 0);),
        quote! {
            if !anchored && !earliest && rec.0 != u32::MAX && mat.is_none_or(|m| m < rec.1) {
                memo.record_loop(rec.0, rec.1, rec.2);
            }
        },
    )
}

pub(super) fn int_ty(d: &Dfa) -> TokenStream {
    if d.width() == 1 {
        quote!(u8)
    } else {
        quote!(u16)
    }
}

pub(super) fn lit_state(d: &Dfa, s: u32) -> Literal {
    if d.width() == 1 {
        Literal::u8_suffixed(narrow(s))
    } else {
        Literal::u16_suffixed(narrow(s))
    }
}

pub(super) fn byte_pat(lo: u8, hi: u8) -> TokenStream {
    range_pat(&byte_lit(lo), &byte_lit(hi), lo == hi)
}

/// A pattern for the symbols `lo..=hi` of a code-point alphabet.
pub(super) fn sym_pat(lo: u8, hi: u8) -> TokenStream {
    range_pat(
        &Literal::u8_suffixed(lo),
        &Literal::u8_suffixed(hi),
        lo == hi,
    )
}

fn range_pat(l: &Literal, h: &Literal, one: bool) -> TokenStream {
    if one {
        quote!(#l)
    } else {
        quote!(#l..=#h)
    }
}

/// `b'a'` for a printable ASCII byte, else a number.
pub(super) fn byte_lit(b: u8) -> Literal {
    if b.is_ascii_graphic() || b == b' ' {
        Literal::byte_character(b)
    } else {
        Literal::u8_unsuffixed(b)
    }
}

/// Whether the start state depends on what is before the search.
pub(super) fn reads_lb(starts: &[u32]) -> bool {
    starts.iter().any(|&s| s != starts[0])
}

/// A `match` from the look-behind byte (`lb`, `None` at offset 0) to a
/// start state.
pub(super) fn start_match(d: &Dfa, starts: &[u32]) -> TokenStream {
    start_match_with(starts, |s| lit_state(d, s))
}

/// `start_match` with the literal of each state from `lit`.
pub(super) fn start_match_with(starts: &[u32], lit: impl Fn(u32) -> Literal) -> TokenStream {
    let none = lit(starts[256]);
    let first = starts[0];
    if starts[..=256].iter().all(|&state| state == first) {
        return quote!(#none);
    }
    if starts[..256].iter().all(|&state| state == first) {
        let f = lit(first);
        return quote!(match lb { ::core::option::Option::None => #none, ::core::option::Option::Some(_) => #f });
    }
    let mut arms = Vec::new();
    let mut byte = 0usize;
    while byte < 256 {
        let state = starts[byte];
        let mut last = byte;
        while last + 1 < 256 && starts[last + 1] == state {
            last += 1;
        }
        let p = byte_pat(narrow(byte), narrow(last));
        let target = lit(state);
        arms.push(quote!(::core::option::Option::Some(#p) => #target));
        byte = last + 1;
    }
    quote!(match lb { ::core::option::Option::None => #none, #(#arms,)* })
}

/// How a forward search jumps out of the self-loop of a state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Accel {
    /// `memchr` finds the next of at most three bytes that leave.
    Memchr(Vec<u8>),
    /// A SIMD search finds the next byte of a set (`byteset::ByteSet`):
    /// the bytes that leave, and over code points maybe every byte from
    /// 0x80 (`accel`).
    Set {
        /// The bytes below 0x80.
        lo: [u8; 16],
        /// The bytes from 0x80.
        hi: [u8; 16],
    },
}

impl Accel {
    /// The jump to the next of `exits`, the bytes that leave a self-loop,
    /// when their share of typical haystacks is small enough that it costs
    /// less than the `steps` that it replaces (`share::skips`): `memchr`
    /// for at most three bytes, else a set search.
    pub(super) fn to(exits: Vec<u8>, steps: Encoding) -> Option<Self> {
        if !crate::share::skips(exits.iter().copied(), steps) {
            return None;
        }
        if exits.len() <= 3 {
            return Some(Self::Memchr(exits));
        }
        let (mut lo, mut hi) = ([0u8; 16], [0u8; 16]);
        for b in exits {
            let t = if b < 0x80 { &mut lo } else { &mut hi };
            t[usize::from(b & 0xF)] |= 1 << ((b >> 4) & 7);
        }
        Some(Self::Set { lo, hi })
    }
}

/// How a forward search jumps out of the self-loop of state `s`, in place
/// of the `steps` of the DFA, if it does (`Accel::to`).
///
/// Over code points, the search looks for the first bytes of the code
/// points that leave (`Alphabet::first_bytes`): such a byte never occurs
/// inside the encoding of another code point. In a match state over a
/// haystack of bytes, the set also holds every byte from 0x80: the match
/// ends at the start of the last code point of the run, and only an
/// ASCII byte is sure to start one there.
#[must_use]
pub(crate) fn accel(d: &Dfa, s: u32, steps: Encoding) -> Option<Accel> {
    if s == 0 || Some(s) == d.quit {
        return None;
    }
    if let Some(a) = &d.alphabet {
        let mut exits = [false; 256];
        for c in d.units().filter(|&c| d.next(s, c) != s) {
            for b in a.first_bytes(c) {
                exits[usize::from(b)] = true;
            }
        }
        let ascii_runs = s <= d.max_match && a.invalid.is_some();
        return Accel::to(
            (0..=255u8)
                .filter(|&b| exits[usize::from(b)] || (ascii_runs && b >= 0x80))
                .collect(),
            steps,
        );
    }
    let stays = |b: u8| d.next(s, b) == s;
    let skips = skips_code_points(d, s);
    Accel::to(
        (0..=255u8)
            .filter(|&b| !(stays(b) || (skips && b >= 0x80)))
            .collect(),
        steps,
    )
}

/// The bytes from the first to the last.
type ByteRange = (u8, u8);

/// The well-formed UTF-8 sequences of two to four bytes: the lead bytes,
/// then the range of each continuation byte (The Unicode Standard, table
/// 3-7).
const UTF8_SEQUENCES: [(ByteRange, &[ByteRange]); 8] = [
    ((0xC2, 0xDF), &[(0x80, 0xBF)]),
    ((0xE0, 0xE0), &[(0xA0, 0xBF), (0x80, 0xBF)]),
    ((0xE1, 0xEC), &[(0x80, 0xBF), (0x80, 0xBF)]),
    ((0xED, 0xED), &[(0x80, 0x9F), (0x80, 0xBF)]),
    ((0xEE, 0xEF), &[(0x80, 0xBF), (0x80, 0xBF)]),
    ((0xF0, 0xF0), &[(0x90, 0xBF), (0x80, 0xBF), (0x80, 0xBF)]),
    ((0xF1, 0xF3), &[(0x80, 0xBF), (0x80, 0xBF), (0x80, 0xBF)]),
    ((0xF4, 0xF4), &[(0x80, 0x8F), (0x80, 0xBF), (0x80, 0xBF)]),
];

/// Whether a jump of a forward byte DFA out of state `s` can skip every
/// byte from 0x80, as the DFA over code points skips non-ASCII code
/// points. The haystack is valid UTF-8 (`Dfa::utf8`). Each state but a
/// start state is at the start of a code point: a search can start inside
/// a code point, but the pattern reads only well-formed sequences. From
/// `s`, each sequence must come back to `s`, through no match state: a
/// match ends only where the jump stops.
fn skips_code_points(d: &Dfa, s: u32) -> bool {
    if !d.utf8
        || s <= d.max_match
        || Some(s) == d.quit
        || d.start_unanchored.contains(&s)
        || d.start_anchored.contains(&s)
    {
        return false;
    }
    let inside = |t: &u32| *t > d.max_match && Some(*t) != d.quit;
    UTF8_SEQUENCES.iter().all(|(leads, rest)| {
        (leads.0..=leads.1).all(|lead| {
            let mut at = BTreeSet::from([d.next(s, lead)]);
            for &(first, last) in *rest {
                if !at.iter().all(inside) {
                    return false;
                }
                at = at
                    .iter()
                    .flat_map(|&t| (first..=last).map(move |c| d.next(t, c)))
                    .collect();
            }
            at == BTreeSet::from([s])
        })
    })
}

/// The offsets of a jump of `accel_jump`, and what it keeps.
pub(super) struct JumpStep<'a> {
    /// The offset after the byte or code point that stays in the loop.
    pub(super) from: TokenStream,
    /// The offset of the last step of the loop, from `p`, the offset of
    /// the next byte that can leave.
    pub(super) last: TokenStream,
    /// The result of the search, when the jump checks the iterator's last
    /// loop (`SearchState::repeats`) and keeps its own in `rec`.
    pub(super) memo: Option<&'a TokenStream>,
}

/// The jump of a forward search in state `s` out of its self-loop. `stays`
/// tests that the byte or code point at `at` keeps the state. A match
/// state marks the last step of the loop. An earliest search returns at
/// the first step, so it does not jump out of a match state. Only a state
/// that does not match reads and keeps the memo.
pub(super) fn accel_jump(
    lib: &TokenStream,
    dfa: &Dfa,
    state: u32,
    acc: &Accel,
    stays: TokenStream,
    step: &JumpStep<'_>,
) -> TokenStream {
    let JumpStep { from, last, memo } = step;
    let some = quote!(::core::option::Option::Some);
    let find = accel_find(lib, acc, from);
    let (cond, mark) = if state <= dfa.max_match {
        (quote!(!earliest && #stays), quote!(mat = #some(#last);))
    } else {
        (stays, quote!())
    };
    let (hit, rec) = match memo {
        Some(done) if state > dfa.max_match => (
            quote! {
                if !anchored && !earliest && memo.repeats(#state, at) {
                    return #done;
                }
            },
            quote!(rec = (#state, at, p);),
        ),
        _ => (quote!(), quote!()),
    };
    quote! {
        if #cond {
            #hit
            let p = #find;
            #mark
            #rec
            at = p;
            continue;
        }
    }
}

/// The offset of the first byte at or after `from` that leaves a self-loop
/// whose jump is `acc`, or `hay.len()`.
fn accel_find(lib: &TokenStream, acc: &Accel, from: &TokenStream) -> TokenStream {
    match acc {
        Accel::Memchr(exits) => {
            let mc = quote!(#lib::__private::memchr);
            let rest = quote!(&hay[#from..]);
            let found = match exits.as_slice() {
                [] => quote!(::core::option::Option::<usize>::None),
                [a] => quote!(#mc::memchr(#a, #rest)),
                [a, b] => quote!(#mc::memchr2(#a, #b, #rest)),
                [a, b, c] => quote!(#mc::memchr3(#a, #b, #c, #rest)),
                _ => unreachable!("at most three exits"),
            };
            quote! {
                match #found {
                    ::core::option::Option::Some(p) => #from + p,
                    ::core::option::Option::None => hay.len(),
                }
            }
        }
        Accel::Set { lo, hi } => {
            let (lo, hi) = (Literal::byte_string(lo), Literal::byte_string(hi));
            let bs = quote!(#lib::__private::byteset);
            quote! {{
                static SET: #bs::ByteSet = #bs::ByteSet { lo: *#lo, hi: *#hi };
                #bs::find(hay, #from, &SET)
            }}
        }
    }
}

/// The states of a forward table DFA that jump out of their self-loops.
///
/// The start states that do not match jump at the top of the loop, with no
/// prefilter (`table_jump_tokens`). Over bytes, the match states jump after
/// the step into them (`table_match_jump_tokens`): that step branches to
/// mark the match, so the other steps do not pay for the jump.
#[must_use]
pub(crate) fn table_jumps(d: &Dfa, prefilter: bool) -> Vec<(u32, Accel)> {
    let starts: BTreeSet<u32> = d.start_unanchored.iter().copied().collect();
    d.states()
        .filter(|&q| {
            Some(q) != d.quit
                && if q > d.max_match {
                    !prefilter && starts.contains(&q)
                } else {
                    q != 0 && d.alphabet.is_none()
                }
        })
        .filter_map(|q| Some((q, accel(d, q, Encoding::Table)?)))
        .collect()
}

/// The jumps of the start states of `table_jumps` at the top of a forward
/// table loop, which reads the unit at `at` next.
pub(super) fn table_jump_tokens(
    k: &TokenStream,
    d: &Dfa,
    tab: &Tab,
    prefilter: bool,
) -> TokenStream {
    let arms: Vec<TokenStream> = table_jumps(d, prefilter)
        .iter()
        .filter(|(q, _)| *q > d.max_match)
        .map(|(q, acc)| {
            let (q, find) = (tab.lit(*q), accel_find(k, acc, &quote!(at)));
            quote! {
                #q => {
                    at = #find;
                    if at >= hay.len() {
                        break;
                    }
                }
            }
        })
        .collect();
    if arms.is_empty() {
        return quote!();
    }
    quote!(match s { #(#arms)* _ => {} })
}

/// The jumps of the match states of `table_jumps`, after the step into a
/// match state that read the byte at `at`. The run of the self-loop ends
/// before `p`, so its last step marks a match that ends at `p - 1`, as
/// `accel_jump` does.
pub(super) fn table_match_jump_tokens(k: &TokenStream, d: &Dfa, tab: &Tab) -> TokenStream {
    let arms: Vec<TokenStream> = table_jumps(d, false)
        .iter()
        .filter(|(q, _)| *q <= d.max_match)
        .map(|(q, acc)| {
            let (q, find) = (tab.lit(*q), accel_find(k, acc, &quote!(at + 1)));
            quote! {
                #q => {
                    let p = #find;
                    mat = ::core::option::Option::Some(p - 1);
                    at = p - 1;
                }
            }
        })
        .collect();
    if arms.is_empty() {
        return quote!();
    }
    quote!(match s { #(#arms)* _ => {} })
}

/// The jump of `accel_jump` for a DFA over bytes, whose byte at `at` is
/// `b`. `rs` are the runs of state `s` (`runs`).
fn byte_accel_jump(
    k: &TokenStream,
    d: &Dfa,
    s: u32,
    acc: &Accel,
    rs: &[(u8, u8, u32)],
    memo: Option<&TokenStream>,
) -> TokenStream {
    let stays = match acc {
        Accel::Memchr(exits) if exits.is_empty() => quote!(true),
        Accel::Memchr(exits) => {
            let ex = exits.iter();
            quote!(!matches!(b, #(#ex)|*))
        }
        Accel::Set { .. } => {
            let pats = rs.iter().filter(|r| r.2 == s).map(|r| byte_pat(r.0, r.1));
            quote!(matches!(b, #(#pats)|*))
        }
    };
    let step = JumpStep {
        from: quote!(at + 1),
        last: quote!(p - 1),
        memo,
    };
    accel_jump(k, d, s, acc, stays, &step)
}

/// Whether the forward loop over DFA code of `d` leaves a self-loop of a
/// state that does not match with a jump or an inner loop, so that
/// `SearchState` can keep the loop. With a prefilter, `trans_arms` gives
/// the start states a prefilter jump instead.
pub(super) fn loop_memo_applies(d: &Dfa, pre: bool) -> bool {
    let starts: BTreeSet<u32> = d.start_unanchored.iter().copied().collect();
    d.live_states().any(|s| {
        let loop_width: usize = runs(d, s)
            .iter()
            .filter(|r| r.2 == s)
            .map(|r| r.1 as usize - r.0 as usize + 1)
            .sum();
        Some(s) != d.quit
            && s > d.max_match
            && !(pre && starts.contains(&s))
            && (accel(d, s, Encoding::Code).is_some() || loop_width >= 2)
    })
}

/// One transition arm for each live state. In the forward direction a
/// state with a self-loop jumps out of it (`accel`) when `lib` names the
/// library, or else scans its loop bytes in an inner loop. In the reverse
/// direction a state jumps back out of a self-loop that `memrchr` serves.
/// With `memo`, a forward state that does not match keeps its loop
/// (`loop_memo_applies`).
pub(super) fn trans_arms(
    d: &Dfa,
    forward: bool,
    lib: Option<&TokenStream>,
    pre: Option<&Ident>,
    quit: &Quit,
    left: Option<&TokenStream>,
    memo: bool,
) -> Vec<TokenStream> {
    let memo_done = memo.then(|| quit.ok(quote!(mat)));
    let starts: BTreeSet<u32> = d.start_unanchored.iter().copied().collect();
    let mut out = Vec::new();
    for s in d.live_states() {
        if Some(s) == d.quit {
            continue;
        }
        let rs = runs(d, s);
        let sl = lit_state(d, s);
        // From a start state, a step to a state that is not one writes
        // where the scan left.
        let exit = left.filter(|_| starts.contains(&s));
        let step = byte_match(&rs, |t| {
            let lt = lit_state(d, t);
            match exit {
                Some(w) if t != 0 && !starts.contains(&t) => quote!({ #w #lt }),
                _ => quote!(#lt),
            }
        });
        let self_loop: Vec<(u8, u8)> = rs.iter().filter(|r| r.2 == s).map(|r| (r.0, r.1)).collect();
        let loop_width: usize = self_loop
            .iter()
            .map(|r| r.1 as usize - r.0 as usize + 1)
            .sum();
        if let (true, Some(pre), true) = (forward, pre, starts.contains(&s) && s > d.max_match) {
            // No partial match is in progress: jump to the next offset
            // where a match can start.
            let su = start_match(d, &d.start_unanchored);
            let lb = reads_lb(&d.start_unanchored)
                .then(|| quote!(let lb = ::core::option::Option::Some(hay[p - 1]);));
            let check = quit.check();
            let done = quit.ok(quote!(mat));
            out.push(quote!(#sl => {
                if !anchored {
                    match #pre(hay, at) {
                        ::core::option::Option::Some(p) if p > at => {
                            at = p;
                            #lb
                            s = #su;
                            #check
                            continue;
                        }
                        ::core::option::Option::Some(_) => {}
                        ::core::option::Option::None => return #done,
                    }
                }
                #step
            }));
        } else if let (true, Some(k), Some(acc)) = (forward, lib, accel(d, s, Encoding::Code)) {
            let jump = byte_accel_jump(k, d, s, &acc, &rs, memo_done.as_ref());
            out.push(quote!(#sl => {
                #jump
                #step
            }));
        } else if forward && s > d.max_match && loop_width >= 2 {
            let pats = self_loop.iter().map(|&(lo, hi)| byte_pat(lo, hi));
            let pats2 = pats.clone();
            let (hit, rec) = memo_done.as_ref().map_or_else(
                || (quote!(), quote!()),
                |done| {
                    (
                        quote! {
                            if !anchored && !earliest && memo.repeats(#s, at) {
                                return #done;
                            }
                            let from = at;
                        },
                        quote!(rec = (#s, from, at);),
                    )
                },
            );
            out.push(quote!(#sl => {
                if matches!(b, #(#pats)|*) {
                    #hit
                    at += 1;
                    while at < hay.len() && matches!(hay[at], #(#pats2)|*) {
                        at += 1;
                    }
                    #rec
                    continue;
                }
                #step
            }));
        } else if let (false, Some(k), Some(Accel::Memchr(exits))) =
            (forward, lib, accel(d, s, Encoding::Code))
        {
            let jump = rev_accel_jump(k, d, s, &exits);
            out.push(quote!(#sl => {
                #jump
                #step
            }));
        } else {
            out.push(quote!(#sl => #step));
        }
    }
    out
}

/// The jump of a reverse search in state `s` back out of its self-loop,
/// whose exits are `exits`. The byte `b` at `at` stays in the loop, and
/// `memrchr` finds the last exit before it. A match state marks a start
/// after each step of the loop, and the last step reads the byte after the
/// exit.
fn rev_accel_jump(k: &TokenStream, d: &Dfa, s: u32, exits: &[u8]) -> TokenStream {
    let mc = quote!(#k::__private::memchr);
    let rest = quote!(&hay[start..at]);
    let (stays, found) = match exits {
        [] => (quote!(true), quote!(::core::option::Option::<usize>::None)),
        [e0] => (quote!(b != #e0), quote!(#mc::memrchr(#e0, #rest))),
        [e0, e1] => (
            quote!(!matches!(b, #e0 | #e1)),
            quote!(#mc::memrchr2(#e0, #e1, #rest)),
        ),
        [e0, e1, e2] => (
            quote!(!matches!(b, #e0 | #e1 | #e2)),
            quote!(#mc::memrchr3(#e0, #e1, #e2, #rest)),
        ),
        _ => unreachable!("at most three exits"),
    };
    let mark = (s <= d.max_match).then(|| quote!(mat = ::core::option::Option::Some(q + 1);));
    quote! {
        if #stays {
            let q = match #found {
                ::core::option::Option::Some(p) => start + p + 1,
                ::core::option::Option::None => start,
            };
            #mark
            at = q;
            continue;
        }
    }
}

/// The next state from the runs of one state: a `match` on the byte `b`,
/// with `_` for the target of the most runs. `to` writes the step to a
/// target.
fn byte_match(rs: &[(u8, u8, u32)], to: impl Fn(u32) -> TokenStream) -> TokenStream {
    let mut targets: Vec<(u32, Vec<TokenStream>)> = Vec::new();
    for &(lo, hi, t) in rs {
        let p = byte_pat(lo, hi);
        match targets.iter_mut().find(|(u, _)| *u == t) {
            Some((_, pats)) => pats.push(p),
            None => targets.push((t, vec![p])),
        }
    }
    let common = targets
        .iter()
        .max_by_key(|(_, pats)| pats.len())
        .map(|(t, _)| *t)
        .expect("a state has transitions");
    let fallback = to(common);
    let arms = targets
        .iter()
        .filter(|(t, _)| *t != common)
        .map(|(t, pats)| {
            let t = to(*t);
            quote!(#(#pats)|* => #t)
        });
    if targets.len() == 1 {
        quote!(#fallback)
    } else {
        quote!(match b { #(#arms,)* _ => #fallback })
    }
}

pub(super) fn eoi_arms(d: &Dfa) -> Vec<TokenStream> {
    d.live_states()
        .filter(|&s| d.eoi[s as usize] != 0)
        .map(|s| {
            let a = lit_state(d, s);
            let b = lit_state(d, d.eoi[s as usize]);
            quote!(#a => #b)
        })
        .collect()
}

/// How a table DFA stores states: each state id premultiplied by the
/// stride, so a step is one addition and one load, in the narrowest
/// unsigned type that holds the largest id. The search holds the state as
/// a `u32`: x86 extends a narrower one again in each step, on the chain of
/// dependent loads.
pub(super) struct Tab {
    pub(super) stride: usize,
    pub(super) width: usize,
}

impl Tab {
    pub(super) fn new(d: &Dfa) -> Self {
        let max = (d.len() - 1) * d.stride;
        let width = if u8::try_from(max).is_ok() {
            1
        } else if u16::try_from(max).is_ok() {
            2
        } else {
            4
        };
        Self {
            stride: d.stride,
            width,
        }
    }

    /// State `s` as a premultiplied literal.
    pub(super) fn lit(&self, s: u32) -> Literal {
        Literal::u32_suffixed(narrow(s as usize * self.stride))
    }

    /// The start state of a table search: a literal when the look-behind
    /// does not change it, else entry `idx` of the start table `name`.
    pub(super) fn start(&self, starts: &[u32], name: &Ident, idx: &TokenStream) -> TokenStream {
        if reads_lb(starts) {
            self.get(name, idx)
        } else {
            self.lit(starts[0]).into_token_stream()
        }
    }

    /// A static table of states as a byte string: one token for rustc to
    /// parse, where an array literal has one token for each entry. Wide
    /// states are little-endian.
    pub(super) fn item(&self, name: &Ident, states: &[u32]) -> TokenStream {
        let bytes: Vec<u8> = states
            .iter()
            .flat_map(|&t| {
                let v: u32 = narrow(t as usize * self.stride);
                v.to_le_bytes().into_iter().take(self.width)
            })
            .collect();
        let n = bytes.len();
        let lit = Literal::byte_string(&bytes);
        quote!(static #name: [u8; #n] = *#lit;)
    }

    /// Reads entry `idx` of a table that `item` wrote, as a `u32`.
    pub(super) fn get(&self, name: &Ident, idx: &TokenStream) -> TokenStream {
        let w = self.width;
        if w == 1 {
            return quote!(u32::from(#name[#idx]));
        }
        let stored = if w == 2 { quote!(u16) } else { quote!(u32) };
        // One bounds check for the whole entry, which LLVM loads at once.
        quote!({
            let j = (#idx) * #w;
            let mut a = [0u8; #w];
            a.copy_from_slice(&#name[j..j + #w]);
            u32::from(#stored::from_le_bytes(a))
        })
    }
}

/// What a DFA search returns when it can quit: `Result<Option<usize>, ()>`,
/// where `Err` sends the search to another backend. Without a quit state it
/// returns the `Option` alone.
pub(super) struct Quit {
    pub(super) state: Option<TokenStream>,
}

impl Quit {
    pub(super) fn ret_ty(&self) -> TokenStream {
        if self.state.is_some() {
            quote!(::core::result::Result<::core::option::Option<usize>, ()>)
        } else {
            quote!(::core::option::Option<usize>)
        }
    }
    pub(super) fn ok(&self, v: TokenStream) -> TokenStream {
        match self.state {
            Some(_) => quote!(::core::result::Result::Ok(#v)),
            None => v,
        }
    }
    /// Returns `Err` when `s` is the quit state.
    pub(super) fn check(&self) -> TokenStream {
        self.state.as_ref().map_or_else(
            || quote!(),
            |q| quote!(if s == #q { return ::core::result::Result::Err(()); }),
        )
    }
}

/// Statics that hold a DFA as tables, named `<NAME>_<PART>`. A start
/// table is left out when it holds one state (`Tab::start`).
pub(super) fn dfa_tables(
    d: &Dfa,
    tab: &Tab,
    name: &Ident,
    unanchored: bool,
    anchored: bool,
) -> TokenStream {
    let up = name.to_string().to_uppercase();
    let n = |s: &str| format_ident!("{}_{}", up, s);
    let (classes, trans, eoi, su, sa) = (n("CLASSES"), n("TRANS"), n("EOI"), n("SU"), n("SA"));
    let cl = Literal::byte_string(&d.classes);
    let trans = tab.item(&trans, &d.trans);
    let eoi = tab.item(&eoi, &d.eoi);
    let sa = (anchored && reads_lb(&d.start_anchored)).then(|| tab.item(&sa, &d.start_anchored));
    let su =
        (unanchored && reads_lb(&d.start_unanchored)).then(|| tab.item(&su, &d.start_unanchored));
    quote! {
        static #classes: [u8; 256] = *#cl;
        #trans
        #eoi
        #su
        #sa
    }
}

/// The parts of a forward search that depend on the encoding of its DFA.
pub(super) struct FwdSteps {
    /// The start state, from `anchored` and the unit before the start, `lb`.
    pub(super) start: TokenStream,
    /// The state after the unit that the loop reads.
    pub(super) step: TokenStream,
    /// The state at the end of the haystack.
    pub(super) eoi: TokenStream,
    /// The prefilter jump at the top of the loop, for steps that do not
    /// jump themselves.
    pub(super) jump: TokenStream,
    /// The jump out of the self-loop of a match state, after the step into
    /// it. DFA code jumps in the arms of each state instead.
    pub(super) match_jump: TokenStream,
}

impl FwdSteps {
    /// The steps of DFA code: a `match` on the state with the arms of
    /// each state. The arms jump themselves.
    pub(super) fn code(d: &Dfa, arms: &[TokenStream]) -> Self {
        let zero = lit_state(d, 0);
        let eoi = eoi_arms(d);
        let (sa, su) = if d.alphabet.is_some() {
            (
                cp_start_match(d, &d.start_anchored),
                cp_start_match(d, &d.start_unanchored),
            )
        } else {
            (
                start_match(d, &d.start_anchored),
                start_match(d, &d.start_unanchored),
            )
        };
        Self {
            start: quote!(if anchored { #sa } else { #su }),
            step: quote!(match s { #(#arms,)* _ => #zero }),
            eoi: quote!(match s { #(#eoi,)* _ => #zero }),
            jump: quote!(),
            match_jump: quote!(),
        }
    }
}

impl Block<'_> {
    /// The forward search: `fn(hay, start, anchored, earliest) ->
    /// Option<usize>`, the end of the leftmost-first match.
    pub(super) fn dfa_fwd(&mut self, d: &Dfa, enc: Encoding, name: &Ident, fs: &FwdSearch<'_>) {
        if d.alphabet.is_some() {
            return self.cp_fwd(d, enc, name, fs);
        }
        match fs.form {
            FwdForm::Loop => {}
            FwdForm::Blocks => return self.dag_fwd(d, name, fs.accelerate),
            FwdForm::Stride => return self.stride_fwd(d, name),
            FwdForm::ShuffleDfa => return self.shuffle_dfa_fwd(d, name, fs),
        }
        let (stop_arg, stop_dead, stop_end) = stop_tokens(fs.writes.stop);
        assert!(
            !fs.writes.left || matches!(enc, Encoding::Code),
            "only DFA code writes where the scan left"
        );
        let (left_arg, left) = left_tokens(fs.writes.left);
        let k = self.k;
        let (memo_arg, memo_init, memo_rec) = memo_tokens(k, fs.writes.memo);
        let tab = Tab::new(d);
        let (ty, mm, zero) = match enc {
            Encoding::Code => (int_ty(d), lit_state(d, d.max_match), lit_state(d, 0)),
            Encoding::Table => (quote!(u32), tab.lit(d.max_match), tab.lit(0)),
        };
        let quit = Quit {
            state: d.quit.map(|q| match enc {
                Encoding::Code => lit_state(d, q).into_token_stream(),
                Encoding::Table => tab.lit(q).into_token_stream(),
            }),
        };
        let upper = quit
            .state
            .clone()
            .unwrap_or_else(|| mm.clone().into_token_stream());
        let (ret_ty, check) = (quit.ret_ty(), quit.check());
        let done = quit.ok(quote!(mat));
        let lb = (reads_lb(&d.start_anchored) || reads_lb(&d.start_unanchored)).then(|| quote!(let lb = if start == 0 { ::core::option::Option::None } else { ::core::option::Option::Some(hay[start - 1]) };));
        let FwdSteps {
            start,
            step: step_code,
            eoi,
            jump,
            match_jump,
        } = match enc {
            Encoding::Code => {
                let lib = fs.accelerate.then_some(self.k);
                let arms = trans_arms(d, true, lib, fs.pre, &quit, left.as_ref(), fs.writes.memo);
                FwdSteps::code(d, &arms)
            }
            Encoding::Table => self.fwd_table_steps(d, &tab, name, fs, &check, &done),
        };
        self.items.extend(quote! {
            #[inline]
            fn #name(hay: &[u8], start: usize, anchored: bool, earliest: bool #stop_arg #left_arg #memo_arg) -> #ret_ty {
                #lb
                let mut s: #ty = #start;
                #check
                let mut mat = ::core::option::Option::None;
                #memo_init
                let mut at = start;
                while at < hay.len() {
                    #jump
                    let b = hay[at];
                    s = #step_code;
                    if s <= #upper {
                        if s == #zero {
                            #stop_dead
                            #memo_rec
                            return #done;
                        }
                        #check
                        mat = ::core::option::Option::Some(at);
                        if earliest {
                            return #done;
                        }
                        #match_jump
                    }
                    at += 1;
                }
                s = #eoi;
                if s != #zero && s <= #mm {
                    mat = ::core::option::Option::Some(hay.len());
                }
                #stop_end
                #memo_rec
                #done
            }
        });
    }

    /// The steps of `dfa_fwd` over tables, whose statics it adds. With a
    /// prefilter, an unanchored search in a start state that does not
    /// match jumps to the next candidate. Else, with `fs.accelerate`, such
    /// a state jumps out of its self-loop (`table_jumps`). With
    /// `fs.accelerate`, a match state also jumps after the step into it.
    fn fwd_table_steps(
        &mut self,
        d: &Dfa,
        tab: &Tab,
        name: &Ident,
        fs: &FwdSearch<'_>,
        check: &TokenStream,
        done: &TokenStream,
    ) -> FwdSteps {
        let pre = fs.pre;
        self.items.extend(dfa_tables(d, tab, name, true, true));
        let up = name.to_string().to_uppercase();
        let n = |s: &str| format_ident!("{}_{}", up, s);
        let (classes, trans, eoi, su, sa) = (n("CLASSES"), n("TRANS"), n("EOI"), n("SU"), n("SA"));
        let stride = d.stride;
        let starts: BTreeSet<u32> = d
            .start_unanchored
            .iter()
            .copied()
            .filter(|&q| q > d.max_match && Some(q) != d.quit)
            .collect();
        let jump = match pre {
            Some(pre) if !starts.is_empty() => {
                let su_at_p = tab.start(&d.start_unanchored, &su, &quote!(hay[p - 1] as usize));
                let starts = starts.iter().map(|&q| tab.lit(q));
                quote! {
                    if !anchored && matches!(s, #(#starts)|*) {
                        match #pre(hay, at) {
                            ::core::option::Option::Some(p) => {
                                if p > at {
                                    at = p;
                                    s = #su_at_p;
                                    #check
                                }
                            }
                            ::core::option::Option::None => return #done,
                        }
                    }
                }
            }
            _ if fs.accelerate => table_jump_tokens(self.k, d, tab, pre.is_some()),
            _ => quote!(),
        };
        let i = quote!(match lb {
            ::core::option::Option::None => 256,
            ::core::option::Option::Some(b) => b as usize,
        });
        let anchored_start = tab.start(&d.start_anchored, &sa, &i);
        let unanchored_start = tab.start(&d.start_unanchored, &su, &i);
        FwdSteps {
            start: quote!(if anchored { #anchored_start } else { #unanchored_start }),
            step: tab.get(&trans, &quote!(s as usize + #classes[b as usize] as usize)),
            eoi: tab.get(&eoi, &quote!(s as usize / #stride)),
            jump,
            match_jump: if fs.accelerate {
                table_match_jump_tokens(self.k, d, tab)
            } else {
                quote!()
            },
        }
    }

    /// The forward search of `dfa_fwd` for a DFA whose steps form no cycle
    /// but self-loops (`Dfa::forward_dag`). Each state is a block after the
    /// labeled block that holds the states before it, so a step to a later
    /// state is a `break` to its label, and a self-loop is a `loop` in the
    /// block. There is no state variable and no jump table.
    fn dag_fwd(&mut self, d: &Dfa, name: &Ident, accelerate: bool) {
        assert!(
            d.quit.is_none() && d.alphabet.is_none(),
            "a byte DFA without quit"
        );
        let order = d.forward_dag().expect("steps with no cycle but self-loops");
        let label = |s: u32| {
            let (tick, id) = (
                proc_macro2::Punct::new('\'', proc_macro2::Spacing::Joint),
                format_ident!("s{}", s),
            );
            quote!(#tick #id)
        };
        let none = quote!(::core::option::Option::None);
        let some = quote!(::core::option::Option::Some);
        let ty = int_ty(d);
        let lb = (reads_lb(&d.start_anchored) || reads_lb(&d.start_unanchored))
            .then(|| quote!(let lb = if start == 0 { #none } else { #some(hay[start - 1]) };));
        let (sa, su) = (
            start_match(d, &d.start_anchored),
            start_match(d, &d.start_unanchored),
        );
        let starts: BTreeSet<u32> = d
            .start_anchored
            .iter()
            .chain(&d.start_unanchored)
            .copied()
            .filter(|&s| s != 0)
            .collect();
        let entry = starts.iter().map(|&s| {
            let (v, l) = (lit_state(d, s), label(s));
            quote!(#v => break #l)
        });
        let mut code = quote! {
            let s: #ty = if anchored { #sa } else { #su };
            match s {
                #(#entry,)*
                _ => return #none,
            }
        };
        for &t in &order {
            let rs = runs(d, t);
            // A step to `u` reads the byte at `at`; a match state means a
            // match that ends at `at`.
            let step = byte_match(&rs, |u| {
                if u == 0 {
                    return quote!(return mat);
                }
                let mark = (u <= d.max_match).then(|| {
                    quote! {
                        mat = #some(at);
                        if earliest {
                            return mat;
                        }
                    }
                });
                if u == t {
                    quote!({ #mark at += 1; continue; })
                } else {
                    let l = label(u);
                    quote!({ #mark at += 1; break #l; })
                }
            });
            let e = d.eoi[t as usize];
            let eoi = if e != 0 && e <= d.max_match {
                quote!(return #some(hay.len()))
            } else {
                quote!(return mat)
            };
            let read = quote!(let b = match hay.get(at) { #some(&b) => b, #none => #eoi };);
            let looped = rs.iter().any(|r| r.2 == t);
            let jump = match (accelerate, accel(d, t, Encoding::Code)) {
                (true, Some(acc)) => byte_accel_jump(self.k, d, t, &acc, &rs, None),
                _ => quote!(),
            };
            let block = if looped {
                quote!(loop { #read #jump #step })
            } else {
                quote!(#read #step)
            };
            let l = label(t);
            code = quote!(#l: { #code } #block);
        }
        self.items.extend(quote! {
            #[inline]
            fn #name(hay: &[u8], start: usize, anchored: bool, earliest: bool) -> ::core::option::Option<usize> {
                #lb
                let mut mat: ::core::option::Option<usize> = #none;
                let mut at = start;
                #code
            }
        });
    }

    /// The forward search of `dfa_fwd` for a DFA of at most 16 states with
    /// no quit state: `shuffle_dfa::scan` steps it, and this code starts it and
    /// reads the end of the haystack.
    fn shuffle_dfa_fwd(&mut self, d: &Dfa, name: &Ident, fs: &FwdSearch<'_>) {
        assert!(
            d.len() <= 16 && d.quit.is_none() && d.alphabet.is_none() && !fs.writes.left,
            "a byte DFA of at most 16 states without quit or left"
        );
        let (stop_arg, stop_dead, stop_end) = stop_tokens(fs.writes.stop);
        let mut classes = [0u8; 256];
        let mut rows: Vec<[u8; 16]> = Vec::new();
        for b in 0..=255u8 {
            let mut row = [0u8; 16];
            for s in d.states() {
                row[s as usize] = narrow(d.next(s, b));
            }
            classes[usize::from(b)] = rows.iter().position(|r| *r == row).map_or_else(
                || {
                    rows.push(row);
                    narrow(rows.len() - 1)
                },
                narrow,
            );
        }
        let k = self.k;
        let sh = quote!(#k::__private::shuffle_dfa);
        let table = format_ident!("{}_SHUFFLE_DFA", name.to_string().to_uppercase());
        let n = rows.len();
        let cl = Literal::byte_string(&classes);
        let rows = rows.iter().map(|r| Literal::byte_string(r));
        let none = quote!(::core::option::Option::None);
        let some = quote!(::core::option::Option::Some);
        let lb = (reads_lb(&d.start_anchored) || reads_lb(&d.start_unanchored))
            .then(|| quote!(let lb = if start == 0 { #none } else { #some(hay[start - 1]) };));
        let (sa, su) = (
            start_match(d, &d.start_anchored),
            start_match(d, &d.start_unanchored),
        );
        let mm = lit_state(d, d.max_match);
        let eoi = eoi_arms(d);
        self.items.extend(quote! {
            static #table: #sh::ShuffleDfa<#n> = #sh::ShuffleDfa { classes: *#cl, rows: [#(*#rows),*] };
            #[inline]
            fn #name(hay: &[u8], start: usize, anchored: bool, earliest: bool #stop_arg) -> ::core::option::Option<usize> {
                #lb
                let s: u8 = if anchored { #sa } else { #su };
                let (at, s, mut mat) = #sh::scan(hay, start, &#table, s, #mm, earliest);
                if at < hay.len() {
                    if s == 0 {
                        #stop_dead
                    }
                    return mat;
                }
                let s: u8 = match s { #(#eoi,)* _ => 0u8 };
                if s != 0 && s <= #mm {
                    mat = #some(hay.len());
                }
                #stop_end
                mat
            }
        });
    }

    /// The reverse search: `fn(hay, start, end) -> Option<usize>`, the
    /// leftmost start at or after `start` of a match that ends at `end`.
    /// With `accelerate`, a search that `limit` does not bound jumps back
    /// out of self-loops (`trans_arms`).
    pub(super) fn dfa_rev(
        &mut self,
        d: &Dfa,
        enc: Encoding,
        name: &Ident,
        limit: bool,
        accelerate: bool,
    ) {
        if let Some(a) = &d.alphabet {
            return self.cp_rev(d, a, enc, name, limit);
        }
        assert!(
            !limit || d.quit.is_none(),
            "a limited reverse search never quits"
        );
        let (min_arg, lret, ok) = limit_tokens(limit);
        let tab = Tab::new(d);
        let (ty, mm, zero) = match enc {
            Encoding::Code => (int_ty(d), lit_state(d, d.max_match), lit_state(d, 0)),
            Encoding::Table => (quote!(u32), tab.lit(d.max_match), tab.lit(0)),
        };
        let quit = Quit {
            state: d.quit.map(|q| match enc {
                Encoding::Code => lit_state(d, q).into_token_stream(),
                Encoding::Table => tab.lit(q).into_token_stream(),
            }),
        };
        let upper = quit
            .state
            .clone()
            .unwrap_or_else(|| mm.clone().into_token_stream());
        let (ret_ty, check) = (quit.ret_ty(), quit.check());
        let done = quit.ok(quote!(mat));
        let ret_ty = if limit { lret } else { ret_ty };
        let (guard, end_guard) = limit_guards(limit, &quote!(start));
        let lb = reads_lb(&d.start_anchored)
            .then(|| quote!(let lb = if end == hay.len() { ::core::option::Option::None } else { ::core::option::Option::Some(hay[end]) };));
        // `step` runs in the loop; `last_step`, the step to the byte before
        // `start`, runs after it and does not jump.
        let (start, step, last_step, eoi) = match enc {
            Encoding::Code => {
                let lib = (accelerate && !limit).then_some(self.k);
                let arms = trans_arms(d, false, lib, None, &quit, None, false);
                let plain = trans_arms(d, false, None, None, &quit, None, false);
                let eoi = eoi_arms(d);
                let sa = start_match(d, &d.start_anchored);
                (
                    sa,
                    quote!(match s { #(#arms,)* _ => #zero }),
                    quote!(match s { #(#plain,)* _ => #zero }),
                    quote!(match s { #(#eoi,)* _ => #zero }),
                )
            }
            Encoding::Table => {
                self.items.extend(dfa_tables(d, &tab, name, false, true));
                let up = name.to_string().to_uppercase();
                let n = |s: &str| format_ident!("{}_{}", up, s);
                let (classes, trans, eoi, sa) = (n("CLASSES"), n("TRANS"), n("EOI"), n("SA"));
                let stride = d.stride;
                let step = tab.get(&trans, &quote!(s as usize + #classes[b as usize] as usize));
                (
                    tab.start(
                        &d.start_anchored,
                        &sa,
                        &quote!(match lb {
                            ::core::option::Option::None => 256,
                            ::core::option::Option::Some(b) => b as usize,
                        }),
                    ),
                    step.clone(),
                    step,
                    tab.get(&eoi, &quote!(s as usize / #stride)),
                )
            }
        };
        self.items.extend(quote! {
            #[inline]
            fn #name(hay: &[u8], start: usize, end: usize #min_arg) -> #ret_ty {
                #lb
                let mut s: #ty = #start;
                #check
                let mut mat = ::core::option::Option::None;
                let mut at = end;
                while at > start {
                    #guard
                    at -= 1;
                    let b = hay[at];
                    s = #step;
                    if s <= #upper {
                        if s == #zero {
                            return #ok(#done);
                        }
                        #check
                        mat = ::core::option::Option::Some(at + 1);
                    }
                }
                s = if start > 0 {
                    let b = hay[start - 1];
                    #last_step
                } else {
                    #eoi
                };
                #check
                if s != #zero && s <= #mm {
                    mat = ::core::option::Option::Some(start);
                }
                #end_guard
                #ok(#done)
            }
        });
    }
}
