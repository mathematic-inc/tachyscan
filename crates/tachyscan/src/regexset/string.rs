//! The [`RegexSet`] trait for `&str` haystacks.

use super::{Members, SetMatches};
use crate::imp;

/// A set of patterns that searches `&str` haystacks. The enum that derives
/// it is the set, and each variant is one member.
///
/// ```
/// use tachyscan::RegexSet;
///
/// #[derive(Debug, PartialEq, RegexSet)]
/// enum Request {
///     #[regex(r"^GET ")]
///     Get,
///     #[regex(r"^POST ")]
///     Post,
///     #[regex(r"HTTP/2")]
///     Http2,
/// }
///
/// let m = Request::matches("POST /index.html HTTP/2");
/// assert!(m.contains(&Request::Post));
/// assert_eq!(m.into_iter().collect::<Vec<_>>(), [Request::Post, Request::Http2]);
/// ```
///
/// `#[derive(RegexSet)]` compiles the patterns when the crate builds. Each
/// variant has no fields and one `#[regex("...")]`. Options go on the
/// enum, as in `#[regex(case_insensitive = true)]`, and apply to every
/// member. A set reports which members match, not where: for spans, derive
/// [`Regex`](crate::Regex) on a type for each member.
///
/// A method with `start` starts its search at that offset, but it reads
/// the bytes before it for assertions such as `\b` and `^`. It panics when
/// `start` is greater than the length of the haystack.
pub trait RegexSet: Sized {
    /// The pattern of each member, in the order of the variants.
    const PATTERNS: &'static [&'static str];

    #[doc(hidden)]
    fn __is_match_at(hay: &[u8], start: usize) -> bool;

    #[doc(hidden)]
    fn __matches_at(hay: &[u8], start: usize, matched: &mut Members);

    /// The position of the variant.
    #[doc(hidden)]
    fn __index(&self) -> usize;

    /// The variant at a position.
    #[doc(hidden)]
    fn __member(index: usize) -> Self;

    /// Reports whether a member matches in `haystack`.
    #[inline]
    #[must_use]
    fn is_match(haystack: &str) -> bool {
        Self::is_match_at(haystack, 0)
    }

    /// Reports whether a member matches at or after `start`.
    #[inline]
    #[must_use]
    fn is_match_at(haystack: &str, start: usize) -> bool {
        imp::check_start(start, haystack.len());
        Self::__is_match_at(haystack.as_bytes(), start)
    }

    /// The members that match in `haystack`.
    #[inline]
    #[must_use]
    fn matches(haystack: &str) -> SetMatches<Self> {
        Self::matches_at(haystack, 0)
    }

    /// The members that match at or after `start`.
    #[inline]
    fn matches_at(haystack: &str, start: usize) -> SetMatches<Self> {
        imp::check_start(start, haystack.len());
        let len = Self::PATTERNS.len();
        let mut matched = Members::new(len);
        Self::__matches_at(haystack.as_bytes(), start, &mut matched);
        SetMatches::new(matched, len, Self::__index, Self::__member)
    }
}
