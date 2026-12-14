//! Tagged DFA captures.

use super::{
    byte_pat, format_ident, quote, sym_pat, Accel, CpNames, Encoding, Ident, Literal, Out, Src,
    Tdfa, TokenStream,
};
use crate::num::narrow;

/// A table of unsigned values as a byte string in the narrowest width that
/// holds its largest value.
pub(super) struct Packed {
    pub(super) width: usize,
}

impl Packed {
    pub(super) fn new(vals: &[u32]) -> Self {
        let max = vals.iter().copied().max().unwrap_or(0);
        let width = if u8::try_from(max).is_ok() {
            1
        } else if u16::try_from(max).is_ok() {
            2
        } else {
            4
        };
        Self { width }
    }

    pub(super) fn item(&self, name: &Ident, vals: &[u32]) -> TokenStream {
        let bytes: Vec<u8> = vals
            .iter()
            .flat_map(|v| v.to_le_bytes().into_iter().take(self.width))
            .collect();
        let n = bytes.len();
        let lit = Literal::byte_string(&bytes);
        quote!(static #name: [u8; #n] = *#lit;)
    }

    /// Entry `idx` as `usize`.
    pub(super) fn get(&self, name: &Ident, idx: &TokenStream) -> TokenStream {
        match self.width {
            1 => quote!((#name[#idx] as usize)),
            2 => {
                quote!({ let j = (#idx) * 2; u16::from_le_bytes([#name[j], #name[j + 1]]) as usize })
            }
            _ => {
                quote!({ let j = (#idx) * 4; u32::from_le_bytes([#name[j], #name[j + 1], #name[j + 2], #name[j + 3]]) as usize })
            }
        }
    }
}

/// How a walk over bytes in `enc` jumps over the run of state `q` that
/// keeps the state and writes no register, as `accel` does for a DFA.
fn tdfa_accel(t: &Tdfa, q: usize, enc: Encoding) -> Option<Accel> {
    let st = &t.states[q];
    let class = |b: u8| t.classes.iter().position(|&(lo, hi)| lo <= b && b <= hi);
    let stays = |b: u8| {
        class(b)
            .and_then(|c| st.trans[c].as_ref())
            .is_some_and(|tr| tr.next as usize == q && tr.ops.is_empty())
    };
    if !(0..=255u8).any(stays) {
        return None;
    }
    Accel::to((0..=255u8).filter(|&b| !stays(b)).collect(), enc)
}

/// Moves `at` to the next byte before `end` that can leave the run of
/// `acc`, or to `end`.
fn tdfa_jump(k: &TokenStream, acc: &Accel) -> TokenStream {
    match acc {
        Accel::Memchr(exits) => {
            let mc = quote!(#k::__private::memchr);
            let rest = quote!(&hay[at..end]);
            let found = match exits.as_slice() {
                [] => quote!(::core::option::Option::<usize>::None),
                [a] => quote!(#mc::memchr(#a, #rest)),
                [a, b] => quote!(#mc::memchr2(#a, #b, #rest)),
                [a, b, c] => quote!(#mc::memchr3(#a, #b, #c, #rest)),
                _ => unreachable!("at most three exits"),
            };
            quote! {
                at = match #found {
                    ::core::option::Option::Some(p) => at + p,
                    ::core::option::Option::None => end,
                };
            }
        }
        Accel::Set { lo, hi } => {
            let (lo, hi) = (Literal::byte_string(lo), Literal::byte_string(hi));
            let bs = quote!(#k::__private::byteset);
            quote! {{
                static SET: #bs::ByteSet = #bs::ByteSet { lo: *#lo, hi: *#hi };
                at = #bs::find(&hay[..end], at, &SET);
            }}
        }
    }
}

/// The jumps of a walk over bytes, for each state that has one.
fn tdfa_jumps(
    k: &TokenStream,
    t: &Tdfa,
    rd: Option<&CpNames>,
    on: bool,
    enc: Encoding,
) -> Vec<Option<TokenStream>> {
    (0..t.states.len())
        .map(|q| {
            (on && rd.is_none())
                .then(|| tdfa_accel(t, q, enc))
                .flatten()
                .map(|acc| tdfa_jump(k, &acc))
        })
        .collect()
}

/// The TDFA walk: `fn(hay, start, end, slots) -> bool`. It writes the slots
/// of the leftmost-first match `hay[start..end]`. Over code points, `rd`
/// names the decoders. With `jumps`, a walk over bytes jumps over the runs
/// of a state that keep it and write no register.
pub(super) fn tdfa_tokens(
    k: &TokenStream,
    t: &Tdfa,
    name: &Ident,
    enc: Encoding,
    rd: Option<&CpNames>,
    jumps: bool,
) -> TokenStream {
    let jumps = tdfa_jumps(k, t, rd, jumps, enc);
    let ntags = t.slots - 2;
    let nregs = t.regs.max(1);
    let write = quote! {
        if let ::core::option::Option::Some(x) = slots.get_mut(0) { *x = start; }
        if let ::core::option::Option::Some(x) = slots.get_mut(1) { *x = end; }
        for (k, v) in o.iter().enumerate() {
            if let ::core::option::Option::Some(x) = slots.get_mut(k + 2) { *x = *v; }
        }
        true
    };
    match enc {
        Encoding::Code => tdfa_code(t, name, ntags, nregs, &write, rd, &jumps),
        Encoding::Table => tdfa_table(t, name, ntags, nregs, &write, rd, &jumps),
    }
}

/// Patterns for the classes in `cls`, merged where adjacent.
pub(super) fn class_pats(t: &Tdfa, cls: &[usize]) -> TokenStream {
    let mut ranges: Vec<(u8, u8)> = Vec::new();
    for &c in cls {
        let (lo, hi) = t.classes[c];
        match ranges.last_mut() {
            Some(last) if last.1 as usize + 1 == lo as usize => last.1 = hi,
            _ => ranges.push((lo, hi)),
        }
    }
    let pat = if t.alphabet.is_some() {
        sym_pat
    } else {
        byte_pat
    };
    let pats = ranges.iter().map(|&(lo, hi)| pat(lo, hi));
    quote!(#(#pats)|*)
}

/// Groups class indexes by a key, in order of first occurrence.
pub(super) fn group_by<K: PartialEq>(keys: impl Iterator<Item = K>) -> Vec<(K, Vec<usize>)> {
    let mut out: Vec<(K, Vec<usize>)> = Vec::new();
    for (i, k) in keys.enumerate() {
        match out.iter_mut().find(|(g, _)| *g == k) {
            Some((_, v)) => v.push(i),
            None => out.push((k, vec![i])),
        }
    }
    out
}

pub(super) fn tdfa_out(o: &[Out]) -> TokenStream {
    let vals = o.iter().map(|v| match v {
        Out::Unset => quote!(usize::MAX),
        Out::Pos => quote!(end),
        Out::Reg(r) => {
            let r = *r as usize;
            quote!(r[#r])
        }
    });
    quote!([#(#vals),*])
}

/// The step of state `st` on the unit `b`: a `match` arm for each
/// transition, with its register assignments.
fn trans_match(tdfa: &Tdfa, st: &crate::tdfa::TState) -> TokenStream {
    let arms = group_by(st.trans.iter())
        .into_iter()
        .filter_map(|(tr, cls)| {
            let tr = tr.as_ref()?;
            let pattern = class_pats(tdfa, &cls);
            let next_state = tr.next;
            let reads = tr.ops.iter().any(|(_, s)| matches!(s, Src::Reg(_)));
            let copy = if reads { quote!(let o = r;) } else { quote!() };
            let ops = tr.ops.iter().map(|&(d, s)| {
                let d = d as usize;
                match s {
                    Src::Pos => quote!(r[#d] = at;),
                    Src::Reg(x) => {
                        let x = x as usize;
                        quote!(r[#d] = o[#x];)
                    }
                }
            });
            Some(quote!(#pattern => { #copy #(#ops)* #next_state }))
        });
    quote!(match b { #(#arms,)* _ => return false, })
}

pub(super) fn tdfa_code(
    tdfa: &Tdfa,
    name: &Ident,
    ntags: usize,
    nregs: usize,
    write: &TokenStream,
    rd: Option<&CpNames>,
    jumps: &[Option<TokenStream>],
) -> TokenStream {
    // What the walk reads: a byte, or over code points a symbol and its
    // length.
    let (before, read, step, after) = match rd {
        None => (
            quote!(hay[i]),
            quote!(let b = hay[at];),
            quote!(1),
            quote!(hay.get(end).copied()),
        ),
        Some(CpNames { sym, back }) => (
            quote!(#back(hay, i + 1).0),
            quote!(let (b, n) = #sym(hay, at);),
            quote!(n),
            quote!(if end < hay.len() { ::core::option::Option::Some(#sym(hay, end).0) } else { ::core::option::Option::None }),
        ),
    };
    let start = if tdfa.start_by_class.iter().all(|&s| s == tdfa.start_none) {
        let s = tdfa.start_none;
        quote!(#s)
    } else {
        let s0 = tdfa.start_none;
        let arms = group_by(tdfa.start_by_class.iter())
            .into_iter()
            .map(|(s, cls)| {
                let pattern = class_pats(tdfa, &cls);
                quote!(#pattern => #s)
            });
        quote!(match start.checked_sub(1) {
            ::core::option::Option::None => #s0,
            ::core::option::Option::Some(i) => match #before { #(#arms,)* _ => #s0 },
        })
    };
    // Over bytes, each arm reads its byte after its jump.
    let top_read = if rd.is_some() { read.clone() } else { quote!() };
    let mut arms = Vec::new();
    let mut finals = Vec::new();
    for (i, st) in tdfa.states.iter().enumerate() {
        let i: u32 = narrow(i);
        let tarms = trans_match(tdfa, st);
        arms.push(match &jumps[i as usize] {
            Some(jump) => quote!(#i => {
                #jump
                if at == end { break; }
                #read
                #tarms
            }),
            None if rd.is_none() => quote!(#i => { #read #tarms }),
            None => quote!(#i => #tarms),
        });
        let fin = group_by(st.finals.iter());
        if fin.len() == 1 {
            if let Some(o) = &fin[0].0 {
                let o = tdfa_out(o);
                finals.push(quote!(#i => #o));
            }
            continue;
        }
        let eoi = tdfa.classes.len();
        let farms = fin.into_iter().filter_map(|(o, cls)| {
            let o = tdfa_out(o.as_ref()?);
            let some: Vec<usize> = cls.iter().copied().filter(|&c| c != eoi).collect();
            let mut pats = Vec::new();
            if cls.contains(&eoi) {
                pats.push(quote!(::core::option::Option::None));
            }
            if !some.is_empty() {
                let pattern = class_pats(tdfa, &some);
                pats.push(quote!(::core::option::Option::Some(#pattern)));
            }
            Some(quote!(#(#pats)|* => #o))
        });
        finals.push(quote!(#i => match #after { #(#farms,)* _ => return false, }));
    }
    quote! {
        fn #name(hay: &[u8], start: usize, end: usize, slots: &mut [usize]) -> bool {
            let mut r = [usize::MAX; #nregs];
            let mut q: u32 = #start;
            let mut at = start;
            while at < end {
                #top_read
                q = match q { #(#arms,)* _ => return false, };
                at += #step;
            }
            let o: [usize; #ntags] = match q { #(#finals,)* _ => return false, };
            #write
        }
    }
}

/// The tables of a TDFA walk.
struct TdfaTables {
    /// Byte to class.
    cls: [u8; 256],
    /// The next state for each state and class; the number of states when
    /// no thread survives.
    next: Vec<u32>,
    /// The assignments of each state and class, as an index of `lstart`.
    list: Vec<u32>,
    /// Where each list of assignments starts in `ops`, then the end.
    lstart: Vec<u32>,
    /// The assignments: the register written times 2^16, plus the
    /// register read or `0xFFFF` for the offset.
    ops: Vec<u32>,
    /// The final output for each state and class, the end of the haystack
    /// last: an index of the outputs plus 1, or 0 for no match.
    fin: Vec<u32>,
    /// The values of the final outputs, one for each tag: a register,
    /// `u32::MAX` for unset, or `u32::MAX - 1` for the end of the span.
    final_values: Vec<u32>,
}

impl TdfaTables {
    fn new(t: &Tdfa) -> Self {
        let nc = t.classes.len();
        let mut cls = [0u8; 256];
        for (c, &(lo, hi)) in t.classes.iter().enumerate() {
            for b in lo..=hi {
                cls[b as usize] = narrow(c);
            }
        }
        let dead: u32 = narrow(t.states.len());
        let mut lists: Vec<Vec<(u16, Src)>> = vec![Vec::new()];
        let mut next = Vec::with_capacity(t.states.len() * nc);
        let mut list = Vec::with_capacity(t.states.len() * nc);
        let mut final_outputs: Vec<Vec<Out>> = Vec::new();
        let mut fin = Vec::with_capacity(t.states.len() * (nc + 1));
        for st in &t.states {
            for tr in &st.trans {
                match tr {
                    None => {
                        next.push(dead);
                        list.push(0);
                    }
                    Some(tr) => {
                        next.push(tr.next);
                        let l = lists.iter().position(|l| *l == tr.ops).unwrap_or_else(|| {
                            lists.push(tr.ops.clone());
                            lists.len() - 1
                        });
                        list.push(narrow(l));
                    }
                }
            }
            for f in &st.finals {
                fin.push(f.as_ref().map_or(0, |o| {
                    let i = final_outputs
                        .iter()
                        .position(|x| x == o)
                        .unwrap_or_else(|| {
                            final_outputs.push(o.clone());
                            final_outputs.len() - 1
                        });
                    narrow::<u32, _>(i) + 1
                }));
            }
        }
        let mut lstart = vec![0u32];
        let mut ops = Vec::new();
        for l in &lists {
            for &(d, s) in l {
                let s = match s {
                    Src::Pos => 0xFFFF,
                    Src::Reg(x) => u32::from(x),
                };
                ops.push(u32::from(d) << 16 | s);
            }
            lstart.push(narrow(ops.len()));
        }
        let final_values: Vec<u32> = final_outputs
            .iter()
            .flat_map(|o| {
                o.iter().map(|v| match v {
                    Out::Unset => u32::MAX,
                    Out::Pos => u32::MAX - 1,
                    Out::Reg(r) => u32::from(*r),
                })
            })
            .collect();
        Self {
            cls,
            next,
            list,
            lstart,
            ops,
            fin,
            final_values,
        }
    }
}

/// How the table search reads a class: the class of the unit before
/// `i + 1`, the class `c` and length `n` of the unit at `at`, and the class
/// after `end`. Class `nc` is the end of the haystack.
fn class_reads(
    rd: Option<&CpNames>,
    cls: &Ident,
    nc: usize,
) -> (TokenStream, TokenStream, TokenStream) {
    match rd {
        None => (
            quote!(#cls[hay[i] as usize] as usize),
            quote!(let (c, n) = (#cls[hay[at] as usize] as usize, 1);),
            quote!(match hay.get(end) {
                ::core::option::Option::Some(&b) => #cls[b as usize] as usize,
                ::core::option::Option::None => #nc,
            }),
        ),
        Some(CpNames { sym, back }) => (
            quote!(#back(hay, i + 1).0 as usize),
            quote!(let (c, n) = { let (c, n) = #sym(hay, at); (c as usize, n) };),
            quote!(if end < hay.len() { #sym(hay, end).0 as usize } else { #nc }),
        ),
    }
}

/// The jumps of the table walk: a `match` on the state, empty when no
/// state jumps.
fn table_jumps(jumps: &[Option<TokenStream>]) -> TokenStream {
    let arms: Vec<TokenStream> = jumps
        .iter()
        .enumerate()
        .filter_map(|(q, j)| {
            let j = j.as_ref()?;
            Some(quote!(#q => { #j if at == end { break; } }))
        })
        .collect();
    if arms.is_empty() {
        quote!()
    } else {
        quote!(match q { #(#arms)* _ => {} })
    }
}

pub(super) fn tdfa_table(
    t: &Tdfa,
    name: &Ident,
    ntags: usize,
    nregs: usize,
    write: &TokenStream,
    rd: Option<&CpNames>,
    jumps: &[Option<TokenStream>],
) -> TokenStream {
    let nc = t.classes.len();
    let up = name.to_string().to_uppercase();
    let n = |s: &str| format_ident!("{}_{}", up, s);
    let TdfaTables {
        cls,
        next,
        list,
        lstart,
        ops,
        fin,
        final_values,
    } = TdfaTables::new(t);
    let dead = t.states.len();
    let starts: Vec<u32> = t.start_by_class.clone();
    let (cls_n, next_n, list_n, lstart_n, ops_n, fin_n, final_values_n, starts_n) = (
        n("CLS"),
        n("NEXT"),
        n("LIST"),
        n("LSTART"),
        n("OPS"),
        n("FIN"),
        n("FINV"),
        n("STARTS"),
    );
    let pk = |v: &[u32]| Packed::new(v);
    let (p_next, p_list, p_lstart, p_fin, p_starts) =
        (pk(&next), pk(&list), pk(&lstart), pk(&fin), pk(&starts));
    let p_ops = Packed { width: 4 };
    let p_final_values = Packed { width: 4 };
    let items = [
        p_next.item(&next_n, &next),
        p_list.item(&list_n, &list),
        p_lstart.item(&lstart_n, &lstart),
        p_ops.item(&ops_n, &ops),
        p_fin.item(&fin_n, &fin),
        p_final_values.item(&final_values_n, &final_values),
        p_starts.item(&starts_n, &starts),
    ];
    let cl = Literal::byte_string(&cls);
    let g_next = p_next.get(&next_n, &quote!(i));
    let g_list = p_list.get(&list_n, &quote!(i));
    let g_list_start = p_lstart.get(&lstart_n, &quote!(l));
    let g_list_end = p_lstart.get(&lstart_n, &quote!(l + 1));
    let g_op = p_ops.get(&ops_n, &quote!(k));
    let g_fin = p_fin.get(&fin_n, &quote!(q * (#nc + 1) + c));
    let g_final_values = p_final_values.get(&final_values_n, &quote!((f - 1) * #ntags + k));
    let (before, read, after) = class_reads(rd, &cls_n, nc);
    let g_start = p_starts.get(&starts_n, &before);
    let s0 = t.start_none as usize;
    let jump = table_jumps(jumps);
    quote! {
        static #cls_n: [u8; 256] = *#cl;
        #(#items)*
        fn #name(hay: &[u8], start: usize, end: usize, slots: &mut [usize]) -> bool {
            let mut r = [usize::MAX; #nregs];
            let mut q: usize = match start.checked_sub(1) {
                ::core::option::Option::None => #s0,
                ::core::option::Option::Some(i) => #g_start,
            };
            let mut at = start;
            while at < end {
                #jump
                #read
                let i = q * #nc + c;
                let nq = #g_next;
                if nq == #dead { return false; }
                let l = #g_list;
                let (a, z) = (#g_list_start, #g_list_end);
                if a < z {
                    let o = r;
                    for k in a..z {
                        let op = #g_op;
                        let s = op & 0xFFFF;
                        r[op >> 16] = if s == 0xFFFF { at } else { o[s] };
                    }
                }
                q = nq;
                at += n;
            }
            let c = #after;
            let f = #g_fin;
            if f == 0 { return false; }
            let mut o = [usize::MAX; #ntags];
            for k in 0..#ntags {
                let v = #g_final_values;
                o[k] = if v == u32::MAX as usize { usize::MAX } else if v == u32::MAX as usize - 1 { end } else { r[v] };
            }
            #write
        }
    }
}
