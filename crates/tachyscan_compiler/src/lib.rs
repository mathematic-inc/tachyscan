//! Host-side compiler for `tachyscan`.
//!
//! Pipeline: `regex-syntax` AST and HIR → `regex-automata` Thompson NFA →
//! `ir::Nfa` (the semantic IR) → analyses and backend selection (`plan`) →
//! Rust tokens ([`gen`]). The derive macros, the tests and the
//! `tachyscan` inspection command all call [`compile`] and [`gen`], so
//! they run exactly the same pipeline.

mod analysis;
mod bitset;
mod class_repeat;
mod cp;
mod dfa;
pub mod gen;
mod inner;
mod ir;
mod num;
mod options;
mod parse;
mod plan;
mod prefilter;
mod share;
mod stride;
mod structured;
mod tdfa;

pub use crate::options::{CodePoints, ForceBackend, Kind, OptionError, Options, Split, Value};
pub use crate::parse::CompileError;
pub use crate::plan::{compile, groups, Compiled, Explain, Group};
