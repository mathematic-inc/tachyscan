//! Rust generation: the search functions of a pattern or a pattern set.
//!
//! The derive macros put these functions beside the trait implementation of
//! the type that they derive for. Every function is written for its
//! pattern alone: no interpreter is shared at run time. The library code
//! that a function calls does not depend on the pattern: `memchr`, the
//! packed multi-literal search, UTF-8 decoding and word characters, the empty-match rule
//! for text, and the bit-set window search, which each pattern
//! instantiates with its own steps.
//!
//! The output names the library through `k`, the path that the derive
//! macro receives, so renamed dependencies work.

use std::collections::BTreeSet;

use proc_macro2::{Ident, Literal, TokenStream};
use quote::{ToTokens, format_ident, quote};

use crate::dfa::{Dfa, runs};
use crate::plan::{Compiled, Encoding, FwdForm, InnerSearch, MatchStart};
use crate::prefilter::Prefilter;
use crate::structured::Structured;
use crate::tdfa::{Out, Src, Tdfa};

mod bitset;
mod class_repeat;
mod cp;
mod dfa;
mod prefilter;
mod set;
mod split;
mod stride;
mod structured;
mod tdfa;

pub(crate) use self::dfa::{Accel, accel, table_jumps};
use self::{
    bitset::BitSetNames,
    cp::{CpNames, cp_start_match, cp_tables, limit_guards, limit_tokens, stop_tokens},
    dfa::{
        FwdSearch, FwdSteps, JumpStep, Quit, Tab, Writes, accel_jump, byte_pat, dfa_tables,
        eoi_arms, int_ty, left_tokens, lit_state, loop_memo_applies, reads_lb, start_match_with,
        sym_pat, table_jump_tokens,
    },
    structured::StNames,
    tdfa::tdfa_tokens,
};

/// Generation state for one block.
struct Block<'a> {
    k: &'a TokenStream,
    items: TokenStream,
    /// The code-point decoders written so far, by alphabet.
    decoders: Vec<(crate::cp::Alphabet, cp::CpNames)>,
}

/// Names of the four search functions of one pattern.
struct Fns {
    is_match: Ident,
    shortest: Ident,
    find: Ident,
    captures: Ident,
    /// The type of the state of the searches of one iteration.
    state: TokenStream,
}

/// The searches of one pattern without the empty-match rule for text.
struct Raw {
    /// An expression of `hay` and `start`: the end of a match, at the first
    /// offset where the search knows that one exists.
    shortest: TokenStream,
    /// An expression of `hay` and `start`: whether there is a match, when
    /// that is less work than `shortest`.
    is_match: Option<TokenStream>,
    /// An expression of `hay`, `start`, `slots` and `state`: whether there
    /// is a match, with its groups in `slots`. Absent when only the boolean
    /// searches are written.
    captures: Option<TokenStream>,
    /// The type of `state`.
    state: TokenStream,
}

/// The search functions of one pattern.
#[derive(Debug)]
pub struct Searches {
    /// The functions and the tables that they read.
    pub items: TokenStream,
    /// The type of the state of the searches of one iteration, which
    /// `find` and `captures` take.
    pub state: TokenStream,
    /// `fn(&[u8], usize) -> bool`: whether there is a match.
    pub is_match: Ident,
    /// `fn(&[u8], usize) -> Option<usize>`: the offset at which the search
    /// knew that a match exists.
    pub shortest: Ident,
    /// `fn(&[u8], usize) -> Option<(usize, usize)>`: the leftmost-first
    /// match.
    pub find: Ident,
    /// `fn(&[u8], usize, &mut [usize]) -> bool`: fills the slots of the
    /// leftmost-first match (two for each group, `NONE` when unset) and
    /// reports whether there is one.
    pub captures: Ident,
    /// The number of slots.
    pub slots: usize,
}

/// The search functions of one compiled pattern.
#[must_use]
pub fn regex(c: &Compiled, k: &TokenStream) -> Searches {
    let mut b = Block::new(k);
    let f = b.pattern(c, "", false);
    Searches {
        items: b.finish(),
        state: f.state,
        is_match: f.is_match,
        shortest: f.shortest,
        find: f.find,
        captures: f.captures,
        slots: c.main.nfa.slots,
    }
}

