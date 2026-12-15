//! The bit-set automaton: a forward scan for the first match end, and the
//! steps of the leftmost-first search with captures in `bitset::find`.

use super::{Block, Ident, Literal, TokenStream, format_ident, quote};
use crate::bitset::{BitSet, Reach, Step};
use crate::num::narrow;

/// Names of the generated searches.
pub(super) struct BitSetNames {
    /// `fn(hay, start) -> Option<usize>`: the first match end.
    pub shortest: Ident,
    /// `fn(hay, start, end, slots) -> Option<(usize, usize)>`: the
    /// leftmost-first match at or after `start` and its captures. An `end`
    /// of `usize::MAX` is not known; any other is the end of the match.
    pub find: Ident,
}

/// The searches to generate.
#[derive(Clone, Copy)]
pub(super) struct Want {
    pub shortest: bool,
    pub find: bool,
    /// The caller drops an empty match inside a code point
    /// (`imp::utf8_empty`).
    pub utf8_empty: bool,
}

/// The word that holds bit `p`, and the bit in that word.
fn word_bit(p: usize) -> (usize, u32) {
    (p / 64, narrow(p % 64))
}

fn words(set: &[bool], k: usize) -> Vec<u64> {
    let mut v = vec![0u64; k];
    for (p, &on) in set.iter().enumerate() {
        if on {
            v[p / 64] |= 1 << (p % 64);
        }
    }
    v
}

