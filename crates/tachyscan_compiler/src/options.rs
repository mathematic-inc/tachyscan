//! Compile-time options. The match-affecting ones mirror
//! `regex::RegexBuilder` in the pinned `regex` release.

/// Which haystack type the matcher searches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `&str`; the pattern can only match valid UTF-8.
    Text,
    /// `&[u8]`; `(?-u)` may match any byte.
    Bytes,
}

/// A backend that tests can force.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForceBackend {
    /// The bit-set automaton for every operation (error when it does not
    /// apply).
    BitSet,
    /// DFA as executable control flow.
    DfaCode,
    /// DFA as static tables.
    DfaTable,
    /// Structural code when applicable (error otherwise).
    Structured,
    /// Tagged DFA capture code as executable control flow (error when the
    /// pattern has none).
    Tdfa,
}

/// When the DFAs step over code points instead of bytes. A byte matcher
/// steps over code points only when its matches are valid UTF-8 and not
/// empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodePoints {
    /// When the pattern has a class above ASCII or a Unicode word boundary,
    /// and its forward DFA over bytes is too large for code or quits, or
    /// only the DFA over code points gives each start from the forward
    /// scan.
    Auto,
    /// For every text pattern, and every byte pattern that fits.
    Always,
    /// For no pattern.
    Never,
}

/// When the branches of a top-level alternation, or the members of a set,
/// get searches of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Split {
    /// When the planner expects the parts to be faster than the whole.
    Auto,
    /// For each branch or member.
    Always,
    /// For no pattern or set.
    Never,
}

/// All options of one pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is independent, as in `RegexBuilder`"
)]
pub struct Options {
    /// The haystack type.
    pub kind: Kind,
    /// As `RegexBuilder::case_insensitive` (flag `i`).
    pub case_insensitive: bool,
    /// As `RegexBuilder::multi_line` (flag `m`).
    pub multi_line: bool,
    /// As `RegexBuilder::dot_matches_new_line` (flag `s`).
    pub dot_matches_new_line: bool,
    /// As `RegexBuilder::crlf` (flag `R`).
    pub crlf: bool,
    /// As `RegexBuilder::line_terminator`.
    pub line_terminator: u8,
    /// As `RegexBuilder::swap_greed` (flag `U`).
    pub swap_greed: bool,
    /// As `RegexBuilder::ignore_whitespace` (flag `x`).
    pub ignore_whitespace: bool,
    /// As `RegexBuilder::unicode` (flag `u`).
    pub unicode: bool,
    /// As `RegexBuilder::octal`.
    pub octal: bool,
    /// As `RegexBuilder::nest_limit`.
    pub nest_limit: u32,
    /// Admission limit: the NFA's heap size, as `RegexBuilder::size_limit`.
    /// A pattern over it is a compile error.
    pub size_limit: usize,
    /// Optimization budget: bytes a DFA may use. Over it, the DFA backends
    /// are skipped. As `RegexBuilder::dfa_size_limit`.
    pub dfa_size_limit: usize,
    /// Optimization budget: DFA states for executable control flow.
    pub dfa_code_max_states: usize,
    /// Optimization budget: match arms for executable control flow.
    pub dfa_code_max_arms: usize,
    /// Optimization budget: bytes of the tables of a forward DFA that reads
    /// four bytes for each step (`stride::StrideTable`).
    pub dfa_stride_max_bytes: usize,
    /// Bytes that each step of the forward DFA reads: 1 or 4. `None` lets
    /// the planner choose. A DFA over code points, or one that a prefilter
    /// or a quit state needs to stop, reads one.
    pub dfa_stride: Option<usize>,
    /// Optimization budget: states of tagged DFA capture code.
    pub tdfa_max_states: usize,
    /// Optimization budget: register assignments of tagged DFA capture code.
    pub tdfa_max_ops: usize,
    /// The backend to use for every operation. `None` lets the planner select.
    pub force: Option<ForceBackend>,
    /// Jumps out of DFA self-loops whose bytes that leave are rare
    /// (`share::skips`): `memchr` for at most three of them, else a SIMD
    /// byte-set search.
    pub accelerate: bool,
    /// Lets the planner select structural code: checks of fixed-length
    /// patterns, and the search for runs of one class (`C{m,n}`).
    pub structured: bool,
    /// Lets the planner select tagged DFA capture code.
    pub tdfa: bool,
    /// Minimizes each DFA before code generation.
    pub minimize: bool,
    /// When the DFAs step over code points.
    pub codepoints: CodePoints,
    /// When the branches of a top-level alternation, or the members of a
    /// set, get searches of their own.
    pub split: Split,
    /// The groups that captures report, by index (ascending, above 0). The
    /// other groups become non-capturing, and the kept ones are numbered
    /// from 1. `None` keeps every group.
    pub kept_groups: Option<Vec<u32>>,
}

impl Options {
    /// Defaults for a text or byte matcher.
    #[must_use]
    pub const fn new(kind: Kind) -> Self {
        Self {
            kind,
            case_insensitive: false,
            multi_line: false,
            dot_matches_new_line: false,
            crlf: false,
            line_terminator: b'\n',
            swap_greed: false,
            ignore_whitespace: false,
            unicode: true,
            octal: false,
            nest_limit: 250,
            size_limit: 10 * (1 << 20),
            dfa_size_limit: 2 * (1 << 20),
            dfa_code_max_states: 128,
            dfa_code_max_arms: 2048,
            dfa_stride_max_bytes: 16 << 10,
            dfa_stride: None,
            tdfa_max_states: 2048,
            tdfa_max_ops: 1 << 16,
            force: None,
            accelerate: true,
            structured: true,
            tdfa: true,
            minimize: true,
            codepoints: CodePoints::Auto,
            split: Split::Auto,
            kept_groups: None,
        }
    }
}

