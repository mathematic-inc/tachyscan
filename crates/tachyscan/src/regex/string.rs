//! The [`Regex`] trait for `&str` haystacks, and its types.

use alloc::{borrow::Cow, string::String};
use core::marker::PhantomData;

use crate::imp::{self, Searcher, Splitter};

/// A pattern that searches `&str` haystacks. The type that derives it is
/// the pattern, and a value of the type holds the groups of one match.
///
/// ```
/// use tachyscan::{Match, Regex};
///
/// #[derive(Regex)]
/// #[regex(r"(?<date>[0-9]{4}-[0-9]{2}-[0-9]{2})(?:T(?<time>[0-9:]{8}))?")]
/// struct Stamp<'h> {
///     date: &'h str,
///     time: Option<Match<'h>>,
/// }
///
/// let s = Stamp::captures("at 2026-12-07T10:30:00").unwrap();
/// assert_eq!(s.date, "2026-12-07");
/// assert_eq!(s.time.unwrap().range(), 14..22);
/// assert!(Stamp::captures("on 2026-12-07").unwrap().time.is_none());
/// ```
///
/// `#[derive(Regex)]` compiles the pattern of `#[regex(...)]` when the
/// crate builds. An invalid pattern is a compile error at the pattern.
///
/// # Fields
///
/// - A named field holds the group of the same name. `r#type` holds the
///   group `type`.
/// - Tuple field `n` holds group `n + 1`, so that the fields follow the
///   groups.
/// - `#[group(N)]` holds group `N`, and group 0 is the whole match.
///   `#[group("name")]` holds the group called `name`.
/// - A field is `&'h str` or [`Match<'h>`](Match), or an `Option` of one.
///   It must be an `Option` when its group can be absent from a match.
/// - A group that no field holds is not tracked, so the searches do less
///   work. A unit struct holds no group.
///
/// A field that names no group, or a field that is not an `Option` when
/// its group can be absent, is a compile error at the field.
///
/// # Options
///
/// Options follow the pattern, as in
/// `#[regex("hello", case_insensitive = true)]`. The crate's README lists
/// them. When the crate uses `tachyscan` under another name, give the
/// path: `#[regex("a+", crate = "other")]`.
///
/// # Methods
///
/// The methods are associated functions, as in `Stamp::find(haystack)`.
/// Bring the trait into scope with `use tachyscan::Regex`.
///
/// A method with `start` starts its search at that offset, but it reads
/// the bytes before it for assertions such as `\b` and `^`. It panics when
/// `start` is greater than the length of the haystack.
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
        haystack: &'h str,
        start: usize,
        state: &mut Self::__State,
    ) -> Option<(usize, usize, Self)>;

    /// Reports whether the pattern matches in `haystack`.
    ///
    /// ```
    /// use tachyscan::Regex;
    ///
    /// #[derive(Regex)]
    /// #[regex(r"\b\w{13}\b")]
    /// struct Long;
    ///
    /// assert!(Long::is_match("I categorically deny having triskaidekaphobia."));
    /// ```
    #[inline]
    #[must_use]
    fn is_match(haystack: &'h str) -> bool {
        Self::is_match_at(haystack, 0)
    }

    /// Reports whether the pattern matches at or after `start`.
    #[inline]
    #[must_use]
    fn is_match_at(haystack: &'h str, start: usize) -> bool {
        imp::check_start(start, haystack.len());
        Self::__is_match_at(haystack.as_bytes(), start)
    }

    /// The leftmost-first match.
    ///
    /// ```
    /// use tachyscan::Regex;
    ///
    /// #[derive(Regex)]
    /// #[regex(r"\b\w{13}\b")]
    /// struct Long;
    ///
    /// let m = Long::find("I categorically deny having triskaidekaphobia.").unwrap();
    /// assert_eq!((m.range(), m.as_str()), (2..15, "categorically"));
    /// ```
    #[inline]
    #[must_use]
    fn find(haystack: &'h str) -> Option<Match<'h>> {
        Self::find_at(haystack, 0)
    }

    /// The leftmost-first match at or after `start`.
    #[inline]
    #[must_use]
    fn find_at(haystack: &'h str, start: usize) -> Option<Match<'h>> {
        imp::check_start(start, haystack.len());
        Self::__find_at(haystack.as_bytes(), start, &mut Self::__State::default())
            .map(|(s, e)| Match::new(haystack, s, e))
    }

    /// Each match that does not overlap the match before it, from left to
    /// right.
    ///
    /// ```
    /// use tachyscan::Regex;
    ///
    /// #[derive(Regex)]
    /// #[regex(r"\b\w{13}\b")]
    /// struct Long;
    ///
    /// let text = "Retroactively relinquishing remunerations is reprehensible.";
    /// let words: Vec<&str> = Long::find_iter(text).map(|m| m.as_str()).collect();
    /// assert_eq!(words, ["Retroactively", "relinquishing", "remunerations", "reprehensible"]);
    /// ```
    #[inline]
    #[must_use]
    fn find_iter(haystack: &'h str) -> Matches<'h, Self> {
        Matches {
            haystack,
            it: Searcher::new(),
            pattern: PhantomData,
        }
    }

    /// The groups of the leftmost-first match.
    ///
    /// ```
    /// use tachyscan::Regex;
    ///
    /// #[derive(Regex)]
    /// #[regex(r"'([^']+)'\s+\(([0-9]{4})\)")]
    /// struct Movie<'h>(&'h str, &'h str);
    ///
    /// let Movie(title, year) = Movie::captures("Not my favorite movie: 'Citizen Kane' (1941).").unwrap();
    /// assert_eq!((title, year), ("Citizen Kane", "1941"));
    /// ```
    #[inline]
    #[must_use]
    fn captures(haystack: &'h str) -> Option<Self> {
        Self::captures_at(haystack, 0)
    }

    /// The groups of the leftmost-first match at or after `start`.
    #[inline]
    #[must_use]
    fn captures_at(haystack: &'h str, start: usize) -> Option<Self> {
        imp::check_start(start, haystack.len());
        Self::__captures_at(haystack, start, &mut Self::__State::default())
            .map(|(_, _, groups)| groups)
    }

    /// The groups of each match that does not overlap the match before it,
    /// from left to right.
    ///
    /// ```
    /// use tachyscan::Regex;
    ///
    /// #[derive(Regex)]
    /// #[regex(r"'(?<title>[^']+)'\s+\((?<year>[0-9]{4})\)")]
    /// struct Movie<'h> {
    ///     title: &'h str,
    ///     year: &'h str,
    /// }
    ///
    /// let text = "'Citizen Kane' (1941), 'The Wizard of Oz' (1939)";
    /// let years: Vec<&str> = Movie::captures_iter(text).map(|m| m.year).collect();
    /// assert_eq!(years, ["1941", "1939"]);
    /// ```
    #[inline]
    #[must_use]
    fn captures_iter(haystack: &'h str) -> CaptureMatches<'h, Self> {
        CaptureMatches {
            haystack,
            it: Searcher::new(),
            pattern: PhantomData,
        }
    }

    /// The end of a match, at the first offset where the search knows that
    /// a match exists. The offset can be before the end of the
    /// leftmost-first match, but never after it.
    ///
    /// ```
    /// use tachyscan::Regex;
    ///
    /// #[derive(Regex)]
    /// #[regex("a+")]
    /// struct As;
    ///
    /// assert_eq!(As::shortest_match("aaaaa"), Some(1));
    /// ```
    #[inline]
    #[must_use]
    fn shortest_match(haystack: &'h str) -> Option<usize> {
        Self::shortest_match_at(haystack, 0)
    }

    /// The end of a match at or after `start`, as [`shortest_match`]
    /// finds it.
    ///
    /// [`shortest_match`]: Regex::shortest_match
    #[inline]
    #[must_use]
    fn shortest_match_at(haystack: &'h str, start: usize) -> Option<usize> {
        imp::check_start(start, haystack.len());
        Self::__shortest_match_at(haystack.as_bytes(), start)
    }

    /// The parts of `haystack` between the matches. A match at the start
    /// or at the end gives an empty part there.
    ///
    /// ```
    /// use tachyscan::Regex;
    ///
    /// #[derive(Regex)]
    /// #[regex(r"[ \t]+")]
    /// struct Blank;
    ///
    /// let parts: Vec<&str> = Blank::split("a b \t  c\td    e").collect();
    /// assert_eq!(parts, ["a", "b", "c", "d", "e"]);
    /// ```
    #[inline]
    #[must_use]
    fn split(haystack: &'h str) -> Split<'h, Self> {
        Split {
            haystack,
            it: Splitter::new(),
            pattern: PhantomData,
        }
    }

    /// At most `limit` parts of `haystack` between the matches. The last
    /// part holds the rest of the haystack.
    ///
    /// ```
    /// use tachyscan::Regex;
    ///
    /// #[derive(Regex)]
    /// #[regex(r"\W+")]
    /// struct NonWord;
    ///
    /// let parts: Vec<&str> = NonWord::splitn("Hey! How are you?", 3).collect();
    /// assert_eq!(parts, ["Hey", "How", "are you?"]);
    /// ```
    #[inline]
    #[must_use]
    fn splitn(haystack: &'h str, limit: usize) -> SplitN<'h, Self> {
        SplitN {
            splits: Self::split(haystack),
            limit,
        }
    }

    /// Replaces the leftmost-first match with what `rep` returns for its
    /// groups. With no match, the result borrows `haystack`.
    ///
    /// ```
    /// use tachyscan::Regex;
    ///
    /// #[derive(Regex)]
    /// #[regex(r"(?<last>[^,\s]+),\s+(?<first>\S+)")]
    /// struct Name<'h> {
    ///     last: &'h str,
    ///     first: &'h str,
    /// }
    ///
    /// let r = Name::replace("Springsteen, Bruce", |n| format!("{} {}", n.first, n.last));
    /// assert_eq!(r, "Bruce Springsteen");
    /// ```
    #[inline]
    fn replace<S: AsRef<str>>(haystack: &'h str, rep: impl FnMut(&Self) -> S) -> Cow<'h, str> {
        Self::replacen(haystack, 1, rep)
    }

    /// Replaces each match that does not overlap the match before it with
    /// what `rep` returns for its groups.
    ///
    /// ```
    /// use tachyscan::Regex;
    ///
    /// #[derive(Regex)]
    /// #[regex(r"(?<y>[0-9]{4})-(?<m>[0-9]{2})-(?<d>[0-9]{2})")]
    /// struct Date<'h> {
    ///     y: &'h str,
    ///     m: &'h str,
    ///     d: &'h str,
    /// }
    ///
    /// #[derive(Regex)]
    /// #[regex(r"[0-9]")]
    /// struct Digit;
    ///
    /// let r = Date::replace_all("2026-12-07, 2027-01-31", |d| format!("{}/{}/{}", d.m, d.d, d.y));
    /// assert_eq!(r, "12/07/2026, 01/31/2027");
    /// assert_eq!(Digit::replace_all("pin 1234", |_| "*"), "pin ****");
    /// ```
    #[inline]
    fn replace_all<S: AsRef<str>>(haystack: &'h str, rep: impl FnMut(&Self) -> S) -> Cow<'h, str> {
        Self::replacen(haystack, 0, rep)
    }

    /// Replaces at most `limit` matches, as [`replace_all`] does. A `limit`
    /// of 0 replaces every match.
    ///
    /// [`replace_all`]: Regex::replace_all
    fn replacen<S: AsRef<str>>(
        haystack: &'h str,
        limit: usize,
        mut rep: impl FnMut(&Self) -> S,
    ) -> Cow<'h, str> {
        let mut it = Self::captures_iter(haystack);
        let Some(mut m) = it.next_with_span() else {
            return Cow::Borrowed(haystack);
        };
        let mut new = String::with_capacity(haystack.len());
        let mut last = 0;
        let mut n = 0;
        loop {
            let (s, e, groups) = m;
            new.push_str(&haystack[last..s]);
            new.push_str(rep(&groups).as_ref());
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
        new.push_str(&haystack[last..]);
        Cow::Owned(new)
    }
}

/// The span of a match or a group, and the text that it holds.
#[derive(Copy, Clone, Eq, PartialEq)]
pub struct Match<'h> {
    haystack: &'h str,
    start: usize,
    end: usize,
}

impl<'h> Match<'h> {
    #[inline]
    const fn new(haystack: &'h str, start: usize, end: usize) -> Self {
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

    /// The text of the match.
    #[inline]
    #[must_use]
    pub fn as_str(&self) -> &'h str {
        &self.haystack[self.range()]
    }
}

impl core::fmt::Debug for Match<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Match")
            .field("start", &self.start)
            .field("end", &self.end)
            .field("string", &self.as_str())
            .finish()
    }
}

impl<'h> From<Match<'h>> for &'h str {
    fn from(m: Match<'h>) -> &'h str {
        m.as_str()
    }
}

impl<'h> From<Match<'h>> for core::ops::Range<usize> {
    fn from(m: Match<'h>) -> Self {
        m.range()
    }
}

/// A field type of `#[derive(Regex)]`: it holds one group.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot hold a group of a text pattern",
    label = "not a group field",
    note = "a field of `#[derive(tachyscan::Regex)]` is `&'h str` or `Match<'h>`, or an `Option` of one"
)]
pub trait Group<'h> {
    /// The group at `start..end` in `haystack`.
    fn group(haystack: &'h str, start: usize, end: usize) -> Self;
}

impl<'h> Group<'h> for &'h str {
    #[inline]
    fn group(haystack: &'h str, start: usize, end: usize) -> Self {
        &haystack[start..end]
    }
}

impl<'h> Group<'h> for Match<'h> {
    #[inline]
    fn group(haystack: &'h str, start: usize, end: usize) -> Self {
        Match::new(haystack, start, end)
    }
}