/// The search functions of one pattern set.
#[derive(Debug)]
pub struct SetSearches {
    /// The functions and the tables that they read.
    pub items: TokenStream,
    /// `fn(&[u8], usize) -> bool`: whether any member matches.
    pub is_match: Ident,
    /// `fn(&[u8], usize, &mut Members)`: adds each member that matches.
    pub matches: Ident,
}

/// The search functions of a pattern set. A member that the set DFA does
/// not cover gets its own search.
#[must_use]
pub fn regex_set(cs: &[Compiled], k: &TokenStream) -> SetSearches {
    let mut b = Block::new(k);
    let set = crate::plan::compile_set(cs);
    // A member has its own search when the set DFA does not cover it, or
    // when the set DFA can quit and the search falls back to the members.
    let quits = set.as_ref().is_some_and(|s| s.dfa.quit.is_some());
    let covered: Vec<bool> = (0..cs.len())
        .map(|i| set.as_ref().is_some_and(|s| s.members.contains(&i)))
        .collect();
    // The index and the boolean search of each member with its own search.
    let own: Vec<(usize, TokenStream)> = cs
        .iter()
        .enumerate()
        .filter(|&(i, _)| !covered[i] || quits)
        .map(|(i, c)| {
            let m = b.pattern(c, &format!("p{i}_"), true).is_match;
            (i, quote!(#m(hay, start)))
        })
        .collect();
    let any = |members: &[(usize, TokenStream)]| {
        let calls = members.iter().map(|(_, m)| m);
        quote!(false #(|| #calls)*)
    };
    let each = |members: &[(usize, TokenStream)]| {
        let ifs = members
            .iter()
            .map(|(i, m)| quote!(if #m { matched.insert(#i); }));
        quote!(#(#ifs)*)
    };
    let (is_match, matches) = set.as_ref().map_or_else(
        || (any(&own), each(&own)),
        |sd| {
            let scan = format_ident!("__set_scan");
            b.set_scan(&sd.dfa, &scan, crate::num::narrow(sd.members.len()));
            let rest: Vec<(usize, TokenStream)> =
                own.iter().filter(|(i, _)| !covered[*i]).cloned().collect();
            let rest_any = rest.iter().map(|(_, m)| m);
            let rest_each = each(&rest);
            let from_mask = sd
                .members
                .iter()
                .enumerate()
                .map(|(bit, &i)| quote!(if m >> #bit & 1 == 1 { matched.insert(#i); }));
            // A set DFA that quits falls back to the members, which then
            // all have their own search.
            let (fallback_any, fallback_each) = if quits {
                (any(&own), each(&own))
            } else {
                (quote!(unreachable!()), quote!(unreachable!()))
            };
            (
                quote! {
                    match #scan(hay, start, true) {
                        ::core::result::Result::Ok(m) => m != 0 #(|| #rest_any)*,
                        ::core::result::Result::Err(()) => #fallback_any,
                    }
                },
                quote! {
                    match #scan(hay, start, false) {
                        ::core::result::Result::Ok(m) => { #(#from_mask)* #rest_each }
                        ::core::result::Result::Err(()) => { #fallback_each }
                    }
                },
            )
        },
    );
    let mut items = b.finish();
    items.extend(quote! {
        #[inline]
        fn __set_is_match_at(hay: &[u8], start: usize) -> bool {
            #is_match
        }
        #[inline]
        fn __set_matches_at(hay: &[u8], start: usize, matched: &mut #k::__private::Members) {
            #matches
        }
    });
    SetSearches {
        items,
        is_match: format_ident!("__set_is_match_at"),
        matches: format_ident!("__set_matches_at"),
    }
}

impl<'a> Block<'a> {
    fn new(k: &'a TokenStream) -> Self {
        Block {
            k,
            items: TokenStream::new(),
            decoders: Vec::new(),
        }
    }

    fn finish(self) -> TokenStream {
        self.items
    }

    /// The forward DFA search `name`. Where `writes.memo` allows it, an
    /// iterator keeps the scan's last loop, so that the searches after a
    /// match do not scan its tail again.
    fn fwd_search(
        &mut self,
        compiled: &Compiled,
        d: &Dfa,
        enc: Encoding,
        name: &Ident,
        pre: Option<&Ident>,
        mut writes: Writes,
    ) -> DfaSearch {
        let prog = &compiled.main;
        writes.memo = writes.memo
            && !writes.stop
            && compiled.options.accelerate
            && matches!(prog.fwd_form, FwdForm::Loop)
            && matches!(enc, Encoding::Code)
            && d.alphabet.is_none()
            && loop_memo_applies(d, pre.is_some());
        let fs = FwdSearch {
            accelerate: compiled.options.accelerate,
            pre,
            form: prog.fwd_form,
            writes,
        };
        self.dfa_fwd(d, enc, name, &fs);
        DfaSearch {
            name: name.clone(),
            quits: d.quit.is_some(),
            memo: writes.memo,
        }
    }

    /// Writes the literal search `pf` as `name`, when there is one.
    fn literal_search(&mut self, pf: Option<&Prefilter>, name: Ident) -> Option<Ident> {
        self.prefilter(pf?, &name);
        Some(name)
    }

    /// Writes the backends of one pattern, each name prefixed by `prefix`.
    /// Structural code answers every operation; then nothing else is
    /// written.
    fn parts<'c>(&mut self, compiled: &'c Compiled, prefix: &str, bool_only: bool) -> Parts<'c> {
        let prog = &compiled.main;
        let id = |s: &str| format_ident!("__{}{}", prefix, s);
        let pre = self.literal_search(prog.prefilter.as_ref(), id("pre"));
        let screen = self.literal_search(prog.screen.as_ref(), id("screen"));
        let st = prog
            .structured
            .as_ref()
            .map(|s| self.structured(s, prefix, pre.as_ref()));
        // The inner literal search needs to know where a forward search
        // stopped; the other calls pass a scratch value.
        let with_stop = prog.inner.is_some() && st.is_none() && !bool_only && prog.rev.is_some();
        let span_start = span_start(prog, st.is_none() && !bool_only);
        // The forward scan gives the start of each match: `find` reads it.
        let with_left = matches!(span_start, MatchStart::ForwardScan);
        let fwd = prog.fwd.as_ref().filter(|_| st.is_none()).map(|(d, enc)| {
            let writes = Writes {
                stop: with_stop,
                left: with_left,
                memo: !bool_only,
            };
            self.fwd_search(compiled, d, *enc, &id("fwd"), pre.as_ref(), writes)
        });
        let scratch = |on: bool| on.then(|| quote!(, &mut 0usize));
        let (stop_scratch, left_scratch) = (scratch(with_stop), scratch(with_left));
        let (memo_arg, memo_scratch) = DfaSearch::memo_args(fwd.as_ref(), self.k);
        // The literals that are the matches give spans without a reverse
        // DFA. Their captures are group 0 alone.
        let literals = prog
            .literals
            .as_ref()
            .filter(|_| st.is_none() && !bool_only);
        let rev = match (&fwd, &prog.rev) {
            (Some(_), Some((d, enc))) if !bool_only && literals.is_none() => {
                let name = id("rev");
                self.dfa_rev(d, *enc, &name, false, compiled.options.accelerate);
                Some(DfaSearch {
                    name,
                    quits: d.quit.is_some(),
                    memo: false,
                })
            }
            _ => None,
        };
        let group0_only = prog.nfa.slots == 2;
        let span_known = rev.is_some() || span_start.forward_only();
        let inner = match (&prog.inner, &fwd, &rev) {
            (Some(i), Some(fstop), Some(_)) => {
                Some(self.inner_literal_search(i, &fstop.name, prefix))
            }
            _ => None,
        };
        let tdfa = prog
            .tdfa
            .as_ref()
            .filter(|_| !group0_only && st.is_none() && !bool_only && span_known)
            .map(|(t, enc)| {
                let name = id("tdfa");
                let rd = t.alphabet.as_ref().map(|a| self.cp_decoders(a, &name));
                let jumps = compiled.options.accelerate;
                self.items
                    .extend(tdfa_tokens(self.k, t, &name, *enc, rd.as_ref(), jumps));
                name
            });

        // The bit-set automaton answers where no DFA does, and where a DFA
        // quits.
        let fwd_quits = fwd.as_ref().is_some_and(|f| f.quits);
        let rev_quits = rev.as_ref().is_some_and(|r| r.quits);
        let need_bool = st.is_none() && (fwd.is_none() || fwd_quits);
        let need_span = !bool_only
            && st.is_none()
            && literals.is_none()
            && (!span_known || fwd_quits || rev_quits);
        let need_caps = !bool_only && st.is_none() && tdfa.is_none() && !group0_only;
        let bs = prog
            .bitset
            .as_ref()
            .filter(|_| need_bool || need_span || need_caps)
            .map(|b| {
                // The search with captures starts with the forward scan.
                let want = bitset::Want {
                    shortest: need_bool || need_span || need_caps,
                    find: need_span || need_caps,
                    utf8_empty: compiled.utf8_empty,
                };
                let gate = prog.gate.as_ref().filter(|_| need_span);
                let gate = self.literal_search(gate, id("gate"));
                self.bitset(b, &id("bs"), want, gate.as_ref())
            });
        Parts {
            k: self.k.clone(),
            span_start,
            pre,
            screen,
            st,
            fwd,
            rev,
            inner,
            tdfa,
            tdfa_alone: prog.tdfa_alone,
            bs,
            literals,
            sa: quote!(#stop_scratch #left_scratch #memo_arg),
            sa_new: quote!(#stop_scratch #left_scratch #memo_scratch),
            memo_arg,
            group0_only,
        }
    }

    /// The inner literal search: `fn(hay, start, earliest, state) ->
    /// Result<Option<(usize, usize)>, ()>`. `Err` sends the search to the
    /// plain forward and reverse DFAs. `fstop` is the forward search that
    /// writes where it stopped.
    fn inner_literal_search(&mut self, i: &InnerSearch, fstop: &Ident, prefix: &str) -> Ident {
        let k = self.k;
        let id = |s: &str| format_ident!("__{}{}", prefix, s);
        let (pre, lit, irev, name) = (
            id("inner_pre"),
            id("inner_lit"),
            id("inner_rev"),
            id("inner"),
        );
        self.prefilter(&i.pre, &pre);
        self.dfa_rev(&i.rev.0, i.rev.1, &irev, true, false);
        let checks = i.literals.iter().map(|l| {
            let n = l.len();
            let b = Literal::byte_string(l);
            quote!(if hay[i..].starts_with(#b) { return ::core::option::Option::Some(i + #n); })
        });
        self.items.extend(quote! {
            /// The end of the preferred literal at `i`.
            #[inline(always)]
            fn #lit(hay: &[u8], i: usize) -> ::core::option::Option<usize> {
                #(#checks)*
                ::core::option::Option::None
            }
            fn #name(hay: &[u8], start: usize, earliest: bool, state: &mut #k::__private::imp::SearchState) -> ::core::result::Result<::core::option::Option<(usize, usize)>, ()> {
                if !state.is_effective(start) {
                    return ::core::result::Result::Err(());
                }
                let mut at = start;
                // A reverse search reads no byte below the end of
                // the last literal, and no candidate starts before
                // the stop of the last forward search.
                let mut min_match = 0usize;
                let mut min_pre = 0usize;
                loop {
                    let i = match #pre(hay, at) {
                        ::core::option::Option::Some(i) => i,
                        ::core::option::Option::None => return ::core::result::Result::Ok(::core::option::Option::None),
                    };
                    if !state.candidate(at, i) {
                        return ::core::result::Result::Err(());
                    }
                    let ::core::option::Option::Some(le) = #lit(hay, i) else {
                        at = i + 1;
                        continue;
                    };
                    if i < min_pre {
                        return ::core::result::Result::Err(());
                    }
                    if let ::core::option::Option::Some(s) = #irev(hay, start, i, min_match)? {
                        let mut stop = 0usize;
                        match #fstop(hay, s, true, earliest, &mut stop) {
                            ::core::option::Option::Some(e) => return ::core::result::Result::Ok(::core::option::Option::Some((s, e))),
                            ::core::option::Option::None => {
                                min_pre = stop;
                                state.miss();
                            }
                        }
                    }
                    at = i + 1;
                    min_match = le;
                }
            }
        });
        name
    }

    /// The searches of one pattern without the empty-match rule for text.
    /// With `bool_only`, only the boolean searches are written. Else `find`
    /// names the span search: `fn(hay, start, state) -> Option<(usize,
    /// usize)>`.
    fn raw(&mut self, compiled: &Compiled, prefix: &str, bool_only: bool, find: &Ident) -> Raw {
        if !compiled.split.is_empty() {
            return self.split(compiled, prefix, bool_only, find);
        }
        let k = self.k;
        let state = quote!(#k::__private::imp::SearchState);
        if let Some(r) = &compiled.main.class_repeat {
            return self.class_repeat_raw(r, prefix, bool_only, find, state);
        }
        let parts = self.parts(compiled, prefix, bool_only);
        let shortest = parts.shortest();
        if bool_only {
            return Raw {
                shortest,
                is_match: None,
                captures: None,
                state,
            };
        }
        let body = parts.find();
        self.items.extend(quote! {
            #[inline]
            fn #find(hay: &[u8], start: usize, state: &mut #state) -> ::core::option::Option<(usize, usize)> {
                #body
            }
        });
        Raw {
            shortest,
            is_match: None,
            captures: Some(parts.captures(find)),
            state,
        }
    }

    /// As `raw`, for a pattern that the search for runs of one class
    /// answers.
    fn class_repeat_raw(
        &mut self,
        r: &crate::class_repeat::ClassRepeat,
        prefix: &str,
        bool_only: bool,
        find: &Ident,
        state: TokenStream,
    ) -> Raw {
        let name = format_ident!("__{}repeat", prefix);
        self.class_repeat(r, &name);
        let shortest = quote!(#name(hay, start, true).map(|(_, e)| e));
        if bool_only {
            return Raw {
                shortest,
                is_match: None,
                captures: None,
                state,
            };
        }
        self.items.extend(quote! {
            #[inline]
            fn #find(hay: &[u8], start: usize, _state: &mut #state) -> ::core::option::Option<(usize, usize)> {
                #name(hay, start, false)
            }
        });
        let captures = quote! {
            match #name(hay, start, false) {
                ::core::option::Option::Some((s, e)) => {
                    if let ::core::option::Option::Some(x) = slots.get_mut(0) { *x = s; }
                    if let ::core::option::Option::Some(x) = slots.get_mut(1) { *x = e; }
                    true
                }
                ::core::option::Option::None => false,
            }
        };
        Raw {
            shortest,
            is_match: None,
            captures: Some(captures),
            state,
        }
    }

    /// Writes the functions of one pattern, each name prefixed by `prefix`.
    /// With `bool_only`, only `is_match` and `shortest` are written: a set
    /// needs nothing else.
    fn pattern(&mut self, compiled: &Compiled, prefix: &str, bool_only: bool) -> Fns {
        let k = self.k;
        let id = |s: &str| format_ident!("__{}{}", prefix, s);
        // Without the empty-match rule, the span search is the `find`
        // function.
        let find = id("find_at");
        let find_raw_name = if compiled.utf8_empty {
            id("find_raw")
        } else {
            find.clone()
        };
        let raw = self.raw(compiled, prefix, bool_only, &find_raw_name);
        let fns = Fns {
            is_match: id("is_match_at"),
            shortest: id("shortest_match_at"),
            find,
            captures: id("captures_at"),
            state: raw.state,
        };
        let shortest_raw = raw.shortest;
        let (shortest, state, is_match) = (&fns.shortest, &fns.state, &fns.is_match);
        // The empty-match rule needs the end of a match.
        let is_match_body = match raw.is_match {
            Some(any) if !compiled.utf8_empty => any,
            _ => quote!(#shortest(hay, start).is_some()),
        };
        self.items.extend(quote! {
            #[inline]
            fn #is_match(hay: &[u8], start: usize) -> bool {
                #is_match_body
            }
        });
        let Some(captures_raw) = raw.captures else {
            let body = if compiled.utf8_empty {
                quote!(#k::__private::imp::utf8_empty::shortest(hay, start, |hay, start| #shortest_raw))
            } else {
                shortest_raw
            };
            self.items.extend(quote! {
                fn #shortest(hay: &[u8], start: usize) -> ::core::option::Option<usize> {
                    #body
                }
            });
            return fns;
        };
        let (find, captures) = (&fns.find, &fns.captures);
        if compiled.utf8_empty {
            let e = quote!(#k::__private::imp::utf8_empty);
            self.items.extend(quote! {
                fn #shortest(hay: &[u8], start: usize) -> ::core::option::Option<usize> {
                    #e::shortest(hay, start, |hay, start| #shortest_raw)
                }
                fn #find(hay: &[u8], start: usize, state: &mut #state) -> ::core::option::Option<(usize, usize)> {
                    #e::find(hay, start, |hay, start| #find_raw_name(hay, start, state))
                }
                fn #captures(hay: &[u8], start: usize, slots: &mut [usize], state: &mut #state) -> bool {
                    #e::captures(hay, start, slots, |hay, start, slots| #captures_raw)
                }
            });
        } else {
            self.items.extend(quote! {
                #[inline]
                fn #shortest(hay: &[u8], start: usize) -> ::core::option::Option<usize> {
                    #shortest_raw
                }
                fn #captures(hay: &[u8], start: usize, slots: &mut [usize], state: &mut #state) -> bool {
                    #captures_raw
                }
            });
        }
        fns
    }
}

