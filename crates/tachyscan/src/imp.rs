//! The searches that do not depend on a pattern: the empty-match rule for
//! text, non-overlapping iteration and splitting. The code that the derive
//! macros write calls them.

/// The value of a capture slot whose group did not participate.
pub const NONE: usize = usize::MAX;

/// The empty-match rule for text: no match ends inside the encoding of a
/// scalar value.
///
/// Each function runs `search` again one byte later until the
/// match that it finds ends on a `char` boundary, as
/// `regex_automata::util::empty::skip_splits_fwd` does.
pub mod utf8_empty {
    use crate::unicode::is_char_boundary;

    /// The shortest match end, on a `char` boundary.
    #[inline]
    pub fn shortest(
        hay: &[u8],
        mut start: usize,
        search: impl Fn(&[u8], usize) -> Option<usize>,
    ) -> Option<usize> {
        loop {
            let end = search(hay, start)?;
            if is_char_boundary(hay, end) {
                return Some(end);
            }
            start += 1;
        }
    }

    /// The leftmost-first match that ends on a `char` boundary.
    #[inline]
    pub fn find(
        hay: &[u8],
        mut start: usize,
        mut search: impl FnMut(&[u8], usize) -> Option<(usize, usize)>,
    ) -> Option<(usize, usize)> {
        loop {
            let m = search(hay, start)?;
            if is_char_boundary(hay, m.1) {
                return Some(m);
            }
            start += 1;
        }
    }

    /// The captures of the leftmost-first match that ends on a `char`
    /// boundary.
    #[inline]
    pub fn captures(
        hay: &[u8],
        mut start: usize,
        slots: &mut [usize],
        mut search: impl FnMut(&[u8], usize, &mut [usize]) -> bool,
    ) -> bool {
        loop {
            if !search(hay, start, slots) {
                return false;
            }
            if is_char_boundary(hay, slots[1]) {
                return true;
            }
            start += 1;
        }
    }
}

/// Checks a start offset the way `regex` does.
///
/// # Panics
///
/// When `start` is past the haystack.
#[track_caller]
#[inline]
pub fn check_start(start: usize, len: usize) {
    assert!(
        start <= len,
        "invalid span {start}..{len} for haystack of length {len}"
    );
}

/// What the searches of one iterator keep from one search to the next.
///
/// Whether the literal search of an inner literal search pays, as
/// `SearchState` of `memchr::memmem`. A candidate costs a reverse and a
/// forward scan. After each 64 candidates, the search compares the bytes
/// that the literal search skipped with that cost. When they are fewer, the
/// search uses the plain DFAs for the next 64 KiB. The cost: for
/// `\b[a-z]+ing\b` on words of 6 to 8 bytes, on Neoverse-V2 and Zen 5, the
/// literal search is faster from 11 to 13 bytes for each candidate, and
/// from 22 to 23 bytes where the forward scan does not confirm the
/// candidates.
///
/// The last self-loop of a forward DFA that a search jumped through with
/// no match after it. A DFA state at an offset has one path to the end of
/// the search. So a later search in that state at an offset of the loop
/// finds no match after that offset either, and stops there. Without this,
/// `.*[^A-Z]|[A-Z]` on `AAAA` scans to the end once for each match.
#[derive(Clone, Copy, Debug)]
pub struct SearchState {
    candidates: u32,
    /// The bytes skipped less the cost of the candidates.
    gain: isize,
    /// No literal search starts before this offset.
    retry_at: usize,
    /// The state of the loop, `u32::MAX` for none.
    loop_state: u32,
    /// The first offset of the loop.
    loop_from: usize,
    /// The offset of the byte that left the loop.
    loop_to: usize,
    /// No screen for a required literal starts before this offset.
    screen_at: usize,
}

impl Default for SearchState {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchState {
    const CANDIDATE: isize = 12;
    const MISS: isize = 12;
    const WINDOW: u32 = 64;
    const RETRY: usize = 64 << 10;
    const SCREEN_NEAR: usize = 256;

    /// A state with no candidates.
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self {
            candidates: 0,
            gain: 0,
            retry_at: 0,
            loop_state: u32::MAX,
            loop_from: 0,
            loop_to: 0,
            screen_at: 0,
        }
    }

    /// Whether a forward search in `state` at `at` is on the path of the
    /// last loop, and so finds no match after `at`.
    #[inline]
    #[must_use]
    pub const fn repeats(&self, state: u32, at: usize) -> bool {
        state == self.loop_state && self.loop_from <= at && at <= self.loop_to
    }

