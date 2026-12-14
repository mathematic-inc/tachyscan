//! The [`RegexSet`] trait for `&[u8]` haystacks.

use super::{Members, SetMatches};
use crate::imp;

/// A set of patterns that searches `&[u8]` haystacks. It is the same as
/// [`tachyscan::RegexSet`](crate::RegexSet), with byte haystacks.
///
/// ```
/// use tachyscan::bytes::RegexSet;
///
/// #[derive(Debug, PartialEq, RegexSet)]
/// enum Bytes {
///     #[regex(r"(?-u)\xFF")]
///     Invalid,
///     #[regex(r"[a-z]+")]
///     Word,
/// }
///
/// let m = Bytes::matches(b"abc\xFF");
/// assert_eq!(m.into_iter().collect::<Vec<_>>(), [Bytes::Invalid, Bytes::Word]);
/// ```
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
    fn is_match(haystack: &[u8]) -> bool {
        Self::is_match_at(haystack, 0)
    }

    /// Reports whether a member matches at or after `start`.
    #[inline]
    #[must_use]
    fn is_match_at(haystack: &[u8], start: usize) -> bool {
        imp::check_start(start, haystack.len());
        Self::__is_match_at(haystack, start)
    }

    /// The members that match in `haystack`.
    #[inline]
    #[must_use]
    fn matches(haystack: &[u8]) -> SetMatches<Self> {
        Self::matches_at(haystack, 0)
    }

    /// The members that match at or after `start`.
    #[inline]
    fn matches_at(haystack: &[u8], start: usize) -> SetMatches<Self> {
        imp::check_start(start, haystack.len());
        let len = Self::PATTERNS.len();
        let mut matched = Members::new(len);
        Self::__matches_at(haystack, start, &mut matched);
        SetMatches::new(matched, len, Self::__index, Self::__member)
    }
}
