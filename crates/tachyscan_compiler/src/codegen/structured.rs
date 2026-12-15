//! Structural code.

use super::{Block, Ident, Literal, Structured, TokenStream, byte_pat, format_ident, quote};

pub(super) struct StNames {
    pub(super) len: Literal,
    pub(super) find: Ident,
    /// Statements that fill `slots` from the match start `s`.
    pub(super) fill: TokenStream,
}

impl Block<'_> {
    pub(super) fn structured(
        &mut self,
        st: &Structured,
        prefix: &str,
        pre: Option<&Ident>,
    ) -> StNames {
        let len = Literal::usize_unsuffixed(st.match_len());
        let at = format_ident!("__{}st_at", prefix);
        let find = format_ident!("__{}st_find", prefix);
        let checks = st.sets.iter().enumerate().map(|(k, set)| {
            let pats = set.iter().map(|&(lo, hi)| byte_pat(lo, hi));
            let at = match k {
                0 => quote!(i),
                k => {
                    let k = Literal::usize_unsuffixed(k);
                    quote!(i + #k)
                }
            };
            quote!(matches!(hay[#at], #(#pats)|*))
        });
        let none = quote!(::core::option::Option::None);
        let some = quote!(::core::option::Option::Some);
        // `\A` allows one start, 0; `\z` allows one, `len - L`.
        let body = match (st.anchor_start, st.anchor_end) {
            (true, true) => quote! {
                if start == 0 && hay.len() == #len && #at(hay, 0) { #some(0) } else { #none }
            },
            (true, false) => quote! {
                if start == 0 && hay.len() >= #len && #at(hay, 0) { #some(0) } else { #none }
            },
            (false, true) => quote! {
                let i = hay.len().checked_sub(#len)?;
                if start <= i && #at(hay, i) { #some(i) } else { #none }
            },
            (false, false) => {
                let jump = match (pre, st.rare_offset()) {
                    (Some(pre), _) => quote! {
                        i = match #pre(hay, i) {
                            #some(c) if c <= last => c,
                            _ => return #none,
                        };
                    },
                    // No prefix literal: jump to the next place where the
                    // rarest offset's bytes occur.
                    (None, Some((k, bytes))) => {
                        let mc = {
                            let lib = self.k;
                            quote!(#lib::__private::memchr)
                        };
                        let call = match bytes.as_slice() {
                            [a] => quote!(#mc::memchr(#a, w)),
                            [a, b] => quote!(#mc::memchr2(#a, #b, w)),
                            [a, b, c] => quote!(#mc::memchr3(#a, #b, #c, w)),
                            _ => unreachable!("one to three bytes"),
                        };
                        quote! {
                            let w = &hay[i + #k..last + #k + 1];
                            i = match #call {
                                #some(c) => i + c,
                                #none => return #none,
                            };
                        }
                    }
                    (None, None) => quote!(),
                };
                quote! {
                    let last = hay.len().checked_sub(#len)?;
                    let mut i = start;
                    while i <= last {
                        #jump
                        if #at(hay, i) { return #some(i); }
                        i += 1;
                    }
                    #none
                }
            }
        };
        self.items.extend(quote! {
            #[inline(always)]
            fn #at(hay: &[u8], i: usize) -> bool {
                #(#checks)&&*
            }
            #[inline]
            fn #find(hay: &[u8], start: usize) -> ::core::option::Option<usize> {
                #body
            }
        });
        let ws = st.slots.iter().enumerate().map(|(k, off)| {
            let k = Literal::usize_unsuffixed(k);
            match off {
                Some(0) => quote!(slots[#k] = s;),
                Some(o) => {
                    let o = Literal::usize_unsuffixed(*o);
                    quote!(slots[#k] = s + #o;)
                }
                None => quote!(slots[#k] = usize::MAX;),
            }
        });
        StNames {
            len,
            find,
            fill: quote!(#(#ws)*),
        }
    }
}
