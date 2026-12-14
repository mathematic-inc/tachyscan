//! The leftmost-first search of a bit-set automaton, with captures.
//!
//! A backward pass over a window `[lo, r]` of the haystack gives two sets
//! at each offset: the positions that reach Match inside the window, and
//! the positions that are still alive at `r`. A forward walk keeps one
//! path. At each offset it searches the epsilon states in priority order
//! and takes the first choice that is not dead. A choice that is alive at
//! `r` but has not matched is undecided: the window grows and the walk
//! tries again. At the end of the haystack nothing is undecided.
//!
//! An undecided choice waits until its path matches or dies. A search that
//! runs every path at once, such as `regex`'s Pike VM, reads as far, so
//! the walk reads no further than it, up to the growth of the window. Each
//! step is a few word operations.
//!
//! A window larger than a block keeps the sets of one block and the sets
//! at each block edge, and computes a block again when the walk enters
//! it. The memory stays bounded for any haystack.
//!
//! A pattern whose every match holds a required literal skips the search
//! for a start (`gate`): a backward pass from the next literal gives the
//! first offset where a match can start.
//!
//! The generated code of a pattern gives the steps through [`Automaton`].

use alloc::vec::Vec;

/// The sets at an offset: `[matched, undecided]`, one bit for each
/// position that reads the unit there.
pub type Sets<const K: usize> = [[u64; K]; 2];

/// The walk takes Match at this offset.
pub const MATCH: usize = usize::MAX;
/// No choice at this offset leads to Match.
pub const DEAD: usize = usize::MAX - 1;
/// The first choice that is not dead is undecided.
pub const MORE: usize = usize::MAX - 2;
/// The `end` of a search where the end of the match is not known.
pub const ANY_END: usize = usize::MAX;

/// The first window, in bytes.
const FIRST: usize = 64;
/// The bytes of a block. A larger window keeps its block edges.
const BLOCK: usize = 4096;
/// A unit has at most four bytes.
const UNIT: usize = 4;

/// The steps of one pattern, written by the derive.
///
/// A side is the state that a backward step carries from one unit to the
/// next, such as the class of the unit after the offset.
pub trait Automaton<const K: usize> {
    /// The step where a match starts.
    const ENTRY: u32;

    /// The first unit start at or after `at`.
    fn boundary(hay: &[u8], at: usize) -> usize;

    /// The length of the unit at `i`.
    fn len(hay: &[u8], i: usize) -> usize;

    /// The first offset at or after `start` where a match ends.
    fn shortest(hay: &[u8], start: usize) -> Option<usize>;

    /// The sets and the side at the right edge `r` of a window.
    fn edge(hay: &[u8], r: usize, end: usize) -> (Sets<K>, usize);

    /// One unit back from `j`, where the sets are `y`: the start of the
    /// unit and the sets there. With a known `end`, Match counts only
    /// there.
    fn step(hay: &[u8], j: usize, y: &Sets<K>, end: usize, side: &mut usize) -> (usize, Sets<K>);

    /// Whether no match starts at `s`.
    fn dead_start(hay: &[u8], s: usize, sets: &Sets<K>, end: usize) -> bool;

    /// The search of the epsilon states from step `sid` at offset `i`: a
    /// position to take, [`MATCH`], [`DEAD`] or [`MORE`]. It writes the
    /// slots of the path that it takes, and leaves them as they were
    /// otherwise.
    fn dfs(
        hay: &[u8],
        i: usize,
        sid: u32,
        end: usize,
        sets: &Sets<K>,
        slots: &mut [usize],
        walk: &mut Walk<'_>,
    ) -> usize;

    /// The step after position `p` reads its unit.
    fn next(p: usize) -> u32;

    /// Whether every match holds a literal that [`Automaton::literal`]
    /// finds.
    const GATED: bool = false;

    /// The first offset at or after `at` where a required literal can
    /// start: every match holds one at or after its own start.
    #[inline]
    #[must_use]
    fn literal(_hay: &[u8], at: usize) -> Option<usize> {
        Some(at)
    }
}

