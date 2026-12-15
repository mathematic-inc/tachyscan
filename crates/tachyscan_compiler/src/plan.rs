//! Backend selection. Every decision is recorded with its reason so that
//! `tachyscan explain` can show why a backend was chosen.

use core::fmt;

use regex_automata::nfa::thompson::{self, WhichCaptures};
use regex_automata::util::look::LookMatcher;
use regex_syntax::hir::{Capture, Hir, HirKind, Look};

use crate::dfa::{self, Dfa, DfaSkip, Direction};
use crate::ir::Nfa;
use crate::options::{CodePoints, ForceBackend, Kind, Options, Split};
use crate::parse::{CompileError, parse};
use crate::prefilter::Prefilter;
use crate::stride::{STRIDE, StrideTable};
use crate::structured::Structured;
use crate::tdfa::Tdfa;

/// How a DFA is encoded in the output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Encoding {
    /// Executable control flow: a `match` on the state with byte arms.
    Code,
    /// Static typed tables walked by a shared executor.
    Table,
}

/// A program and the backends chosen for it.
#[derive(Clone, Debug)]
pub(crate) struct Program {
    /// The complete fallback: always present.
    pub nfa: Nfa,
    /// Forward leftmost-first DFA for boolean and end-of-match searches.
    pub fwd: Option<(Dfa, Encoding)>,
    /// Reverse DFA that finds the start of a match from its end.
    pub rev: Option<(Dfa, Encoding)>,
    /// Tagged DFA capture code (captures inside a known span).
    pub tdfa: Option<(Tdfa, Encoding)>,
    /// Bit-set automaton: the first match end when there is no forward
    /// DFA, and captures inside a known span when there is no tagged DFA.
    pub bitset: Option<crate::bitset::BitSet>,
    /// Structural code for recognizable patterns.
    pub structured: Option<Structured>,
    /// A search for runs of one class, when the pattern is one repetition
    /// of it: it answers every operation.
    pub class_repeat: Option<crate::class_repeat::ClassRepeat>,
    /// A `memchr` search for the offsets where a match can start.
    pub prefilter: Option<Prefilter>,
    /// A search for a required literal inside the pattern, for unanchored
    /// spans when no prefix prefilter exists.
    pub inner: Option<InnerSearch>,
    /// A search for literals that every match holds, for the bit-set span
    /// search (`inner::required`): it skips to where a match can start.
    pub gate: Option<Prefilter>,
    /// A search for literals that every match holds, of two bytes or more,
    /// where the prefix prefilter finds single bytes or there is none: no
    /// match follows `start` where none of them follows (`screen`).
    pub screen: Option<Prefilter>,
    /// The literals that are the matches of the pattern, in preference
    /// order: spans come from the prefilter and a comparison.
    pub literals: Option<Vec<crate::prefilter::Folded>>,
    /// Where a span search takes the start of a match from.
    pub start: MatchStart,
    /// Every match is the whole haystack (`\A` to `\z`): the tagged DFA
    /// alone walks it and gives the captures, with no span search.
    pub tdfa_alone: bool,
    /// How the forward DFA steps.
    pub fwd_form: FwdForm,
}

/// How the forward DFA steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FwdForm {
    /// A loop around a `match` on the state, or a loop over tables.
    Loop,
    /// A block of code for each state, with forward jumps
    /// (`Dfa::forward_dag`).
    Blocks,
    /// Tables that read four bytes for each step (`stride::StrideTable`).
    Stride,
    /// At most 16 states, one byte shuffle for each byte (`shuffle_dfa::scan`).
    ShuffleDfa,
}

/// The parts of a span search that starts at an inner literal.
#[derive(Clone, Debug)]
pub(crate) struct InnerSearch {
    /// The literals, in preference order.
    pub literals: Vec<Vec<u8>>,
    pub pre: Prefilter,
    /// The reverse DFA of the pattern before the literals.
    pub rev: (Dfa, Encoding),
}

/// The result of compiling one pattern.
#[derive(Clone, Debug)]
pub struct Compiled {
    /// The pattern as written.
    pub pattern: String,
    pub(crate) options: Options,
    pub(crate) hir: Hir,
    /// Group names by index; group 0 is `None`.
    pub(crate) names: Vec<Option<String>>,
    /// Whether every match sets each group.
    pub(crate) always: Vec<bool>,
    /// Text matcher whose pattern can match the empty string.
    pub(crate) utf8_empty: bool,
    /// The program of the whole pattern.
    pub(crate) main: Program,
    /// The parts of the pattern, each with searches of its own, when the
    /// pattern is split; else empty.
    pub(crate) split: Vec<Part>,
    /// Each decision and its reason, in order.
    pub(crate) decisions: Vec<String>,
}

/// A run of consecutive branches of the pattern as an alternation,
/// compiled as a pattern of its own.
#[derive(Clone, Debug)]
pub(crate) struct Part {
    pub compiled: Compiled,
    /// The group of the whole pattern that each group of the part is:
    /// entry `k` for group `k + 1`.
    pub groups: Vec<usize>,
}

fn thompson_config(opts: &Options, reverse: bool) -> thompson::Config {
    let mut lookm = LookMatcher::new();
    lookm.set_line_terminator(opts.line_terminator);
    thompson::Config::new()
        .utf8(opts.kind == Kind::Text)
        .reverse(reverse)
        .shrink(false)
        .which_captures(if reverse {
            WhichCaptures::None
        } else {
            WhichCaptures::All
        })
        .nfa_size_limit(Some(opts.size_limit))
        .look_matcher(lookm)
}

fn admission(e: &thompson::BuildError, opts: &Options) -> CompileError {
    CompileError::plain(format!(
        "the pattern exceeds the compilation admission limit: {e}. \
         The limit is size_limit = {} bytes of NFA; raise it with `size_limit = N`.",
        opts.size_limit
    ))
}

/// One capture group of a pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// The name, for a named group.
    pub name: Option<String>,
    /// Every match sets the group. `false` when the analysis cannot show it.
    pub always: bool,
}

/// The groups of `pattern`, group 0 first. It only parses the pattern.
///
/// # Errors
///
/// When `regex` rejects the pattern with `opts`.
pub fn groups(pattern: &str, opts: &Options) -> Result<Vec<Group>, CompileError> {
    let hir = parse(pattern, opts)?;
    let names = crate::analysis::group_names(&hir);
    let always = crate::analysis::always_participates(&hir, names.len());
    Ok(names
        .into_iter()
        .zip(always)
        .map(|(name, always)| Group { name, always })
        .collect())
}

/// Compiles `pattern` and selects backends.
///
/// # Errors
///
/// When `regex` rejects the pattern with `opts`, when its NFA is over
/// `size_limit`, when no automaton fits the pattern within the budgets,
/// or when `force` names a backend that does not apply.
pub fn compile(pattern: &str, opts: &Options) -> Result<Compiled, CompileError> {
    let hir = parse(pattern, opts)?;
    let hir = match &opts.kept_groups {
        Some(keep) => crate::analysis::keep_groups(&hir, keep),
        None => hir,
    };
    compile_hir(pattern.to_string(), hir, opts)
}

/// Compiles `hir`, the parsed `pattern`.
fn compile_hir(pattern: String, hir: Hir, opts: &Options) -> Result<Compiled, CompileError> {
    let mut decisions = Vec::new();

    let nfa = thompson::Compiler::new()
        .configure(thompson_config(opts, false))
        .build_from_hir(&hir)
        .map_err(|e| admission(&e, opts))?;
    decisions.push(format!(
        "nfa: {} states ({} reachable from the anchored start), {} bytes, {} capture slots",
        nfa.states().len(),
        Nfa::from_thompson(&nfa, opts.line_terminator).states.len(),
        nfa.memory_usage(),
        nfa.group_info().slot_len()
    ));

    let names: Vec<Option<String>> = nfa
        .group_info()
        .pattern_names(regex_automata::PatternID::ZERO)
        .map(|n| n.map(str::to_string))
        .collect();
    let always = crate::analysis::always_participates(&hir, names.len());
    let utf8_empty = opts.kind == Kind::Text && nfa.has_empty();
    let main = main_program(&hir, &nfa, utf8_empty, opts, &mut decisions)?;
    let split = split(&hir, &main, opts, &mut decisions)?;
    Ok(Compiled {
        pattern,
        options: opts.clone(),
        hir,
        names,
        always,
        utf8_empty,
        main,
        split,
        decisions,
    })
}

/// The most branches for which `split = "auto"` compiles each branch alone.
const SPLIT_MAX_BRANCHES: usize = 16;

/// The pattern as an alternation, when it is one: the branches of its
/// top-level alternation; `(A|B)` as `(A)|(B)`, with both groups the same
/// group; or `P(?:A|B)S` as `PAS|PBS`. Each has the same leftmost-first
/// spans and groups. A group does not change the preference order of what
/// it holds. In `P(?:A|B)S`, every match of `P` has one length: each choice
/// inside `P` then ends at one offset, so the choice of `P` does not change
/// which continuations exist, and the branches keep their order.
fn branches(hir: &Hir) -> Option<Vec<Hir>> {
    match hir.kind() {
        HirKind::Alternation(branches) => Some(branches.clone()),
        HirKind::Capture(c) => Some(
            branches(&c.sub)?
                .into_iter()
                .map(|b| {
                    Hir::capture(Capture {
                        index: c.index,
                        name: c.name.clone(),
                        sub: Box::new(b),
                    })
                })
                .collect(),
        ),
        HirKind::Concat(subs) => subs.iter().enumerate().find_map(|(j, sub)| {
            let alts = branches(sub)?;
            let prefix = Hir::concat(subs[..j].to_vec());
            let p = prefix.properties();
            if p.minimum_len() != p.maximum_len() {
                return None;
            }
            let suffix = &subs[j + 1..];
            Some(
                alts.into_iter()
                    .map(|a| {
                        let mut parts = vec![prefix.clone(), a];
                        parts.extend(suffix.iter().cloned());
                        Hir::concat(parts)
                    })
                    .collect(),
            )
        }),
        _ => None,
    }
}