    /// Records the loop of `state` from `from` to `to` of a search that
    /// found no match after `from`.
    #[inline]
    pub const fn record_loop(&mut self, state: u32, from: usize, to: usize) {
        self.loop_state = state;
        self.loop_from = from;
        self.loop_to = to;
    }

    /// Whether a search from `at` uses the literal search.
    #[inline]
    #[must_use]
    pub const fn is_effective(&self, at: usize) -> bool {
        at >= self.retry_at
    }

    /// Records a candidate at `i` that a literal search from `at` found.
    /// False when the search must use the plain DFAs.
    #[inline]
    pub const fn candidate(&mut self, at: usize, i: usize) -> bool {
        self.gain = self.gain.saturating_add_unsigned(i - at) - Self::CANDIDATE;
        self.candidates += 1;
        if self.candidates < Self::WINDOW {
            return true;
        }
        let pays = self.gain >= 0;
        if !pays {
            self.retry_at = i.saturating_add(Self::RETRY);
        }
        self.candidates = 0;
        self.gain = 0;
        pays
    }

    /// Records a candidate that the forward scan did not confirm.
    #[inline]
    pub const fn miss(&mut self) {
        self.gain -= Self::MISS;
    }

    /// Whether a search from `at` first looks for a required literal.
    #[inline]
    #[must_use]
    pub const fn screens(&self, at: usize) -> bool {
        at >= self.screen_at
    }

    /// Records a required literal at `i` that the screen from `at` found.
    /// A literal near `at` shows dense matches: the screen then reads the
    /// text between them a second time for no gain, and it stops for the
    /// next `RETRY` bytes.
    #[inline]
    pub const fn screened(&mut self, at: usize, i: usize) {
        if i - at < Self::SCREEN_NEAR {
            self.screen_at = at.saturating_add(Self::RETRY);
        }
    }
}

/// The searches of one iteration of a pattern in `N` parts, each a branch
/// or a run of branches of its top-level alternation: for each part, its
/// literal search and the last match that it found.
#[derive(Clone, Debug)]
pub struct SplitState<const N: usize> {
    parts: [PartState; N],
}

impl<const N: usize> SplitState<N> {
    /// A state with no searches.
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self {
            parts: [PartState::NEW; N],
        }
    }

    /// The match of part `i` at or after `start`. `search` runs the search
    /// of the part, unless an earlier search of the part from at most
    /// `start` gives the answer: a match that starts at or after `start`,
    /// or no match.
    #[inline]
    pub fn find(
        &mut self,
        i: usize,
        start: usize,
        search: impl FnOnce(&mut SearchState) -> Option<(usize, usize)>,
    ) -> Option<(usize, usize)> {
        let p = &mut self.parts[i];
        if p.from <= start && (p.found.0 == NONE || p.found.0 >= start) {
            return (p.found.0 != NONE).then_some(p.found);
        }
        let m = search(&mut p.pre);
        p.from = start;
        p.found = m.unwrap_or((NONE, NONE));
        m
    }
}

impl<const N: usize> Default for SplitState<N> {
    fn default() -> Self {
        Self::new()
    }
}

/// The last search of one part of a split pattern.
#[derive(Clone, Copy, Debug)]
struct PartState {
    /// The start of the last search; `NONE` before the first search.
    from: usize,
    /// The match that the last search found; `(NONE, NONE)` for none.
    found: (usize, usize),
    pre: SearchState,
}

impl PartState {
    const NEW: Self = Self {
        from: NONE,
        found: (NONE, NONE),
        pre: SearchState::new(),
    };
}

/// Non-overlapping iteration, ported from
/// `regex_automata::util::iter::Searcher`.
///
/// An empty match that ends where the previous match ended is skipped by
/// searching again one byte later. `S` is the state of the searches of the
/// iteration.
#[derive(Clone, Debug)]
pub struct Searcher<S> {
    start: usize,
    last_match_end: Option<usize>,
    state: S,
}

