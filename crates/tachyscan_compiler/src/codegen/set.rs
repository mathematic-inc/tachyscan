//! The set search.

use super::{
    Block, Dfa, Ident, Literal, Quit, Tab, ToTokens, cp_tables, dfa_tables, format_ident, quote,
};

impl Block<'_> {
    /// The set search: `fn(hay, start, earliest) -> Result<u64, ()>`, a bit
    /// for each DFA pattern that matches at or after `start`; with
    /// `earliest`, it returns at the first match. `Err` means the DFA quit.
    pub(super) fn set_scan(&mut self, d: &Dfa, name: &Ident, members: u32) {
        if let Some(a) = &d.alphabet {
            return self.cp_set_scan(d, a, name);
        }
        let tab = Tab::new(d);
        self.items.extend(dfa_tables(d, &tab, name, true, false));
        let up = name.to_string().to_uppercase();
        let n = |s: &str| format_ident!("{}_{}", up, s);
        let (classes, trans, eoi, su, masks) =
            (n("CLASSES"), n("TRANS"), n("EOI"), n("SU"), n("MASKS"));
        let mask_bytes: Vec<u8> = d.match_masks[..=d.max_match as usize]
            .iter()
            .flat_map(|m| m.to_le_bytes())
            .collect();
        let nm = mask_bytes.len();
        let ml = Literal::byte_string(&mask_bytes);
        self.items.extend(quote!(static #masks: [u8; #nm] = *#ml;));
        // A member that only a quit byte can reach has no match state, so
        // with a quit the scan may stop early only when every member matched.
        let all = match d.quit {
            Some(_) => u64::MAX >> (64 - members),
            None => d.match_masks.iter().fold(0u64, |a, m| a | m),
        };
        let stride = d.stride;
        let (ty, mm, zero) = (quote!(u32), tab.lit(d.max_match), tab.lit(0));
        let quit = Quit {
            state: d.quit.map(|q| tab.lit(q).into_token_stream()),
        };
        let upper = quit
            .state
            .clone()
            .unwrap_or_else(|| mm.clone().into_token_stream());
        let check = quit.state.as_ref().map_or_else(
            || quote!(),
            |q| quote!(if s == #q { return ::core::result::Result::Err(()); }),
        );
        let start = tab.start(
            &d.start_unanchored,
            &su,
            &quote!(if start == 0 {
                256
            } else {
                hay[start - 1] as usize
            }),
        );
        let step = tab.get(&trans, &quote!(s as usize + #classes[b as usize] as usize));
        let eoi_step = tab.get(&eoi, &quote!(s as usize / #stride));
        let mask = quote!({
            let j = s as usize / #stride * 8;
            let mut a = [0u8; 8];
            a.copy_from_slice(&#masks[j..j + 8]);
            u64::from_le_bytes(a)
        });
        self.items.extend(quote! {
            fn #name(hay: &[u8], start: usize, earliest: bool) -> ::core::result::Result<u64, ()> {
                let mut s: #ty = #start;
                #check
                let mut seen = 0u64;
                let mut at = start;
                while at < hay.len() {
                    let b = hay[at];
                    s = #step;
                    if s <= #upper {
                        if s == #zero {
                            return ::core::result::Result::Ok(seen);
                        }
                        #check
                        seen |= #mask;
                        if earliest || seen == #all {
                            return ::core::result::Result::Ok(seen);
                        }
                    }
                    at += 1;
                }
                s = #eoi_step;
                if s != #zero && s <= #mm {
                    seen |= #mask;
                }
                ::core::result::Result::Ok(seen)
            }
        });
    }

    /// `set_scan` over code points. The DFA never quits, and every member
    /// is in it.
    fn cp_set_scan(&mut self, d: &Dfa, a: &crate::cp::Alphabet, name: &Ident) {
        let names = self.cp_decoders(a, name);
        let (sym, back) = (&names.sym, &names.back);
        let tab = Tab::new(d);
        self.items.extend(cp_tables(d, &tab, name, true, false));
        let up = name.to_string().to_uppercase();
        let n = |s: &str| format_ident!("{}_{}", up, s);
        let (trans, eoi, su, masks) = (n("TRANS"), n("EOI"), n("SU"), n("MASKS"));
        let mask_bytes: Vec<u8> = d.match_masks[..=d.max_match as usize]
            .iter()
            .flat_map(|m| m.to_le_bytes())
            .collect();
        let nm = mask_bytes.len();
        let ml = Literal::byte_string(&mask_bytes);
        self.items.extend(quote!(static #masks: [u8; #nm] = *#ml;));
        let all = d.match_masks.iter().fold(0u64, |a, m| a | m);
        let (stride, nsym) = (d.stride, d.stride);
        let (ty, mm, zero) = (quote!(u32), tab.lit(d.max_match), tab.lit(0));
        let start = tab.start(
            &d.start_unanchored,
            &su,
            &quote!(if at == 0 { #nsym } else { #back(hay, at).0 as usize }),
        );
        let step = tab.get(&trans, &quote!(s as usize + c as usize));
        let eoi_step = tab.get(&eoi, &quote!(s as usize / #stride));
        let mask = quote!({
            let j = s as usize / #stride * 8;
            let mut a = [0u8; 8];
            a.copy_from_slice(&#masks[j..j + 8]);
            u64::from_le_bytes(a)
        });
        self.items.extend(quote! {
            fn #name(hay: &[u8], start: usize, earliest: bool) -> ::core::result::Result<u64, ()> {
                let mut at = start;
                // No match starts inside a code point.
                while at < hay.len() && hay[at] & 0xC0 == 0x80 {
                    at += 1;
                }
                let mut s: #ty = #start;
                let mut seen = 0u64;
                while at < hay.len() {
                    let (c, n) = #sym(hay, at);
                    s = #step;
                    if s <= #mm {
                        if s == #zero {
                            return ::core::result::Result::Ok(seen);
                        }
                        seen |= #mask;
                        if earliest || seen == #all {
                            return ::core::result::Result::Ok(seen);
                        }
                    }
                    at += n;
                }
                s = #eoi_step;
                if s != #zero && s <= #mm {
                    seen |= #mask;
                }
                ::core::result::Result::Ok(seen)
            }
        });
    }
}
