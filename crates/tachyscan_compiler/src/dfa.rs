//! DFA construction with budgets, through `regex-automata`'s dense
//! determinizer, and extraction into a renumbered, reachable-only form that
//! the emitter turns into code or tables.
//!
//! Budgets are enforced during construction: `determinize_size_limit` caps
//! the determinizer's working memory and `dfa_size_limit` caps the DFA, so
//! an exponential DFA stops early instead of exhausting resources.

use regex_automata::dfa::{dense, Automaton, StartKind};
use regex_automata::nfa::thompson;
use regex_automata::util::start;
use regex_automata::{Anchored, MatchKind};

use std::collections::{HashMap, HashSet};

use regex_automata::util::primitives::StateID;

use crate::num::narrow;

/// A DFA with dead state 0 and match states `1..=max_match`.
#[derive(Clone, Debug)]
pub(crate) struct Dfa {
    /// Byte to class.
    pub classes: [u8; 256],
    /// Number of classes.
    pub stride: usize,
    /// `states * stride` transitions.
    pub trans: Vec<u32>,
    /// End-of-input transitions.
    pub eoi: Vec<u32>,
    /// Start states by look-behind byte; index 256 for none.
    pub start_unanchored: Vec<u32>,
    pub start_anchored: Vec<u32>,
    pub max_match: u32,
    /// The quit state, `max_match + 1`, when the DFA cannot decide a
    /// Unicode word boundary next to a non-ASCII byte; a search that
    /// enters it must run on another backend.
    pub quit: Option<u32>,
    /// For each state, a bit for each pattern that it matches.
    pub match_masks: Vec<u64>,
    /// For a DFA over code points: the symbols. Transitions, starts and
    /// runs are then indexed by symbol, and `classes` is unused.
    pub alphabet: Option<crate::cp::Alphabet>,
    /// A forward DFA over bytes that searches valid UTF-8: a jump can skip
    /// whole code points (`gen::accel`).
    pub utf8: bool,
}

impl Dfa {
    /// Number of states, the dead state included.
    #[must_use]
    pub(crate) fn len(&self) -> usize {
        self.eoi.len()
    }

    /// The state ids, the dead state 0 included.
    #[must_use]
    pub(crate) fn states(&self) -> std::ops::Range<u32> {
        0..narrow(self.len())
    }

    /// The state ids without the dead state 0.
    #[must_use]
    pub(crate) fn live_states(&self) -> std::ops::Range<u32> {
        1..narrow(self.len())
    }

    /// Next state for byte `b`, or for symbol `b` over code points.
    #[must_use]
    pub(crate) fn next(&self, s: u32, b: u8) -> u32 {
        let c = match self.alphabet {
            Some(_) => b as usize,
            None => self.classes[b as usize] as usize,
        };
        self.trans[s as usize * self.stride + c]
    }

    /// The bytes or symbols of the alphabet.
    #[must_use]
    pub(crate) fn units(&self) -> std::ops::RangeInclusive<u8> {
        self.alphabet
            .as_ref()
            .map_or(0..=u8::MAX, |a| 0..=narrow(a.len() - 1))
    }

    /// Match arms that executable control flow needs: for each state, the
    /// number of runs of bytes with the same target.
    #[must_use]
    pub(crate) fn arm_count(&self) -> usize {
        self.states().map(|s| runs(self, s).len()).sum()
    }

    /// Table size in bytes for an element type of `width` bytes.
    #[must_use]
    pub(crate) fn table_bytes(&self, width: usize) -> usize {
        self.alphabet.as_ref().map_or_else(
            || (self.trans.len() + self.eoi.len() + 2 * 257) * width + 256,
            |a| {
                (self.trans.len() + self.eoi.len() + 2 * (a.len() + 1)) * width
                    + 128
                    + 5 * a.ranges.len()
            },
        )
    }

    /// The unanchored start states, without the dead state.
    #[must_use]
    pub(crate) fn starts(&self) -> std::collections::BTreeSet<u32> {
        self.start_unanchored
            .iter()
            .copied()
            .filter(|&s| s != 0)
            .collect()
    }