/// The iterator of [`Regex::find_iter`].
pub struct Matches<'h, R: Regex<'h>> {
    haystack: &'h str,
    it: Searcher<R::__State>,
    pattern: PhantomData<fn() -> R>,
}

impl<'h, R: Regex<'h>> Iterator for Matches<'h, R> {
    type Item = Match<'h>;

    #[inline]
    fn next(&mut self) -> Option<Match<'h>> {
        let hay = self.haystack;
        let (s, e, ()) = self.it.advance(hay.len(), |at, state| {
            R::__find_at(hay.as_bytes(), at, state).map(|(s, e)| (s, e, ()))
        })?;
        Some(Match::new(hay, s, e))
    }
}

impl<'h, R: Regex<'h>> core::iter::FusedIterator for Matches<'h, R> {}

impl<'h, R: Regex<'h>> core::fmt::Debug for Matches<'h, R> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Matches")
            .field("haystack", &self.haystack)
            .field("it", &self.it)
            .finish()
    }
}

/// The iterator of [`Regex::captures_iter`].
pub struct CaptureMatches<'h, R: Regex<'h>> {
    haystack: &'h str,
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
            .field("haystack", &self.haystack)
            .field("it", &self.it)
            .finish()
    }
}

/// The iterator of [`Regex::split`].
pub struct Split<'h, R: Regex<'h>> {
    haystack: &'h str,
    it: Splitter<R::__State>,
    pattern: PhantomData<fn() -> R>,
}

impl<'h, R: Regex<'h>> Iterator for Split<'h, R> {
    type Item = &'h str;

    #[inline]
    fn next(&mut self) -> Option<&'h str> {
        let hay = self.haystack;
        let (s, e) = self.it.next(hay.len(), |at, state| {
            R::__find_at(hay.as_bytes(), at, state)
        })?;
        Some(&hay[s..e])
    }
}

impl<'h, R: Regex<'h>> core::iter::FusedIterator for Split<'h, R> {}

impl<'h, R: Regex<'h>> core::fmt::Debug for Split<'h, R> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Split")
            .field("haystack", &self.haystack)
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
    type Item = &'h str;

    #[inline]
    fn next(&mut self) -> Option<&'h str> {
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
