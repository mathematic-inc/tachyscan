//! A forward DFA search that reads four bytes for each step (Brodie,
//! Taylor and Cytron, "A scalable architecture for high-throughput
//! regular-expression pattern matching", ISCA 2006). Byte pairs with the
//! same two steps from every state share a class. An entry for a state and
//! the classes of two pairs holds the state after the four bytes, and in
//! bit `j` whether a match ends before byte `j` of the step.

use std::collections::BTreeMap;

use crate::dfa::Dfa;
use crate::num::narrow;

/// Bytes that each step reads.
pub(crate) const STRIDE: usize = 4;

/// The tables of a search that reads `STRIDE` bytes for each step. Fewer
/// than `STRIDE` bytes at the end of the haystack step through `tail`, one
/// byte at a time.
#[derive(Clone, Debug)]
pub(crate) struct StrideTable {
    /// Byte to class, over the states that the start states reach.
    pub(crate) classes: [u8; 256],
    /// Number of byte classes.
    pub(crate) width: usize,
    /// Entry `c1 * width + c2` is the class of a byte pair.
    pub(crate) pairs: Vec<u32>,
    /// Number of pair classes.
    pub(crate) units: usize,
    /// For each state, `units * units` entries. Entry `u1 * units + u2`
    /// holds the next state times `units * units`, shifted left by
    /// `STRIDE`, and the match bits. State 0 is dead.
    pub(crate) next: Vec<u32>,
    /// One byte: entry `state * width + class` holds the next state,
    /// shifted left by one, and whether a match ends before the byte.
    pub(crate) tail: Vec<u32>,
    /// For each state, whether the end of the haystack makes a match.
    pub(crate) end: Vec<bool>,
    /// DFA state to its index in the tables; 0 for a state that no start
    /// state reaches.
    ids: Vec<u32>,
}

/// One step: the next state and the match bits.
type Step = (usize, u32);

/// Two steps of `step`, which gives `shift` match bits for each step.
fn compose(
    step: impl Fn(usize, usize) -> Step,
    shift: usize,
    from: usize,
    first: usize,
    second: usize,
) -> Step {
    let (mid, bits) = step(from, first);
    if mid == 0 {
        return (0, bits);
    }
    let (to, more) = step(mid, second);
    (to, bits | more << shift)
}

/// The live states of `d` that its start states reach: the index of each
/// DFA state, and the states by index, after the dead state 0.
fn reached(d: &Dfa) -> (Vec<u32>, Vec<u32>) {
    let mut ids = vec![0u32; d.len()];
    let mut states = vec![0u32];
    let mut todo: Vec<u32> = d
        .start_anchored
        .iter()
        .chain(&d.start_unanchored)
        .copied()
        .filter(|&state| state != 0)
        .collect();
    while let Some(state) = todo.pop() {
        if ids[state as usize] == 0 {
            ids[state as usize] = narrow(states.len());
            states.push(state);
            todo.extend(d.units().map(|u| d.next(state, u)).filter(|&to| to != 0));
        }
    }
    (ids, states)
}

/// Byte to class, where bytes with the same steps from each of `states`
/// share a class, and a byte of each class.
fn classes(d: &Dfa, states: &[u32]) -> ([u8; 256], Vec<u8>) {
    let mut by_steps: BTreeMap<Vec<u32>, u8> = BTreeMap::new();
    let mut classes = [0u8; 256];
    let mut reps = Vec::new();
    for byte in d.units() {
        let steps: Vec<u32> = states.iter().map(|&state| d.next(state, byte)).collect();
        let class = by_steps.len();
        classes[byte as usize] = *by_steps.entry(steps).or_insert_with(|| {
            reps.push(byte);
            narrow(class)
        });
    }
    (classes, reps)
}

