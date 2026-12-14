//! The forward search of a stride table (`stride::StrideTable`).

use super::{
    format_ident, quote, reads_lb, start_match_with, Block, Dfa, Ident, Literal, TokenStream,
};
use crate::num::narrow;
use crate::stride::{StrideTable, STRIDE};

/// A static of little-endian entries of `width` bytes, 2 or 4, and a
/// closure that reads entry `j` with one bounds check.
fn entries(name: &Ident, v: &[u32], width: usize) -> (TokenStream, TokenStream) {
    let bytes: Vec<u8> = v
        .iter()
        .flat_map(|e| e.to_le_bytes().into_iter().take(width))
        .collect();
    let (len, lit) = (bytes.len(), Literal::byte_string(&bytes));
    let ty = if width == 2 { quote!(u16) } else { quote!(u32) };
    (
        quote!(static #name: [u8; #len] = *#lit;),
        quote!(|j: usize| -> usize {
            let mut a = [0u8; #width];
            a.copy_from_slice(&#name[j * #width..j * #width + #width]);
            #ty::from_le_bytes(a) as usize
        }),
    )
}

/// The static of the pair classes, its reader, and the pair classes of
/// the four bytes in `c`.
fn pair_classes(
    t: &StrideTable,
    classes: &Ident,
    pairs: &Ident,
) -> (TokenStream, TokenStream, [TokenStream; 2]) {
    let class = |i: usize| quote!(#classes[c[#i] as usize] as usize);
    let (item, get) = if t.units <= 256 {
        let bytes: Vec<u8> = t.pairs.iter().map(|&p| narrow(p)).collect();
        let (len, lit) = (bytes.len(), Literal::byte_string(&bytes));
        (
            quote!(static #pairs: [u8; #len] = *#lit;),
            quote!(|j: usize| -> usize { #pairs[j] as usize }),
        )
    } else {
        entries(pairs, &t.pairs, 2)
    };
    let width = t.width;
    let (c0, c1, c2, c3) = (class(0), class(1), class(2), class(3));
    (
        item,
        quote!(let pair = #get;),
        [
            quote!(pair(#c0 * #width + #c1)),
            quote!(pair(#c2 * #width + #c3)),
        ],
    )
}

impl Block<'_> {
    /// The forward search of a stride table: `fn(hay, start, anchored,
    /// earliest) -> Option<usize>`, the end of the leftmost-first match.
    /// Each step reads four bytes and one entry: the state after them, and
    /// a bit for each byte before which a match ends. The last bytes step
    /// one at a time.
    pub(super) fn stride_fwd(&mut self, dfa: &Dfa, name: &Ident) {
        let t = StrideTable::new(dfa, usize::MAX).expect("a stride table");
        let up = name.to_string().to_uppercase();
        let n = |s: &str| format_ident!("{}_{}", up, s);
        let (classes, pairs, next, tail, end) =
            (n("CLASSES"), n("PAIRS"), n("NEXT"), n("TAIL"), n("END"));
        let (next_bytes, tail_bytes) = t.entry_bytes();
        let (next_item, next_get) = entries(&next, &t.next, next_bytes);
        let (tail_item, tail_get) = entries(&tail, &t.tail, tail_bytes);
        let (pairs_item, pair_let, [u1, u2]) = pair_classes(&t, &classes, &pairs);
        let cl = Literal::byte_string(&t.classes);
        let eb: Vec<u8> = t.end.iter().map(|&m| u8::from(m)).collect();
        let (en, el) = (eb.len(), Literal::byte_string(&eb));
        let (width, units, row) = (t.width, t.units, t.row());
        let none = quote!(::core::option::Option::None);
        let some = quote!(::core::option::Option::Some);
        let lb = (reads_lb(&dfa.start_anchored) || reads_lb(&dfa.start_unanchored))
            .then(|| quote!(let lb = if start == 0 { #none } else { #some(hay[start - 1]) };));
        let start = |starts: &[u32]| {
            let ids: Vec<u32> = starts
                .iter()
                .map(|&s| t.id(s) * narrow::<u32, usize>(row))
                .collect();
            start_match_with(&ids, Literal::u32_suffixed)
        };
        let (sa, su) = (start(&dfa.start_anchored), start(&dfa.start_unanchored));
        let mask = (1usize << STRIDE) - 1;
        // A pattern whose matches all end at the end of the haystack sets no
        // match bit, and its steps test none.
        let step_match = t.next.iter().any(|&e| e as usize & mask != 0).then(|| {
            quote! {
                let m = e & #mask;
                if m != 0 {
                    if earliest {
                        return #some(at + m.trailing_zeros() as usize);
                    }
                    mat = #some(at + (usize::BITS - 1 - m.leading_zeros()) as usize);
                }
            }
        });
        let tail_match = t.tail.iter().any(|&e| e & 1 != 0).then(|| {
            quote! {
                if e & 1 != 0 {
                    if earliest {
                        return #some(at);
                    }
                    mat = #some(at);
                }
            }
        });
        self.items.extend(quote! {
            static #classes: [u8; 256] = *#cl;
            #pairs_item
            #next_item
            #tail_item
            static #end: [u8; #en] = *#el;
            #[inline]
            fn #name(hay: &[u8], start: usize, anchored: bool, earliest: bool) -> ::core::option::Option<usize> {
                #lb
                let next = #next_get;
                let tail = #tail_get;
                #pair_let
                let mut s = (if anchored { #sa } else { #su }) as usize;
                let mut mat = #none;
                let mut at = start;
                while let #some(c) = hay.get(at..).and_then(<[u8]>::first_chunk::<#STRIDE>) {
                    let e = next(s + #u1 * #units + #u2);
                    #step_match
                    s = e >> #STRIDE;
                    if s == 0 {
                        return mat;
                    }
                    at += #STRIDE;
                }
                let mut i = s / #row;
                while let #some(&b) = hay.get(at) {
                    let e = tail(i * #width + #classes[b as usize] as usize);
                    #tail_match
                    i = e >> 1;
                    if i == 0 {
                        return mat;
                    }
                    at += 1;
                }
                if #end[i] != 0 {
                    mat = #some(hay.len());
                }
                mat
            }
        });
    }
}