/// The memory of the search of the epsilon states, which `find` lends to
/// each call of [`Automaton::dfs`].
#[derive(Debug)]
pub struct Walk<'a> {
    /// The stamp of the call that last visited each step.
    pub seen: &'a mut [usize],
    /// The entries of the search: a step to explore, or a slot to restore.
    pub stack: &'a mut [(u32, usize)],
    /// New for each call.
    pub stamp: usize,
}

/// The sets of a window, one block at a time.
struct Window<const K: usize> {
    lo: usize,
    r: usize,
    /// The block holds the sets at the offsets `from..=to`.
    from: usize,
    to: usize,
    small: [Sets<K>; FIRST + UNIT],
    large: Vec<Sets<K>>,
    /// The offset, sets and side at `r`.
    top: Edge<K>,
    /// The same at each block edge below `r`, right to left.
    below: Vec<Edge<K>>,
    /// The block: 0 ends at `r`, and `k` at `below[k - 1]`.
    at: usize,
}

type Edge<const K: usize> = (usize, Sets<K>, usize);

impl<const K: usize> Window<K> {
    const fn new() -> Self {
        Self {
            lo: 0,
            r: 0,
            from: 0,
            to: 0,
            small: [[[0; K]; 2]; FIRST + UNIT],
            large: Vec::new(),
            top: (0, [[0; K]; 2], 0),
            below: Vec::new(),
            at: 0,
        }
    }

    fn block(&mut self) -> &mut [Sets<K>] {
        if self.to - self.from < self.small.len() {
            &mut self.small[..]
        } else {
            &mut self.large[..]
        }
    }

    /// The backward pass over `lo..=r`.
    fn build<A: Automaton<K>>(&mut self, hay: &[u8], lo: usize, r: usize, end: usize) {
        self.lo = lo;
        self.r = r;
        self.below.clear();
        let (sets, side) = A::edge(hay, r, end);
        self.top = (r, sets, side);
        if r - lo > BLOCK {
            let (mut offset, mut sets, mut side, mut last) = (r, sets, side, r);
            while offset > lo {
                let (prev, prev_sets) = A::step(hay, offset, &sets, end, &mut side);
                if last - prev >= BLOCK && prev > lo {
                    self.below.push((prev, prev_sets, side));
                    last = prev;
                }
                offset = prev;
                sets = prev_sets;
            }
        }
        self.at = self.below.len();
        self.load::<A>(hay, end);
    }

    /// Computes the block `at`.
    fn load<A: Automaton<K>>(&mut self, hay: &[u8], end: usize) {
        let (to, sets, side) = match self.at {
            0 => self.top,
            k => self.below[k - 1],
        };
        let from = match self.below.get(self.at) {
            Some(&(o, _, _)) => o,
            None => self.lo,
        };
        self.from = from;
        self.to = to;
        if to - from >= self.small.len() && self.large.len() <= to - from {
            self.large.resize(to - from + 1, [[0; K]; 2]);
        }
        let block = self.block();
        block[to - from] = sets;
        let (mut offset, mut sets, mut side) = (to, sets, side);
        while offset > from {
            let (prev, prev_sets) = A::step(hay, offset, &sets, end, &mut side);
            block[prev - from] = prev_sets;
            offset = prev;
            sets = prev_sets;
        }
    }

    /// The sets at the unit start `i`, in the block or after it.
    fn sets<A: Automaton<K>>(&mut self, hay: &[u8], i: usize, end: usize) -> Sets<K> {
        while i > self.to {
            self.at -= 1;
            self.load::<A>(hay, end);
        }
        let from = self.from;
        self.block()[i - from]
    }
}

/// The first offset at or after `at` where a match can start, and the
/// next literal `r` at or after `at`; `None` when no literal follows, so
/// no match does.
///
/// A match that starts at or after `at` holds a literal at or after `r`,
/// so it is alive at `r` and has not ended there. A backward pass from
/// `r` with every position alive there finds where no position reaches
/// `r` or a match: no match starts at or before that offset.
fn gate<A: Automaton<K>, const K: usize>(hay: &[u8], at: usize) -> Option<(usize, usize)> {
    let r = A::literal(hay, at)?;
    let (mut sets, mut side) = A::edge(hay, r, ANY_END);
    let mut j = r;
    while j > at {
        let (prev, prev_sets) = A::step(hay, j, &sets, ANY_END, &mut side);
        if prev_sets.iter().flatten().all(|&w| w == 0) {
            return Some((j, r));
        }
        (j, sets) = (prev, prev_sets);
    }
    Some((at, r))
}