/// A DFA search that `Block::parts` wrote.
struct DfaSearch {
    name: Ident,
    /// The DFA can quit: the search then returns `Err`.
    quits: bool,
    /// The forward search takes the iterator's state (`Writes::memo`).
    memo: bool,
}

impl DfaSearch {
    /// The last arguments of a call of `fwd`: with an iterator's state,
    /// and with a new state, for a forward search that keeps its loop.
    fn memo_args(fwd: Option<&Self>, k: &TokenStream) -> (TokenStream, TokenStream) {
        if fwd.is_some_and(|f| f.memo) {
            (
                quote!(, state),
                quote!(, &mut #k::__private::imp::SearchState::new()),
            )
        } else {
            (quote!(), quote!())
        }
    }
}

/// Where `find` takes the start of a match from. `forward` holds when
/// `find` runs the forward DFA search.
const fn span_start(prog: &crate::plan::Program, forward: bool) -> MatchStart {
    match prog.start {
        MatchStart::HaystackEnd => MatchStart::HaystackEnd,
        s if forward => s,
        _ => MatchStart::MatchEnd,
    }
}

/// What `Block::parts` wrote for one pattern, and the facts that its
/// searches branch on.
struct Parts<'c> {
    k: TokenStream,
    span_start: MatchStart,
    pre: Option<Ident>,
    /// The search for literals that every match holds
    /// (`Program::screen`).
    screen: Option<Ident>,
    st: Option<StNames>,
    fwd: Option<DfaSearch>,
    rev: Option<DfaSearch>,
    inner: Option<Ident>,
    tdfa: Option<Ident>,
    /// `Program::tdfa_alone`.
    tdfa_alone: bool,
    bs: Option<BitSetNames>,
    /// The literals that are the matches.
    literals: Option<&'c Vec<crate::prefilter::Folded>>,
    /// The scratch arguments of the forward search, for the parameters
    /// that only some calls read.
    sa: TokenStream,
    /// As `sa`, with a new state: for a search without one.
    sa_new: TokenStream,
    /// The iterator's `state` as the last argument, when the forward
    /// search takes it.
    memo_arg: TokenStream,
    /// Captures are group 0 alone: the span from `find`.
    group0_only: bool,
}

