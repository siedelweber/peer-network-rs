//! CDDL syntax, parsing, printing, and reference resolution.
//!
//! This notation leaf owns draft syntax and its resolved view. Assignment,
//! evaluation, document construction, and checked schemas belong to higher
//! layers.
//! The grammar is checked in beside the parser at
//! `packages/cddl-serde/tests/corpus/rfc8610-abnf.txt` so it can be audited
//! against its specification without leaving the tree.

#![warn(missing_docs, missing_debug_implementations)]

#[doc(hidden)]
pub mod ast;
#[doc(hidden)]
pub mod lex;
#[doc(hidden)]
pub mod parse;
#[doc(hidden)]
#[path = "print.rs"]
pub mod printer;
#[doc(hidden)]
pub mod resolve;

pub use lex::{Span, SyntaxError};
pub use resolve::{ResolutionError, ResolvedSyntax, RuleTable};
