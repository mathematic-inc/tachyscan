//! The derive macros of `tachyscan`: `Regex` and `RegexSet`, and their
//! byte forms. Each one reads `#[regex(...)]`, checks the fields against
//! the groups of the pattern, calls `tachyscan_compiler` and writes the
//! trait implementation. Use them through the `tachyscan` crate.

use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::{quote, quote_spanned};
use syn::ext::IdentExt;
use syn::parse::ParseStream;
use syn::spanned::Spanned;
use syn::{
    Attribute, Data, DeriveInput, Error, Fields, GenericArgument, Ident, Lifetime, LitInt, LitStr,
    PathArguments, Token, Type,
};
use tachyscan_compiler::{
    CompileError, Compiled, Group, Kind, Options, Value, codegen, compile, groups,
};

/// Derives `tachyscan::Regex` for a struct. See that trait.
#[proc_macro_derive(Regex, attributes(regex, group))]
pub fn derive_regex(input: TokenStream) -> TokenStream {
    expand(input, |i| regex(i, Kind::Text))
}

/// Derives `tachyscan::bytes::Regex` for a struct. See that trait.
#[proc_macro_derive(BytesRegex, attributes(regex, group))]
pub fn derive_bytes_regex(input: TokenStream) -> TokenStream {
    expand(input, |i| regex(i, Kind::Bytes))
}

/// Derives `tachyscan::RegexSet` for an enum. See that trait.
#[proc_macro_derive(RegexSet, attributes(regex))]
pub fn derive_regex_set(input: TokenStream) -> TokenStream {
    expand(input, |i| regex_set(i, Kind::Text))
}

/// Derives `tachyscan::bytes::RegexSet` for an enum. See that trait.
#[proc_macro_derive(BytesRegexSet, attributes(regex))]
pub fn derive_bytes_regex_set(input: TokenStream) -> TokenStream {
    expand(input, |i| regex_set(i, Kind::Bytes))
}

fn expand(
    input: TokenStream,
    f: impl FnOnce(&DeriveInput) -> syn::Result<TokenStream2>,
) -> TokenStream {
    match syn::parse::<DeriveInput>(input).and_then(|i| f(&i)) {
        Ok(ts) => ts.into(),
        Err(e) => e.to_compile_error().into(),
    }
}

/// The contents of one `#[regex(...)]`.
struct RegexAttr {
    pattern: Option<LitStr>,
    opts: Options,
    /// The options that the attribute names, for the error on a variant.
    named: Option<Span>,
    krate: Option<syn::Path>,
}

/// `pattern` says whether the attribute holds a pattern: a struct's and a
/// variant's do, and an enum's does not.
fn parse_regex_attr(attr: &Attribute, kind: Kind, pattern: bool) -> syn::Result<RegexAttr> {
    let mut out = RegexAttr {
        pattern: None,
        opts: Options::new(kind),
        named: None,
        krate: None,
    };
    attr.parse_args_with(|input: ParseStream<'_>| {
        if pattern {
            let lit: LitStr = input.parse().map_err(|e| {
                Error::new(
                    e.span(),
                    "expected the pattern as a string literal: the derive compiles it when the crate builds",
                )
            })?;
            out.pattern = Some(lit);
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        } else if input.peek(LitStr) {
            return Err(input.error("each pattern goes on its variant; the enum holds only the options"));
        }
        while !input.is_empty() {
            out.named.get_or_insert_with(|| input.span());
            if input.peek(Token![crate]) {
                input.parse::<Token![crate]>()?;
                input.parse::<Token![=]>()?;
                let path: LitStr = input.parse()?;
                out.krate = Some(path.parse()?);
            } else {
                parse_option(input, &mut out.opts)?;
            }
            if input.is_empty() {
                break;
            }
            input.parse::<Token![,]>()?;
        }
        Ok(())
    })?;
    Ok(out)
}

/// The one `#[regex(...)]` of an item, or `None`.
fn regex_attr(attrs: &[Attribute], kind: Kind, pattern: bool) -> syn::Result<Option<RegexAttr>> {
    let mut found = None;
    for a in attrs.iter().filter(|a| a.path().is_ident("regex")) {
        if found.is_some() {
            return Err(Error::new_spanned(
                a,
                "only one `#[regex(...)]` is allowed here",
            ));
        }
        found = Some(parse_regex_attr(a, kind, pattern)?);
    }
    Ok(found)
}

