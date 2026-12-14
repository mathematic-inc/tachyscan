//! The [`Regex`] trait for `&[u8]` haystacks, and its types.

use alloc::{borrow::Cow, vec::Vec};
use core::marker::PhantomData;

use crate::imp::{self, DebugHaystack, Searcher, Splitter};

/// A pattern that searches `&[u8]` haystacks. It is the same as
/// [`tachyscan::Regex`](crate::Regex), with byte haystacks: `(?-u)` lets
/// a pattern match bytes that are not valid UTF-8.
///
/// ```
/// use tachyscan::bytes::{self, Regex};
///
/// #[derive(Regex)]
/// #[regex(r"(?-u)key=(?<value>[^\x00]+)", case_insensitive = true)]
/// struct Key<'h> {
///     value: &'h [u8],
/// }
///
/// let k = Key::captures(b"KEY=\xFF\xFE\x00").unwrap();
/// assert_eq!(k.value, b"\xFF\xFE");
///
/// // The field types: `&'h [u8]` or `bytes::Match<'h>`, or an `Option` of one.
/// #[derive(Regex)]
/// #[regex(r"(?-u)\xFF+")]
/// struct Run<'h>(#[group(0)] bytes::Match<'h>);
///
/// assert_eq!(Run::captures(b"a\xFF\xFFb").unwrap().0.range(), 1..3);
/// ```
pub trait Regex<'h>: Sized {
    /// The pattern as written.
    const PATTERN: &'static str;

    #[doc(hidden)]
    fn __is_match_at(hay: &[u8], start: usize) -> bool;

    #[doc(hidden)]
    fn __shortest_match_at(hay: &[u8], start: usize) -> Option<usize>;

    /// The state of the searches of one iteration.
    #[doc(hidden)]
    type __State: Default + Clone + core::fmt::Debug;

    #[doc(hidden)]
    fn __find_at(hay: &[u8], start: usize, state: &mut Self::__State) -> Option<(usize, usize)>;

    /// The span of the leftmost-first match at or after `start`, and its
    /// groups.
    #[doc(hidden)]
    fn __captures_at(
        haystack: &'h [u8],
        start: usize,
        state: &mut Self::__State,
    ) -> Option<(usize, usize, Self)>;

    /// Reports whether the pattern matches in `haystack`.
    #[inline]
    #[must_use]
    fn is_match(haystack: &'h [u8]) -> bool {
        Self::is_match_at(haystack, 0)
    }

    /// Reports whether the pattern matches at or after `start`.
    #[inline]
    #[must_use]
    fn is_match_at(haystack: &'h [u8], start: usize) -> bool {
        imp::check_start(start, haystack.len());
        Self::__is_match_at(haystack, start)
    }

    /// The leftmost-first match.
    #[inline]
    #[must_use]
    fn find(haystack: &'h [u8]) -> Option<Match<'h>> {
        Self::find_at(haystack, 0)
    }

    /// The leftmost-first match at or after `start`.
    #[inline]
    #[must_use]
    fn find_at(haystack: &'h [u8], start: usize) -> Option<Match<'h>> {
        imp::check_start(start, haystack.len());
        Self::__find_at(haystack, start, &mut Self::__State::default())
            .map(|(s, e)| Match::new(haystack, s, e))
    }

    /// Each match that does not overlap the match before it, from left to
    /// right.
    #[inline]
    #[must_use]
    fn find_iter(haystack: &'h [u8]) -> Matches<'h, Self> {
        Matches {
            haystack,
            it: Searcher::new(),
            pattern: PhantomData,
        }
    }

    /// The groups of the leftmost-first match.
    #[inline]
    #[must_use]
    fn captures(haystack: &'h [u8]) -> Option<Self> {
        Self::captures_at(haystack, 0)
    }

    /// The groups of the leftmost-first match at or after `start`.
    #[inline]
    #[must_use]
    fn captures_at(haystack: &'h [u8], start: usize) -> Option<Self> {
        imp::check_start(start, haystack.len());
        Self::__captures_at(haystack, start, &mut Self::__State::default())
            .map(|(_, _, groups)| groups)
    }

    /// The groups of each match that does not overlap the match before it,
    /// from left to right.
    #[inline]
    #[must_use]
    fn captures_iter(haystack: &'h [u8]) -> CaptureMatches<'h, Self> {
        CaptureMatches {
            haystack,
            it: Searcher::new(),
            pattern: PhantomData,
        }
    }

    /// The end of a match, at the first offset where the search knows that
    /// a match exists. The offset can be before the end of the
    /// leftmost-first match, but never after it.
    #[inline]
    #[must_use]
    fn shortest_match(haystack: &'h [u8]) -> Option<usize> {
        Self::shortest_match_at(haystack, 0)
    }

    /// The end of a match at or after `start`, as [`shortest_match`]
    /// finds it.
    ///
    /// [`shortest_match`]: Regex::shortest_match
    #[inline]
    #[must_use]
    fn shortest_match_at(haystack: &'h [u8], start: usize) -> Option<usize> {
        imp::check_start(start, haystack.len());
        Self::__shortest_match_at(haystack, start)
    }

    /// The parts of `haystack` between the matches. A match at the start
    /// or at the end gives an empty part there.
    #[inline]
    #[must_use]
    fn split(haystack: &'h [u8]) -> Split<'h, Self> {
        Split {
            haystack,
            it: Splitter::new(),
            pattern: PhantomData,
        }
    }

    /// At most `limit` parts of `haystack` between the matches. The last
    /// part holds the rest of the haystack.
    #[inline]
    #[must_use]
    fn splitn(haystack: &'h [u8], limit: usize) -> SplitN<'h, Self> {
        SplitN {
            splits: Self::split(haystack),
            limit,
        }
    }

    /// Replaces the leftmost-first match with what `rep` returns for its
    /// groups. With no match, the result borrows `haystack`.
    #[inline]
    fn replace<S: AsRef<[u8]>>(haystack: &'h [u8], rep: impl FnMut(&Self) -> S) -> Cow<'h, [u8]> {
        Self::replacen(haystack, 1, rep)
    }

    /// Replaces each match that does not overlap the match before it with
    /// what `rep` returns for its groups.
    #[inline]
    fn replace_all<S: AsRef<[u8]>>(
        haystack: &'h [u8],
        rep: impl FnMut(&Self) -> S,
    ) -> Cow<'h, [u8]> {
        Self::replacen(haystack, 0, rep)
    }

    /// Replaces at most `limit` matches, as [`replace_all`] does. A `limit`
    /// of 0 replaces every match.
    ///
    /// [`replace_all`]: Regex::replace_all
    fn replacen<S: AsRef<[u8]>>(
        haystack: &'h [u8],
        limit: usize,
        mut rep: impl FnMut(&Self) -> S,
    ) -> Cow<'h, [u8]> {
        let mut it = Self::captures_iter(haystack);
        let Some(mut m) = it.next_with_span() else {
            return Cow::Borrowed(haystack);
        };
        let mut new = Vec::with_capacity(haystack.len());
        let mut last = 0;
        let mut n = 0;
        loop {
            let (s, e, groups) = m;
            new.extend_from_slice(&haystack[last..s]);
            new.extend_from_slice(rep(&groups).as_ref());
            last = e;
            n += 1;
            if n == limit {
                break;
            }
            match it.next_with_span() {
                Some(next) => m = next,
                None => break,
            }
        }
        new.extend_from_slice(&haystack[last..]);
        Cow::Owned(new)
    }
}

/// The span of a match or a group, and the bytes that it holds.
#[derive(Copy, Clone, Eq, PartialEq)]
pub struct Match<'h> {
    haystack: &'h [u8],
    start: usize,
    end: usize,
}

impl<'h> Match<'h> {
    #[inline]
    const fn new(haystack: &'h [u8], start: usize, end: usize) -> Self {
        Match {
            haystack,
            start,
            end,
        }
    }

    /// The offset of the first byte.
    #[inline]
    #[must_use]
    pub const fn start(&self) -> usize {
        self.start
    }

    /// The offset after the last byte.
    #[inline]
    #[must_use]
    pub const fn end(&self) -> usize {
        self.end
    }

    /// Reports whether the match has no bytes.
    #[inline]
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.start == self.end
    }

    /// The number of bytes.
    #[inline]
    #[must_use]
    pub const fn len(&self) -> usize {
        self.end - self.start
    }

    /// The span in the haystack.
    #[inline]
    #[must_use]
    pub const fn range(&self) -> core::ops::Range<usize> {
        self.start..self.end
    }

    /// The bytes of the match.
    #[inline]
    #[must_use]
    pub fn as_bytes(&self) -> &'h [u8] {
        &self.haystack[self.range()]
    }
}

impl core::fmt::Debug for Match<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Match")
            .field("start", &self.start)
            .field("end", &self.end)
            .field("bytes", &DebugHaystack(self.as_bytes()))
            .finish()
    }
}