fn word_lit(v: &[u64]) -> TokenStream {
    let ws = v.iter().map(|&w| Literal::u64_suffixed(w));
    quote!([#(#ws),*])
}

/// `r[w] |= c & t` for each non-zero word `c` of `set`, where `t` is all
/// ones when bit `src` of `x` is set.
fn exception(x: &Ident, src: usize, set: &[u64]) -> TokenStream {
    let (w, b) = word_bit(src);
    let ors = set
        .iter()
        .enumerate()
        .filter(|&(_, &c)| c != 0)
        .map(|(i, &c)| {
            let c = Literal::u64_suffixed(c);
            quote!(r[#i] |= #c & t;)
        });
    quote!({ let t = 0u64.wrapping_sub((#x[#w] >> #b) & 1); #(#ors)* })
}

/// The positions that `r`, a closure after position `p`, reaches beyond
/// the shift `p -> p + 1`, in `nwords` words. `sh` marks the shifts.
fn exceptions_of(sh: &[bool], p: usize, r: &Reach, nwords: usize) -> Vec<u64> {
    let mut v = r.pos.clone();
    if sh[p] {
        v[p + 1] = false;
    }
    words(&v, nwords)
}

/// The shift `p -> p + 1` of the positions in `shift_words`, word by word: the
/// forward step from `x` and the backward step from `y`.
fn shift(shift_words: &[u64], x: &Ident, y: &Ident) -> (Vec<TokenStream>, Vec<TokenStream>) {
    let mut fwd = Vec::new();
    let mut bwd = Vec::new();
    for (w, &sw) in shift_words.iter().enumerate() {
        let cw = Literal::u64_suffixed(sw);
        let carry = if w > 0 {
            let (pw, pc) = (w - 1, Literal::u64_suffixed(shift_words[w - 1]));
            quote!(| (#x[#pw] & #pc) >> 63)
        } else {
            quote!()
        };
        fwd.push(quote!(r[#w] = (#x[#w] & #cw) << 1 #carry;));
        let carry = if w + 1 < shift_words.len() {
            let nw = w + 1;
            quote!(| (#y[#nw] << 63) & #cw)
        } else {
            quote!()
        };
        bwd.push(quote!(r[#w] = (#y[#w] >> 1) & #cw #carry;));
    }
    (fwd, bwd)
}

/// The walk keeps its stamps and stack on the call stack up to this size.
const WALK_STACK_BYTES: usize = 16 * 1024;

/// The names and facts that the code of one bit-set automaton shares.
struct BitSetCode<'a> {
    automaton: &'a BitSet,
    lib: &'a TokenStream,
    /// The Unicode helpers of the runtime.
    uni: TokenStream,
    nwords: usize,
    nctx: usize,
    /// An offset has more than one class: the pattern has assertions.
    looks: bool,
    /// The type of a set of positions, and the empty set.
    ty: TokenStream,
    zero: TokenStream,
    mask_t: Ident,
    fin_t: Ident,
    s0_t: Ident,
    sacc_t: Ident,
    class_t: Ident,
    map_t: Ident,
    exc_t: Ident,
    reach_t: Ident,
    next_t: Ident,
    succ: Ident,
    pred: Ident,
    unit: Ident,
    before: Ident,
    after: Ident,
    hit: Ident,
    /// The prefix of the names of the statics.
    up: String,
}

/// The code of the walk of the search with captures.
struct Walk {
    /// One match arm for each step that does not fail.
    arms: Vec<TokenStream>,
    /// The `REACH` rows that the arms read.
    reach_rows: Vec<TokenStream>,
    /// The most entries that the walk pushes on its stack.
    nstk: usize,
}

impl<'a> BitSetCode<'a> {
    fn new(lib: &'a TokenStream, automaton: &'a BitSet, name: &Ident) -> Self {
        let nwords = automaton.words();
        let up = name.to_string().to_uppercase();
        let const_name = |s: &str| format_ident!("{}_{}", up, s);
        let fn_name = |s: &str| format_ident!("{}_{}", name, s);
        Self {
            automaton,
            lib,
            uni: quote!(#lib::__private::unicode),
            nwords,
            nctx: automaton.contexts(),
            looks: automaton.nclass > 1,
            ty: quote!([u64; #nwords]),
            zero: quote!([0u64; #nwords]),
            mask_t: const_name("MASK"),
            fin_t: const_name("FIN"),
            s0_t: const_name("S0"),
            sacc_t: const_name("SACC"),
            class_t: const_name("CLASS"),
            map_t: const_name("MAP"),
            exc_t: const_name("EXC"),
            reach_t: const_name("REACH"),
            next_t: const_name("NEXT"),
            succ: fn_name("succ"),
            pred: fn_name("pred"),
            unit: fn_name("unit"),
            before: fn_name("before"),
            after: fn_name("after"),
            hit: fn_name("hit"),
            up,
        }
    }

    /// The context of an offset is read from the text around it when
    /// decoding decides a class or the offset can be inside a sequence.
    const fn full(&self) -> bool {
        self.automaton.decoded.is_some() || self.automaton.inside.is_some()
    }

    /// The context `other` of offset `i`, or the context of an offset
    /// inside a sequence.
    fn in_seq(&self, i: &TokenStream, other: TokenStream) -> TokenStream {
        let uni = &self.uni;
        match self.automaton.inside {
            Some(c) => {
                let nc = self.automaton.nclass;
                let ic = c as usize * nc + c as usize;
                quote!(if #uni::inside(hay, #i) { #ic } else { #other })
            }
            None => other,
        }
    }

    /// The context of offset `i`, read from the text around it.
    fn ctx_at(&self, i: &TokenStream) -> TokenStream {
        let Self { before, after, .. } = self;
        let nc = self.automaton.nclass;
        if self.looks {
            self.in_seq(i, quote!(#before(hay, #i) * #nc + #after(hay, #i)))
        } else {
            quote!(0usize)
        }
    }

    /// The tables that both searches read: the positions that read each
    /// unit, and per context the accepting positions, the start set, and
    /// whether the start accepts.
    fn tables(&self) -> TokenStream {
        let Self {
            automaton,
            nwords,
            nctx,
            ty,
            mask_t,
            fin_t,
            s0_t,
            sacc_t,
            ..
        } = self;
        let mut accepting = Vec::new();
        let mut s0s = Vec::new();
        let mut saccs = Vec::new();
        for c in 0..*nctx {
            let fin: Vec<bool> = automaton.after.iter().map(|a| a.at(c).accept).collect();
            accepting.push(word_lit(&words(&fin, *nwords)));
            s0s.push(word_lit(&words(&automaton.start.at(c).pos, *nwords)));
            saccs.push(automaton.start.at(c).accept);
        }
        let units = automaton.units;
        let masks = automaton.masks.iter().map(|s| word_lit(&words(s, *nwords)));
        quote! {
            static #mask_t: [#ty; #units] = [#(#masks),*];
            static #fin_t: [#ty; #nctx] = [#(#accepting),*];
            static #s0_t: [#ty; #nctx] = [#(#s0s),*];
            static #sacc_t: [bool; #nctx] = [#(#saccs),*];
        }
    }

    /// The rows of the exceptions that depend on the context: the first
    /// row of each such position, the row of each position and context
    /// after that first row, and the rows. Such a position reads them from
    /// `EXC[base + MAP[p * nctx + c]]`.
    fn context_rows(&self, sh: &[bool]) -> (Vec<usize>, Vec<u8>, Vec<TokenStream>) {
        let (automaton, nwords, nctx) = (self.automaton, self.nwords, self.nctx);
        let positions = automaton.m;
        let mut exc_rows: Vec<TokenStream> = Vec::new();
        let mut base = vec![usize::MAX; positions];
        let mut map: Vec<u8> = Vec::new();
        let dep = |p: usize| automaton.after[p].sets.len() > 1;
        if (0..positions).any(dep) {
            map = vec![0u8; positions * nctx];
            for p in (0..positions).filter(|&p| dep(p)) {
                base[p] = exc_rows.len();
                for r in &automaton.after[p].sets {
                    exc_rows.push(word_lit(&exceptions_of(sh, p, r, nwords)));
                }
                for c in 0..nctx {
                    map[p * nctx + c] = narrow(automaton.after[p].of_ctx[c]);
                }
            }
        }
        (base, map, exc_rows)
    }

    /// The forward step `succ` and the backward step `pred`: the shift
    /// `p -> p + 1` where it holds in every context, and the rest as
    /// exceptions.
    fn steps(&self, want: Want) -> TokenStream {
        let Self {
            automaton,
            nwords,
            nctx,
            ty,
            zero,
            map_t,
            exc_t,
            succ,
            pred,
            ..
        } = self;
        let positions = automaton.m;
        let sh: Vec<bool> = (0..positions)
            .map(|p| p + 1 < positions && automaton.after[p].sets.iter().all(|r| r.pos[p + 1]))
            .collect();
        let shift_words = words(&sh, *nwords);
        let (base, map, exc_rows) = self.context_rows(&sh);
        let dep = |p: usize| automaton.after[p].sets.len() > 1;
        let fwd_arg = format_ident!("x");
        let bwd_arg = format_ident!("y");
        let (mut fwd, mut bwd) = shift(&shift_words, &fwd_arg, &bwd_arg);
        // Constant exceptions: forward by source, backward by target.
        let mut fixed = vec![vec![false; positions]; positions];
        for p in (0..positions).filter(|&p| !dep(p)) {
            let e = exceptions_of(&sh, p, &automaton.after[p].sets[0], *nwords);
            if e.iter().any(|&w| w != 0) {
                fwd.push(exception(&fwd_arg, p, &e));
                for q in 0..positions {
                    fixed[q][p] = e[q / 64] >> (q % 64) & 1 == 1;
                }
            }
        }
        for (q, srcs) in fixed.iter().enumerate() {
            let e = words(srcs, *nwords);
            if e.iter().any(|&w| w != 0) {
                bwd.push(exception(&bwd_arg, q, &e));
            }
        }
        for p in (0..positions).filter(|&p| dep(p)) {
            let (pw, pb) = word_bit(p);
            let bp = base[p];
            let at = quote!(&#exc_t[#bp + #map_t[#p * #nctx + c] as usize]);
            fwd.push(quote!({
                let t = 0u64.wrapping_sub((#fwd_arg[#pw] >> #pb) & 1);
                let e = #at;
                for w in 0..#nwords { r[w] |= e[w] & t; }
            }));
            bwd.push(quote!({
                let e = #at;
                let mut h = 0u64;
                for w in 0..#nwords { h |= e[w] & #bwd_arg[w]; }
                r[#pw] |= ((h != 0) as u64) << #pb;
            }));
        }
        let mut items = TokenStream::new();
        if want.shortest {
            items.extend(quote! {
                #[inline(always)]
                fn #succ(c: usize, #fwd_arg: &#ty) -> #ty {
                    let mut r = #zero;
                    #(#fwd)*
                    r
                }
            });
        }
        if want.find {
            items.extend(quote! {
                #[inline(always)]
                fn #pred(c: usize, #bwd_arg: &#ty) -> #ty {
                    let mut r = #zero;
                    #(#bwd)*
                    r
                }
            });
        }
        if !map.is_empty() {
            let (nm, ne) = (map.len(), exc_rows.len());
            let ml = Literal::byte_string(&map);
            items.extend(quote! {
                static #map_t: [u8; #nm] = *#ml;
                static #exc_t: [#ty; #ne] = [#(#exc_rows),*];
            });
        }
        items
    }

    /// The class of each side of an offset: `before(hay, at)` and
    /// `after(hay, at)`, 0 at an edge of the haystack. `back` is the
    /// decoder of the unit that ends at an offset, over code points.
    fn sides(&self, back: Option<&Ident>) -> TokenStream {
        let Self {
            automaton,
            uni,
            class_t,
            unit,
            before,
            after,
            ..
        } = self;
        let units = automaton.units;
        let classes = Literal::byte_string(&automaton.class);
        let (unit_before, unit_after) = back.map_or_else(
            || {
                (
                    quote!(#class_t[hay[at - 1] as usize] as usize),
                    quote!(#class_t[hay[at] as usize] as usize),
                )
            },
            |back| {
                (
                    quote!(#class_t[#back(hay, at).0 as usize] as usize),
                    quote!(#class_t[#unit(hay, at).0] as usize),
                )
            },
        );
        let (before_body, after_body) = match automaton.decoded {
            None => (unit_before, unit_after),
            Some(d) => {
                let (dw, dot, di) = (d.word as usize, d.other as usize, d.invalid as usize);
                let of = |v: TokenStream| {
                    quote!({
                        let v = #v;
                        if v == #uni::INVALID { #di } else if #uni::is_word_char(v) { #dw } else { #dot }
                    })
                };
                let db = of(quote!(#uni::decode_last(hay, at)));
                let da = of(quote!(#uni::decode(hay, at)));
                (
                    quote!(if hay[at - 1] < 0x80 { #unit_before } else #db),
                    quote!(if hay[at] < 0x80 { #unit_after } else #da),
                )
            }
        };
        quote! {
            static #class_t: [u8; #units] = *#classes;
            #[inline(always)]
            fn #before(hay: &[u8], at: usize) -> usize {
                if at == 0 { 0 } else { #before_body }
            }
            #[inline(always)]
            fn #after(hay: &[u8], at: usize) -> usize {
                if at >= hay.len() { 0 } else { #after_body }
            }
        }
    }

    /// The forward scan `shortest`: the first offset where a match ends.
    fn shortest(&self, back: Option<&Ident>, shortest: &Ident) -> TokenStream {
        let Self {
            nwords,
            looks,
            zero,
            mask_t,
            fin_t,
            s0_t,
            sacc_t,
            class_t,
            succ,
            unit,
            before,
            after,
            ..
        } = self;
        let nc = self.automaton.nclass;
        // The classes of the sides of `i` in the scan, where `u` is the
        // unit that ends at `i` or starts there. Units give them directly
        // unless the text around `i` decides them.
        let (side_prev, side_next) = match (looks, self.full()) {
            (false, _) => (quote!(0usize), quote!(0usize)),
            (true, true) => (quote!(#before(hay, i)), quote!(#after(hay, i))),
            (true, false) => (quote!(#class_t[u] as usize), quote!(#class_t[u] as usize)),
        };
        let (ctx_now, prev0) = if *looks {
            (
                self.in_seq(&quote!(i), quote!(prev * #nc + nxt)),
                quote!(#before(hay, start)),
            )
        } else {
            (quote!(0usize), quote!(0usize))
        };
        // Over code points, no match starts inside a scalar value.
        let to_boundary = if back.is_some() {
            quote!(while start < hay.len() && hay[start] & 0xC0 == 0x80 {
                start += 1;
            })
        } else {
            quote!()
        };
        quote! {
            fn #shortest(hay: &[u8], mut start: usize) -> ::core::option::Option<usize> {
                #to_boundary
                let n = hay.len();
                let mut i = start;
                let mut prev = #prev0;
                let (mut u, mut l) = if i < n { #unit(hay, i) } else { (0, 0) };
                let mut nxt = if i < n { #side_next } else { 0usize };
                let mut c = #ctx_now;
                if #sacc_t[c] { return ::core::option::Option::Some(i); }
                let mut a = #s0_t[c];
                while i < n {
                    let mb = &#mask_t[u];
                    let mut x = #zero;
                    for w in 0..#nwords { x[w] = a[w] & mb[w]; }
                    i += l;
                    prev = #side_prev;
                    if i < n { let t = #unit(hay, i); u = t.0; l = t.1; nxt = #side_next; } else { nxt = 0; }
                    c = #ctx_now;
                    let fin = &#fin_t[c];
                    let mut hit = 0u64;
                    for w in 0..#nwords { hit |= x[w] & fin[w]; }
                    if hit != 0 || #sacc_t[c] { return ::core::option::Option::Some(i); }
                    let s = #succ(c, &x);
                    let s0 = &#s0_t[c];
                    for w in 0..#nwords { a[w] = s[w] | s0[w]; }
                }
                ::core::option::Option::None
            }
        }
    }

    /// The arms of the depth-first search of the epsilon states that
    /// `bitset::find` runs. A stack entry explores a state, or restores a
    /// slot when its number is past the states.
    fn walk(&self) -> Walk {
        let Self {
            automaton,
            lib,
            nwords,
            reach_t,
            hit,
            ..
        } = self;
        let nst = automaton.steps.len();
        let nst_u: u32 = narrow(nst);
        let mut reach_rows: Vec<TokenStream> = Vec::new();
        let mut reach_row = vec![usize::MAX; nst];
        let mut nstk = 1usize;
        let push = |s: u32| quote!({ stk[sp] = (#s, 0); sp += 1; });
        let mut arms = Vec::new();
        let more = syn_label("more");
        for (s, step) in automaton.steps.iter().enumerate() {
            let su: u32 = narrow(s);
            let body = match step {
                Step::Fail => continue,
                Step::Read(ps) => {
                    let tests = ps.iter().map(|&q| {
                        let (qw, qb) = word_bit(q);
                        quote! {
                            if (cs[#qw] >> #qb) & 1 != 0 { return #q; }
                            if (bs[#qw] >> #qb) & 1 != 0 { break #more; }
                        }
                    });
                    quote!({ #(#tests)* })
                }
                Step::Match => quote!(if end == usize::MAX || i == end {
                    return #lib::__private::bitset::MATCH;
                }),
                Step::Alts(alts) if alts.len() == 1 => {
                    nstk += 1;
                    push(alts[0])
                }
                Step::Alts(alts) => {
                    // An alternative is tried only when it can reach a
                    // position that is not dead, or Match.
                    let mut tries = Vec::new();
                    for &a in alts.iter().rev() {
                        let ai = a as usize;
                        let mut cond = Vec::new();
                        if automaton.reach[ai].iter().any(|&v| v) {
                            if reach_row[ai] == usize::MAX {
                                reach_row[ai] = reach_rows.len();
                                reach_rows.push(word_lit(&words(&automaton.reach[ai], *nwords)));
                            }
                            let r = reach_row[ai];
                            cond.push(quote!(#hit(&any, &#reach_t[#r])));
                        }
                        if automaton.matchable[ai] {
                            cond.push(quote!((end == usize::MAX || i == end)));
                        }
                        let Some(cond) = cond
                            .into_iter()
                            .reduce(|left, right| quote!(#left || #right))
                        else {
                            continue;
                        };
                        nstk += 1;
                        let p = push(a);
                        tries.push(quote!(if #cond #p));
                    }
                    quote!({ #(#tries)* })
                }
                Step::Capture { slot, next } => {
                    nstk += 2;
                    let sl = *slot as usize;
                    let rs = nst_u + *slot;
                    let p = push(*next);
                    quote!({ stk[sp] = (#rs, slots[#sl]); sp += 1; slots[#sl] = i; #p })
                }
                Step::Look { ctx, next } => {
                    nstk += 1;
                    let cl = Literal::u64_suffixed(*ctx);
                    let p = push(*next);
                    quote!(if (#cl >> c) & 1 != 0 #p)
                }
            };
            arms.push(quote!(#su => #body));
        }
        Walk {
            arms,
            reach_rows,
            nstk,
        }
    }

    /// The `edge` and `step` methods of the automaton: the backward pass
    /// of the search with captures.
    fn backward(&self, back: Option<&Ident>) -> TokenStream {
        let Self {
            automaton,
            nwords,
            looks,
            ty,
            zero,
            mask_t,
            fin_t,
            class_t,
            pred,
            unit,
            after,
            ..
        } = self;
        let nc = automaton.nclass;
        // The side that a backward step carries: the class of the unit
        // after the offset, where units give classes directly.
        let (side_edge, pc_of, c_back) = match (looks, self.full()) {
            (false, _) => (quote!(0usize), quote!(0usize), quote!(0usize)),
            (true, true) => (quote!(0usize), quote!(0usize), self.ctx_at(&quote!(j))),
            (true, false) => (
                quote!(#after(hay, r)),
                quote!(#class_t[u] as usize),
                quote!(pc * #nc + *side),
            ),
        };
        // The unit that ends at `j`, and its start.
        let back_unit = match (back, &automaton.lead) {
            (Some(back), _) => quote!({ let t = #back(hay, j); (t.0 as usize, j - t.1) }),
            (None, Some(_)) => quote!((#unit(hay, j - 1).0, j - 1)),
            (None, None) => quote!((hay[j - 1] as usize, j - 1)),
        };
        let sets_t = quote!([#ty; 2]);
        quote! {
            #[inline(always)]
            fn edge(hay: &[u8], r: usize, end: usize) -> (#sets_t, usize) {
                let mut sets = [#zero; 2];
                if end == usize::MAX && r < hay.len() {
                    sets[1] = #mask_t[#unit(hay, r).0];
                }
                (sets, #side_edge)
            }
            #[inline(always)]
            fn step(hay: &[u8], j: usize, y: &#sets_t, end: usize, side: &mut usize) -> (usize, #sets_t) {
                let (u, i) = #back_unit;
                let pc = #pc_of;
                let c = #c_back;
                let mb = &#mask_t[u];
                let mut r = [#zero; 2];
                let p = #pred(c, &y[0]);
                if end == usize::MAX || j == end {
                    let f = &#fin_t[c];
                    for w in 0..#nwords { r[0][w] = (p[w] | f[w]) & mb[w]; }
                } else {
                    for w in 0..#nwords { r[0][w] = p[w] & mb[w]; }
                }
                if end == usize::MAX {
                    let p = #pred(c, &y[1]);
                    for w in 0..#nwords { r[1][w] = p[w] & mb[w]; }
                }
                *side = pc;
                (i, r)
            }
        }
    }

    /// The `dead_start` and `dfs` methods of the automaton: the forward
    /// walk of the search with captures, with the arms of `walk`.
    fn forward(&self, arms: &[TokenStream]) -> TokenStream {
        let Self {
            automaton,
            lib,
            nwords,
            ty,
            zero,
            s0_t,
            sacc_t,
            ..
        } = self;
        let nst_u: u32 = narrow(automaton.steps.len());
        let more = syn_label("more");
        // The walk is undecided only at a position. A pattern without
        // positions decides in the loop, and code after it is unreachable.
        let undecided = if automaton
            .steps
            .iter()
            .any(|s| matches!(s, Step::Read(ps) if !ps.is_empty()))
        {
            quote! {
                // Undecided: put the slots back as they were.
                while sp > 0 {
                    sp -= 1;
                    let (t, v) = stk[sp];
                    if t >= #nst_u { slots[(t - #nst_u) as usize] = v; }
                }
                #lib::__private::bitset::MORE
            }
        } else {
            quote!()
        };
        let c_i = self.ctx_at(&quote!(i));
        let c_s = self.ctx_at(&quote!(s));
        let sets_t = quote!([#ty; 2]);
        quote! {
            #[inline(always)]
            fn dead_start(hay: &[u8], s: usize, sets: &#sets_t, end: usize) -> bool {
                let c = #c_s;
                if #sacc_t[c] && (end == usize::MAX || s == end) {
                    return false;
                }
                let s0 = &#s0_t[c];
                let mut h = 0u64;
                for w in 0..#nwords { h |= s0[w] & (sets[0][w] | sets[1][w]); }
                h == 0
            }
            #[inline(always)]
            fn dfs(
                hay: &[u8],
                i: usize,
                sid: u32,
                end: usize,
                sets: &#sets_t,
                slots: &mut [usize],
                walk: &mut #lib::__private::bitset::Walk<'_>,
            ) -> usize {
                let (seen, stk, stamp) = (&mut *walk.seen, &mut *walk.stack, walk.stamp);
                let c = #c_i;
                let (cs, bs) = (&sets[0], &sets[1]);
                let mut any = #zero;
                for w in 0..#nwords { any[w] = cs[w] | bs[w]; }
                stk[0] = (sid, 0);
                let mut sp = 1usize;
                #more: loop {
                    if sp == 0 {
                        return #lib::__private::bitset::DEAD;
                    }
                    sp -= 1;
                    let (t, v) = stk[sp];
                    if t >= #nst_u { slots[(t - #nst_u) as usize] = v; continue; }
                    if seen[t as usize] == stamp { continue; }
                    seen[t as usize] = stamp;
                    match t { #(#arms)* _ => {} }
                }
                #undecided
            }
        }
    }

    /// The search with captures: an `Automaton` for `bitset::find`, and
    /// `names.find` that runs it. `gate` names the search for literals
    /// that every match holds.
    /// The table of the rows that the walk reads, and the test of a row
    /// against a set.
    fn reach(&self, reach_rows: &[TokenStream]) -> TokenStream {
        let Self {
            nwords,
            ty,
            reach_t,
            hit,
            ..
        } = self;
        if reach_rows.is_empty() {
            return TokenStream::new();
        }
        let nr = reach_rows.len();
        quote! {
            static #reach_t: [#ty; #nr] = [#(#reach_rows),*];
            #[inline(always)]
            fn #hit(l: &#ty, r: &#ty) -> bool {
                let mut h = 0u64;
                for w in 0..#nwords { h |= l[w] & r[w]; }
                h != 0
            }
        }
    }

    fn find(
        &self,
        back: Option<&Ident>,
        names: &BitSetNames,
        gate: Option<&Ident>,
        utf8_empty: bool,
    ) -> TokenStream {
        let Self {
            automaton,
            lib,
            nwords,
            next_t,
            unit,
            up,
            ..
        } = self;
        let BitSetNames { shortest, find } = names;
        let Walk {
            arms,
            reach_rows,
            nstk,
        } = self.walk();
        let mut items = self.reach(&reach_rows);
        let positions = automaton.m;
        let next_l = automaton.next_of.iter().map(|&s| Literal::u32_suffixed(s));
        let nst = automaton.steps.len();
        let (seen_init, stk_init) = if nst * 8 + nstk * 16 <= WALK_STACK_BYTES {
            (quote!([0usize; #nst]), quote!([(0u32, 0usize); #nstk]))
        } else {
            (
                quote!(#lib::__private::vec![0usize; #nst]),
                quote!(#lib::__private::vec![(0u32, 0usize); #nstk]),
            )
        };
        let boundary = if back.is_some() {
            quote!(while at < hay.len() && hay[at] & 0xC0 == 0x80 {
                at += 1;
            })
        } else {
            quote!()
        };
        let (entry, nslots) = (automaton.entry, automaton.slots);
        let auto = format_ident!("{}_Automaton", up);
        let gated = gate.map(|g| {
            quote! {
                const GATED: bool = true;
                #[inline(always)]
                fn literal(hay: &[u8], at: usize) -> ::core::option::Option<usize> {
                    #g(hay, at)
                }
            }
        });
        let (backward, forward) = (self.backward(back), self.forward(&arms));
        // Over code points the walk starts at a boundary, so it cannot end
        // inside a code point. A span that ends there is an empty match,
        // which the caller drops.
        let inside = (back.is_some() && utf8_empty).then(|| {
            let bs = quote!(#lib::__private::bitset);
            quote! {
                if end != #bs::ANY_END && !#lib::__private::unicode::is_char_boundary(hay, end) {
                    for (i, d) in slots.iter_mut().enumerate() { *d = if i < 2 { end } else { usize::MAX }; }
                    return ::core::option::Option::Some((end, end));
                }
            }
        });
        items.extend(quote! {
            static #next_t: [u32; #positions] = [#(#next_l),*];
            struct #auto;
            impl #lib::__private::bitset::Automaton<#nwords> for #auto {
                const ENTRY: u32 = #entry;
                #[inline(always)]
                fn boundary(hay: &[u8], mut at: usize) -> usize {
                    #boundary
                    at
                }
                #[inline(always)]
                fn len(hay: &[u8], i: usize) -> usize {
                    #unit(hay, i).1
                }
                #[inline(always)]
                fn shortest(hay: &[u8], start: usize) -> ::core::option::Option<usize> {
                    #shortest(hay, start)
                }
                #backward
                #forward
                #[inline(always)]
                fn next(p: usize) -> u32 {
                    #next_t[p]
                }
                #gated
            }
            fn #find(hay: &[u8], start: usize, end: usize, slots: &mut [usize]) -> ::core::option::Option<(usize, usize)> {
                #inside
                let mut seen = #seen_init;
                let mut stk = #stk_init;
                let mut all = [usize::MAX; #nslots];
                let m = #lib::__private::bitset::find::<#auto, #nwords>(hay, start, end, &mut all, &mut seen[..], &mut stk[..]);
                if let ::core::option::Option::Some((s, e)) = m {
                    all[0] = s;
                    all[1] = e;
                    for (d, v) in slots.iter_mut().zip(all.iter()) { *d = *v; }
                }
                m
            }
        });
        items
    }
}

impl Block<'_> {
    pub(super) fn bitset(
        &mut self,
        automaton: &BitSet,
        name: &Ident,
        want: Want,
        gate: Option<&Ident>,
    ) -> BitSetNames {
        let code = BitSetCode::new(self.k, automaton, name);
        let fn_name = |s: &str| format_ident!("{}_{}", name, s);
        let names = BitSetNames {
            shortest: fn_name("shortest"),
            find: fn_name("find"),
        };
        let mut items = code.tables();
        items.extend(code.steps(want));
        let back = self.bitset_unit(&code, name, &mut items);
        if code.looks {
            items.extend(code.sides(back.as_ref()));
        }
        if want.shortest {
            items.extend(code.shortest(back.as_ref(), &names.shortest));
        }
        if want.find {
            items.extend(code.find(back.as_ref(), &names, gate, want.utf8_empty));
        }
        self.items.extend(items);
        names
    }

    /// Writes `unit(hay, at) -> (unit, length)` into `items`. Over code
    /// points, returns the decoder of the unit that ends at an offset.
    fn bitset_unit(
        &mut self,
        code: &BitSetCode<'_>,
        name: &Ident,
        items: &mut TokenStream,
    ) -> Option<Ident> {
        let (unit, uni) = (&code.unit, &code.uni);
        match (&code.automaton.alphabet, &code.automaton.lead) {
            (None, None) => {
                items.extend(quote! {
                    #[inline(always)]
                    fn #unit(hay: &[u8], at: usize) -> (usize, usize) { (hay[at] as usize, 1) }
                });
                None
            }
            (None, Some(a)) => {
                // A byte, or the symbol of the code point that a valid
                // sequence of two or more bytes starts.
                let lookup = super::cp::sym_lookup(a, &format!("{}_LEAD", code.up), items);
                items.extend(quote! {
                    #[inline(always)]
                    fn #unit(hay: &[u8], at: usize) -> (usize, usize) {
                        let b = hay[at];
                        if b < 0xC0 {
                            return (b as usize, 1);
                        }
                        let c = #uni::decode(hay, at);
                        if c >= #uni::INVALID {
                            return (b as usize, 1);
                        }
                        (256 + #lookup as usize, 1)
                    }
                });
                None
            }
            (Some(a), _) => {
                let names = self.cp_decoders(a, name);
                let (sym, back) = (names.sym.clone(), names.back);
                items.extend(quote! {
                    #[inline(always)]
                    fn #unit(hay: &[u8], at: usize) -> (usize, usize) { let (s, n) = #sym(hay, at); (s as usize, n) }
                });
                Some(back)
            }
        }
    }
}

fn syn_label(s: &str) -> TokenStream {
    let l = proc_macro2::Punct::new('\'', proc_macro2::Spacing::Joint);
    let i = format_ident!("{}", s);
    quote!(#l #i)
}