/// The parts of `hir` when the pattern is split as an alternation
/// (`branches`), else none. With `split = "always"`, each branch is a part.
fn split(
    hir: &Hir,
    main: &Program,
    opts: &Options,
    decisions: &mut Vec<String>,
) -> Result<Vec<Part>, CompileError> {
    if opts.force.is_some() || opts.split == Split::Never {
        return Ok(Vec::new());
    }
    let Some(branches) = branches(hir) else {
        return Ok(Vec::new());
    };
    let runs = if opts.split == Split::Always {
        (0..branches.len()).map(|i| i..i + 1).collect()
    } else {
        match split_runs(hir, &branches, main, opts, decisions) {
            Some(runs) => runs,
            None => return Ok(Vec::new()),
        }
    };
    let parts = parts(&branches, &runs, opts)?;
    decisions.push(format!(
        "main: split into {} parts, each with searches of its own: {}",
        parts.len(),
        parts
            .iter()
            .map(|p| format!(
                "{} ({})",
                p.compiled.pattern,
                p.compiled.main.span_backend()
            ))
            .collect::<Vec<_>>()
            .join(", ")
    ));
    Ok(parts)
}

/// The options of a part: no split of its own, and every group.
fn part_options(opts: &Options) -> Options {
    let mut o = opts.clone();
    o.split = Split::Never;
    o.kept_groups = None;
    o
}

/// Compiles each run of `branches` as a pattern, with its groups numbered
/// from 1.
fn parts(
    branches: &[Hir],
    runs: &[core::ops::Range<usize>],
    opts: &Options,
) -> Result<Vec<Part>, CompileError> {
    let part_opts = part_options(opts);
    let mut parts = Vec::with_capacity(runs.len());
    for run in runs {
        let (hir, old) =
            crate::analysis::number_groups(&Hir::alternation(branches[run.clone()].to_vec()));
        let compiled = compile_hir(hir.to_string(), hir, &part_opts)?;
        parts.push(Part {
            compiled,
            groups: old.into_iter().map(|g| g as usize).collect(),
        });
    }
    Ok(parts)
}

/// Whether the forward search of `p` skips to the candidates that a
/// literal gives: a literal search, a prefilter for rare bytes, an inner
/// literal search, or structured code that jumps or is anchored.
fn skips_by_literal(p: &Program) -> bool {
    p.literals.is_some()
        || p.prefilter.as_ref().is_some_and(Prefilter::skips)
        || p.inner.is_some()
        || p.structured
            .as_ref()
            .is_some_and(|s| s.anchor_start || s.anchor_end || s.rare_offset().is_some())
}

/// Whether the forward search of `p` skips to its candidates: by a
/// literal, or with a forward DFA that jumps out of each of its start
/// states.
fn skips(p: &Program, opts: &Options) -> bool {
    skips_by_literal(p) || (p.structured.is_none() && opts.accelerate && starts_jump(p))
}

/// Whether the forward DFA of `p` jumps out of each start state that can
/// match (`codegen::accel`). A table jumps out of a start state only when it
/// does not match (`codegen::table_jumps`).
fn starts_jump(p: &Program) -> bool {
    let Some((d, enc)) = &p.fwd else {
        return false;
    };
    let mut starts = d.start_unanchored.clone();
    starts.sort_unstable();
    starts.dedup();
    let table =
        (*enc == Encoding::Table).then(|| crate::codegen::table_jumps(d, p.prefilter.is_some()));
    starts.iter().filter(|&&s| s != 0).all(|&s| {
        table.as_ref().map_or_else(
            || crate::codegen::accel(d, s, Encoding::Code).is_some(),
            |jumps| jumps.iter().any(|j| j.0 == s && s > d.max_match),
        )
    })
}

/// Whether each match of `branch` starts at the start of the haystack or
/// ends at its end: its part reads at one place only.
fn pinned(branch: &Hir) -> bool {
    let p = branch.properties();
    p.look_set_prefix().contains(Look::Start) || p.look_set_suffix().contains(Look::End)
}

/// The runs of `branches` that `split = "auto"` splits the pattern into,
/// one for each branch, when each branch alone skips (`skips`). A whole
/// that jumps only out of its start states stops at each byte that can
/// start a branch, and each part stops at fewer. A whole that skips by a
/// literal splits only where a branch is `pinned` and the whole is not: the
/// whole also stops at each first byte of that branch.
fn split_runs(
    hir: &Hir,
    branches: &[Hir],
    main: &Program,
    opts: &Options,
    decisions: &mut Vec<String>,
) -> Option<Vec<core::ops::Range<usize>>> {
    let pinned_branch = !pinned(hir) && branches.iter().any(pinned);
    if (skips_by_literal(main) && !pinned_branch) || branches.len() > SPLIT_MAX_BRANCHES {
        return None;
    }
    let part_opts = part_options(opts);
    for (i, b) in branches.iter().enumerate() {
        let (hir, _) = crate::analysis::number_groups(b);
        let skip =
            compile_hir(String::new(), hir, &part_opts).is_ok_and(|c| skips(&c.main, &part_opts));
        if !skip {
            decisions.push(format!(
                "main: not split: the search of branch {} alone reads every byte",
                i + 1
            ));
            return None;
        }
    }
    Some((0..branches.len()).map(|i| i..i + 1).collect())
}

/// Selects the backends of the main pattern.
fn main_program(
    hir: &Hir,
    nfa: &thompson::NFA,
    utf8_empty: bool,
    opts: &Options,
    decisions: &mut Vec<String>,
) -> Result<Program, CompileError> {
    let force = opts.force;
    let main_ir = Nfa::from_thompson(nfa, opts.line_terminator);
    let MainDfas { fwd, rev, cp_nfa } = main_dfas(hir, nfa, opts, decisions)?;
    let structured = structured_code(hir, main_ir.slots, opts, decisions)?;
    let tdfa = tagged_dfa(
        &main_ir,
        cp_nfa.as_ref(),
        structured.is_none() && (rev.is_some() || (main_ir.always_anchored && fwd.is_some())),
        opts,
        decisions,
    )?;

    // The bit-set automaton answers each search that no DFA answers.
    let quits = |d: &Option<(Dfa, Encoding)>| d.as_ref().is_none_or(|d| d.0.quit.is_some());
    let bitset = if structured.is_none()
        && (quits(&fwd)
            || (!main_ir.always_anchored && quits(&rev))
            || (tdfa.is_none() && main_ir.slots > 2))
    {
        Some(bit_set(hir, &main_ir, cp_nfa.as_ref(), opts, decisions)?)
    } else {
        None
    };

    let (prefilter, literals) =
        prefilter_and_literals(hir, &main_ir, structured.is_none(), opts, decisions);
    let class_repeat = class_repeat(
        hir,
        structured.is_none() && prefilter.is_none() && main_ir.slots == 2,
        opts,
        decisions,
    );
    let rev_anchored = reverse_anchored(
        hir,
        &main_ir,
        utf8_empty,
        structured.is_none(),
        rev.as_ref(),
        opts,
        decisions,
    );
    let inner = if !rev_anchored
        && prefilter.is_none()
        && opts.accelerate
        && !main_ir.always_anchored
        && !utf8_empty
        && structured.is_none()
        && force.is_none()
        && rev.as_ref().is_some_and(|r| r.0.quit.is_none())
        && fwd.as_ref().is_some_and(|f| f.0.quit.is_none())
    {
        let cp = cp_nfa.as_ref().map(|n| &n.alphabet);
        let jumps = fwd.as_ref().is_some_and(start_jumps);
        inner_search(hir, cp, jumps, opts, decisions)
    } else {
        None
    };
    let (fwd, rev) = (forced(fwd, force), forced(rev, force));
    let plain = !rev_anchored && inner.is_none() && literals.is_none() && structured.is_none();
    let start = if rev_anchored {
        MatchStart::HaystackEnd
    } else {
        match_start(
            hir,
            &main_ir,
            fwd.as_ref(),
            prefilter.as_ref(),
            plain && class_repeat.is_none(),
            opts,
            decisions,
        )
    };
    let gate = (!main_ir.always_anchored && opts.accelerate && bitset.is_some())
        .then(|| bitset_gate(hir, decisions))
        .flatten();
    let screen = (plain && opts.accelerate && !main_ir.always_anchored && class_repeat.is_none())
        .then(|| screen(hir, prefilter.as_ref(), decisions))
        .flatten();
    let fwd_form = fwd_form(
        fwd.as_ref(),
        start != MatchStart::ForwardScan && structured.is_none() && prefilter.is_none(),
        inner.is_some(),
        opts,
        decisions,
    );
    Ok(Program {
        tdfa_alone: tdfa_alone(hir, start, tdfa.as_ref(), decisions),
        nfa: main_ir,
        fwd,
        rev: rev.filter(|_| !matches!(start, MatchStart::ForwardScan | MatchStart::Candidate)),
        tdfa,
        bitset,
        structured,
        class_repeat,
        prefilter,
        gate,
        screen,
        inner,
        literals,
        start,
        fwd_form,
    })
}

/// Where a span search takes the start of a match from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MatchStart {
    /// Every match ends at the end of the haystack (`\z`): the reverse DFA
    /// from there finds the span without a forward scan.
    HaystackEnd,
    /// Each match starts where the forward DFA leaves its start states
    /// (`Dfa::starts_where_scan_leaves`): no reverse DFA.
    ForwardScan,
    /// Every match starts at the start of the haystack (`\A`), where the
    /// search starts: no reverse DFA.
    SearchStart,
    /// Every match starts at a candidate of the literal prefilter and is at
    /// most `VERIFY_MAX_LEN` bytes: the first candidate where an anchored
    /// forward search matches. No reverse DFA.
    Candidate,
    /// A reverse search from the end of the match: the reverse DFA, or the
    /// bit-set automaton.
    MatchEnd,
}

impl MatchStart {
    /// The forward search alone gives the span.
    pub(crate) const fn forward_only(self) -> bool {
        matches!(
            self,
            Self::ForwardScan | Self::SearchStart | Self::Candidate
        )
    }
}

/// The longest match for which a span comes from an anchored forward
/// search at each candidate (`MatchStart::Candidate`). A candidate that is not a
/// match costs at most this many steps.
const VERIFY_MAX_LEN: usize = 64;

