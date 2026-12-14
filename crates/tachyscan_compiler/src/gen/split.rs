//! The searches of a pattern in parts: each part is a run of branches of
//! the pattern as an alternation (`plan::branches`) with searches of its
//! own.
//!
//! The leftmost-first match of `A|B` is the match of the part whose match
//! starts first, and of the earlier part when two start at the same
//! offset: from one start, every match of `A` comes before every match of
//! `B` in preference order.

use super::{format_ident, quote, Block, Compiled, Ident, Literal, Raw, TokenStream};
use crate::plan::Part;

/// The functions written for the parts.
struct PartFns<'c> {
    /// `fn(&[u8], usize) -> Option<usize>` of each part.
    shortest: Vec<Ident>,
    /// The raw find of each part, which takes the part's state.
    finds: Vec<Ident>,
    /// The raw captures of each part, with the part and its state type.
    captures: Vec<(Ident, &'c Part, TokenStream)>,
}

impl Block<'_> {
    /// The raw searches of a split pattern, as `Block::raw`.
    pub(super) fn split(
        &mut self,
        compiled: &Compiled,
        prefix: &str,
        bool_only: bool,
        find: &Ident,
    ) -> Raw {
        let k = self.k;
        let fns = self.split_parts(compiled, prefix, bool_only);
        let n = compiled.split.len();
        let state = quote!(#k::__private::imp::SplitState<#n>);
        let shortest = &fns.shortest;
        // A match of any part is a match of the whole.
        let is_match = Some(quote!(false #(|| #shortest(hay, start).is_some())*));
        // The first match end of the whole is the first of the parts: it is
        // at most the end of the leftmost-first match, whichever part has
        // that match.
        let shortest = quote! {{
            let mut best: ::core::option::Option<usize> = ::core::option::Option::None;
            #(
                if let ::core::option::Option::Some(e) = #shortest(hay, start) {
                    if best.is_none_or(|b| e < b) {
                        best = ::core::option::Option::Some(e);
                    }
                }
            )*
            best
        }};
        if bool_only {
            return Raw {
                shortest,
                is_match,
                captures: None,
                state,
            };
        }
        let win = self.split_find(&fns.finds, find, &state);
        let captures = self.split_captures(&fns.captures, &win);
        Raw {
            shortest,
            is_match,
            captures: Some(captures),
            state,
        }
    }

    /// Writes the raw searches of each part, with the name prefix
    /// `{prefix}s{i}_`.
    fn split_parts<'c>(
        &mut self,
        compiled: &'c Compiled,
        prefix: &str,
        bool_only: bool,
    ) -> PartFns<'c> {
        let mut fns = PartFns {
            shortest: Vec::new(),
            finds: Vec::new(),
            captures: Vec::new(),
        };
        for (i, part) in compiled.split.iter().enumerate() {
            let prefix = format!("{prefix}s{i}_");
            let id = |s: &str| format_ident!("__{}{}", prefix, s);
            let (part_shortest, part_find) = (id("shortest_raw"), id("find_raw"));
            let raw = self.raw(&part.compiled, &prefix, bool_only, &part_find);
            let body = raw.shortest;
            self.items.extend(quote! {
                #[inline]
                fn #part_shortest(hay: &[u8], start: usize) -> ::core::option::Option<usize> {
                    #body
                }
            });
            fns.shortest.push(part_shortest);
            if let Some(body) = raw.captures {
                let (part_captures, state) = (id("captures_raw"), raw.state);
                self.items.extend(quote! {
                    fn #part_captures(hay: &[u8], start: usize, slots: &mut [usize], state: &mut #state) -> bool {
                        #body
                    }
                });
                fns.finds.push(part_find);
                fns.captures.push((part_captures, part, state));
            }
        }
        fns
    }

    /// Writes `find` and the function that gives the leftmost-first match
    /// with its part, and returns the name of that function. A part after
    /// the first wins only with a match that starts before the best so far,
    /// so none is searched once a match starts at `start`.
    fn split_find(&mut self, finds: &[Ident], find: &Ident, state: &TokenStream) -> Ident {
        let win = format_ident!("{}_part", find);
        let searches = finds.iter().enumerate().map(|(i, f)| {
            let i = Literal::usize_unsuffixed(i);
            quote! {
                if best.is_none_or(|b| b.0 > start) {
                    if let ::core::option::Option::Some((s, e)) = state.find(#i, start, |pre| #f(hay, start, pre)) {
                        if best.is_none_or(|b| s < b.0) {
                            best = ::core::option::Option::Some((s, e, #i));
                        }
                    }
                }
            }
        });
        self.items.extend(quote! {
            #[inline]
            fn #win(hay: &[u8], start: usize, state: &mut #state) -> ::core::option::Option<(usize, usize, usize)> {
                let mut best: ::core::option::Option<(usize, usize, usize)> = ::core::option::Option::None;
                #(#searches)*
                best
            }
            #[inline]
            fn #find(hay: &[u8], start: usize, state: &mut #state) -> ::core::option::Option<(usize, usize)> {
                #win(hay, start, state).map(|(s, e, _)| (s, e))
            }
        });
        win
    }

    /// The body of the raw captures: the groups of the winning part, from
    /// its start, where the part's leftmost-first match is the same one.
    /// The slots of the other parts are unset, also after an earlier call
    /// with the same slots.
    fn split_captures(&self, captures: &[(Ident, &Part, TokenStream)], win: &Ident) -> TokenStream {
        let k = self.k;
        let fills = captures.iter().enumerate().map(|(i, (f, part, pstate))| {
            let i = Literal::usize_unsuffixed(i);
            let len = part.compiled.main.nfa.slots;
            let copies = part.groups.iter().enumerate().flat_map(|(g, &to)| {
                [0, 1].map(|half| {
                    let (to, from) = (2 * to + half, 2 * (g + 1) + half);
                    quote! {
                        if let ::core::option::Option::Some(x) = slots.get_mut(#to) {
                            *x = own[#from];
                        }
                    }
                })
            });
            quote! {
                #i => {
                    let mut own = [#k::__private::NONE; #len];
                    if !#f(hay, s, &mut own, &mut <#pstate>::new()) {
                        return false;
                    }
                    #(#copies)*
                }
            }
        });
        quote! {{
            let ::core::option::Option::Some((s, e, part)) = #win(hay, start, state) else {
                return false;
            };
            for x in slots.iter_mut() {
                *x = #k::__private::NONE;
            }
            match part {
                #(#fills)*
                _ => unreachable!(),
            }
            if let ::core::option::Option::Some(x) = slots.get_mut(0) {
                *x = s;
            }
            if let ::core::option::Option::Some(x) = slots.get_mut(1) {
                *x = e;
            }
            true
        }}
    }
}