    /// The live states that the start states reach, in an order where every
    /// step goes to a later state or stays, when the steps form no other
    /// cycle. A search then needs no state variable: each state is a block
    /// of code, and each step is a jump forward or a loop in the block.
    #[must_use]
    pub(crate) fn forward_dag(&self) -> Option<Vec<u32>> {
        use std::collections::BTreeSet;
        let mut live: BTreeSet<u32> = BTreeSet::new();
        let mut todo: Vec<u32> = self
            .start_unanchored
            .iter()
            .chain(&self.start_anchored)
            .copied()
            .filter(|&s| s != 0)
            .collect();
        while let Some(s) = todo.pop() {
            if live.insert(s) {
                todo.extend(self.units().map(|b| self.next(s, b)).filter(|&t| t != 0));
            }
        }
        let succ = |s: u32| -> BTreeSet<u32> {
            self.units()
                .map(|b| self.next(s, b))
                .filter(|&t| t != 0 && t != s)
                .collect()
        };
        let mut preds: std::collections::BTreeMap<u32, usize> =
            live.iter().map(|&s| (s, 0)).collect();
        for &s in &live {
            for t in succ(s) {
                *preds.get_mut(&t).expect("a live state") += 1;
            }
        }
        // Kahn's algorithm: a state comes after every state that steps to it.
        let mut ready: Vec<u32> = preds
            .iter()
            .filter(|(_, &n)| n == 0)
            .map(|(&s, _)| s)
            .collect();
        let mut order = Vec::with_capacity(live.len());
        while let Some(s) = ready.pop() {
            order.push(s);
            for t in succ(s) {
                let n = preds.get_mut(&t).expect("a live state");
                *n -= 1;
                if *n == 0 {
                    ready.push(t);
                }
            }
        }
        (order.len() == live.len()).then_some(order)
    }

    /// Whether each match starts where a forward scan last left its start
    /// states. A product of this DFA with its anchored start states shows
    /// it. From each step out of a start state on `x`, an anchored state
    /// runs the thread that starts at `x`, and a set of anchored states
    /// runs each thread that starts later. Until the scan is back in a
    /// start state:
    ///
    /// - Each match, the end of input included, is a match of the thread
    ///   from `x`. That thread has the highest priority of the live
    ///   threads, so the leftmost-first match starts at `x`.
    /// - On the step back to a start state, every thread is dead.
    ///
    /// A start state can stand for a partial match after minimization, as
    /// in `a*b`, so the state alone does not show that a thread is dead.
    /// So each step from a start state to a start state also kills the
    /// thread that starts with it. In JSON strings, `"(?:[^"\\]|\\.)*"`,
    /// a string can start at an escaped quote inside another one, but it
    /// dies with the outer one. The pattern matches no empty string: no
    /// start state matches. Past `PRODUCT_LIMIT` states, the answer is no.
    #[must_use]
    pub(crate) fn starts_where_scan_leaves(&self) -> bool {
        use std::collections::BTreeSet;
        /// The states of the product that the check visits at most.
        const PRODUCT_LIMIT: usize = 1 << 12;
        let is_match = |s: u32| s != 0 && s <= self.max_match;
        let starts = self.starts();
        if self.quit.is_some() || starts.iter().any(|&s| is_match(s)) {
            return false;
        }
        // A start state and the anchored start state after the same unit,
        // from each place where a search begins.
        let mut start_todo: Vec<(u32, u32)> = self
            .start_unanchored
            .iter()
            .zip(&self.start_anchored)
            .filter(|&(&s, _)| s != 0)
            .map(|(&s, &a)| (s, a))
            .collect();
        let mut start_seen: BTreeSet<(u32, u32)> = BTreeSet::new();
        // The scan, the thread from where it left, the later threads, and
        // the anchored start state of a thread that starts at the next unit.
        let mut todo: Vec<(u32, u32, Vec<u32>, u32)> = Vec::new();
        let mut seen: BTreeSet<(u32, u32, Vec<u32>, u32)> = BTreeSet::new();
        loop {
            if start_seen.len() + seen.len() > PRODUCT_LIMIT {
                return false;
            }
            if let Some((s, a)) = start_todo.pop() {
                if !start_seen.insert((s, a)) {
                    continue;
                }
                for x in self.units() {
                    let (t, born) = (self.next(s, x), self.next(a, x));
                    let a2 = self.start_anchored[usize::from(x)];
                    if t == 0 {
                        continue;
                    }
                    if starts.contains(&t) {
                        if born != 0 {
                            return false;
                        }
                        start_todo.push((t, a2));
                    } else {
                        todo.push((t, born, Vec::new(), a2));
                    }
                }
            } else if let Some(state) = todo.pop() {
                if !seen.insert(state.clone()) {
                    continue;
                }
                let (u, first, later, a) = &state;
                if is_match(*u) != is_match(*first)
                    || is_match(self.eoi[*u as usize]) != is_match(self.eoi[*first as usize])
                {
                    return false;
                }
                for y in self.units() {
                    let u2 = self.next(*u, y);
                    if u2 == 0 {
                        continue;
                    }
                    let (first2, a2) = (self.next(*first, y), self.start_anchored[usize::from(y)]);
                    let mut later2: Vec<u32> = later
                        .iter()
                        .chain([a])
                        .map(|&r| self.next(r, y))
                        .filter(|&r| r != 0)
                        .collect();
                    later2.sort_unstable();
                    later2.dedup();
                    if starts.contains(&u2) {
                        if first2 != 0 || !later2.is_empty() {
                            return false;
                        }
                        start_todo.push((u2, a2));
                    } else {
                        todo.push((u2, first2, later2, a2));
                    }
                }
            } else {
                return true;
            }
        }
    }