impl Parts<'_> {
    /// `find` gives the span without the bit-set automaton.
    const fn span_known(&self) -> bool {
        self.rev.is_some() || self.span_start.forward_only()
    }

    /// The bit-set search for the first match end. The plan builds the
    /// bit-set automaton wherever a search calls this.
    fn bs_shortest(&self) -> TokenStream {
        let f = &self.bs.as_ref().expect("a bit-set search").shortest;
        quote!(#f(hay, start))
    }

    /// The bit-set search from `start`, to a known end or to any.
    fn bs_find(&self, end: &TokenStream, slots: &TokenStream) -> TokenStream {
        let f = &self.bs.as_ref().expect("a bit-set search").find;
        quote!(#f(hay, start, #end, #slots))
    }

    /// A full search for the span with the bit-set automaton. With a known
    /// end, only the start is searched.
    fn span_search(&self, end: Option<TokenStream>) -> TokenStream {
        self.bs_find(&end.unwrap_or_else(|| quote!(usize::MAX)), &quote!(&mut []))
    }

    /// The match end from the forward search `fwd`. With no match it
    /// returns, and where `fwd` quits it returns the bit-set search.
    fn fwd_end(&self, fwd: &DfaSearch) -> TokenStream {
        let (some, none) = (
            quote!(::core::option::Option::Some),
            quote!(::core::option::Option::None),
        );
        let (sa, quits, fwd) = (&self.sa, fwd.quits, &fwd.name);
        if quits {
            let (ok, err) = (
                quote!(::core::result::Result::Ok),
                quote!(::core::result::Result::Err),
            );
            let fallback = self.span_search(None);
            quote!(match #fwd(hay, start, false, false #sa) { #ok(#some(e)) => e, #ok(#none) => return #none, #err(()) => return #fallback })
        } else {
            quote!(match #fwd(hay, start, false, false #sa) { #some(e) => e, #none => return #none })
        }
    }

    /// The first match end, without the empty-match rule for text.
    fn shortest(&self) -> TokenStream {
        self.screened(self.shortest_body())
    }

    /// The leftmost-first span, without the empty-match rule for text,
    /// after the screen (`Program::screen`) where there is one and the
    /// iteration's `state` wants it.
    fn find(&self) -> TokenStream {
        let body = self.find_body();
        match &self.screen {
            Some(screen) => quote! {{
                if state.screens(start) {
                    match #screen(hay, start) {
                        ::core::option::Option::Some(i) => state.screened(start, i),
                        ::core::option::Option::None => return ::core::option::Option::None,
                    }
                }
                #body
            }},
            None => body,
        }
    }

    /// `body`, a function body that returns an `Option`, after the screen
    /// (`Program::screen`) where there is one.
    fn screened(&self, body: TokenStream) -> TokenStream {
        match &self.screen {
            Some(screen) => quote! {{
                if #screen(hay, start).is_none() {
                    return ::core::option::Option::None;
                }
                #body
            }},
            None => body,
        }
    }

    /// `shortest` without the screen.
    fn shortest_body(&self) -> TokenStream {
        let (some, none) = (
            quote!(::core::option::Option::Some),
            quote!(::core::option::Option::None),
        );
        let (k, sa) = (&self.k, &self.sa_new);
        if let Some(st) = &self.st {
            let (len, f) = (&st.len, &st.find);
            return quote!(#f(hay, start).map(|i| i + #len));
        }
        let Some(DfaSearch {
            name: fwd, quits, ..
        }) = &self.fwd
        else {
            return self.bs_shortest();
        };
        if *quits {
            let fallback = self.bs_shortest();
            return quote!(match #fwd(hay, start, false, true #sa) {
                ::core::result::Result::Ok(r) => r,
                ::core::result::Result::Err(()) => #fallback,
            });
        }
        if let (MatchStart::HaystackEnd, Some(DfaSearch { name: rev, .. })) =
            (self.span_start, &self.rev)
        {
            return quote!(match #rev(hay, start, hay.len()) { #some(_) => #some(hay.len()), #none => #none });
        }
        if let Some(inner) = &self.inner {
            return quote! {
                match #inner(hay, start, true, &mut #k::__private::imp::SearchState::new()) {
                    ::core::result::Result::Ok(r) => r.map(|(_, e)| e),
                    ::core::result::Result::Err(()) => #fwd(hay, start, false, true #sa),
                }
            };
        }
        quote!(#fwd(hay, start, false, true #sa))
    }

    /// `find` without the screen.
    fn find_body(&self) -> TokenStream {
        let (some, none) = (
            quote!(::core::option::Option::Some),
            quote!(::core::option::Option::None),
        );
        if let Some(literals) = self.literals {
            // At the leftmost candidate where a literal starts, the first
            // one in preference order is the leftmost-first match.
            let pre = self.pre.as_ref().expect("literals have a prefilter");
            let checks = literals.iter().map(|l| {
                let n = l.len();
                let starts = prefilter::starts(&self.k, l);
                quote!(if #starts { return #some((p, p + #n)); })
            });
            return quote! {
                let mut at = start;
                loop {
                    let p = #pre(hay, at)?;
                    #(#checks)*
                    at = p + 1;
                }
            };
        }
        if let Some(st) = &self.st {
            let (len, f) = (&st.len, &st.find);
            return quote!(#f(hay, start).map(|i| (i, i + #len)));
        }
        if let (MatchStart::HaystackEnd, Some(DfaSearch { name: rev, .. })) =
            (self.span_start, &self.rev)
        {
            return quote!(match #rev(hay, start, hay.len()) { #some(s) => #some((s, hay.len())), #none => #none });
        }
        if let (MatchStart::ForwardScan, Some(DfaSearch { name: fwd, .. })) =
            (self.span_start, &self.fwd)
        {
            let memo = &self.memo_arg;
            return quote! {{
                let mut left = start;
                #fwd(hay, start, false, false, &mut left #memo).map(|end| (left, end))
            }};
        }
        if let (MatchStart::Candidate, Some(DfaSearch { name: fwd, .. })) =
            (self.span_start, &self.fwd)
        {
            let pre = self.pre.as_ref().expect("a verified span has a prefilter");
            let sa = &self.sa;
            return quote! {
                let mut at = start;
                loop {
                    let p = #pre(hay, at)?;
                    if let #some(e) = #fwd(hay, p, true, false #sa) {
                        return #some((p, e));
                    }
                    at = p + 1;
                }
            };
        }
        if let (MatchStart::SearchStart, Some(fwd)) = (self.span_start, &self.fwd) {
            let end = self.fwd_end(fwd);
            return quote! {{
                let end = #end;
                #some((start, end))
            }};
        }
        if let (Some(fwd), Some(rev)) = (&self.fwd, &self.rev) {
            let end = self.fwd_end(fwd);
            let quits = rev.quits;
            let rev = &rev.name;
            let span = if quits {
                let (ok, err) = (
                    quote!(::core::result::Result::Ok),
                    quote!(::core::result::Result::Err),
                );
                let fallback = self.span_search(Some(quote!(end)));
                quote!(match #rev(hay, start, end) { #ok(#some(s)) => #some((s, end)), #ok(#none) => #none, #err(()) => #fallback })
            } else {
                quote!(match #rev(hay, start, end) { #some(s) => #some((s, end)), #none => #none })
            };
            let plain = quote! {{
                let end = #end;
                #span
            }};
            return match &self.inner {
                Some(inner) => quote! {
                    match #inner(hay, start, false, state) {
                        ::core::result::Result::Ok(r) => r,
                        ::core::result::Result::Err(()) => #plain,
                    }
                },
                None => plain,
            };
        }
        if let (Some(fwd), Some(_)) = (&self.fwd, &self.bs) {
            // No reverse DFA: the forward DFA gives the end, and the bit-set
            // automaton the leftmost start of a match that ends there.
            let end = self.fwd_end(fwd);
            let span = self.span_search(Some(quote!(end)));
            return quote! {{
                let end = #end;
                #span
            }};
        }
        self.span_search(None)
    }

    /// The captures of the leftmost-first match, without the empty-match
    /// rule for text. `find` is the span search.
    fn captures(&self, find: &Ident) -> TokenStream {
        let (some, none) = (
            quote!(::core::option::Option::Some),
            quote!(::core::option::Option::None),
        );
        if let Some(st) = &self.st {
            let (f, fill) = (&st.find, &st.fill);
            return quote! {
                match #f(hay, start) {
                    #some(s) => { #fill true }
                    #none => false,
                }
            };
        }
        if self.group0_only {
            return quote! {
                match #find(hay, start, state) {
                    #some((s, e)) => {
                        if let ::core::option::Option::Some(x) = slots.get_mut(0) { *x = s; }
                        if let ::core::option::Option::Some(x) = slots.get_mut(1) { *x = e; }
                        true
                    }
                    #none => false,
                }
            };
        }
        if let Some(t) = &self.tdfa {
            if self.tdfa_alone {
                // Every match starts at offset 0 (`\A`).
                return quote!(start == 0 && #t(hay, 0, hay.len(), slots));
            }
            return quote! {
                match #find(hay, start, state) {
                    #some((s, e)) => #t(hay, s, e, slots),
                    #none => false,
                }
            };
        }
        if self.bs.is_some() && self.span_known() {
            // The span is known: the search starts at its start and ends at
            // its end, where the leftmost-first match is the same one.
            let call = self.bs_find(&quote!(e), &quote!(slots));
            return quote! {
                match #find(hay, start, state) {
                    #some((s, e)) => { let start = s; #call.is_some() }
                    #none => false,
                }
            };
        }
        if let (
            Some(DfaSearch {
                name: fwd, quits, ..
            }),
            Some(_),
        ) = (&self.fwd, &self.bs)
        {
            let sa = &self.sa;
            let call = self.bs_find(&quote!(end), &quote!(slots));
            if *quits {
                let any = self.bs_find(&quote!(usize::MAX), &quote!(slots));
                return quote! {
                    match #fwd(hay, start, false, false #sa) {
                        ::core::result::Result::Ok(#some(end)) => #call.is_some(),
                        ::core::result::Result::Ok(#none) => false,
                        ::core::result::Result::Err(()) => #any.is_some(),
                    }
                };
            }
            return quote! {
                match #fwd(hay, start, false, false #sa) {
                    #some(end) => #call.is_some(),
                    #none => false,
                }
            };
        }
        let call = self.bs_find(&quote!(usize::MAX), &quote!(slots));
        quote!(#call.is_some())
    }
}
