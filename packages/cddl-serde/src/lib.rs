//! CDDL syntax, parsing, printing, and reference resolution.
//!
//! This notation leaf owns draft syntax, its resolved view, checked schema
//! values, and their comment-preserving text pair. Assignment, evaluation,
//! and document construction belong to higher layers.
//! The grammar is checked in beside the parser at
//! `packages/cddl-serde/tests/corpus/rfc8610-abnf.txt` so it can be audited
//! against its specification without leaving the tree.

#![warn(missing_docs, missing_debug_implementations)]

#[doc(hidden)]
pub mod ast;
mod comments;
#[doc(hidden)]
pub mod lex;
#[doc(hidden)]
pub mod parse;
#[doc(hidden)]
#[path = "print.rs"]
pub mod printer;
mod publication;
#[doc(hidden)]
pub mod resolve;
mod schema;

pub use ast as syntax;
pub use comments::{Comment, CommentPosition, CommentValue};
pub use lex::{Span, SyntaxError};
pub use publication::{SchemaWriteError, write_schema, write_schema_draft};
pub use resolve::{ResolutionError, ResolvedSyntax, RuleTable};
pub use schema::{Schema, SchemaBuildError, SchemaBuilder, SchemaDraft, SchemaLimits, SchemaResource, Shape, parse_schema};