impl<'h> From<Match<'h>> for &'h [u8] {
    fn from(m: Match<'h>) -> &'h [u8] {
        m.as_bytes()
    }
}

impl<'h> From<Match<'h>> for core::ops::Range<usize> {
    fn from(m: Match<'h>) -> Self {
        m.range()
    }
}

/// A field type of `#[derive(bytes::Regex)]`: it holds one group.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot hold a group of a byte pattern",
    label = "not a group field",
    note = "a field of `#[derive(tachyscan::bytes::Regex)]` is `&'h [u8]` or `bytes::Match<'h>`, or an `Option` of one"
)]
pub trait Group<'h> {
    /// The group at `start..end` in `haystack`.
    fn group(haystack: &'h [u8], start: usize, end: usize) -> Self;
}

impl<'h> Group<'h> for &'h [u8] {
    #[inline]
    fn group(haystack: &'h [u8], start: usize, end: usize) -> Self {
        &haystack[start..end]
    }
}

impl<'h> Group<'h> for Match<'h> {
    #[inline]
    fn group(haystack: &'h [u8], start: usize, end: usize) -> Self {
        Match::new(haystack, start, end)
    }
}

/// The iterator of [`Regex::find_iter`].
pub struct Matches<'h, R: Regex<'h>> {
    haystack: &'h [u8],
    it: Searcher<R::__State>,
    pattern: PhantomData<fn() -> R>,
}

