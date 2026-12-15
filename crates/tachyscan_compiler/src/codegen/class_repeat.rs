//! The search for runs of one class (`crate::class_repeat`).

use super::{Block, Ident, cp::sym_pats, format_ident, quote};
use crate::class_repeat::ClassRepeat;

impl Block<'_> {
    /// Writes `fn(hay, start, earliest) -> Option<(usize, usize)>`: the
    /// leftmost-first span, or with `earliest` the span that ends first.
    pub(super) fn class_repeat(&mut self, r: &ClassRepeat, name: &Ident) {
        let (some, none) = (
            quote!(::core::option::Option::Some),
            quote!(::core::option::Option::None),
        );
        let min = r.min as usize;
        let max = r.max.map_or_else(
            || quote!(usize::MAX),
            |n| {
                let n = n as usize;
                quote!(#n)
            },
        );
        let sym = self
            .cp_decoders(&r.alphabet, &format_ident!("{}_dec", name))
            .sym;
        let pats = sym_pats(&r.members);
        self.items.extend(quote! {
            #[inline]
            fn #name(hay: &[u8], start: usize, earliest: bool) -> ::core::option::Option<(usize, usize)> {
                let mut at = start;
                // A match starts at a code point.
                while at < hay.len() && hay[at] & 0xC0 == 0x80 {
                    at += 1;
                }
                let lim: usize = if earliest { #min } else { #max };
                loop {
                    let s = loop {
                        if at == hay.len() {
                            return #none;
                        }
                        let (c, n) = #sym(hay, at);
                        at += n;
                        if matches!(c, #(#pats)|*) {
                            break at - n;
                        }
                    };
                    let (mut count, mut end) = (1usize, at);
                    while count < lim && at < hay.len() {
                        let (c, n) = #sym(hay, at);
                        at += n;
                        if !matches!(c, #(#pats)|*) {
                            break;
                        }
                        count += 1;
                        end = at;
                    }
                    if count >= #min {
                        return #some((s, end));
                    }
                }
            }
        });
    }
}