fn library(krate: Option<&syn::Path>) -> TokenStream2 {
    krate.map_or_else(|| quote!(::tachyscan), |p| quote!(#p))
}

fn pattern_error(lit: &LitStr, e: &CompileError) -> Error {
    let loc = match (e.span, e.line_col) {
        (Some((start, end)), Some((line, column))) => {
            format!("pattern bytes {start}..{end} (line {line}, column {column}): ")
        }
        _ => String::new(),
    };
    Error::new(lit.span(), format!("{loc}{}", e.message))
}

/// The lints that generated code does not follow.
fn allow() -> TokenStream2 {
    quote! {
        #[allow(
            unused,
            unused_comparisons,
            unused_qualifications,
            unreachable_pub,
            non_camel_case_types,
            trivial_casts,
            trivial_numeric_casts,
            clippy::all,
            clippy::pedantic,
            clippy::nursery,
            clippy::restriction
        )]
    }
}

/// The group that a field holds, as `#[group(...)]` gives it.
enum GroupRef {
    Index(LitInt),
    Name(LitStr),
}

fn group_attr(attrs: &[Attribute]) -> syn::Result<Option<GroupRef>> {
    let mut found = None;
    for a in attrs.iter().filter(|a| a.path().is_ident("group")) {
        if found.is_some() {
            return Err(Error::new_spanned(
                a,
                "only one `#[group(...)]` is allowed on a field",
            ));
        }
        found = Some(a.parse_args_with(|input: ParseStream<'_>| {
            if input.peek(LitStr) {
                Ok(GroupRef::Name(input.parse()?))
            } else if input.peek(LitInt) {
                Ok(GroupRef::Index(input.parse()?))
            } else {
                Err(input.error("expected a group index such as `#[group(1)]` or a name such as `#[group(\"year\")]`"))
            }
        })?);
    }
    Ok(found)
}

/// `T` when `ty` is `Option<T>`.
fn option_inner(ty: &Type) -> Option<&Type> {
    let Type::Path(p) = ty else { return None };
    if p.qself.is_some() {
        return None;
    }
    let seg = p.path.segments.last()?;
    if seg.ident != "Option" {
        return None;
    }
    let PathArguments::AngleBracketed(a) = &seg.arguments else {
        return None;
    };
    match (a.args.len(), a.args.first()?) {
        (1, GenericArgument::Type(t)) => Some(t),
        _ => None,
    }
}

fn group_label(groups: &[Group], i: usize) -> String {
    groups[i]
        .name
        .as_ref()
        .map_or_else(|| format!("group {i}"), |n| format!("group {i} (`{n}`)"))
}

fn named_groups(groups: &[Group]) -> String {
    let names: Vec<String> = groups
        .iter()
        .filter_map(|g| g.name.as_ref().map(|n| format!("`{n}`")))
        .collect();
    if names.is_empty() {
        "it has no named group".to_string()
    } else {
        format!("its named groups are {}", names.join(", "))
    }
}

fn find_name(groups: &[Group], name: &str, span: Span) -> syn::Result<usize> {
    groups
        .iter()
        .position(|g| g.name.as_deref() == Some(name))
        .ok_or_else(|| {
            Error::new(
                span,
                format!(
                    "the pattern has no group named `{name}`; {}. Name another group with `#[group(...)]`",
                    named_groups(groups)
                ),
            )
        })
}

/// The lifetime of a pattern type: its one generic parameter, if any.
fn haystack_lifetime<'a>(
    input: &'a DeriveInput,
    data: &syn::DataStruct,
) -> syn::Result<Option<&'a Lifetime>> {
    let generics = &input.generics;
    let lifetimes: Vec<&Lifetime> = generics.lifetimes().map(|l| &l.lifetime).collect();
    if generics.type_params().next().is_some()
        || generics.const_params().next().is_some()
        || lifetimes.len() > 1
    {
        return Err(Error::new_spanned(
            generics,
            "a pattern type has at most one generic parameter: the lifetime of the haystack, as in `struct Date<'h>`",
        ));
    }
    if let Some(w) = &generics.where_clause {
        return Err(Error::new_spanned(
            w,
            "a pattern type has no `where` clause",
        ));
    }
    if !data.fields.is_empty() && lifetimes.is_empty() {
        return Err(Error::new_spanned(
            &input.ident,
            "the fields borrow the haystack: add its lifetime, as in `struct Date<'h>`",
        ));
    }
    Ok(lifetimes.first().copied())
}