    /// Whether each path that leaves the start states reaches a match
    /// before it dies or comes back to a start state, the end of input
    /// included: each leave gives a match.
    #[must_use]
    pub(crate) fn each_leave_matches(&self) -> bool {
        use std::collections::BTreeSet;
        let is_match = |s: u32| s != 0 && s <= self.max_match;
        let starts = self.starts();
        let mut todo: Vec<u32> = starts
            .iter()
            .flat_map(|&s| self.units().map(move |x| self.next(s, x)))
            .filter(|&t| t != 0 && !starts.contains(&t) && !is_match(t))
            .collect();
        let mut seen: BTreeSet<u32> = BTreeSet::new();
        while let Some(u) = todo.pop() {
            if !seen.insert(u) {
                continue;
            }
            if !is_match(self.eoi[u as usize]) {
                return false;
            }
            for y in self.units() {
                let v = self.next(u, y);
                if v == 0 || starts.contains(&v) {
                    return false;
                }
                if !is_match(v) {
                    todo.push(v);
                }
            }
        }
        true
    }

    /// Element width for tables.
    #[must_use]
    pub(crate) fn width(&self) -> usize {
        if self.len() <= 256 {
            1
        } else {
            2
        }
    }
}

/// Runs of consecutive bytes (or symbols) with the same target:
/// `(lo, hi, target)`.
#[must_use]
pub(crate) fn runs(d: &Dfa, s: u32) -> Vec<(u8, u8, u32)> {
    let mut out: Vec<(u8, u8, u32)> = Vec::new();
    for b in d.units() {
        let t = d.next(s, b);
        match out.last_mut() {
            Some(last) if last.2 == t => last.1 = b,
            _ => out.push((b, b, t)),
        }
    }
    out
}

/// Why no DFA was built.
#[derive(Clone, Debug)]
pub(crate) enum DfaSkip {
    /// The pattern uses an assertion that DFAs do not support.
    Unsupported(String),
    /// A construction budget ran out.
    Budget(String),
}

/// Direction and match semantics of a DFA.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    /// Leftmost-first forward search, anchored and unanchored starts.
    Forward,
    /// Reverse, anchored, `MatchKind::All`: finds the leftmost start.
    Reverse,
    /// Forward, unanchored, `MatchKind::All`, many patterns: reports every
    /// pattern that matches.
    Set,
}

/// Most patterns in one set DFA: one bit of a `u64` each.
pub(crate) const SET_MAX_PATTERNS: usize = 64;