/// `MatchStart::Candidate`: each match starts at a candidate of a literal
/// prefilter, which is in order, so the first candidate where an anchored
/// forward search matches is the start of the leftmost-first match. A
/// prefilter for single bytes is excluded: its candidates are dense.
fn verifies(
    hir: &Hir,
    fwd: Option<&(Dfa, Encoding)>,
    prefilter: Option<&Prefilter>,
    decisions: &mut Vec<String>,
) -> bool {
    let props = hir.properties();
    let verify = matches!(
        prefilter,
        Some(Prefilter::Packed { .. } | Prefilter::Pair { .. } | Prefilter::Literal { .. })
    ) && props.minimum_len().is_some_and(|n| n > 0)
        && props.maximum_len().is_some_and(|n| n <= VERIFY_MAX_LEN)
        && fwd.is_some_and(|(d, _)| d.quit.is_none());
    if verify {
        decisions.push(format!(
            "main: every match starts at a prefilter candidate and is at most {VERIFY_MAX_LEN} bytes: an anchored forward search from each candidate gives the span, with no reverse DFA"
        ));
    }
    verify
}

/// The skip of the bit-set span search (`Program::gate`): a fast search
/// for literals that every match holds. The span search reads them only to
/// skip offsets where no match starts (`bitset::find`), so one byte is
/// enough.
fn bitset_gate(hir: &Hir, decisions: &mut Vec<String>) -> Option<Prefilter> {
    let pre = Prefilter::from_literals(&crate::inner::required(hir)?).filter(|p| {
        matches!(
            p,
            Prefilter::Bytes(_) | Prefilter::Literal { .. } | Prefilter::Packed { .. }
        )
    })?;
    decisions.push(format!(
        "main: the bit-set span search skips to where a match can start before the next required literal: {}",
        pre.describe()
    ));
    Some(pre)
}

/// `Program::tdfa_alone`. Every match then ends at the end of the
/// haystack, so no thread reaches a match before it, and the first match
/// in closure order there is the match of the Pike VM.
fn tdfa_alone(
    hir: &Hir,
    start: MatchStart,
    tdfa: Option<&(Tdfa, Encoding)>,
    decisions: &mut Vec<String>,
) -> bool {
    let alone = start == MatchStart::SearchStart
        && tdfa.is_some()
        && hir
            .properties()
            .look_set_suffix()
            .contains(regex_syntax::hir::Look::End);
    if alone {
        decisions.push(
            "main: every match is the whole haystack (\\A to \\z): the tagged DFA alone gives the captures".into(),
        );
    }
    alone
}

/// `d` with the encoding that `force` names, if it names one.
fn forced(d: Option<(Dfa, Encoding)>, force: Option<ForceBackend>) -> Option<(Dfa, Encoding)> {
    match force {
        Some(ForceBackend::DfaCode) => d.map(|(d, _)| (d, Encoding::Code)),
        Some(ForceBackend::DfaTable) => d.map(|(d, _)| (d, Encoding::Table)),
        _ => d,
    }
}

/// `Program::screen`: a search for the literals that every match holds,
/// when it looks for two bytes or more and the prefix `prefilter` looks
/// for single bytes or does not exist. A search that finds none of them
/// after `start` ends there. Else it stops at or before the end of the
/// next match, so it reads no more than the search for the match.
fn screen(
    hir: &Hir,
    prefilter: Option<&Prefilter>,
    decisions: &mut Vec<String>,
) -> Option<Prefilter> {
    if !matches!(
        prefilter,
        None | Some(Prefilter::Bytes(_) | Prefilter::Set(_))
    ) {
        return None;
    }
    let pre = Prefilter::from_literals(&crate::inner::required(hir)?)
        .filter(|p| matches!(p, Prefilter::Literal { .. } | Prefilter::Packed { .. }))?;
    decisions.push(format!(
        "main: each search first looks for a literal that every match holds, and ends where none follows: {}",
        pre.describe()
    ));
    Some(pre)
}

/// Where a span search takes the start of a match from, when every match
/// does not end at `\z`. `plain` holds when no other search gives the
/// span. Where the forward DFA beside a reverse DFA reads four bytes for
/// each step (`FwdForm::Stride`), the forward scan that gives the start
/// reads one byte for each step. So it is used there only where each
/// leave of the start states gives a match, as in `\b\w+\b`,
/// and the reverse scans would read each match again. On aarch64, over
/// English text, the forward scan alone takes 0.67 of the time for
/// `\b\w+\b`, and 3.5 times the time for `\b\w{12,}\b`.
fn match_start(
    hir: &Hir,
    main_ir: &Nfa,
    fwd: Option<&(Dfa, Encoding)>,
    prefilter: Option<&Prefilter>,
    plain: bool,
    opts: &Options,
    decisions: &mut Vec<String>,
) -> MatchStart {
    if !plain {
        return MatchStart::MatchEnd;
    }
    // The start of the search costs nothing, and the table of a DFA that
    // writes no start can step four bytes at a time.
    if main_ir.always_anchored && fwd.is_some() {
        decisions.push(
            "main: every match starts at the start of the haystack: spans need no reverse DFA"
                .into(),
        );
        return MatchStart::SearchStart;
    }
    if verifies(hir, fwd, prefilter, decisions) {
        return MatchStart::Candidate;
    }
    if hir.properties().minimum_len().is_some_and(|n| n > 0)
        && fwd.is_some_and(|(d, enc)| {
            matches!(enc, Encoding::Code)
                && (d.each_leave_matches()
                    || fwd_form(fwd, prefilter.is_none(), false, opts, &mut Vec::new())
                        != FwdForm::Stride)
                && d.starts_where_scan_leaves()
        })
    {
        decisions.push(
            "main: each match starts where the forward DFA leaves its start states: spans need no reverse DFA".into(),
        );
        return MatchStart::ForwardScan;
    }
    MatchStart::MatchEnd
}

/// The forward DFA of `n` with its encoding, unless the bit-set automaton
/// is forced or the DFA does not apply.
fn build_fwd(
    n: &thompson::NFA,
    label: &str,
    opts: &Options,
    decisions: &mut Vec<String>,
) -> Option<(Dfa, Encoding)> {
    if matches!(opts.force, Some(ForceBackend::BitSet)) {
        decisions.push(format!(
            "{label}: forward DFA skipped: backend forced to bitset"
        ));
        return None;
    }
    match dfa::build(n, Direction::Forward, opts.dfa_size_limit, opts.minimize) {
        Ok(mut d) => {
            d.utf8 = opts.kind == Kind::Text;
            let enc = encoding(&d, opts, label, decisions);
            Some((d, enc))
        }
        Err(DfaSkip::Unsupported(m)) => {
            decisions.push(format!("{label}: forward DFA not applicable: {m}"));
            None
        }
        Err(DfaSkip::Budget(m)) => {
            decisions.push(format!(
                "{label}: forward DFA over its budget (dfa_size_limit = {} bytes): {m}; the compact NFA program is used",
                opts.dfa_size_limit
            ));
            None
        }
    }
}

/// The forward DFA over bytes, when it is small enough for code and does
/// not quit. A byte step then costs less than the decode of a code point:
/// code points pay only where a class of many code points makes the byte
/// DFA large, or where every non-ASCII code point is one symbol
/// (`Alphabet::non_ascii_is_one_symbol`). For the JSON strings of
/// `"(?:[^"\\\x00-\x1F]|\\.)*"`, the DFAs over code points have 9 and 8
/// states, and those over bytes 23 and 13.
fn small_byte_fwd(hir: &Hir, nfa: &thompson::NFA, opts: &Options) -> Option<Dfa> {
    if hir.properties().look_set().contains_word_unicode() {
        return None;
    }
    // A table of `dfa_code_max_states` states with a class for each byte.
    let limit = opts.dfa_size_limit.min(opts.dfa_code_max_states * 256 * 4);
    let mut d = dfa::build(nfa, Direction::Forward, limit, opts.minimize).ok()?;
    d.utf8 = opts.kind == Kind::Text;
    (d.quit.is_none() && d.len() <= opts.dfa_code_max_states).then_some(d)
}

/// The DFAs of the main pattern.
struct MainDfas {
    fwd: Option<(Dfa, Encoding)>,
    rev: Option<(Dfa, Encoding)>,
    /// The NFA of DFAs that step over code points.
    cp_nfa: Option<crate::cp::CpNfa>,
}

/// The forward and the reverse DFA: over code points when the pattern
/// wants them and they apply, and else over bytes. A byte pattern steps over
/// code points only when `cp::fits_bytes` holds. A pattern that is always
/// anchored at the start gets no reverse DFA: each match starts where the
/// search starts.
fn main_dfas(
    hir: &Hir,
    nfa: &thompson::NFA,
    opts: &Options,
    decisions: &mut Vec<String>,
) -> Result<MainDfas, CompileError> {
    let want_rev = !nfa.is_always_start_anchored();
    let use_cp = !matches!(opts.force, Some(ForceBackend::BitSet))
        && (opts.kind == Kind::Text || crate::cp::fits_bytes(hir))
        && match opts.codepoints {
            CodePoints::Always => true,
            CodePoints::Auto => crate::cp::wanted(hir),
            CodePoints::Never => false,
        };
    let small = (use_cp && opts.codepoints == CodePoints::Auto)
        .then(|| small_byte_fwd(hir, nfa, opts))
        .flatten();
    if use_cp {
        let mut log = Vec::new();
        match build_cp(hir, want_rev, opts, &mut log) {
            // A small byte DFA stays, unless only the DFA over code points
            // gives each start from the forward scan, or a step over a
            // code point costs as little as a byte step.
            Ok(c)
                if small.as_ref().is_none_or(|b| {
                    (!b.starts_where_scan_leaves() && c.fwd.0.starts_where_scan_leaves())
                        || c.nfa.alphabet.non_ascii_is_one_symbol()
                }) =>
            {
                decisions.extend(log);
                return Ok(MainDfas {
                    fwd: Some(c.fwd),
                    rev: c.rev,
                    cp_nfa: Some(c.nfa),
                });
            }
            Ok(_) => {}
            Err(why) => {
                decisions.extend(log);
                decisions.push(format!("main: code-point DFAs not applicable: {why}"));
            }
        }
    }
    if let Some(d) = small {
        decisions.push(format!(
            "main: DFAs over bytes, not code points: the forward DFA has {} states, and a byte step costs less than a decode",
            d.len()
        ));
        let enc = encoding(&d, opts, "main", decisions);
        let fwd = Some((d, enc));
        let rev = byte_rev(fwd.as_ref().filter(|_| want_rev), hir, opts, decisions)?;
        return Ok(MainDfas {
            fwd,
            rev,
            cp_nfa: None,
        });
    }
    let fwd = build_fwd(nfa, "main", opts, decisions);
    let rev = byte_rev(fwd.as_ref().filter(|_| want_rev), hir, opts, decisions)?;
    Ok(MainDfas {
        fwd,
        rev,
        cp_nfa: None,
    })
}

