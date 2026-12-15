//! DFAs over code points.

use super::{
    BTreeSet, Block, Dfa, Encoding, FwdSearch, FwdSteps, Ident, JumpStep, Literal, Quit, Tab,
    ToTokens, TokenStream, accel, accel_jump, eoi_arms, format_ident, int_ty, left_tokens,
    lit_state, quote, reads_lb, runs, sym_pat, table_jump_tokens,
};

/// The quit state of a DFA over code points (`cp::build`), as `enc` names
/// it.
fn cp_quit(d: &Dfa, tab: &Tab, enc: Encoding) -> Quit {
    Quit {
        state: d.quit.map(|q| match enc {
            Encoding::Code => lit_state(d, q).into_token_stream(),
            Encoding::Table => tab.lit(q).into_token_stream(),
        }),
    }
}
use crate::num::narrow;

/// Patterns for a set of symbols.
pub(super) fn sym_pats(syms: &[u8]) -> Vec<TokenStream> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < syms.len() {
        let mut j = i;
        while j + 1 < syms.len() && syms[j + 1] == syms[j] + 1 {
            j += 1;
        }
        out.push(sym_pat(syms[i], syms[j]));
        i = j + 1;
    }
    out
}

/// What a code-point search names: its decoders and how a state reads.
#[derive(Clone)]
pub(super) struct CpNames {
    /// `fn(hay, at) -> (u8, usize)`: the symbol of the code point at `at`
    /// and its length.
    pub(super) sym: Ident,
    /// `fn(hay, end) -> (u8, usize)`: the symbol of the code point that
    /// ends at `end` and its length.
    pub(super) back: Ident,
}

impl Block<'_> {
    /// The decoders of an alphabet. The haystack is valid UTF-8, or else
    /// the alphabet has a symbol for invalid bytes (`Alphabet::invalid`).
    /// Searches over the same alphabet share one copy.
    pub(super) fn cp_decoders(&mut self, a: &crate::cp::Alphabet, name: &Ident) -> CpNames {
        if let Some((_, names)) = self.decoders.iter().find(|(b, _)| b == a) {
            return names.clone();
        }
        let (items, names) = cp_decoder_tokens(self.k, a, name);
        self.items.extend(items);
        self.decoders.push((a.clone(), names.clone()));
        names
    }
}