/// The classes of byte pairs, where pairs of byte classes with the same two
/// steps from each state share a class: the class of each pair, and the
/// steps of each class from each state, at `state * classes + class`.
fn pair_classes(one: &[Step], width: usize) -> (Vec<u32>, Vec<Step>, usize) {
    let count = one.len() / width;
    let one_byte = |from: usize, class: usize| one[from * width + class];
    let mut by_steps: BTreeMap<Vec<Step>, u32> = BTreeMap::new();
    let mut pairs = vec![0u32; width * width];
    let mut reps = Vec::new();
    for c1 in 0..width {
        for c2 in 0..width {
            let steps: Vec<Step> = (0..count)
                .map(|from| compose(one_byte, 1, from, c1, c2))
                .collect();
            let unit = narrow(by_steps.len());
            pairs[c1 * width + c2] = *by_steps.entry(steps).or_insert_with(|| {
                reps.push((c1, c2));
                unit
            });
        }
    }
    let half = (0..count)
        .flat_map(|from| reps.iter().map(move |&(c1, c2)| (from, c1, c2)))
        .map(|(from, c1, c2)| compose(one_byte, 1, from, c1, c2))
        .collect();
    (pairs, half, reps.len())
}

impl StrideTable {
    /// The tables; `None` for a DFA over code points or with a quit state,
    /// or with more than `max_entries` entries in a table.
    #[must_use]
    pub(crate) fn new(d: &Dfa, max_entries: usize) -> Option<Self> {
        if d.alphabet.is_some() || d.quit.is_some() {
            return None;
        }
        let is_match = |state: u32| state != 0 && state <= d.max_match;
        let (ids, states) = reached(d);
        let (classes, reps) = classes(d, &states);
        let (count, width) = (states.len(), reps.len());
        // One byte from state `i` and class `c`, at `i * width + c`.
        let one: Vec<Step> = (0..count)
            .flat_map(|from| reps.iter().map(move |&byte| (from, byte)))
            .map(|(from, byte)| {
                let to = d.next(states[from], byte);
                (ids[to as usize] as usize, u32::from(is_match(to)))
            })
            .collect();
        if count * width * width > max_entries {
            return None;
        }
        let (pairs, half, units) = pair_classes(&one, width);
        let row = units * units;
        if count * row > max_entries || (count * row) << STRIDE > u32::MAX as usize {
            return None;
        }
        let one_unit = |from: usize, unit: usize| half[from * units + unit];
        let next = (0..count)
            .flat_map(|from| (0..row).map(move |j| (from, j)))
            .map(|(from, j)| {
                let (to, bits) = compose(one_unit, 2, from, j / units, j % units);
                narrow::<u32, usize>(to * row) << STRIDE | bits
            })
            .collect();
        let tail = one
            .iter()
            .map(|&(to, bit)| narrow::<u32, usize>(to) << 1 | bit)
            .collect();
        let end = states
            .iter()
            .map(|&state| state != 0 && is_match(d.eoi[state as usize]))
            .collect();
        Some(Self {
            classes,
            width,
            pairs,
            units,
            next,
            tail,
            end,
            ids,
        })
    }

    /// The index of DFA state `s`; 0 for the dead state.
    #[must_use]
    pub(crate) fn id(&self, s: u32) -> u32 {
        self.ids[s as usize]
    }

    /// Entries for each state of `next`.
    #[must_use]
    pub(crate) const fn row(&self) -> usize {
        self.units * self.units
    }

    /// Bytes of an entry of `next` and of `tail`: 2 when every entry fits
    /// in a `u16`, else 4.
    #[must_use]
    pub(crate) fn entry_bytes(&self) -> (usize, usize) {
        let fits = |v: &[u32]| {
            if v.iter().all(|&e| u16::try_from(e).is_ok()) {
                2
            } else {
                4
            }
        };
        (fits(&self.next), fits(&self.tail))
    }

    /// Bytes of the tables.
    #[must_use]
    pub(crate) fn bytes(&self) -> usize {
        let (next, tail) = self.entry_bytes();
        let pair = if self.units <= 256 { 1 } else { 2 };
        256 + self.pairs.len() * pair
            + self.next.len() * next
            + self.tail.len() * tail
            + self.end.len()
    }
}