/// Structural code, when it applies and no other backend is forced.
fn structured_code(
    hir: &Hir,
    slots: usize,
    opts: &Options,
    decisions: &mut Vec<String>,
) -> Result<Option<Structured>, CompileError> {
    let structured = if opts.structured
        && !matches!(
            opts.force,
            Some(ForceBackend::BitSet | ForceBackend::DfaCode | ForceBackend::DfaTable)
        ) {
        match Structured::analyze(hir, slots, opts) {
            Ok(s) => {
                decisions.push(format!("main: structural code applies: {}", s.describe()));
                Some(s)
            }
            Err(why) => {
                decisions.push(format!("main: structural code not applicable: {why}"));
                None
            }
        }
    } else {
        None
    };
    if matches!(opts.force, Some(ForceBackend::Structured)) && structured.is_none() {
        return Err(CompileError::plain(
            "backend = \"structured\" was forced, but the pattern does not fit the structural rules",
        ));
    }
    Ok(structured)
}

/// The search for runs of one class, when the planner may select
/// structural code and no other backend is forced. `wanted`: no other
/// structural code or prefilter applies, and only group 0 is reported.
fn class_repeat(
    hir: &Hir,
    wanted: bool,
    opts: &Options,
    decisions: &mut Vec<String>,
) -> Option<crate::class_repeat::ClassRepeat> {
    if !(wanted && opts.structured && opts.force.is_none()) {
        return None;
    }
    match crate::class_repeat::ClassRepeat::analyze(hir, opts.kind) {
        Ok(r) => {
            decisions.push(format!(
                "main: a search for runs of one class over code points, repeated {}, answers every operation",
                r.describe()
            ));
            Some(r)
        }
        Err(why) => {
            if matches!(hir.kind(), HirKind::Repetition(_)) {
                decisions.push(format!("main: no search for runs of one class: {why}"));
            }
            None
        }
    }
}

/// Tagged DFA capture code, over code points with `cp_nfa`. `wanted`: no
/// structural code replaces it and a reverse DFA finds the spans.
fn tagged_dfa(
    main_ir: &Nfa,
    cp_nfa: Option<&crate::cp::CpNfa>,
    wanted: bool,
    opts: &Options,
    decisions: &mut Vec<String>,
) -> Result<Option<(Tdfa, Encoding)>, CompileError> {
    let force = opts.force;
    let tdfa = if wanted
        && opts.tdfa
        && main_ir.slots > 2
        && !matches!(force, Some(ForceBackend::BitSet | ForceBackend::Structured))
    {
        let built = cp_nfa.map_or_else(
            || Tdfa::build(main_ir, opts.tdfa_max_states, opts.tdfa_max_ops),
            |n| {
                Tdfa::build_symbols(
                    &n.to_ir(main_ir.slots),
                    &n.alphabet,
                    n.sym_props(),
                    opts.tdfa_max_states,
                    opts.tdfa_max_ops,
                )
            },
        );
        match built {
            Ok(t) => {
                let arms: usize = t
                    .states
                    .iter()
                    .map(|s| s.trans.iter().flatten().count())
                    .sum();
                let code = matches!(force, Some(ForceBackend::Tdfa))
                    || (t.states.len() <= opts.dfa_code_max_states
                        && arms <= opts.dfa_code_max_arms);
                let enc = if code {
                    Encoding::Code
                } else {
                    Encoding::Table
                };
                decisions.push(format!(
                    "main: tagged DFA capture code{} applies: {} states, {} registers, {} transitions -> {}",
                    if t.alphabet.is_some() { " over code points" } else { "" },
                    t.states.len(),
                    t.regs,
                    arms,
                    if code { "code" } else { "static table" }
                ));
                Some((t, enc))
            }
            Err(why) => {
                decisions.push(format!(
                    "main: tagged DFA capture code not applicable: {why}"
                ));
                None
            }
        }
    } else {
        None
    };
    if matches!(force, Some(ForceBackend::Tdfa)) && tdfa.is_none() {
        return Err(CompileError::plain(
            "backend = \"tdfa\" was forced, but the pattern has no tagged DFA",
        ));
    }
    Ok(tdfa)
}

/// The bit-set automaton. It reads code points for a text pattern whose
/// DFAs would read them, and else bytes. A byte pattern reads its classes
/// above ASCII by code point when that takes fewer words of state. Each
/// refusal goes into the error.
fn bit_set(
    hir: &Hir,
    main_ir: &Nfa,
    cp_nfa: Option<&crate::cp::CpNfa>,
    opts: &Options,
    decisions: &mut Vec<String>,
) -> Result<crate::bitset::BitSet, CompileError> {
    let mut why: Vec<String> = Vec::new();
    let mut built = None;
    if opts.kind == Kind::Text && (cp_nfa.is_some() || crate::cp::wanted(hir)) {
        let over_code_points = |n: &crate::cp::CpNfa| {
            crate::bitset::BitSet::build(
                &n.to_ir(main_ir.slots),
                &crate::bitset::Over::CodePoints(&n.alphabet, n.sym_props()),
                opts.dfa_code_max_arms,
            )
        };
        match cp_nfa.map_or_else(
            || {
                crate::cp::CpNfa::build(hir, opts.line_terminator, false, false)
                    .and_then(|n| over_code_points(&n))
            },
            over_code_points,
        ) {
            Ok(b) => built = Some(b),
            Err(e) => why.push(format!("over code points: {e}")),
        }
    }
    if built.is_none() {
        match crate::bitset::BitSet::build(
            main_ir,
            &crate::bitset::Over::Bytes,
            opts.dfa_code_max_arms,
        ) {
            Ok(b) => built = Some(b),
            Err(e) => why.push(format!("over bytes: {e}")),
        }
    }
    if opts.kind == Kind::Bytes && built.as_ref().is_none_or(|b| b.words() > 1) {
        match crate::cp::CpNfa::build_bytes(hir, opts.line_terminator).and_then(|n| {
            crate::bitset::BitSet::build(
                &n.to_ir(main_ir.slots),
                &crate::bitset::Over::Mixed(&n.alphabet),
                opts.dfa_code_max_arms,
            )
        }) {
            Ok(b) if built.as_ref().is_none_or(|o| b.words() < o.words()) => built = Some(b),
            Ok(_) => {}
            Err(e) => why.push(format!("over bytes and code points: {e}")),
        }
    }
    match built {
        Some(b) => {
            decisions.push(format!("main: bit-set automaton applies: {}", b.describe()));
            Ok(b)
        }
        None if matches!(opts.force, Some(ForceBackend::BitSet)) => {
            Err(CompileError::plain(format!(
                "backend = \"bitset\" was forced, but the bit-set automaton does not apply: {}",
                why.join("; ")
            )))
        }
        None => Err(CompileError::plain(format!(
            "no automaton fits the pattern. The DFAs do not answer every search (dfa_size_limit = {} bytes), and the bit-set automaton does not apply: {}",
            opts.dfa_size_limit,
            why.join("; ")
        ))),
    }
}

/// The prefilter, and the prefix literals when they are the matches.
fn prefilter_and_literals(
    hir: &Hir,
    main_ir: &Nfa,
    no_structured: bool,
    opts: &Options,
    decisions: &mut Vec<String>,
) -> (Option<Prefilter>, Option<Vec<crate::prefilter::Folded>>) {
    let prefilter = if opts.accelerate && !main_ir.always_anchored {
        Prefilter::build(hir)
    } else {
        None
    };
    match &prefilter {
        Some(p) => decisions.push(format!("main: prefilter: {}", p.describe())),
        None => decisions
            .push("main: no prefilter: no short set of prefix literals, or anchored".into()),
    }
    // As `regex-automata`'s `meta::strategy::Pre`: when the prefix literals
    // are the matches, the literal search finds the span without a DFA.
    let literals = prefilter
        .as_ref()
        .filter(|_| no_structured && opts.force.is_none())
        .and_then(|_| {
            crate::prefilter::exact_literals(hir)
                .map(|l| {
                    l.iter()
                        .map(|b| crate::prefilter::Folded::plain(b))
                        .collect()
                })
                .or_else(|| crate::prefilter::exact_folded(hir))
        });
    if let Some(l) = &literals {
        decisions.push(format!(
            "main: the {} prefix literals are the matches: spans come from the prefilter and a comparison",
            l.len()
        ));
    }
    (prefilter, literals)
}

/// Whether every match ends at the end of the haystack, so that the
/// reverse DFA from there finds the span without a forward scan, as
/// `regex-automata`'s `meta::ReverseAnchored`.
fn reverse_anchored(
    hir: &Hir,
    main_ir: &Nfa,
    utf8_empty: bool,
    no_structured: bool,
    rev: Option<&(Dfa, Encoding)>,
    opts: &Options,
    decisions: &mut Vec<String>,
) -> bool {
    let rev_anchored = !main_ir.always_anchored
        && !utf8_empty
        && no_structured
        && opts.force.is_none()
        && rev.is_some_and(|r| r.0.quit.is_none())
        && hir
            .properties()
            .look_set_suffix()
            .contains(regex_syntax::hir::Look::End);
    if rev_anchored {
        decisions.push(
            "main: every match ends at \\z: spans come from the reverse DFA at the end".into(),
        );
    }
    rev_anchored
}