/// The group that each field holds, and the type in its `Option`, if any.
fn field_groups<'a>(
    data: &'a syn::DataStruct,
    groups: &[Group],
) -> syn::Result<Vec<(usize, Option<&'a Type>)>> {
    let mut targets = Vec::new();
    for (i, f) in data.fields.iter().enumerate() {
        let target = match group_attr(&f.attrs)? {
            Some(GroupRef::Index(n)) => {
                let v: usize = n.base10_parse()?;
                if v >= groups.len() {
                    return Err(Error::new(
                        n.span(),
                        format!(
                            "the pattern has no group {v}: its groups are 0 to {}",
                            groups.len() - 1
                        ),
                    ));
                }
                v
            }
            Some(GroupRef::Name(n)) => find_name(groups, &n.value(), n.span())?,
            None => {
                if let Some(id) = &f.ident {
                    find_name(groups, &id.unraw().to_string(), id.span())?
                } else if i + 1 >= groups.len() {
                    return Err(Error::new_spanned(
                        &f.ty,
                        format!(
                            "tuple field {i} holds group {}, but the pattern has {} groups after group 0",
                            i + 1,
                            groups.len() - 1
                        ),
                    ));
                } else {
                    i + 1
                }
            }
        };
        let inner = option_inner(&f.ty);
        if inner.is_none() && !groups[target].always {
            let ty = &f.ty;
            return Err(Error::new_spanned(
                ty,
                format!(
                    "{} can be absent from a match: use `Option<{}>`",
                    group_label(groups, target),
                    quote!(#ty)
                        .to_string()
                        .replace(" '", "'")
                        .replace("& ", "&")
                ),
            ));
        }
        targets.push((target, inner));
    }
    Ok(targets)
}

/// The expression that builds the pattern type from `slots`, where the
/// groups of `keep` follow group 0.
fn construct(
    data: &syn::DataStruct,
    targets: &[(usize, Option<&Type>)],
    keep: &[usize],
    lib: &TokenStream2,
    group_trait: &TokenStream2,
    lt: &Lifetime,
) -> TokenStream2 {
    let values = data
        .fields
        .iter()
        .zip(targets)
        .map(|(f, &(target, inner))| {
            let slot = keep.binary_search(&target).map_or(0, |i| 2 * (i + 1));
            let end = slot + 1;
            let ty = inner.unwrap_or(&f.ty);
            let group = quote_spanned!(ty.span()=> <#ty as #group_trait<#lt>>::group);
            let value = quote!(#group(haystack, slots[#slot], slots[#end]));
            if inner.is_some() {
                quote! {
                    if slots[#slot] == #lib::__private::NONE {
                        ::core::option::Option::None
                    } else {
                        ::core::option::Option::Some(#value)
                    }
                }
            } else {
                value
            }
        });
    match &data.fields {
        Fields::Named(n) => {
            let names = n
                .named
                .iter()
                .map(|f| f.ident.as_ref().expect("a named field"));
            quote!(Self { #(#names: #values),* })
        }
        Fields::Unnamed(_) => quote!(Self(#(#values),*)),
        Fields::Unit => quote!(Self),
    }
}

fn regex(input: &DeriveInput, kind: Kind) -> syn::Result<TokenStream2> {
    let derive = if kind == Kind::Text {
        "Regex"
    } else {
        "bytes::Regex"
    };
    let Data::Struct(data) = &input.data else {
        return Err(Error::new_spanned(
            &input.ident,
            format!(
                "`#[derive({derive})]` needs a struct whose fields hold the groups; derive `RegexSet` on an enum"
            ),
        ));
    };
    let attr = regex_attr(&input.attrs, kind, true)?.ok_or_else(|| {
        Error::new_spanned(
            &input.ident,
            format!("`#[derive({derive})]` needs the pattern: add `#[regex(\"...\")]`"),
        )
    })?;
    let lit = attr.pattern.as_ref().expect("a parsed pattern");
    let declared = haystack_lifetime(input, data)?;
    let groups = groups(&lit.value(), &attr.opts).map_err(|e| pattern_error(lit, &e))?;
    let targets = field_groups(data, &groups)?;
    let mut keep: Vec<usize> = targets.iter().map(|&(t, _)| t).filter(|&t| t > 0).collect();
    keep.sort_unstable();
    keep.dedup();
    let mut opts = attr.opts.clone();
    opts.kept_groups = Some(
        keep.iter()
            .map(|&t| u32::try_from(t).expect("regex-syntax numbers groups with u32"))
            .collect(),
    );
    let compiled = compile(&lit.value(), &opts).map_err(|e| pattern_error(lit, &e))?;
    let lib = library(attr.krate.as_ref());
    let lt = declared.map_or_else(|| Lifetime::new("'__h", Span::call_site()), Lifetime::clone);
    let (group_trait, trait_path, hay_ty, hay_bytes) = match kind {
        Kind::Text => (
            quote!(#lib::__private::Group),
            quote!(#lib::Regex),
            quote!(&#lt str),
            quote!(haystack.as_bytes()),
        ),
        Kind::Bytes => (
            quote!(#lib::__private::BytesGroup),
            quote!(#lib::bytes::Regex),
            quote!(&#lt [u8]),
            quote!(haystack),
        ),
    };
    let value = construct(data, &targets, &keep, &lib, &group_trait, &lt);
    let name = &input.ident;
    let ty_generics = if declared.is_some() {
        quote!(<#lt>)
    } else {
        quote!()
    };
    let pattern = &compiled.pattern;
    let codegen::Searches {
        items,
        state,
        is_match,
        shortest,
        find,
        captures,
        slots,
    } = codegen::regex(&compiled, &lib);
    let allow = allow();
    Ok(quote! {
        #allow
        const _: () = {
            #items
            #[automatically_derived]
            impl<#lt> #trait_path<#lt> for #name #ty_generics {
                const PATTERN: &'static str = #pattern;
                type __State = #state;
                #[inline]
                fn __is_match_at(hay: &[u8], start: usize) -> bool {
                    #is_match(hay, start)
                }
                #[inline]
                fn __shortest_match_at(hay: &[u8], start: usize) -> ::core::option::Option<usize> {
                    #shortest(hay, start)
                }
                #[inline]
                fn __find_at(hay: &[u8], start: usize, state: &mut #state) -> ::core::option::Option<(usize, usize)> {
                    #find(hay, start, state)
                }
                #[inline]
                fn __captures_at(haystack: #hay_ty, start: usize, state: &mut #state) -> ::core::option::Option<(usize, usize, Self)> {
                    let mut slots = [#lib::__private::NONE; #slots];
                    if !#captures(#hay_bytes, start, &mut slots, state) {
                        return ::core::option::Option::None;
                    }
                    ::core::option::Option::Some((slots[0], slots[1], #value))
                }
            }
        };
    })
}

/// The compiled pattern and the name of each variant. The error holds the
/// error of each pattern that does not compile.
fn compile_variants<'a>(
    data: &'a syn::DataEnum,
    kind: Kind,
    opts: &Options,
) -> syn::Result<(Vec<Compiled>, Vec<&'a Ident>)> {
    let mut compiled = Vec::new();
    let mut variants = Vec::new();
    let mut errors: Option<Error> = None;
    for v in &data.variants {
        if !matches!(v.fields, Fields::Unit) {
            return Err(Error::new_spanned(
                &v.fields,
                "a variant of a pattern set has no fields",
            ));
        }
        let va = regex_attr(&v.attrs, kind, true)?.ok_or_else(|| {
            Error::new_spanned(
                &v.ident,
                "each variant needs its pattern: add `#[regex(\"...\")]`",
            )
        })?;
        if let Some(span) = va.named {
            return Err(Error::new(
                span,
                "options go on the enum, and apply to every pattern",
            ));
        }
        let lit = va.pattern.expect("a parsed pattern");
        match compile(&lit.value(), opts) {
            Ok(c) => compiled.push(c),
            Err(e) => {
                let e = pattern_error(&lit, &e);
                match &mut errors {
                    Some(all) => all.combine(e),
                    None => errors = Some(e),
                }
            }
        }
        variants.push(&v.ident);
    }
    errors.map_or(Ok((compiled, variants)), Err)
}

fn regex_set(input: &DeriveInput, kind: Kind) -> syn::Result<TokenStream2> {
    let derive = if kind == Kind::Text {
        "RegexSet"
    } else {
        "bytes::RegexSet"
    };
    let Data::Enum(data) = &input.data else {
        return Err(Error::new_spanned(
            &input.ident,
            format!(
                "`#[derive({derive})]` needs an enum with one variant for each pattern; derive `Regex` on a struct"
            ),
        ));
    };
    if !input.generics.params.is_empty() || input.generics.where_clause.is_some() {
        return Err(Error::new_spanned(
            &input.generics,
            "a pattern set has no generic parameters",
        ));
    }
    let attr = regex_attr(&input.attrs, kind, false)?;
    let mut opts = attr
        .as_ref()
        .map_or_else(|| Options::new(kind), |a| a.opts.clone());
    // A set reports no groups.
    opts.kept_groups = Some(Vec::new());
    if data.variants.is_empty() {
        return Err(Error::new_spanned(
            &input.ident,
            "a pattern set needs at least one variant",
        ));
    }
    let (compiled, variants) = compile_variants(data, kind, &opts)?;
    let lib = library(attr.as_ref().and_then(|a| a.krate.as_ref()));
    let codegen::SetSearches {
        items,
        is_match,
        matches,
    } = codegen::regex_set(&compiled, &lib);
    let trait_path = match kind {
        Kind::Text => quote!(#lib::RegexSet),
        Kind::Bytes => quote!(#lib::bytes::RegexSet),
    };
    let patterns = compiled.iter().map(|c| &c.pattern);
    let index = 0..variants.len();
    let index2 = 0..variants.len();
    let name = &input.ident;
    let allow = allow();

    Ok(quote! {
        #allow
        const _: () = {
            #items
            #[automatically_derived]
            impl #trait_path for #name {
                const PATTERNS: &'static [&'static str] = &[#(#patterns),*];
                #[inline]
                fn __is_match_at(hay: &[u8], start: usize) -> bool {
                    #is_match(hay, start)
                }
                #[inline]
                fn __matches_at(hay: &[u8], start: usize, matched: &mut #lib::__private::Members) {
                    #matches(hay, start, matched)
                }
                #[inline]
                fn __index(&self) -> usize {
                    match *self {
                        #(Self::#variants => #index,)*
                    }
                }
                #[inline]
                fn __member(index: usize) -> Self {
                    match index {
                        #(#index2 => Self::#variants,)*
                        _ => ::core::panic!("no member at this position"),
                    }
                }
            }
        };
    })
}

/// One `key` or `key = value` option.
fn parse_option(input: ParseStream<'_>, opts: &mut Options) -> syn::Result<()> {
    let key: Ident = input.call(syn::ext::IdentExt::parse_any)?;
    let expr = if input.peek(Token![=]) {
        input.parse::<Token![=]>()?;
        let mut e: syn::Expr = input.parse()?;
        // A `macro_rules!` fragment arrives in an invisible group.
        while let syn::Expr::Group(g) = e {
            e = *g.expr;
        }
        Some(e)
    } else {
        None
    };
    let text;
    let value = match &expr {
        None => Value::Absent,
        Some(syn::Expr::Lit(syn::ExprLit { lit, .. })) => match lit {
            syn::Lit::Bool(b) => Value::Bool(b.value),
            syn::Lit::Int(i) => Value::Int(i.base10_parse()?),
            syn::Lit::Byte(b) => Value::Int(b.value().into()),
            syn::Lit::Str(s) => {
                text = s.value();
                Value::Str(&text)
            }
            _ => Value::Other,
        },
        Some(_) => Value::Other,
    };
    opts.set(&key.to_string(), value).map_err(|e| match &expr {
        Some(v) if e.in_value => syn::Error::new_spanned(v, e.message),
        _ => syn::Error::new(key.span(), e.message),
    })
}