/// The symbol of a code point `c` at or above 0x80, as an expression. Its
/// tables, if any, go in `items` with names from `up`.
pub(super) fn sym_lookup(
    a: &crate::cp::Alphabet,
    up: &str,
    items: &mut TokenStream,
) -> TokenStream {
    if a.ranges.len() <= 16 {
        return range_lookup(&a.ranges, &format!("{up}_CP"), items);
    }
    // More ranges: a two-stage table for the BMP (The Unicode Standard,
    // section 5.1) and a search of the supplementary ranges. `\w` has
    // about 1,600 ranges; the table gives each symbol in two loads.
    let sym_of = |c: u32| a.ranges[a.ranges.partition_point(|r| r.0 <= c) - 1].2;
    let bmp: Vec<u8> = (0..0x10000)
        .map(|c| if c < 0x80 { 0 } else { sym_of(c) })
        .collect();
    let (bits, index, blocks) = (5..=7)
        .map(|bits| {
            let mut blocks: Vec<&[u8]> = Vec::new();
            let index: Vec<usize> = bmp
                .chunks(1 << bits)
                .map(|b| {
                    blocks.iter().position(|x| *x == b).unwrap_or_else(|| {
                        blocks.push(b);
                        blocks.len() - 1
                    })
                })
                .collect();
            (bits, index, blocks.concat())
        })
        .min_by_key(|(_, index, blocks)| {
            index.len() * if blocks.len() >> 5 > 256 { 2 } else { 1 } + blocks.len()
        })
        .expect("three block sizes");
    let (idx_t, blk_t) = (
        format_ident!("{}_BMP_INDEX", up),
        format_ident!("{}_BMP_SYM", up),
    );
    let (ni, nb) = (
        Literal::usize_unsuffixed(index.len()),
        Literal::usize_unsuffixed(blocks.len()),
    );
    let blk = Literal::byte_string(&blocks);
    let idx = index
        .iter()
        .map(|&i| u8::try_from(i))
        .collect::<Result<Vec<u8>, _>>()
        .map_or_else(
            |_| {
                let l = index.iter().map(|&i| narrow::<u16, _>(i));
                quote!(static #idx_t: [u16; #ni] = [#(#l),*];)
            },
            |bytes| {
                let l = Literal::byte_string(&bytes);
                quote!(static #idx_t: [u8; #ni] = *#l;)
            },
        );
    items.extend(quote! {
        #idx
        static #blk_t: [u8; #nb] = *#blk;
    });
    let sup: Vec<(u32, u32, u8)> = a
        .ranges
        .iter()
        .filter(|r| r.1 >= 0x10000)
        .map(|&(lo, hi, s)| (lo.max(0x10000), hi, s))
        .collect();
    let sup = range_lookup(&sup, &format!("{up}_SUP"), items);
    let (b, m) = (
        Literal::u32_unsuffixed(bits),
        Literal::usize_unsuffixed((1 << bits) - 1),
    );
    quote! {
        if c < 0x10000 {
            #blk_t[(#idx_t[(c >> #b) as usize] as usize) << #b | (c as usize & #m)]
        } else {
            #sup
        }
    }
}

/// The symbol of `c` in `ranges`, which cover every `c` that reaches it in
/// order: a constant, a `match`, or a search of a static table.
fn range_lookup(ranges: &[(u32, u32, u8)], up: &str, items: &mut TokenStream) -> TokenStream {
    if let [(_, _, s)] = ranges {
        quote!(#s)
    } else if ranges.len() <= 16 {
        let arms = ranges.iter().map(|&(lo, hi, s)| {
            let (l, h) = (Literal::u32_suffixed(lo), Literal::u32_suffixed(hi));
            quote!(#l..=#h => #s)
        });
        quote!(match c { #(#arms,)* _ => 0 })
    } else {
        let (lo_t, sym_t) = (format_ident!("{}_LO", up), format_ident!("{}_SYM", up));
        let los = ranges.iter().map(|r| r.0);
        let syms = Literal::byte_string(&ranges.iter().map(|r| r.2).collect::<Vec<u8>>());
        let n = Literal::usize_unsuffixed(ranges.len());
        items.extend(quote! {
            static #lo_t: [u32; #n] = [#(#los),*];
            static #sym_t: [u8; #n] = *#syms;
        });
        quote!(#sym_t[#lo_t.partition_point(|&lo| lo <= c) - 1])
    }
}

/// The items of `cp_decoders`.
fn cp_decoder_tokens(
    k: &TokenStream,
    a: &crate::cp::Alphabet,
    name: &Ident,
) -> (TokenStream, CpNames) {
    let mut items = TokenStream::new();
    {
        let up = name.to_string().to_uppercase();
        let sym = format_ident!("{}_sym", name);
        let back = format_ident!("{}_sym_back", name);
        let ascii_t = format_ident!("{}_ASCII", up);
        let al = Literal::byte_string(&a.ascii);
        let lookup = sym_lookup(a, &up, &mut items);
        // Two bytes: the symbol of each code point below 0x800 in one load,
        // or a constant when they have one symbol. Each pattern below binds
        // the two bytes only for the load.
        let sym_of = |c: u32| a.ranges[a.ranges.partition_point(|r| r.0 <= c) - 1].2;
        let two_syms: Vec<u8> = (0..0x800u32)
            .map(|c| if c < 0x80 { 0 } else { sym_of(c) })
            .collect();
        let (two_of, b0, b1, fwd_two, back_two) =
            if two_syms[0x80..].iter().all(|&t| t == two_syms[0x80]) {
                let t = two_syms[0x80];
                (quote!(#t), quote!(), quote!(), quote!(), quote!())
            } else {
                let two_t = format_ident!("{}_TWO", up);
                let two = Literal::byte_string(&two_syms);
                items.extend(quote!(static #two_t: [u8; 0x800] = *#two;));
                (
                    quote!(#two_t[((b0 as usize & 0x1F) << 6) | (b1 as usize & 0x3F)]),
                    quote!(b0 @),
                    quote!(b1 @),
                    quote!(let (b0, b1) = (b, hay[at + 1]);),
                    quote!(let (b0, b1) = (hay[end - 2], b);),
                )
            };
        if let Some(inv) = a.invalid {
            // Bytes: each byte that does not start valid UTF-8 is one
            // symbol.
            let u = quote!(#k::__private::unicode);
            items.extend(quote! {
                static #ascii_t: [u8; 128] = *#al;
                #[inline(always)]
                fn #sym(hay: &[u8], at: usize) -> (u8, usize) {
                    let b = hay[at];
                    if b < 0x80 {
                        return (#ascii_t[b as usize], 1);
                    }
                    if let [#b0 0xC2..=0xDF, b1, ..] = hay[at..] {
                        if b1 & 0xC0 == 0x80 {
                            return (#two_of, 2);
                        }
                        return (#inv, 1);
                    }
                    match #u::decode_len(hay, at) {
                        ::core::option::Option::Some((c, n)) => (#lookup, n),
                        ::core::option::Option::None => (#inv, 1),
                    }
                }
                #[inline(always)]
                fn #back(hay: &[u8], end: usize) -> (u8, usize) {
                    let b = hay[end - 1];
                    if b < 0x80 {
                        return (#ascii_t[b as usize], 1);
                    }
                    if let [.., #b0 0xC2..=0xDF, #b1 0x80..=0xBF] = hay[..end] {
                        return (#two_of, 2);
                    }
                    match #u::decode_last_len(hay, end) {
                        ::core::option::Option::Some((c, n)) => (#lookup, n),
                        ::core::option::Option::None => (#inv, 1),
                    }
                }
            });
            return (items, CpNames { sym, back });
        }
        items.extend(quote! {
            static #ascii_t: [u8; 128] = *#al;
            #[inline(always)]
            fn #sym(hay: &[u8], at: usize) -> (u8, usize) {
                let b = hay[at];
                if b < 0x80 {
                    return (#ascii_t[b as usize], 1);
                }
                if b < 0xE0 {
                    #fwd_two
                    return (#two_of, 2);
                }
                let (c, n) = #k::__private::unicode::decode_valid(hay, at);
                (#lookup, n)
            }
            #[inline(always)]
            fn #back(hay: &[u8], end: usize) -> (u8, usize) {
                let b = hay[end - 1];
                if b < 0x80 {
                    return (#ascii_t[b as usize], 1);
                }
                if hay[end - 2] & 0xE0 == 0xC0 {
                    #back_two
                    return (#two_of, 2);
                }
                let mut p = end - 1;
                while hay[p] & 0xC0 == 0x80 {
                    p -= 1;
                }
                (#sym(hay, p).0, end - p)
            }
        });
        (items, CpNames { sym, back })
    }
}

impl Block<'_> {
    /// The forward search over code points, with the signature of
    /// `dfa_fwd`.
    pub(super) fn cp_fwd(&mut self, d: &Dfa, enc: Encoding, name: &Ident, fs: &FwdSearch<'_>) {
        let (stop_arg, stop_dead, stop_end) = stop_tokens(fs.writes.stop);
        assert!(
            !fs.writes.left || matches!(enc, Encoding::Code),
            "only DFA code writes where the scan left"
        );
        let (left_arg, left) = left_tokens(fs.writes.left);
        let a = d.alphabet.as_ref().expect("a DFA over code points");
        let names = self.cp_decoders(a, name);
        let sym = &names.sym;
        let tab = Tab::new(d);
        let none = quote!(::core::option::Option::None);
        let some = quote!(::core::option::Option::Some);
        let (ty, mm, zero) = match enc {
            Encoding::Code => (int_ty(d), lit_state(d, d.max_match), lit_state(d, 0)),
            Encoding::Table => (quote!(u32), tab.lit(d.max_match), tab.lit(0)),
        };
        let quit = cp_quit(d, &tab, enc);
        let (ret_ty, check, done) = (quit.ret_ty(), quit.check(), quit.ok(quote!(mat)));
        let upper = quit
            .state
            .clone()
            .unwrap_or_else(|| mm.clone().into_token_stream());
        let lb = (reads_lb(&d.start_anchored) || reads_lb(&d.start_unanchored)).then(|| {
            let back = &names.back;
            quote!(let lb = if at == 0 { #none } else { #some(#back(hay, at).0) };)
        });
        let FwdSteps {
            start: start_of,
            step: step_code,
            eoi,
            jump,
            match_jump: _,
        } = match enc {
            Encoding::Code => {
                FwdSteps::code(d, &self.cp_fwd_arms(d, fs, left.as_ref(), &names, &quit))
            }
            Encoding::Table => self.cp_fwd_table_steps(d, &tab, name, fs, &names.back, &quit),
        };
        let inline = inline_attr(enc);
        self.items.extend(quote! {
            #inline
            fn #name(hay: &[u8], start: usize, anchored: bool, earliest: bool #stop_arg #left_arg) -> #ret_ty {
                let mut at = start;
                let mut mat = #none;
                if at < hay.len() && hay[at] & 0xC0 == 0x80 {
                    // No match starts inside a code point.
                    if anchored {
                        return #done;
                    }
                    while at < hay.len() && hay[at] & 0xC0 == 0x80 {
                        at += 1;
                    }
                }
                #lb
                let mut s: #ty = #start_of;
                #check
                while at < hay.len() {
                    #jump
                    let (c, n) = #sym(hay, at);
                    s = #step_code;
                    if s <= #upper {
                        if s == #zero {
                            #stop_dead
                            return #done;
                        }
                        #check
                        mat = #some(at);
                        if earliest {
                            return #done;
                        }
                    }
                    at += n;
                }
                s = #eoi;
                if s != #zero && s <= #mm {
                    mat = #some(hay.len());
                }
                #stop_end
                #done
            }
        });
    }

    /// The arms of `cp_fwd` as code: one for each live state but the quit
    /// state.
    fn cp_fwd_arms(
        &self,
        d: &Dfa,
        fs: &FwdSearch<'_>,
        left: Option<&TokenStream>,
        names: &CpNames,
        quit: &Quit,
    ) -> Vec<TokenStream> {
        let (check, done) = (quit.check(), quit.ok(quote!(mat)));
        let (sym, back) = (&names.sym, &names.back);
        let none = quote!(::core::option::Option::None);
        let some = quote!(::core::option::Option::Some);
        let zero = lit_state(d, 0);
        let su = cp_start_match(d, &d.start_unanchored);
        let lb_at_p =
            reads_lb(&d.start_unanchored).then(|| quote!(let lb = #some(#back(hay, p).0);));
        let starts: BTreeSet<u32> = d.start_unanchored.iter().copied().collect();
        let mut arms = Vec::new();
        for s in d.live_states().filter(|&s| Some(s) != d.quit) {
            let sl = lit_state(d, s);
            let rs = runs(d, s);
            // From a start state, a step to a state that is not one
            // writes where the scan left.
            let exit = left.filter(|_| starts.contains(&s));
            let all: Vec<TokenStream> = rs
                .iter()
                .map(|&(lo, hi, t)| {
                    let p = sym_pat(lo, hi);
                    let lt = lit_state(d, t);
                    match exit {
                        Some(w) if t != 0 && !starts.contains(&t) => {
                            quote!(#p => { #w #lt })
                        }
                        _ => quote!(#p => #lt),
                    }
                })
                .collect();
            let self_loop: Vec<u8> = d.units().filter(|&c| d.next(s, c) == s).collect();
            if let (Some(pre), true) = (fs.pre, starts.contains(&s) && s > d.max_match) {
                arms.push(quote!(#sl => {
                    if !anchored {
                        match #pre(hay, at) {
                            #some(p) if p > at => {
                                at = p;
                                #lb_at_p
                                s = #su;
                                #check
                                continue;
                            }
                            #some(_) => {}
                            #none => return #done,
                        }
                    }
                    match c { #(#all,)* _ => #zero }
                }));
            } else if let (true, Some(acc), false) = (
                fs.accelerate,
                accel(d, s, Encoding::Code),
                self_loop.is_empty(),
            ) {
                // No code point between `at + n` and `p` leaves the
                // state. The last step reads the code point that ends
                // at `p`: back from `p - 1` over its continuation bytes.
                let lp = sym_pats(&self_loop);
                let step = JumpStep {
                    from: quote!(at + n),
                    last: quote! {
                        if p > at + n {
                            let mut l = p - 1;
                            while hay[l] & 0xC0 == 0x80 {
                                l -= 1;
                            }
                            l
                        } else {
                            at
                        }
                    },
                    memo: None,
                };
                let jump = accel_jump(self.k, d, s, &acc, quote!(matches!(c, #(#lp)|*)), &step);
                arms.push(quote!(#sl => {
                    #jump
                    match c { #(#all,)* _ => #zero }
                }));
            } else if s > d.max_match && !self_loop.is_empty() {
                let lp = sym_pats(&self_loop);
                let lp2 = lp.clone();
                arms.push(quote!(#sl => {
                    if matches!(c, #(#lp)|*) {
                        at += n;
                        while at < hay.len() {
                            let (c, n) = #sym(hay, at);
                            if !matches!(c, #(#lp2)|*) {
                                break;
                            }
                            at += n;
                        }
                        continue;
                    }
                    match c { #(#all,)* _ => #zero }
                }));
            } else {
                arms.push(quote!(#sl => match c { #(#all,)* _ => #zero }));
            }
        }
        arms
    }

    /// The steps of `cp_fwd` over tables, whose statics it adds. With a
    /// prefilter, an unanchored search in a start state that does not
    /// match jumps to the next candidate. Else, with `fs.accelerate`, such
    /// a state jumps out of its self-loop (`table_jumps`).
    fn cp_fwd_table_steps(
        &mut self,
        d: &Dfa,
        tab: &Tab,
        name: &Ident,
        fs: &FwdSearch<'_>,
        back: &Ident,
        quit: &Quit,
    ) -> FwdSteps {
        let (check, done) = (quit.check(), quit.ok(quote!(mat)));
        let pre = fs.pre;
        let none = quote!(::core::option::Option::None);
        let some = quote!(::core::option::Option::Some);
        self.items.extend(cp_tables(d, tab, name, true, true));
        let up = name.to_string().to_uppercase();
        let n = |s: &str| format_ident!("{}_{}", up, s);
        let (trans, eoi, su, sa) = (n("TRANS"), n("EOI"), n("SU"), n("SA"));
        let (stride, nsym) = (d.stride, d.stride);
        let starts: BTreeSet<u32> = d
            .start_unanchored
            .iter()
            .copied()
            .filter(|&q| q > d.max_match)
            .collect();
        let jump = match pre {
            Some(pre) if !starts.is_empty() => {
                let starts = starts.iter().map(|&q| tab.lit(q));
                let su_at_p =
                    tab.start(&d.start_unanchored, &su, &quote!(#back(hay, p).0 as usize));
                quote! {
                    if !anchored && matches!(s, #(#starts)|*) {
                        match #pre(hay, at) {
                            #some(p) => {
                                if p > at {
                                    at = p;
                                    s = #su_at_p;
                                    #check
                                }
                            }
                            #none => return #done,
                        }
                    }
                }
            }
            _ if fs.accelerate => table_jump_tokens(self.k, d, tab, pre.is_some()),
            _ => quote!(),
        };
        let i = quote!(match lb { #none => #nsym, #some(c) => c as usize });
        let anchored_start = tab.start(&d.start_anchored, &sa, &i);
        let unanchored_start = tab.start(&d.start_unanchored, &su, &i);
        FwdSteps {
            start: quote!(if anchored { #anchored_start } else { #unanchored_start }),
            step: tab.get(&trans, &quote!(s as usize + c as usize)),
            eoi: tab.get(&eoi, &quote!(s as usize / #stride)),
            jump,
            match_jump: quote!(),
        }
    }

    /// The reverse search over code points, with the signature of
    /// `dfa_rev`.
    /// The start state, the step and the step at the end of the haystack
    /// of `cp_rev`, as `enc` writes them. The table form adds its statics.
    fn cp_rev_steps(
        &mut self,
        d: &Dfa,
        tab: &Tab,
        enc: Encoding,
        name: &Ident,
        zero: &Literal,
    ) -> (TokenStream, TokenStream, TokenStream) {
        let none = quote!(::core::option::Option::None);
        let some = quote!(::core::option::Option::Some);
        match enc {
            Encoding::Code => {
                let arms = d.live_states().filter(|&s| Some(s) != d.quit).map(|s| {
                    let sl = lit_state(d, s);
                    let all = runs(d, s).into_iter().map(|(lo, hi, t)| {
                        let p = sym_pat(lo, hi);
                        let t = lit_state(d, t);
                        quote!(#p => #t)
                    });
                    quote!(#sl => match c { #(#all,)* _ => #zero })
                });
                let eoi = eoi_arms(d);
                (
                    cp_start_match(d, &d.start_anchored),
                    quote!(match s { #(#arms,)* _ => #zero }),
                    quote!(match s { #(#eoi,)* _ => #zero }),
                )
            }
            Encoding::Table => {
                self.items.extend(cp_tables(d, tab, name, false, true));
                let up = name.to_string().to_uppercase();
                let n = |s: &str| format_ident!("{}_{}", up, s);
                let (trans, eoi, sa) = (n("TRANS"), n("EOI"), n("SA"));
                let stride = d.stride;
                (
                    tab.start(
                        &d.start_anchored,
                        &sa,
                        &quote!(match lb { #none => #stride, #some(c) => c as usize }),
                    ),
                    tab.get(&trans, &quote!(s as usize + c as usize)),
                    tab.get(&eoi, &quote!(s as usize / #stride)),
                )
            }
        }
    }

    pub(super) fn cp_rev(
        &mut self,
        d: &Dfa,
        a: &crate::cp::Alphabet,
        enc: Encoding,
        name: &Ident,
        limit: bool,
    ) {
        let tab = Tab::new(d);
        let quit = cp_quit(d, &tab, enc);
        assert!(
            !limit || quit.state.is_none(),
            "a limited reverse search never quits"
        );
        let (min_arg, ret_ty, ok) = if quit.state.is_some() {
            (quote!(), quit.ret_ty(), quote!(::core::result::Result::Ok))
        } else {
            limit_tokens(limit)
        };
        let check = quit.check();
        let (guard, end_guard) = limit_guards(limit, &quote!(lo));
        let names = self.cp_decoders(a, name);
        let (sym, back) = (&names.sym, &names.back);
        let none = quote!(::core::option::Option::None);
        let some = quote!(::core::option::Option::Some);
        let (ty, mm, zero) = match enc {
            Encoding::Code => (int_ty(d), lit_state(d, d.max_match), lit_state(d, 0)),
            Encoding::Table => (quote!(u32), tab.lit(d.max_match), tab.lit(0)),
        };
        let upper = quit.state.unwrap_or_else(|| mm.clone().into_token_stream());
        let lb = reads_lb(&d.start_anchored).then(
            || quote!(let lb = if end == hay.len() { #none } else { #some(#sym(hay, end).0) };),
        );
        let (start_of, step, eoi) = self.cp_rev_steps(d, &tab, enc, name, &zero);
        let body = quote! {
            s = #step;
            if s <= #upper {
                if s == #zero {
                    return #ok(mat);
                }
                #check
                mat = #some(at);
            }
        };
        // A table search steps through a run of ASCII bytes in an inner
        // loop, without the branches of the decoder for longer code points.
        let ascii_run = matches!(enc, Encoding::Table).then(|| {
            quote! {
                if hay[at - 1] < 0x80 {
                    loop {
                        let (c, _) = #back(hay, at);
                        #body
                        at -= 1;
                        if at == lo || hay[at - 1] >= 0x80 {
                            break;
                        }
                        #guard
                    }
                    continue;
                }
            }
        });
        let inline = inline_attr(enc);
        self.items.extend(quote! {
            #inline
            fn #name(hay: &[u8], start: usize, end: usize #min_arg) -> #ret_ty {
                // No match starts inside a code point.
                let mut lo = start;
                while lo < end && hay[lo] & 0xC0 == 0x80 {
                    lo += 1;
                }
                #lb
                let mut s: #ty = #start_of;
                #check
                let mut mat = #none;
                let mut at = end;
                while at > lo {
                    #guard
                    #ascii_run
                    let (c, n) = #back(hay, at);
                    #body
                    at -= n;
                }
                s = if lo > 0 {
                    let (c, _) = #back(hay, lo);
                    #step
                } else {
                    #eoi
                };
                #check
                if s != #zero && s <= #mm {
                    mat = #some(lo);
                }
                #end_guard
                #ok(mat)
            }
        });
    }
}

/// The inline attribute of a search over code points. A call to a table
/// search saves and restores registers: inlined, a search with many short
/// matches is about 10% faster.
fn inline_attr(enc: Encoding) -> TokenStream {
    match enc {
        Encoding::Table => quote!(#[inline(always)]),
        Encoding::Code => quote!(#[inline]),
    }
}

/// With `stop`, a forward search also writes where it stopped: where the
/// DFA died, or the end of the haystack. The inner literal search starts no
/// later candidate before it, so its scans stay linear.
pub(super) fn stop_tokens(stop: bool) -> (TokenStream, TokenStream, TokenStream) {
    if stop {
        (
            quote!(, stop: &mut usize),
            quote!(*stop = at;),
            quote!(*stop = hay.len();),
        )
    } else {
        (quote!(), quote!(), quote!())
    }
}

/// With `limit`, a reverse search takes `min` and returns `Err(())` when
/// it would read below `min`, or when it reaches `start` still able to go
/// on with a match after it: then the start it found is not proven.
pub(super) fn limit_tokens(limit: bool) -> (TokenStream, TokenStream, TokenStream) {
    if limit {
        (
            quote!(, min: usize),
            quote!(::core::result::Result<::core::option::Option<usize>, ()>),
            quote!(::core::result::Result::Ok),
        )
    } else {
        (quote!(), quote!(::core::option::Option<usize>), quote!())
    }
}

/// The two checks of a limited reverse search whose lower bound is `lo`:
/// one before each read after the first, one after the end of input.
pub(super) fn limit_guards(limit: bool, lo: &TokenStream) -> (TokenStream, TokenStream) {
    if limit {
        (
            quote! {
                if at != end && at <= min {
                    return ::core::result::Result::Err(());
                }
            },
            quote! {
                if end > #lo && matches!(mat, ::core::option::Option::Some(m) if m > #lo) {
                    return ::core::result::Result::Err(());
                }
            },
        )
    } else {
        (quote!(), quote!())
    }
}

/// A `match` from the symbol before the search (`lb`, `None` at an end) to
/// a start state.
pub(super) fn cp_start_match(dfa: &Dfa, starts: &[u32]) -> TokenStream {
    let nsym = dfa.stride;
    let none = lit_state(dfa, starts[nsym]);
    if starts[..=nsym].iter().all(|&state| state == starts[nsym]) {
        return quote!(#none);
    }
    let mut arms = Vec::new();
    let mut c = 0usize;
    while c < nsym {
        let state = starts[c];
        let mut last = c;
        while last + 1 < nsym && starts[last + 1] == state {
            last += 1;
        }
        let p = sym_pat(narrow(c), narrow(last));
        let target = lit_state(dfa, state);
        arms.push(quote!(::core::option::Option::Some(#p) => #target));
        c = last + 1;
    }
    quote!(match lb { ::core::option::Option::None => #none, #(#arms,)* _ => #none })
}

/// Statics that hold a DFA over code points as tables. A start table is
/// left out when it holds one state (`Tab::start`).
pub(super) fn cp_tables(
    d: &Dfa,
    tab: &Tab,
    name: &Ident,
    unanchored: bool,
    anchored: bool,
) -> TokenStream {
    let up = name.to_string().to_uppercase();
    let n = |s: &str| format_ident!("{}_{}", up, s);
    let trans = tab.item(&n("TRANS"), &d.trans);
    let eoi = tab.item(&n("EOI"), &d.eoi);
    let sa =
        (anchored && reads_lb(&d.start_anchored)).then(|| tab.item(&n("SA"), &d.start_anchored));
    let su = (unanchored && reads_lb(&d.start_unanchored))
        .then(|| tab.item(&n("SU"), &d.start_unanchored));
    quote!(#trans #eoi #su #sa)
}