/// How the forward DFA steps. No form but the loop has a prefilter jump, a
/// start store or a quit: those searches, and a DFA that structural code
/// replaces, keep the loop (`plain` false). Only the loop and the shuffle DFA write
/// where the scan stopped, which the inner literal search reads (`stop`).
fn fwd_form(
    fwd: Option<&(Dfa, Encoding)>,
    plain: bool,
    stop: bool,
    opts: &Options,
    decisions: &mut Vec<String>,
) -> FwdForm {
    let Some((d, enc)) = fwd.filter(|_| plain) else {
        return FwdForm::Loop;
    };
    // A jump out of a self-loop skips a run of any length. A wider step
    // reads at most four times as many bytes for each step, so it does not
    // replace a jump. A jump pays where it costs less than the steps of the
    // four-byte table.
    let jumps = opts.accelerate
        && d.live_states()
            .any(|q| crate::codegen::accel(d, q, Encoding::Code).is_some());
    if opts.force.is_none()
        && !stop
        && (opts.dfa_stride == Some(STRIDE) || (opts.dfa_stride.is_none() && !jumps))
        && stride_fits(d, opts, decisions)
    {
        return FwdForm::Stride;
    }
    if !stop
        && matches!(enc, Encoding::Code)
        && d.alphabet.is_none()
        && d.quit.is_none()
        && d.forward_dag().is_some()
    {
        decisions.push(
            "main: the forward DFA has no cycle but self-loops: its code is a block for each state, with forward jumps".into(),
        );
        return FwdForm::Blocks;
    }
    // A shuffle step costs the same for each byte. A `match` on the state
    // costs less only where it jumps over a self-loop.
    if opts.force.is_none() && d.alphabet.is_none() && d.quit.is_none() && d.len() <= 16 && !jumps {
        decisions.push(format!(
            "main: the forward DFA has {} states and no jump: one byte shuffle for each byte (a shuffle DFA)",
            d.len()
        ));
        return FwdForm::ShuffleDfa;
    }
    FwdForm::Loop
}

/// Whether the tables of a forward DFA that reads `STRIDE` bytes for each
/// step fit `Options::dfa_stride_max_bytes`, or `Options::dfa_stride`
/// forces them.
fn stride_fits(d: &Dfa, opts: &Options, decisions: &mut Vec<String>) -> bool {
    // The size of a forced table.
    const MAX_ENTRIES: usize = 1 << 20;
    let forced = opts.dfa_stride.is_some();
    let max_entries = if forced {
        MAX_ENTRIES
    } else {
        (opts.dfa_stride_max_bytes / 2).min(MAX_ENTRIES)
    };
    let Some(t) = StrideTable::new(d, max_entries) else {
        return false;
    };
    let fits = forced || t.bytes() <= opts.dfa_stride_max_bytes;
    decisions.push(format!(
        "main: forward DFA that reads {STRIDE} bytes for each step: {} states, {} byte classes, {} pair classes, {} table bytes{}",
        t.end.len(),
        t.width,
        t.units,
        t.bytes(),
        if fits {
            String::new()
        } else {
            format!(" -> over {} (dfa_stride_max_bytes)", opts.dfa_stride_max_bytes)
        }
    ));
    fits
}

/// The reverse byte DFA, when there is a forward one.
fn byte_rev(
    fwd: Option<&(Dfa, Encoding)>,
    hir: &Hir,
    opts: &Options,
    decisions: &mut Vec<String>,
) -> Result<Option<(Dfa, Encoding)>, CompileError> {
    Ok(if fwd.is_some() {
        let rnfa = thompson::Compiler::new()
            .configure(thompson_config(opts, true))
            .build_from_hir(hir)
            .map_err(|e| admission(&e, opts))?;
        match dfa::build(
            &rnfa,
            Direction::Reverse,
            opts.dfa_size_limit,
            opts.minimize,
        ) {
            Ok(d) => {
                let enc = encoding(&d, opts, "main reverse", decisions);
                Some((d, enc))
            }
            Err(DfaSkip::Unsupported(m) | DfaSkip::Budget(m)) => {
                decisions.push(format!(
                    "main: reverse DFA unavailable: {m}; spans use the compact NFA program"
                ));
                None
            }
        }
    } else {
        None
    })
}

/// Whether an unanchored start state of the forward DFA already jumps with
/// `memchr`. The plain search then skips the text between candidates, as
/// the inner literal search does.
fn start_jumps((fwd, enc): &(Dfa, Encoding)) -> bool {
    let memchr =
        |a: Option<crate::codegen::Accel>| matches!(a, Some(crate::codegen::Accel::Memchr(_)));
    match enc {
        Encoding::Code => fwd
            .start_unanchored
            .iter()
            .any(|&q| memchr(crate::codegen::accel(fwd, q, Encoding::Code))),
        Encoding::Table => crate::codegen::table_jumps(fwd, false)
            .into_iter()
            .any(|j| fwd.start_unanchored.contains(&j.0) && memchr(Some(j.1))),
    }
}

/// The inner literal search, with a reverse DFA of the prefix over code
/// points when the main DFAs step over code points. It is tried only with
/// no prefilter. When the forward start state jumps (`jumps`), the
/// two searches read the text before the literal and the text after it in
/// turn: the plain search reads the part after it twice, forward and in
/// reverse, and the inner search reads the part before it twice. So the
/// inner search is used only when a match has no limit after its literal,
/// as in `.*=.*`; `(?m)^\w+=` keeps the plain search.
fn inner_search(
    hir: &Hir,
    cp: Option<&crate::cp::Alphabet>,
    jumps: bool,
    opts: &Options,
    decisions: &mut Vec<String>,
) -> Option<InnerSearch> {
    let i = crate::inner::Inner::extract(hir)?;
    if let (true, Some(n)) = (jumps, i.suffix_max_len) {
        decisions.push(format!(
            "main: inner literal search not used: the forward DFA's start state jumps with memchr, and a match ends at most {n} byte(s) after its literal starts"
        ));
        return None;
    }
    let built = if let Some(a) = cp {
        crate::cp::CpNfa::build_over(&i.prefix, opts.line_terminator, true, Some(a))
            .ok()
            .and_then(|r| {
                crate::cp::build(&r, Direction::Reverse, opts.dfa_size_limit, opts.minimize).ok()
            })
    } else {
        thompson::Compiler::new()
            .configure(thompson_config(opts, true).which_captures(WhichCaptures::None))
            .build_from_hir(&i.prefix)
            .ok()
            .and_then(|r| {
                dfa::build(&r, Direction::Reverse, opts.dfa_size_limit, opts.minimize).ok()
            })
    };
    let d = built.filter(|d| d.quit.is_none())?;
    let enc = encoding(&d, opts, "inner prefix reverse", decisions);
    decisions.push(format!(
        "main: inner literal search: {}, then the prefix in reverse; the plain DFAs where candidates are dense",
        i.pre.describe()
    ));
    Some(InnerSearch {
        literals: i.literals,
        pre: i.pre,
        rev: (d, enc),
    })
}

/// The DFAs over code points and the forward NFA they come from.
struct CpDfas {
    fwd: (Dfa, Encoding),
    rev: Option<(Dfa, Encoding)>,
    nfa: crate::cp::CpNfa,
}

/// The forward DFA over code points, and the reverse DFA when `want_rev`.
fn build_cp(
    hir: &Hir,
    want_rev: bool,
    opts: &Options,
    decisions: &mut Vec<String>,
) -> Result<CpDfas, String> {
    let lim = opts.dfa_size_limit;
    let msg = |e: DfaSkip| match e {
        DfaSkip::Unsupported(m) | DfaSkip::Budget(m) => m,
    };
    let invalid = opts.kind == Kind::Bytes;
    let f = crate::cp::CpNfa::build(hir, opts.line_terminator, false, invalid)?;
    let fwd = crate::cp::build(&f, Direction::Forward, lim, opts.minimize).map_err(msg)?;
    let rev = if want_rev {
        let r = crate::cp::CpNfa::build(hir, opts.line_terminator, true, invalid)?;
        Some(crate::cp::build(&r, Direction::Reverse, lim, opts.minimize).map_err(msg)?)
    } else {
        None
    };
    decisions.push(format!(
        "main: DFAs over code points: {} symbols",
        f.alphabet.len()
    ));
    let fe = encoding(&fwd, opts, "main", decisions);
    let rev = rev.map(|rev| {
        let re = encoding(&rev, opts, "main reverse", decisions);
        (rev, re)
    });
    Ok(CpDfas {
        fwd: (fwd, fe),
        rev,
        nfa: f,
    })
}

/// One DFA for the members of a set, which reports every member that
/// matches in one pass.
#[derive(Clone, Debug)]
pub(crate) struct SetDfa {
    pub dfa: Dfa,
    /// The member index of each DFA pattern, in pattern order.
    pub members: Vec<usize>,
}

/// The most members for which `split = "auto"` gives each member of a set
/// its own search.
const SET_SPLIT_MAX_MEMBERS: usize = 16;

/// Whether each member of a set gets its own search in place of the set
/// DFA. With `split = "auto"`: when the set has at most 16 members and the
/// search of at most one of them reads every byte. The set DFA is a table
/// that reads every byte, and the search of a member skips as the pattern
/// alone does.
fn set_splits(cs: &[Compiled], opts: &Options) -> bool {
    match opts.split {
        Split::Always => true,
        Split::Never => false,
        Split::Auto => {
            cs.len() <= SET_SPLIT_MAX_MEMBERS
                && cs
                    .iter()
                    .filter(|c| c.split.is_empty() && !skips(&c.main, &c.options))
                    .count()
                    <= 1
        }
    }
}

