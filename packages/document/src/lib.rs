//! Bounded document membership over validated CBOR and resolved CDDL.
//!
//! Family construction and public document types await the upper layers.

#![warn(missing_docs, missing_debug_implementations)]

#[doc(hidden)]
pub mod evaluation;
#[doc(hidden)]
pub mod internal;

pub use evaluation::{MismatchKind, PrepareError, PreparedTheory, RegexpError};