impl<'h, R: Regex<'h>> Iterator for Matches<'h, R> {
    type Item = Match<'h>;

    #[inline]
    fn next(&mut self) -> Option<Match<'h>> {
        let hay = self.haystack;
        let (s, e, ()) = self.it.advance(hay.len(), |at, state| {
            R::__find_at(hay, at, state).map(|(s, e)| (s, e, ()))
        })?;
        Some(Match::new(hay, s, e))
    }
}

impl<'h, R: Regex<'h>> core::iter::FusedIterator for Matches<'h, R> {}

impl<'h, R: Regex<'h>> core::fmt::Debug for Matches<'h, R> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Matches")
            .field("haystack", &DebugHaystack(self.haystack))
            .field("it", &self.it)
            .finish()
    }
}

/// The iterator of [`Regex::captures_iter`].
pub struct CaptureMatches<'h, R: Regex<'h>> {
    haystack: &'h [u8],
    it: Searcher<R::__State>,
    pattern: PhantomData<fn() -> R>,
}

impl<'h, R: Regex<'h>> CaptureMatches<'h, R> {
    #[inline]
    fn next_with_span(&mut self) -> Option<(usize, usize, R)> {
        let hay = self.haystack;
        self.it
            .advance(hay.len(), |at, state| R::__captures_at(hay, at, state))
    }
}

impl<'h, R: Regex<'h>> Iterator for CaptureMatches<'h, R> {
    type Item = R;

    #[inline]
    fn next(&mut self) -> Option<R> {
        self.next_with_span().map(|(_, _, groups)| groups)
    }
}

impl<'h, R: Regex<'h>> core::iter::FusedIterator for CaptureMatches<'h, R> {}

impl<'h, R: Regex<'h>> core::fmt::Debug for CaptureMatches<'h, R> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("CaptureMatches")
            .field("haystack", &DebugHaystack(self.haystack))
            .field("it", &self.it)
            .finish()
    }
}

/// The iterator of [`Regex::split`].
pub struct Split<'h, R: Regex<'h>> {
    haystack: &'h [u8],
    it: Splitter<R::__State>,
    pattern: PhantomData<fn() -> R>,
}

impl<'h, R: Regex<'h>> Iterator for Split<'h, R> {
    type Item = &'h [u8];

    #[inline]
    fn next(&mut self) -> Option<&'h [u8]> {
        let hay = self.haystack;
        let (s, e) = self
            .it
            .next(hay.len(), |at, state| R::__find_at(hay, at, state))?;
        Some(&hay[s..e])
    }
}

impl<'h, R: Regex<'h>> core::iter::FusedIterator for Split<'h, R> {}

impl<'h, R: Regex<'h>> core::fmt::Debug for Split<'h, R> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Split")
            .field("haystack", &DebugHaystack(self.haystack))
            .field("it", &self.it)
            .finish()
    }
}

/// The iterator of [`Regex::splitn`].
pub struct SplitN<'h, R: Regex<'h>> {
    splits: Split<'h, R>,
    limit: usize,
}

impl<'h, R: Regex<'h>> Iterator for SplitN<'h, R> {
    type Item = &'h [u8];

    #[inline]
    fn next(&mut self) -> Option<&'h [u8]> {
        if self.limit == 0 {
            return None;
        }
        self.limit -= 1;
        if self.limit > 0 {
            return self.splits.next();
        }
        let hay = self.splits.haystack;
        let (s, e) = self.splits.it.rest(hay.len())?;
        Some(&hay[s..e])
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (0, Some(self.limit))
    }
}

impl<'h, R: Regex<'h>> core::iter::FusedIterator for SplitN<'h, R> {}

impl<'h, R: Regex<'h>> core::fmt::Debug for SplitN<'h, R> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SplitN")
            .field("splits", &self.splits)
            .field("limit", &self.limit)
            .finish()
    }
}