/// Builds the set DFA over the members it can decide. Over bytes, a text
/// member that can match the empty string keeps its own search, which drops
/// empty matches inside a code point; the others share the DFA. Over code
/// points, which a text set uses as a single pattern does, every member
/// shares it: no search stops inside a code point. `None` when each member
/// gets its own search (`set_splits`), no member fits, the backend is
/// forced to the bit-set automaton, or a budget runs out.
#[must_use]
pub(crate) fn compile_set(cs: &[Compiled]) -> Option<SetDfa> {
    let opts = &cs.first()?.options;
    if matches!(opts.force, Some(ForceBackend::BitSet)) || set_splits(cs, opts) {
        return None;
    }
    let use_cp = cs.len() <= dfa::SET_MAX_PATTERNS
        && opts.kind == Kind::Text
        && match opts.codepoints {
            CodePoints::Always => true,
            CodePoints::Auto => cs.iter().any(|c| crate::cp::wanted(&c.hir)),
            CodePoints::Never => false,
        };
    if use_cp {
        let hirs: Vec<&Hir> = cs.iter().map(|c| &c.hir).collect();
        let dfa = crate::cp::CpNfa::build_many(&hirs, opts.line_terminator, false, false, None)
            .ok()
            .and_then(|n| {
                crate::cp::build(&n, Direction::Set, opts.dfa_size_limit, opts.minimize).ok()
            });
        if let Some(dfa) = dfa {
            return Some(SetDfa {
                dfa,
                members: (0..cs.len()).collect(),
            });
        }
    }
    let members: Vec<usize> = (0..cs.len()).filter(|&i| !cs[i].utf8_empty).collect();
    if members.is_empty() || members.len() > dfa::SET_MAX_PATTERNS {
        return None;
    }
    let hirs: Vec<&Hir> = members.iter().map(|&i| &cs[i].hir).collect();
    let nfa = thompson::Compiler::new()
        .configure(thompson_config(opts, false).which_captures(WhichCaptures::None))
        .build_many_from_hir(&hirs)
        .ok()?;
    let dfa = dfa::build(&nfa, Direction::Set, opts.dfa_size_limit, opts.minimize).ok()?;
    Some(SetDfa { dfa, members })
}

fn encoding(d: &Dfa, opts: &Options, label: &str, decisions: &mut Vec<String>) -> Encoding {
    let arms = d.arm_count();
    let enc = if d.len() <= opts.dfa_code_max_states && arms <= opts.dfa_code_max_arms {
        Encoding::Code
    } else {
        Encoding::Table
    };
    decisions.push(format!(
        "{label}: DFA {} states, {} {}, {} arms, {} table bytes{} -> {}",
        d.len(),
        d.stride,
        if d.alphabet.is_some() {
            "symbols"
        } else {
            "classes"
        },
        arms,
        d.table_bytes(d.width()),
        match (d.quit, &d.alphabet) {
            (None, _) => "",
            (Some(_), None) => {
                ", Unicode \\b as ASCII: a non-ASCII byte next to it sends the search to the bit-set automaton"
            }
            (Some(_), Some(_)) => {
                ", Unicode \\b: a byte that does not start valid UTF-8 sends the search to the bit-set automaton"
            }
        },
        match enc {
            Encoding::Code => format!(
                "executable code (<= {} states and <= {} arms)",
                opts.dfa_code_max_states, opts.dfa_code_max_arms
            ),
            Encoding::Table => format!(
                "static table (over {} states or {} arms for code)",
                opts.dfa_code_max_states, opts.dfa_code_max_arms
            ),
        }
    ));
    enc
}

impl Compiled {
    /// A human-readable report of the plan.
    #[must_use]
    pub const fn explain(&self) -> Explain<'_> {
        Explain(self)
    }
}

/// The report of [`Compiled::explain`].
#[derive(Debug)]
pub struct Explain<'a>(&'a Compiled);

impl fmt::Display for Explain<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let c = self.0;
        writeln!(f, "pattern: {:?}", c.pattern)?;
        writeln!(f, "kind: {:?}", c.options.kind)?;
        writeln!(f, "groups: {} (names: {:?})", c.names.len(), c.names)?;
        writeln!(f, "always set: {:?}", c.always)?;
        writeln!(f, "utf8 empty-match rule: {}", c.utf8_empty)?;
        let p = &c.main;
        writeln!(f, "main: nfa {} states", p.nfa.states.len())?;
        if c.split.is_empty() {
            writeln!(
                f,
                "main: backends: bool={} span={} captures={}",
                p.bool_backend(),
                p.span_backend(),
                p.captures_backend()
            )?;
        } else {
            writeln!(f, "main: backends: {} parts, below", c.split.len())?;
        }
        if let Some((d, enc)) = &p.fwd {
            let (mut memchr, mut set) = (0, 0);
            let accels: Vec<crate::codegen::Accel> = match enc {
                Encoding::Code => d
                    .live_states()
                    .filter_map(|q| crate::codegen::accel(d, q, Encoding::Code))
                    .collect(),
                Encoding::Table => crate::codegen::table_jumps(d, p.prefilter.is_some())
                    .into_iter()
                    .map(|j| j.1)
                    .collect(),
            };
            for a in accels {
                match a {
                    crate::codegen::Accel::Memchr(_) => memchr += 1,
                    crate::codegen::Accel::Set { .. } => set += 1,
                }
            }
            if memchr + set > 0 && p.structured.is_none() && c.options.accelerate {
                writeln!(
                    f,
                    "main: forward DFA: {memchr} state(s) jump with memchr, {set} with a byte-set search"
                )?;
            }
        }
        if let Some((d, Encoding::Code)) = &p.rev {
            let jumps = d
                .live_states()
                .filter(|&q| {
                    matches!(
                        crate::codegen::accel(d, q, Encoding::Code),
                        Some(crate::codegen::Accel::Memchr(_))
                    )
                })
                .count();
            let used = p.structured.is_none() && p.literals.is_none() && d.alphabet.is_none();
            if jumps > 0 && used && c.options.accelerate {
                writeln!(
                    f,
                    "main: reverse DFA: {jumps} state(s) jump back with memrchr"
                )?;
            }
        }
        writeln!(f, "decisions:")?;
        for d in &c.decisions {
            writeln!(f, "  - {d}")?;
        }
        for (i, part) in c.split.iter().enumerate() {
            let (pc, pp) = (&part.compiled, &part.compiled.main);
            writeln!(
                f,
                "part {}: {:?}, groups {:?}",
                i + 1,
                pc.pattern,
                part.groups
            )?;
            writeln!(
                f,
                "  backends: bool={} span={} captures={}",
                pp.bool_backend(),
                pp.span_backend(),
                pp.captures_backend()
            )?;
            for d in &pc.decisions {
                writeln!(f, "  - {d}")?;
            }
        }
        Ok(())
    }
}