/// Builds and extracts a DFA from `nfa` within `limit` bytes.
pub(crate) fn build(
    nfa: &thompson::NFA,
    dir: Direction,
    limit: usize,
    minimize: bool,
) -> Result<Dfa, DfaSkip> {
    if dir == Direction::Set && nfa.pattern_len() > SET_MAX_PATTERNS {
        return Err(DfaSkip::Unsupported(format!(
            "more than {SET_MAX_PATTERNS} patterns"
        )));
    }
    let cfg = dense::Config::new()
        .match_kind(if dir == Direction::Forward {
            MatchKind::LeftmostFirst
        } else {
            MatchKind::All
        })
        .start_kind(match dir {
            Direction::Forward => StartKind::Both,
            Direction::Reverse => StartKind::Anchored,
            Direction::Set => StartKind::Unanchored,
        })
        // A Unicode `\b` is decided as an ASCII one, and non-ASCII bytes
        // quit, as regex's own DFAs do. Patterns without it get no quit
        // bytes.
        .unicode_word_boundary(true)
        .byte_classes(true)
        .accelerate(false)
        .specialize_start_states(false)
        .minimize(minimize)
        .dfa_size_limit(Some(limit))
        .determinize_size_limit(Some(limit.saturating_mul(2)));
    let dfa = dense::Builder::new()
        .configure(cfg)
        .build_from_nfa(nfa)
        .map_err(|e| {
            let msg = e.to_string();
            if msg.contains("Unicode word boundar") {
                DfaSkip::Unsupported(msg)
            } else {
                DfaSkip::Budget(msg)
            }
        })?;
    Ok(extract(&dfa, dir))
}

/// The byte classes of `dfa`, their number, and the lowest byte of each.
fn byte_classes(dfa: &dense::DFA<Vec<u32>>) -> ([u8; 256], usize, Vec<u8>) {
    let bc = dfa.byte_classes();
    let mut classes = [0u8; 256];
    let mut stride = 0usize;
    for b in 0..=255u8 {
        classes[b as usize] = bc.get(b);
        stride = stride.max(bc.get(b) as usize + 1);
    }
    let mut reps = vec![0u8; stride];
    for b in (0..=255u8).rev() {
        reps[classes[b as usize] as usize] = b;
    }
    (classes, stride, reps)
}

/// The fewest classes that step `trans` as `classes` does: the classes
/// whose columns are equal in every state become one. `regex-automata`
/// takes its classes from the NFA, so states that determinization or
/// minimization merges can leave two classes with equal columns.
fn coarsest_classes(
    classes: &[u8; 256],
    stride: usize,
    trans: &[u32],
) -> ([u8; 256], usize, Vec<u32>) {
    let states = trans.len() / stride.max(1);
    let column = |c: usize| -> Vec<u32> { (0..states).map(|s| trans[s * stride + c]).collect() };
    let mut columns: Vec<Vec<u32>> = Vec::new();
    let new_of: Vec<u8> = (0..stride)
        .map(|c| {
            let col = column(c);
            narrow(columns.iter().position(|k| *k == col).unwrap_or_else(|| {
                columns.push(col);
                columns.len() - 1
            }))
        })
        .collect();
    let new_stride = columns.len();
    let mut merged = [0u8; 256];
    for (b, &c) in classes.iter().enumerate() {
        merged[b] = new_of[c as usize];
    }
    let mut new_trans = vec![0u32; states * new_stride];
    for (c, col) in columns.iter().enumerate() {
        for (s, &t) in col.iter().enumerate() {
            new_trans[s * new_stride + c] = t;
        }
    }
    (merged, new_stride, new_trans)
}

/// Start states for each look-behind byte, then for none. `None` is the
/// quit state: the look-behind byte is not ASCII.
type Starts = Vec<Option<StateID>>;

/// The unanchored and the anchored start states, as far as `dir` searches
/// them.
fn start_states(dfa: &dense::DFA<Vec<u32>>, dir: Direction) -> (Starts, Starts) {
    let start_of = |anchored: Anchored, lb: Option<u8>| -> Option<StateID> {
        match dfa.start_state(&start::Config::new().anchored(anchored).look_behind(lb)) {
            Ok(s) if dfa.is_quit_state(s) => None,
            Ok(s) => Some(s),
            Err(regex_automata::dfa::StartError::Quit { .. }) => None,
            Err(e) => panic!("start state: {e}"),
        }
    };
    let mut starts_u = Vec::with_capacity(257);
    let mut starts_a = Vec::with_capacity(257);
    for lb in (0..=u8::MAX).map(Some).chain([None]) {
        if dir != Direction::Reverse {
            starts_u.push(start_of(Anchored::No, lb));
        }
        if dir != Direction::Set {
            starts_a.push(start_of(Anchored::Yes, lb));
        }
    }
    (starts_u, starts_a)
}