/// The leftmost-first match at or after `start`, and its captures in
/// `slots`.
///
/// With a known `end`, the match ends there. `seen` has one entry for each
/// step, all zero, and `stack` has the size that the pattern gives.
pub fn find<A: Automaton<K>, const K: usize>(
    hay: &[u8],
    start: usize,
    end: usize,
    slots: &mut [usize],
    seen: &mut [usize],
    stack: &mut [(u32, usize)],
) -> Option<(usize, usize)> {
    let len = hay.len();
    let last = if end == ANY_END { len } else { end };
    let gated = A::GATED && end == ANY_END;
    let mut s = A::boundary(hay, start);
    if s > last {
        return None;
    }
    // The next literal: the search for a start gates again after it.
    let mut lit = if gated {
        let (w, r) = gate::<A, K>(hay, s)?;
        s = A::boundary(hay, w);
        r.max(s)
    } else {
        s
    };
    let r = if end == ANY_END {
        A::boundary(hay, len.min(lit + FIRST))
    } else {
        end
    };
    let mut window = Window::<K>::new();
    window.build::<A>(hay, s, r, end);
    let mut i = s;
    let mut sid = A::ENTRY;
    let mut started = false;
    let mut walk = Walk {
        seen,
        stack,
        stamp: 0,
    };
    // When the search for a start outgrows the first window, the forward
    // scan gives the first match end: none means no match, and every match
    // ends at or after it. A gated search does not scan ahead: the next
    // match can be far after the next literal.
    let mut known_end = None;
    let mut first_end = |i: usize| -> Option<usize> {
        if known_end.is_none() {
            known_end = Some(A::shortest(hay, i)?);
        }
        known_end
    };
    loop {
        if i > window.r {
            // The search for a start leaves the window: the next window
            // doubles, up to a block.
            let size = (2 * (window.r - window.lo)).clamp(FIRST, BLOCK);
            let r = if gated {
                i + size
            } else {
                (i + size).max(first_end(i)?)
            };
            window.build::<A>(hay, i, A::boundary(hay, len.min(r)), end);
        }
        let sets = window.sets::<A>(hay, i, end);
        if !started && A::dead_start(hay, i, &sets, end) {
            if i >= last {
                return None;
            }
            i += A::len(hay, i);
            if gated && i > lit {
                (i, lit) = regate::<A, K>(hay, i, &mut window)?;
            }
            s = i;
            continue;
        }
        walk.stamp += 1;
        match A::dfs(hay, i, sid, end, &sets, slots, &mut walk) {
            MATCH => return Some((s, i)),
            DEAD => {
                if started || i >= last {
                    return None;
                }
                i += A::len(hay, i);
                if gated && i > lit {
                    (i, lit) = regate::<A, K>(hay, i, &mut window)?;
                }
                s = i;
            }
            MORE => {
                // At least double the reach past `i`, and keep the size of
                // the window when the walk is near its edge.
                let mut r = i + (2 * (window.r - i)).max(window.r - window.lo).max(FIRST);
                if !started && !gated {
                    r = r.max(first_end(i)?);
                }
                window.build::<A>(hay, i, A::boundary(hay, len.min(r)), end);
            }
            p => {
                started = true;
                i += A::len(hay, i);
                sid = A::next(p);
            }
        }
    }
}

/// The search for a start at `i`, past the last literal: the next start
/// and literal (`gate`). After a skip, a new window reaches past the
/// literal.
fn regate<A: Automaton<K>, const K: usize>(
    hay: &[u8],
    i: usize,
    window: &mut Window<K>,
) -> Option<(usize, usize)> {
    let (w, r) = gate::<A, K>(hay, i)?;
    if w <= i {
        return Some((i, r.max(i)));
    }
    let i = A::boundary(hay, w);
    let lit = r.max(i);
    window.build::<A>(
        hay,
        i,
        A::boundary(hay, hay.len().min(lit + FIRST)),
        ANY_END,
    );
    Some((i, lit))
}