impl Program {
    /// Backend for boolean searches.
    #[must_use]
    pub(crate) const fn bool_backend(&self) -> &'static str {
        if self.structured.is_some() {
            "structured"
        } else if self.class_repeat.is_some() {
            "class-repeat"
        } else {
            match &self.fwd {
                Some((_, Encoding::Code)) => "dfa-code",
                Some((_, Encoding::Table)) => "dfa-table",
                None => "bitset",
            }
        }
    }
    /// Backend for span searches.
    #[must_use]
    pub(crate) const fn span_backend(&self) -> &'static str {
        if self.structured.is_some() {
            "structured"
        } else if self.class_repeat.is_some() {
            "class-repeat"
        } else if self.literals.is_some() {
            "literals"
        } else if matches!(self.start, MatchStart::ForwardScan) {
            "dfa-code (fwd)"
        } else if matches!(self.start, MatchStart::SearchStart) {
            match &self.fwd {
                Some((_, Encoding::Code)) => "dfa-code (fwd, anchored)",
                _ => "dfa-table (fwd, anchored)",
            }
        } else if matches!(self.start, MatchStart::Candidate) {
            match &self.fwd {
                Some((_, Encoding::Code)) => "dfa-code (fwd, anchored at each candidate)",
                _ => "dfa-table (fwd, anchored at each candidate)",
            }
        } else if self.fwd.is_some() && self.rev.is_some() {
            match &self.fwd {
                Some((_, Encoding::Code)) => "dfa-code (fwd+rev)",
                _ => "dfa-table (fwd+rev)",
            }
        } else {
            match &self.fwd {
                Some((_, Encoding::Code)) => "dfa-code (fwd) + bitset (start)",
                Some((_, Encoding::Table)) => "dfa-table (fwd) + bitset (start)",
                None => "bitset",
            }
        }
    }
    /// Backend for capture searches.
    #[must_use]
    pub(crate) const fn captures_backend(&self) -> &'static str {
        if self.structured.is_some() {
            "structured"
        } else if self.nfa.slots == 2 {
            "the span"
        } else if let Some((_, enc)) = &self.tdfa {
            match (enc, self.tdfa_alone) {
                (Encoding::Code, false) => "tdfa-code (after span)",
                (Encoding::Table, false) => "tdfa-table (after span)",
                (Encoding::Code, true) => "tdfa-code (whole haystack, no span)",
                (Encoding::Table, true) => "tdfa-table (whole haystack, no span)",
            }
        } else {
            match (&self.fwd, self.rev.is_some() || self.start.forward_only()) {
                (Some(_), true) => "bitset (on the span)",
                (Some(_), false) => "bitset (to the end)",
                _ => "bitset",
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::Kind;
    use std::time::Instant;

    fn plan(p: &str, f: impl FnOnce(&mut Options)) -> Compiled {
        let mut o = Options::new(Kind::Text);
        f(&mut o);
        compile(p, &o).unwrap()
    }

    #[test]
    fn a_set_splits_where_at_most_one_member_reads_every_byte() {
        let set = |pats: &[&str], split: Split| {
            let cs: Vec<Compiled> = pats.iter().map(|p| plan(p, |o| o.split = split)).collect();
            compile_set(&cs).is_some()
        };
        let lines = [
            "Holmes",
            "Watson",
            "[0-9]{4}-[0-9]{2}-[0-9]{2}",
            r"(?-u:\b)street(?-u:\b)",
            "café",
        ];
        assert!(!set(&lines, Split::Auto));
        assert!(set(&lines, Split::Never));
        assert!(!set(&[r"\w+", "Holmes"], Split::Auto));
        assert!(set(&[r"\w+", r"[a-z]{3}", "Holmes"], Split::Auto));
        assert!(!set(&[r"\w+", r"[a-z]{3}"], Split::Always));
        let words: Vec<String> = (0..=SET_SPLIT_MAX_MEMBERS)
            .map(|i| format!("word{i:02}"))
            .collect();
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        assert!(!set(&words[1..], Split::Auto));
        assert!(set(&words, Split::Auto));
    }

    #[test]
    fn a_unicode_text_set_shares_one_code_point_dfa() {
        let never = |o: &mut Options| o.split = Split::Never;
        let cs: Vec<Compiled> = [r"\b\w{2}\b", "", "é"]
            .iter()
            .map(|p| plan(p, never))
            .collect();
        let set = compile_set(&cs).unwrap();
        assert!(set.dfa.alphabet.is_some());
        assert_eq!(set.members, vec![0, 1, 2]);
        let ascii: Vec<Compiled> = ["ab", ""].iter().map(|p| plan(p, never)).collect();
        let set = compile_set(&ascii).unwrap();
        assert!(set.dfa.alphabet.is_none());
        assert_eq!(set.members, vec![0]);
    }

    #[test]
    fn exponential_family_stops_at_the_dfa_budget() {
        for k in [8usize, 16, 24, 30] {
            let t = Instant::now();
            let c = plan(&format!(r"\A[ab]*a[ab]{{{k}}}\z"), |_| {});
            // The budget stops determinization early; it does not explode.
            assert!(t.elapsed().as_secs() < 20, "k = {k} took {:?}", t.elapsed());
            if k >= 16 {
                assert!(c.main.fwd.is_none(), "k = {k}");
                assert_eq!(
                    (c.main.bool_backend(), c.main.span_backend()),
                    ("bitset", "bitset")
                );
                assert!(
                    c.decisions
                        .iter()
                        .any(|d| d.contains("DFA unavailable") || d.contains("budget")),
                    "{:?}",
                    c.decisions
                );
            } else {
                assert!(c.main.fwd.is_some(), "k = {k}");
            }
        }
    }

    #[test]
    fn a_forward_dfa_with_no_reverse_dfa_gets_the_start_from_the_bit_set() {
        // The reverse search counts in the middle: 2^21 states.
        let c = plan(r"([ab]{20})a([ab]*)", |o| o.tdfa = false);
        assert!(c.main.fwd.is_some() && c.main.rev.is_none());
        assert_eq!(
            (c.main.span_backend(), c.main.captures_backend()),
            ("dfa-code (fwd) + bitset (start)", "bitset (to the end)")
        );
    }

    #[test]
    fn a_byte_matcher_reads_a_unicode_class_by_its_code_point() {
        // Over bytes, `\w` is hundreds of positions. Over bytes and code
        // points it is a lead position and a continuation position.
        let c = plan(r"(\w+) (\w+)", |o| {
            o.kind = Kind::Bytes;
            o.tdfa = false;
        });
        let b = c.main.bitset.as_ref().unwrap();
        assert!(b.lead.is_some() && b.inside.is_some());
        assert_eq!(b.m, 5);
        assert_eq!(c.main.captures_backend(), "bitset (on the span)");
    }

    #[test]
    fn a_text_byte_dfa_jumps_over_code_points() {
        let jumps = |p: &str, kind: Kind| {
            let c = plan(p, |o| {
                o.kind = kind;
                o.codepoints = CodePoints::Never;
            });
            let d = c.main.fwd.unwrap().0;
            d.live_states()
                .filter_map(|q| crate::codegen::accel(&d, q, Encoding::Code))
                .collect::<Vec<_>>()
        };
        // In valid UTF-8, each code point leads back to the state, so a
        // search for the ASCII bytes that leave jumps over it. A byte
        // matcher would stop at each byte from 0x80, which costs more than
        // it skips in text in other scripts.
        for p in [r#""[^"]*""#, r"(?m)^([a-z_]+)\s*=\s*(.*?)\s*$"] {
            let text = jumps(p, Kind::Text);
            assert!(!text.is_empty(), "{p}");
            assert!(
                text.iter()
                    .all(|a| matches!(a, crate::codegen::Accel::Memchr(_))),
                "{p}"
            );
            assert!(jumps(p, Kind::Bytes).len() < text.len(), "{p}");
        }
    }

    #[test]
    fn a_byte_matcher_steps_over_code_points_when_its_matches_are_utf8() {
        let bytes = |o: &mut Options| o.kind = Kind::Bytes;
        let always = |o: &mut Options| {
            o.kind = Kind::Bytes;
            o.codepoints = CodePoints::Always;
        };
        for p in ["[^a]+", r"(?m)^\w+$", r"(?-u:\b)\pL+"] {
            let a = plan(p, always).main.fwd.unwrap().0.alphabet;
            assert!(a.is_some_and(|a| a.invalid.is_some()), "{p}");
        }
        let a = plan(r"\p{L}{8,13}", bytes).main.fwd.unwrap().0.alphabet;
        assert!(a.is_some_and(|a| a.invalid.is_some()));
        // A small byte DFA reads bytes, unless only the DFA over code points
        // gives each start from the forward scan, or a text matcher's
        // non-ASCII code points are one symbol.
        for o in [bytes, |_: &mut Options| {}] {
            let c = plan("(?i)Шерлок Холмс", o);
            assert!(c.main.fwd.unwrap().0.alphabet.is_none());
            // Without the search for runs of one class, which answers it.
            let c = plan("[^a]+", |x| {
                o(x);
                x.structured = false;
            });
            assert!(
                c.main.start == MatchStart::ForwardScan && c.main.fwd.unwrap().0.alphabet.is_some()
            );
        }
        let json = r#""(?:[^"\\\x00-\x1F]|\\.)*""#;
        assert!(plan(json, |_| {}).main.fwd.unwrap().0.alphabet.is_some());
        // In a byte matcher, a `"` after a cut sequence starts a string
        // while the byte DFA is in the outer one. Over code points, the
        // cut sequence is an invalid symbol that ends the outer string.
        let c = plan(json, bytes);
        assert!(
            c.main.start == MatchStart::ForwardScan && c.main.fwd.unwrap().0.alphabet.is_some()
        );
        // An empty match, or a byte above ASCII.
        for p in [r"\pL*", r"\pL(?-u:\xFF)"] {
            let fwd = plan(p, bytes).main.fwd;
            assert!(fwd.is_none_or(|f| f.0.alphabet.is_none()), "{p}");
        }
        // A Unicode `\b` quits at invalid UTF-8, and the bit-set automaton
        // decides.
        let c = plan(r"\b\w+\b", bytes);
        let fwd = &c.main.fwd.as_ref().unwrap().0;
        assert!(fwd.quit.is_some() && c.main.bitset.is_some());
        let a = fwd.alphabet.as_ref().unwrap();
        assert_ne!(
            a.invalid,
            Some(a.sym(u32::from(' '))),
            "only an invalid byte quits"
        );
        assert!(plan(r"\w+", bytes).main.fwd.unwrap().0.quit.is_none());
        assert!(
            plan(r"\p{L}{8,13}", |_| {})
                .main
                .fwd
                .unwrap()
                .0
                .alphabet
                .unwrap()
                .invalid
                .is_none()
        );
    }

    #[test]
    fn a_pattern_anchored_at_the_start_has_no_reverse_dfa() {
        for p in [
            r"^(\w+) (\d+)",
            r"\A(a|ab)(c|bcd)",
            r"^([^ ]+) ([DIWEF]): (.*?)$",
        ] {
            let c = plan(p, |_| {});
            assert!(
                c.main.start == MatchStart::SearchStart
                    && c.main.rev.is_none()
                    && c.main.tdfa.is_some(),
                "{p}"
            );
            assert!(c.main.bitset.is_none(), "{p}");
        }
        // `(?m)^` matches after each line terminator.
        assert_ne!(
            plan(r"(?m)^(\w+) (\d+)", |_| {}).main.start,
            MatchStart::SearchStart
        );
    }

    #[test]
    fn the_forward_scan_gives_the_start_only_where_no_match_starts_in_a_start_state() {
        // Without the search for runs of one class, which answers `\w+`.
        let runs_off = |o: &mut Options| o.structured = false;
        for p in [r"\w+", r"(?m)^\w+", "a+b?|c", "(a)|(b+)", r"\b\w+\b"] {
            let c = plan(p, runs_off);
            assert!(
                c.main.start == MatchStart::ForwardScan && c.main.rev.is_none(),
                "{p}"
            );
        }
        // `a*b`: minimization makes the state after `a` the start state.
        for p in ["a*b", "[ab]*c", r"\w+@\w+"] {
            assert_ne!(plan(p, runs_off).main.start, MatchStart::ForwardScan, "{p}");
        }
        // Only DFA code writes where the scan leaves.
        assert_ne!(
            plan(r"\w+", |o| {
                runs_off(o);
                o.dfa_code_max_states = 1;
            })
            .main
            .start,
            MatchStart::ForwardScan
        );
        // A short word leaves the start states and gives no match: a step
        // of four bytes and a reverse scan read the long words faster.
        let long = r"(?-u)\b\w{12,}\b";
        assert_eq!(plan(long, |_| {}).main.start, MatchStart::MatchEnd);
        assert_eq!(
            plan(long, |o| o.dfa_stride = Some(1)).main.start,
            MatchStart::ForwardScan
        );
        assert_eq!(
            plan(r"(?-u)\b\w+\b", |_| {}).main.start,
            MatchStart::ForwardScan
        );
    }

    #[test]
    fn a_start_state_that_jumps_keeps_the_inner_search_only_for_a_long_tail() {
        let inner = |p: &str| {
            let mut o = Options::new(Kind::Bytes);
            o.unicode = false;
            compile(p, &o).unwrap().main.inner.is_some()
        };
        // The plain search reads `.*` after `=` twice, the inner search once.
        assert!(inner(r".*.*=.*"));
        // At most one byte from `=`: the inner search reads `\w+` twice.
        assert!(!inner(r"(?m)^\w+="));
    }

    #[test]
    fn the_forward_dfa_steps_by_its_shape() {
        let ipv4 = r"\A(?:(?:25[0-5]|2[0-4][0-9]|1[0-9]{2}|[1-9]?[0-9])\.){3}(?:25[0-5]|2[0-4][0-9]|1[0-9]{2}|[1-9]?[0-9])\z";
        let form = |p: &str, f: fn(&mut Options)| plan(p, f).main.fwd_form;
        // No state jumps: four bytes for each step, with or without a cycle
        // or a match before the end.
        for p in [
            ipv4,
            r"\A(?:jan|feb|mar)-[0-9]{1,2}\z",
            r"(?m)\A[0-9]{1,3}$",
            r"\A[a-z]+@[a-z]+\z",
            r"\A(?:ab)+\z",
            r"(?:[ac-z]{3}|[ac-z])(?:aba|baa)",
        ] {
            assert_eq!(form(p, |_| {}), FwdForm::Stride, "{p}");
        }
        // Over the budget, with a forced backend or with one byte for each
        // step: blocks.
        assert_eq!(form(ipv4, |o| o.dfa_stride_max_bytes = 0), FwdForm::Blocks);
        assert_eq!(form(ipv4, |o| o.dfa_stride = Some(1)), FwdForm::Blocks);
        assert_eq!(
            form(ipv4, |o| o.force = Some(ForceBackend::DfaCode)),
            FwdForm::Blocks
        );
        // The inner literal search needs where the scan stopped: shuffle
        // steps confirm its candidates.
        for p in [r"(?-u)\b[a-z]+ing\b", r"(?-u)[a-z]+ing [0-9]"] {
            assert_eq!(form(p, |_| {}), FwdForm::ShuffleDfa, "{p}");
        }
        // A state that jumps, or code points: the loop. A forced stride
        // replaces the jump.
        let quote = r#"(?-u)[^"]+\z"#;
        assert_eq!(form(quote, |o| o.kind = Kind::Bytes), FwdForm::Loop);
        assert_eq!(form(r"\w+ing [0-9]", |_| {}), FwdForm::Loop);
        assert_eq!(
            form(quote, |o| {
                o.kind = Kind::Bytes;
                o.accelerate = false;
            }),
            FwdForm::Stride
        );
        assert_eq!(
            form(quote, |o| {
                o.kind = Kind::Bytes;
                o.dfa_stride = Some(4);
            }),
            FwdForm::Stride
        );
    }

    #[test]
    fn captures_of_a_whole_haystack_match_need_no_span() {
        assert!(plan(r"^([^ ]*) (.*?)(_*)$", |_| {}).main.tdfa_alone);
        // The end of a line, or no end at all: the span comes first.
        for p in [r"(?m)^([^ ]*) (.*?)(_*)$", r"^([^ ]*) (.*?)(_*)"] {
            assert!(!plan(p, |_| {}).main.tdfa_alone, "{p}");
        }
    }

    #[test]
    fn a_search_first_looks_for_a_rarer_required_literal() {
        for p in ["['\"][a-z]*key[a-z]*['\"]", "[ab][a-z]*(?:xyz|uvw)"] {
            assert!(plan(p, |_| {}).main.screen.is_some(), "{p}");
        }
        // A prefilter for literals, a required literal of one byte, or an
        // anchored pattern: no screen.
        for p in [
            "(?:x|y)[a-c]*(?:foo|bar)",
            "['\"][a-z]*k[a-z]*['\"]",
            r"\A[ab][a-z]*xyz",
        ] {
            assert!(plan(p, |_| {}).main.screen.is_none(), "{p}");
        }
    }

    #[test]
    fn a_short_match_after_literals_is_verified_at_each_candidate() {
        for p in [
            "foo[0-9]{1,2}x",
            "(?i)шерлок[0-9]?|ватсон",
            r"\bfoo[0-9]{1,2}\b",
        ] {
            let c = plan(p, |_| {});
            assert_eq!(c.main.start, MatchStart::Candidate, "{p}");
            assert!(c.main.rev.is_none(), "{p}");
        }
        // No bound on the length, or a prefilter for one byte: a reverse
        // DFA.
        for p in ["foo[0-9]+x", r"[ab]\w{1,3}x"] {
            assert_eq!(plan(p, |_| {}).main.start, MatchStart::MatchEnd, "{p}");
        }
    }

    #[test]
    fn an_alternation_splits_where_each_branch_alone_skips() {
        let parts = |p: &str, f: fn(&mut Options)| -> Vec<(&'static str, Vec<usize>)> {
            plan(p, f)
                .split
                .iter()
                .map(|x| (x.compiled.main.span_backend(), x.groups.clone()))
                .collect()
        };
        let date = r"([0-9]{4})-([0-9]{2})-([0-9]{2})|\b(street)\b";
        assert_eq!(
            parts(date, |_| {}),
            [
                ("structured", vec![1, 2, 3]),
                ("dfa-code (fwd, anchored at each candidate)", vec![4])
            ]
        );
        let whole: Vec<(&str, Vec<usize>)> = Vec::new();
        // A literal alternation stays whole: one packed search.
        for p in ["Holmes|Watson", "Holmes|Watson|Adler", "foo|bar"] {
            assert_eq!(parts(p, |_| {}), whole, "{p}");
        }
        // A branch that matches at one place splits off, also where the
        // whole skips by a literal: the whole stops at each `a`.
        for p in ["^a|b", "a$|z", "^foo|bar"] {
            assert_eq!(parts(p, |_| {}).len(), 2, "{p}");
        }
        assert_eq!(parts("(abc|a)$", |_| {}), whole);
        // A branch whose search reads every byte keeps the whole: `\w+`,
        // or `[a-e]+`, whose prefilter looks for common bytes.
        assert_eq!(parts(r"[0-9]{4}-[0-9]{2}-[0-9]{2}|\w+", |_| {}), whole);
        assert_eq!(parts(r"(?-u)[a-e]+|[0-9]+", |_| {}), whole);
        // A start state that jumps over most text skips, also in a part
        // whose whole jumps only out of its start states.
        assert_eq!(
            parts(r"\p{Greek}+|[0-9]{4}-[0-9]{2}-[0-9]{2}", |_| {})
                .into_iter()
                .map(|p| p.0)
                .collect::<Vec<_>>(),
            ["dfa-code (fwd)", "structured"]
        );
        // Each literal alone is structured code that jumps.
        assert_eq!(
            parts(r"Holmes|Watson|[0-9]{4}-[0-9]{2}-[0-9]{2}", |_| {})
                .into_iter()
                .map(|p| p.0)
                .collect::<Vec<_>>(),
            ["structured", "structured", "structured"]
        );
        assert_eq!(parts(date, |o| o.split = Split::Never), whole);
        assert_eq!(
            parts(date, |o| o.force = Some(ForceBackend::DfaCode)),
            whole
        );
        let groups = |p: &str| -> Vec<Vec<usize>> {
            parts(p, |o| o.split = Split::Always)
                .into_iter()
                .map(|p| p.1)
                .collect()
        };
        assert_eq!(groups("(a)|()|(b+)"), [vec![1], vec![2], vec![3]]);
        // `P(?:A|B)S` as `PAS|PBS`: the groups of `P` and `S` are in each
        // part.
        assert_eq!(groups("(x)(?:(a)|b)(y)"), [vec![1, 2, 3], vec![1, 3]]);
        // `(A|B)` as `(A)|(B)`: both parts write group 1.
        assert_eq!(groups("(a|b+)"), [vec![1], vec![1]]);
        assert_eq!(groups(r"\b(x|(y))\b(z)"), [vec![1, 3], vec![1, 2, 3]]);
        // A prefix whose matches differ in length keeps the pattern whole.
        assert_eq!(groups("x+(?:a|b)"), Vec::<Vec<usize>>::new());
    }

    #[test]
    fn code_budget_switches_to_tables() {
        let p = r"[a-z]{3}[0-9]{2}x+";
        assert!(matches!(
            plan(p, |_| {}).main.fwd,
            Some((_, Encoding::Code))
        ));
        let c = plan(p, |o| o.dfa_code_max_states = 2);
        assert!(matches!(c.main.fwd, Some((_, Encoding::Table))));
        assert_eq!(c.main.bool_backend(), "dfa-table");
    }

    #[test]
    fn admission_limit_is_an_error_and_budget_is_not() {
        let e = compile(r"\w{100}", &{
            let mut o = Options::new(Kind::Text);
            o.size_limit = 1000;
            o
        })
        .unwrap_err();
        assert!(e.message.contains("size_limit"), "{}", e.message);
        let c = plan(r"\w{100}!", |o| o.dfa_size_limit = 1000);
        assert!(c.main.fwd.is_none() && c.main.bool_backend() == "bitset");
    }

    #[test]
    fn one_class_repeated_needs_no_automaton() {
        for p in [r"\p{L}{8,13}", r"\w+", r"\w{2,3}?"] {
            assert_eq!(plan(p, |_| ()).main.span_backend(), "class-repeat", "{p}");
        }
        // An empty match, a group and a look keep the DFAs.
        for p in [r"\w*", r"(\w+)", r"\b\w+"] {
            assert_ne!(plan(p, |_| ()).main.span_backend(), "class-repeat", "{p}");
        }
    }

    #[test]
    fn switches_disable_each_optimization() {
        let c = plan(r"\A[A-Z]{2}[0-9]{4}\z", |o| o.structured = false);
        assert_ne!(c.main.bool_backend(), "structured");
        let c = plan(r"\w+", |o| o.structured = false);
        assert_ne!(c.main.bool_backend(), "class-repeat");
        let c = plan(r"(a+)(b)", |o| {
            o.tdfa = false;
        });
        assert_eq!(c.main.captures_backend(), "bitset (on the span)");
        let c = plan(r"(a)(b)", |o| o.force = Some(ForceBackend::BitSet));
        assert_eq!(
            (c.main.bool_backend(), c.main.span_backend()),
            ("bitset", "bitset")
        );
    }

    #[test]
    fn a_pattern_that_no_automaton_fits_does_not_compile() {
        // No DFA within the budget, and more positions than the bit-set
        // automaton has.
        let mut o = Options::new(Kind::Text);
        o.dfa_size_limit = 1;
        let e = compile(r"[ab]*a[ab]{600}", &o).err().unwrap();
        assert!(
            e.message.contains("602 positions; the limit is 512"),
            "{}",
            e.message
        );
    }
}