/// The value of one option, as in `#[regex(key = value)]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value<'a> {
    /// The key alone.
    Absent,
    /// `true` or `false`.
    Bool(bool),
    /// An integer, or a byte literal such as `b'\n'`.
    Int(u128),
    /// A string literal.
    Str(&'a str),
    /// Any other expression.
    Other,
}

/// Why [`Options::set`] refused an option.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionError {
    /// What is wrong and what fits.
    pub message: String,
    /// Whether the value is at fault, else the key.
    pub in_value: bool,
}

fn bad_value(message: impl Into<String>) -> OptionError {
    OptionError {
        message: message.into(),
        in_value: true,
    }
}

/// The integer option `key`.
fn int<N: TryFrom<u128>>(key: &str, value: Value<'_>) -> Result<N, OptionError> {
    match value {
        Value::Int(n) => N::try_from(n).map_err(|_| bad_value("too large")),
        Value::Absent => Err(bad_value(format!("needs a value: `{key} = N`"))),
        _ => Err(bad_value("expected an integer")),
    }
}

impl Options {
    /// Sets the option `key` of `#[regex(...)]`.
    ///
    /// # Errors
    ///
    /// When no option has the name `key`, or when `value` does not fit it.
    pub fn set(&mut self, key: &str, value: Value<'_>) -> Result<(), OptionError> {
        let flag = || match value {
            Value::Absent => Ok(true),
            Value::Bool(b) => Ok(b),
            _ => Err(bad_value("expected `true` or `false`")),
        };
        match key {
            "case_insensitive" | "i" => self.case_insensitive = flag()?,
            "multi_line" | "m" => self.multi_line = flag()?,
            "dot_matches_new_line" | "s" => self.dot_matches_new_line = flag()?,
            "crlf" | "R" => self.crlf = flag()?,
            "swap_greed" | "U" => self.swap_greed = flag()?,
            "ignore_whitespace" | "x" => self.ignore_whitespace = flag()?,
            "unicode" | "u" => self.unicode = flag()?,
            "octal" => self.octal = flag()?,
            "accelerate" => self.accelerate = flag()?,
            "structured" => self.structured = flag()?,
            "tdfa" => self.tdfa = flag()?,
            "minimize" => self.minimize = flag()?,
            "nest_limit" => self.nest_limit = int(key, value)?,
            "size_limit" => self.size_limit = int(key, value)?,
            "dfa_size_limit" => self.dfa_size_limit = int(key, value)?,
            "dfa_code_max_states" => self.dfa_code_max_states = int(key, value)?,
            "dfa_code_max_arms" => self.dfa_code_max_arms = int(key, value)?,
            "dfa_stride_max_bytes" => self.dfa_stride_max_bytes = int(key, value)?,
            "dfa_stride" => {
                self.dfa_stride = match int(key, value)? {
                    k @ (1 | 4) => Some(k),
                    _ => return Err(bad_value("expected 1 or 4")),
                }
            }
            "tdfa_max_states" => self.tdfa_max_states = int(key, value)?,
            "tdfa_max_ops" => self.tdfa_max_ops = int(key, value)?,
            "line_terminator" => {
                self.line_terminator = match value {
                    Value::Absent => {
                        return Err(bad_value("needs a value: `line_terminator = b'\\0'`"));
                    }
                    Value::Int(n) => u8::try_from(n).map_err(|_| bad_value("expected one byte"))?,
                    _ => return Err(bad_value("expected a byte, such as b'\\n' or 10")),
                }
            }
            "codepoints" => {
                self.codepoints = match value {
                    Value::Str("auto") => CodePoints::Auto,
                    Value::Str("always") => CodePoints::Always,
                    Value::Str("never") => CodePoints::Never,
                    _ => {
                        return Err(bad_value(
                            "expected `\"auto\"`, `\"always\"` or `\"never\"`",
                        ));
                    }
                }
            }
            "split" => {
                self.split = match value {
                    Value::Str("auto") => Split::Auto,
                    Value::Str("always") => Split::Always,
                    Value::Str("never") => Split::Never,
                    _ => {
                        return Err(bad_value(
                            "expected `\"auto\"`, `\"always\"` or `\"never\"`",
                        ));
                    }
                }
            }
            "backend" => {
                self.force = Some(match value {
                    Value::Str("bitset") => ForceBackend::BitSet,
                    Value::Str("dfa-code") => ForceBackend::DfaCode,
                    Value::Str("dfa-table") => ForceBackend::DfaTable,
                    Value::Str("structured") => ForceBackend::Structured,
                    Value::Str("tdfa") => ForceBackend::Tdfa,
                    Value::Str(_) => return Err(bad_value("unknown backend")),
                    _ => {
                        return Err(bad_value(
                            "expected `\"bitset\"`, `\"dfa-code\"`, `\"dfa-table\"`, `\"structured\"` or `\"tdfa\"`",
                        ));
                    }
                });
            }
            _ => {
                return Err(OptionError {
                    message: format!("unknown option `{key}`"),
                    in_value: false,
                });
            }
        }
        Ok(())
    }
}
