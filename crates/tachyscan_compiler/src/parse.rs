//! Parsing with the pinned `regex-syntax`, configured as `regex` configures it.

use regex_syntax::hir::Hir;

use crate::options::{Kind, Options};

/// A pattern that `regex` rejects, or one over a resource limit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompileError {
    /// The full message, including the parser's diagram.
    pub message: String,
    /// Byte range in the pattern, when the error has one.
    pub span: Option<(usize, usize)>,
    /// 1-based line and column of the span start.
    pub line_col: Option<(usize, usize)>,
}

impl core::fmt::Display for CompileError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CompileError {}

impl CompileError {
    pub(crate) fn plain(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            span: None,
            line_col: None,
        }
    }
}

/// Parses `pattern` into HIR with the settings `regex` uses.
pub(crate) fn parse(pattern: &str, opts: &Options) -> Result<Hir, CompileError> {
    let mut b = regex_syntax::ParserBuilder::new();
    b.utf8(opts.kind == Kind::Text)
        .case_insensitive(opts.case_insensitive)
        .multi_line(opts.multi_line)
        .dot_matches_new_line(opts.dot_matches_new_line)
        .crlf(opts.crlf)
        .line_terminator(opts.line_terminator)
        .swap_greed(opts.swap_greed)
        .ignore_whitespace(opts.ignore_whitespace)
        .unicode(opts.unicode)
        .octal(opts.octal)
        .nest_limit(opts.nest_limit);
    b.build().parse(pattern).map_err(|e| {
        let span = match &e {
            regex_syntax::Error::Parse(e) => Some(*e.span()),
            regex_syntax::Error::Translate(e) => Some(*e.span()),
            _ => None,
        };
        CompileError {
            message: e.to_string(),
            span: span.map(|s| (s.start.offset, s.end.offset)),
            line_col: span.map(|s| (s.start.line, s.start.column)),
        }
    })
}
