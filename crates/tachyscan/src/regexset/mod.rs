pub(crate) mod bytes;
pub(crate) mod string;

use alloc::vec;
use alloc::vec::Vec;

/// The members of a set that match: a bit of `low` for each member below
/// 64, and an entry of `high` for each member from 64. So a set of at
/// most 64 members needs no allocation.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct Members {
    low: u64,
    high: Vec<bool>,
}

impl Members {
    /// No member of a set of `len` members.
    #[inline]
    #[must_use]
    pub fn new(len: usize) -> Self {
        Self {
            low: 0,
            high: vec![false; len.saturating_sub(64)],
        }
    }

    /// Adds member `i`.
    #[inline]
    pub fn insert(&mut self, i: usize) {
        if i < 64 {
            self.low |= 1 << i;
        } else {
            self.high[i - 64] = true;
        }
    }

    #[inline]
    fn contains(&self, i: usize) -> bool {
        if i < 64 {
            self.low >> i & 1 == 1
        } else {
            self.high[i - 64]
        }
    }
}

/// The members of a set that match, from [`RegexSet::matches`]. It
/// iterates over the members in the order of their variants.
///
/// [`RegexSet::matches`]: crate::RegexSet::matches
pub struct SetMatches<S> {
    members: Members,
    len: usize,
    index: fn(&S) -> usize,
    member: fn(usize) -> S,
}

impl<S> SetMatches<S> {
    #[inline]
    pub(crate) const fn new(
        members: Members,
        len: usize,
        index: fn(&S) -> usize,
        member: fn(usize) -> S,
    ) -> Self {
        Self {
            members,
            len,
            index,
            member,
        }
    }

    /// Reports whether at least one member matches.
    #[inline]
    #[must_use]
    pub fn matched_any(&self) -> bool {
        self.members.low != 0 || self.members.high.contains(&true)
    }

    /// Reports whether every member matches.
    #[inline]
    #[must_use]
    pub fn matched_all(&self) -> bool {
        let low = if self.len >= 64 {
            u64::MAX
        } else {
            (1 << self.len) - 1
        };
        self.members.low & low == low && !self.members.high.contains(&false)
    }

    /// Reports whether `member` matches.
    #[inline]
    #[must_use]
    pub fn contains(&self, member: &S) -> bool {
        self.members.contains((self.index)(member))
    }

    /// The members that match.
    #[inline]
    #[must_use]
    pub fn iter(&self) -> SetMatchesIter<'_, S> {
        SetMatchesIter {
            members: &self.members,
            it: 0..self.len,
            member: self.member,
        }
    }
}

impl<S> Clone for SetMatches<S> {
    fn clone(&self) -> Self {
        Self {
            members: self.members.clone(),
            len: self.len,
            index: self.index,
            member: self.member,
        }
    }
}

impl<S: core::fmt::Debug> core::fmt::Debug for SetMatches<S> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("SetMatches")
            .field(&DebugMembers(self))
            .finish()
    }
}

struct DebugMembers<'a, S>(&'a SetMatches<S>);

impl<S: core::fmt::Debug> core::fmt::Debug for DebugMembers<'_, S> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_list().entries(self.0.iter()).finish()
    }
}

impl<S> IntoIterator for SetMatches<S> {
    type IntoIter = SetMatchesIntoIter<S>;
    type Item = S;

    fn into_iter(self) -> Self::IntoIter {
        SetMatchesIntoIter {
            members: self.members,
            it: 0..self.len,
            member: self.member,
        }
    }
}

impl<'a, S> IntoIterator for &'a SetMatches<S> {
    type IntoIter = SetMatchesIter<'a, S>;
    type Item = S;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// The owning iterator over the members that match.
pub struct SetMatchesIntoIter<S> {
    members: Members,
    it: core::ops::Range<usize>,
    member: fn(usize) -> S,
}

impl<S> Iterator for SetMatchesIntoIter<S> {
    type Item = S;

    fn next(&mut self) -> Option<S> {
        let members = &self.members;
        self.it
            .by_ref()
            .find(|&i| members.contains(i))
            .map(self.member)
    }
}

impl<S> DoubleEndedIterator for SetMatchesIntoIter<S> {
    fn next_back(&mut self) -> Option<S> {
        let members = &self.members;
        self.it
            .by_ref()
            .rev()
            .find(|&i| members.contains(i))
            .map(self.member)
    }
}

impl<S> core::iter::FusedIterator for SetMatchesIntoIter<S> {}

impl<S> core::fmt::Debug for SetMatchesIntoIter<S> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SetMatchesIntoIter")
            .field("members", &self.members)
            .field("it", &self.it)
            .finish_non_exhaustive()
    }
}

/// The borrowing iterator over the members that match.
pub struct SetMatchesIter<'a, S> {
    members: &'a Members,
    it: core::ops::Range<usize>,
    member: fn(usize) -> S,
}

impl<S> Iterator for SetMatchesIter<'_, S> {
    type Item = S;

    fn next(&mut self) -> Option<S> {
        let members = self.members;
        self.it
            .by_ref()
            .find(|&i| members.contains(i))
            .map(self.member)
    }
}

impl<S> DoubleEndedIterator for SetMatchesIter<'_, S> {
    fn next_back(&mut self) -> Option<S> {
        let members = self.members;
        self.it
            .by_ref()
            .rev()
            .find(|&i| members.contains(i))
            .map(self.member)
    }
}

impl<S> core::iter::FusedIterator for SetMatchesIter<'_, S> {}

impl<S> Clone for SetMatchesIter<'_, S> {
    fn clone(&self) -> Self {
        SetMatchesIter {
            members: self.members,
            it: self.it.clone(),
            member: self.member,
        }
    }
}

impl<S> core::fmt::Debug for SetMatchesIter<'_, S> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SetMatchesIter")
            .field("members", self.members)
            .field("it", &self.it)
            .finish_non_exhaustive()
    }
}