/// The states that `starts` reach, in breadth-first order, and whether a
/// start or a step is the quit state. `reps` holds one byte of each class.
fn reachable(
    dfa: &dense::DFA<Vec<u32>>,
    starts: &[Option<StateID>],
    reps: &[u8],
) -> (Vec<StateID>, bool) {
    let mut seen: HashSet<StateID> = HashSet::new();
    let mut order: Vec<StateID> = Vec::new();
    let mut queue = std::collections::VecDeque::new();
    let mut has_quit = starts.iter().any(Option::is_none);
    for &s in starts.iter().flatten() {
        if seen.insert(s) {
            order.push(s);
            queue.push_back(s);
        }
    }
    while let Some(s) = queue.pop_front() {
        let mut succ: Vec<StateID> = reps.iter().map(|&b| dfa.next_state(s, b)).collect();
        succ.push(dfa.next_eoi_state(s));
        for t in succ {
            if dfa.is_quit_state(t) {
                has_quit = true;
                continue;
            }
            if seen.insert(t) {
                order.push(t);
                queue.push_back(t);
            }
        }
    }
    (order, has_quit)
}

fn extract(dfa: &dense::DFA<Vec<u32>>, dir: Direction) -> Dfa {
    let (classes, stride, reps) = byte_classes(dfa);
    let (starts_u, starts_a) = start_states(dfa, dir);
    let all_starts: Starts = starts_u.iter().chain(&starts_a).copied().collect();
    let (order, has_quit) = reachable(dfa, &all_starts, &reps);

    // Number: dead first, then match states, then the rest, each group in
    // discovery order.
    let dead: Vec<StateID> = order
        .iter()
        .copied()
        .filter(|&s| dfa.is_dead_state(s))
        .collect();
    let matches: Vec<StateID> = order
        .iter()
        .copied()
        .filter(|&s| dfa.is_match_state(s))
        .collect();
    let rest: Vec<StateID> = order
        .iter()
        .copied()
        .filter(|&s| !dfa.is_dead_state(s) && !dfa.is_match_state(s))
        .collect();
    let mut id: HashMap<StateID, u32> = HashMap::new();
    let mut next_id = 1u32;
    for s in &dead {
        id.insert(*s, 0);
    }
    for s in matches.iter().chain(rest.iter()) {
        id.insert(*s, next_id);
        next_id += 1;
    }
    let max_match: u32 = narrow(matches.len());
    let quit = has_quit.then_some(max_match + 1);
    if has_quit {
        for s in &rest {
            *id.get_mut(s).unwrap() += 1;
        }
        next_id += 1;
    }
    let n = next_id as usize;
    let mut ids_in_order = vec![StateID::ZERO; n];
    for s in matches.iter().chain(rest.iter()) {
        ids_in_order[id[s] as usize] = *s;
    }
    let map = |s: StateID| -> u32 {
        if dfa.is_quit_state(s) {
            quit.expect("a quit transition was seen")
        } else {
            id[&s]
        }
    };
    let map_start = |s: &Option<StateID>| -> u32 {
        s.as_ref()
            .map_or_else(|| quit.expect("a quit start was seen"), |s| map(*s))
    };

    // The quit state's row stays dead: no search steps from it.
    let mut trans = vec![0u32; n * stride];
    let mut eoi = vec![0u32; n];
    for (new, &old) in ids_in_order.iter().enumerate().skip(1) {
        if Some(narrow(new)) == quit {
            continue;
        }
        for (c, &b) in reps.iter().enumerate() {
            trans[new * stride + c] = map(dfa.next_state(old, b));
        }
        eoi[new] = map(dfa.next_eoi_state(old));
    }
    let mut match_masks = vec![0u64; n];
    for (new, &old) in ids_in_order
        .iter()
        .enumerate()
        .skip(1)
        .take(max_match as usize)
    {
        for i in 0..dfa.match_len(old) {
            match_masks[new] |= 1 << dfa.match_pattern(old, i).as_usize();
        }
    }
    let (classes, stride, trans) = coarsest_classes(&classes, stride, &trans);
    Dfa {
        classes,
        stride,
        trans,
        eoi,
        start_unanchored: if dir == Direction::Reverse {
            starts_a.iter().map(map_start).collect()
        } else {
            starts_u.iter().map(map_start).collect()
        },
        start_anchored: if dir == Direction::Set {
            starts_u.iter().map(map_start).collect()
        } else {
            starts_a.iter().map(map_start).collect()
        },
        max_match,
        quit,
        match_masks,
        alphabet: None,
        utf8: false,
    }
}
