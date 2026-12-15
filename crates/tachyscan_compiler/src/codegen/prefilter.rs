//! Prefilters.

use super::{Block, Ident, Literal, Prefilter, TokenStream, quote};
use crate::prefilter::Folded;

impl Block<'_> {
    /// `fn(hay, at) -> Option<usize>`: the first offset at or after `at`
    /// where a match can start.
    pub(super) fn prefilter(&mut self, pf: &Prefilter, name: &Ident) {
        let k = self.k;
        let mc = quote!(#k::__private::memchr);
        let body = match pf {
            Prefilter::Bytes(b) => bytes_search(&mc, b),
            Prefilter::Set(bytes) => set_search(bytes),
            Prefilter::Packed { literals, offsets } => packed_search(k, literals, offsets),
            Prefilter::Pair { literals, i1, i2 } => pair_search(k, literals, *i1, *i2),
            Prefilter::Literal { lit, rare } => literal_search(k, &mc, lit, *rare),
        };
        self.items.extend(quote! {
            #[inline(always)]
            fn #name(hay: &[u8], at: usize) -> ::core::option::Option<usize> {
                #body
            }
        });
    }
}

/// A `memchr` search for one to three bytes.
fn bytes_search(mc: &TokenStream, b: &[u8]) -> TokenStream {
    let call = match b {
        [a] => quote!(#mc::memchr(#a, &hay[at..])),
        [a, b] => quote!(#mc::memchr2(#a, #b, &hay[at..])),
        [a, b, c] => quote!(#mc::memchr3(#a, #b, #c, &hay[at..])),
        _ => unreachable!("one to three bytes"),
    };
    quote!(match #call { ::core::option::Option::Some(i) => ::core::option::Option::Some(at + i), ::core::option::Option::None => ::core::option::Option::None })
}

/// A search for a set of bytes that reads eight bytes at a time.
fn set_search(bytes: &[u8]) -> TokenStream {
    // Each word lane that equals a byte becomes zero after the XOR;
    // `(y - LO) & !y & HI` marks zero lanes, and its lowest mark is always
    // exact.
    let lanes = bytes.iter().map(|&b| {
        let rep = u64::from_ne_bytes([b; 8]);
        quote! {
            let y = x ^ #rep;
            m |= y.wrapping_sub(0x0101_0101_0101_0101) & !y & 0x8080_8080_8080_8080;
        }
    });
    quote! {
        let mut i = at;
        while i + 8 <= hay.len() {
            let x = u64::from_le_bytes([
                hay[i], hay[i + 1], hay[i + 2], hay[i + 3],
                hay[i + 4], hay[i + 5], hay[i + 6], hay[i + 7],
            ]);
            let mut m = 0u64;
            #(#lanes)*
            if m != 0 {
                return ::core::option::Option::Some(i + (m.trailing_zeros() / 8) as usize);
            }
            i += 8;
        }
        while i < hay.len() {
            if matches!(hay[i], #(#bytes)|*) {
                return ::core::option::Option::Some(i);
            }
            i += 1;
        }
        ::core::option::Option::None
    }
}

/// The test that `lit` starts at `p`.
pub(super) fn starts(k: &TokenStream, lit: &Folded) -> TokenStream {
    let v = Literal::byte_string(&lit.bytes);
    if lit.folds() {
        let m = Literal::byte_string(&lit.mask);
        quote!(#k::__private::pair::fits(hay, p, #v, #m))
    } else {
        quote!(hay[p..].starts_with(#v))
    }
}

/// A search for literals with case bits that share their first bytes:
/// offsets `i1` and `i2` of the shared bytes, then the literals.
fn pair_search(k: &TokenStream, literals: &[Folded], i1: usize, i2: usize) -> TokenStream {
    let f = &literals[0];
    let (v1, m1, v2, m2) = (f.bytes[i1], f.mask[i1], f.bytes[i2], f.mask[i2]);
    let n = literals.iter().map(Folded::len).min().unwrap_or(0);
    let checks = literals.iter().map(|l| starts(k, l));
    quote! {
        static PAIR: #k::__private::pair::Pair = #k::__private::pair::Pair {
            i1: #i1, v1: #v1, m1: #m1, i2: #i2, v2: #v2, m2: #m2,
        };
        #k::__private::pair::find(hay, at, &PAIR, #n, |p| #(#checks)||*)
    }
}

/// A packed search for `literals`, on their bytes at `offsets`.
fn packed_search(k: &TokenStream, literals: &[Folded], offsets: &[usize]) -> TokenStream {
    let m = offsets.len();
    let mut lo = vec![[0u8; 16]; m];
    let mut hi = vec![[0u8; 16]; m];
    for (j, lit) in literals.iter().enumerate() {
        let bucket = 1u8 << (j % 8);
        for (i, &o) in offsets.iter().enumerate() {
            for b in lit.fitting(o) {
                lo[i][usize::from(b & 0xF)] |= bucket;
                hi[i][usize::from(b >> 4)] |= bucket;
            }
        }
    }
    let rows = |t: &[[u8; 16]]| {
        let r = t.iter().map(|row| quote!([#(#row),*]));
        quote!([#(#r),*])
    };
    let (lo, hi) = (rows(&lo), rows(&hi));
    let last = offsets.iter().copied().max().unwrap_or(0);
    let checks = literals.iter().enumerate().map(|(j, lit)| {
        let bucket = 1u8 << (j % 8);
        let starts = starts(k, lit);
        quote!((b & #bucket != 0 && #starts))
    });
    quote! {
        static MASKS: #k::__private::packed::Masks<#m> =
            #k::__private::packed::Masks { lo: #lo, hi: #hi, off: [#(#offsets),*], last: #last };
        #k::__private::packed::find::<#m>(hay, at, &MASKS, |p, b| #(#checks)||*)
    }
}

/// A search for one literal: memchr's SIMD search for two rare bytes of
/// it where the target has one, and else `memchr` for byte `rare`.
fn literal_search(k: &TokenStream, mc: &TokenStream, lit: &[u8], rare: usize) -> TokenStream {
    let n = lit.len();
    let byte = lit[rare];
    let tail = n - 1 - rare;
    let l = Literal::byte_string(lit);
    let simd = crate::prefilter::rare_pair(lit).map_or_else(
        || quote!(),
        |(i1, i2)| {
            let pair = |path: &TokenStream| {
                quote! {
                    #mc::arch::all::packedpair::Pair::with_indices(#l, #i1, #i2)
                        .and_then(|p| #path::Finder::with_pair(#l, p))
                }
            };
            let search = quote! {
                let h = &hay[at..];
                if h.len() >= f.min_haystack_len() {
                    return match f.find(h, #l) {
                        ::core::option::Option::Some(i) => ::core::option::Option::Some(at + i),
                        ::core::option::Option::None => ::core::option::Option::None,
                    };
                }
            };
            // NEON and `simd128` need no CPU feature check, and their finder
            // is built for each call: kept in a `static`, it made
            // `set_lines_ascii` 9% slower on aarch64.
            let built = |path: TokenStream| {
                let pair = pair(&path);
                quote! {
                    if let ::core::option::Option::Some(f) = #pair {
                        #search
                    }
                }
            };
            // On x86-64, the first search builds each finder and keeps it
            // in a `static`. Built for each call, the AVX2 finder, which
            // holds an SSE2 finder too, is moved with `memmove`. On the
            // benchmark prose, a search for `Holmes` in each line takes
            // 401 µs with the AVX2 finder built once, 434 µs with the SSE2
            // finder built for each call, and 491 µs with the AVX2 finder
            // built for each call. For each match in 1 MiB: 28.8, 49.7 and
            // 72.5 µs.
            let kept = |path: TokenStream| {
                let pair = pair(&path);
                quote! {{
                    static FINDER: #k::__private::FinderCell<#path::Finder> =
                        #k::__private::FinderCell::new();
                    if let ::core::option::Option::Some(f) = FINDER.get(|| #pair) {
                        #search
                    }
                }}
            };
            let neon = built(quote!(#mc::arch::aarch64::neon::packedpair));
            let avx2 = kept(quote!(#mc::arch::x86_64::avx2::packedpair));
            let sse2 = kept(quote!(#mc::arch::x86_64::sse2::packedpair));
            let wasm = built(quote!(#mc::arch::wasm32::simd128::packedpair));
            quote! {
                #[cfg(target_arch = "aarch64")]
                { #neon }
                #[cfg(target_arch = "x86_64")]
                { #avx2 #sse2 }
                #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
                { #wasm }
            }
        },
    );
    quote! {
        #simd
        let mut at = at;
        while at + #n <= hay.len() {
            let p = at + #mc::memchr(#byte, &hay[at + #rare..hay.len() - #tail])?;
            if &hay[p..p + #n] == #l {
                return ::core::option::Option::Some(p);
            }
            at = p + 1;
        }
        ::core::option::Option::None
    }
}