impl<S: Default> Searcher<S> {
    /// A searcher that starts at offset 0.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self {
            start: 0,
            last_match_end: None,
            state: S::default(),
        }
    }

    /// The next match and what `find` gives with it. `find` runs one
    /// search from the given start, with the state of the iteration. It
    /// has one call site, so that the search inlines once.
    #[inline]
    pub fn advance<T>(
        &mut self,
        len: usize,
        mut find: impl FnMut(usize, &mut S) -> Option<(usize, usize, T)>,
    ) -> Option<(usize, usize, T)> {
        loop {
            if self.start > len {
                return None;
            }
            let m = find(self.start, &mut self.state)?;
            // A match after the skip starts past the last end, so this
            // skips at most once.
            if m.0 == m.1 && Some(m.1) == self.last_match_end {
                self.start += 1;
                continue;
            }
            self.start = m.1;
            self.last_match_end = Some(m.1);
            return Some(m);
        }
    }
}

impl<S: Default> Default for Searcher<S> {
    fn default() -> Self {
        Self::new()
    }
}

/// `regex`'s `Split` over spans: the pieces between matches, then the rest.
#[derive(Clone, Debug)]
pub struct Splitter<S> {
    searcher: Searcher<S>,
    last: usize,
}

impl<S: Default> Splitter<S> {
    /// A splitter at offset 0.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self {
            searcher: Searcher::new(),
            last: 0,
        }
    }

    /// The next piece.
    pub fn next(
        &mut self,
        len: usize,
        mut find: impl FnMut(usize, &mut S) -> Option<(usize, usize)>,
    ) -> Option<(usize, usize)> {
        match self
            .searcher
            .advance(len, |at, state| find(at, state).map(|(s, e)| (s, e, ())))
        {
            None => {
                if self.last > len {
                    None
                } else {
                    let span = (self.last, len);
                    self.last = len + 1;
                    Some(span)
                }
            }
            Some((s, e, ())) => {
                let span = (self.last, s);
                self.last = e;
                Some(span)
            }
        }
    }

    /// The rest of the haystack, once; for the last piece of `splitn`.
    #[inline]
    pub const fn rest(&mut self, len: usize) -> Option<(usize, usize)> {
        if self.last > len {
            None
        } else {
            let span = (self.last, len);
            self.last = len + 1;
            Some(span)
        }
    }
}

impl<S: Default> Default for Splitter<S> {
    fn default() -> Self {
        Self::new()
    }
}

/// Shows a byte haystack as a string with invalid UTF-8 escaped; ported
/// from `regex_automata::util::escape::DebugHaystack`.
pub struct DebugHaystack<'a>(pub &'a [u8]);

impl core::fmt::Debug for DebugHaystack<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "\"")?;
        let mut bytes = self.0;
        while let Some(result) = decode_utf8(bytes) {
            let ch = match result {
                Ok(ch) => ch,
                Err(byte) => {
                    write!(f, r"\x{byte:02x}")?;
                    bytes = &bytes[1..];
                    continue;
                }
            };
            bytes = &bytes[ch.len_utf8()..];
            match ch {
                '\0' => write!(f, "\\0")?,
                '\x01'..='\x08' | '\x0b' | '\x0c' | '\x0e'..='\x19' | '\x7f' => {
                    write!(f, "\\x{:02x}", u32::from(ch))?;
                }
                _ => write!(f, "{}", ch.escape_debug())?,
            }
        }
        write!(f, "\"")
    }
}

/// The first scalar of `bytes`, or its first byte when that does not start
/// a valid encoding; `None` when `bytes` is empty.
fn decode_utf8(bytes: &[u8]) -> Option<Result<char, u8>> {
    let &b0 = bytes.first()?;
    let len = match b0 {
        0x00..=0x7F => return Some(Ok(char::from(b0))),
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF7 => 4,
        _ => return Some(Err(b0)),
    };
    match bytes.get(..len).map(core::str::from_utf8) {
        Some(Ok(s)) => s.chars().next().map(Ok),
        _ => Some(Err(b0)),
    }
}

#[cfg(test)]
mod tests {
    use super::SearchState;

    #[test]
    fn the_literal_search_stops_where_candidates_are_dense_and_retries_later() {
        let mut state = SearchState::new();
        // 64 candidates 12 bytes apart pay for themselves.
        for k in 0..64 {
            assert!(state.candidate(k * 12, k * 12 + 12));
        }
        // With a miss for each, they do not.
        let at = 64 * 12;
        for k in 0..63 {
            assert!(state.candidate(at + k * 12, at + k * 12 + 12));
            state.miss();
        }
        let i = at + 64 * 12;
        assert!(!state.candidate(i - 12, i));
        assert!(!state.is_effective(i + (64 << 10) - 1));
        assert!(state.is_effective(i + (64 << 10)));
    }
}
