//! Build-host attributes for CBOR codec metadata and one-case document declarations.
//!
//! The codec attribute emits metadata beside serde's derives. The document
//! attribute and the envelope attribute emit private serde wires for their checked declarations.

#![warn(missing_docs, missing_debug_implementations)]

use proc_macro::TokenStream;

mod codec;
mod document;
mod envelope;

/// Add a declared CBOR profile to a type with serde's Serialize and Deserialize derives.
///
/// The settings `mode`, `repr`, and `none` are required. The attribute does not
/// implement serialization or deserialization; serde's derives remain the
/// value traversal. Invalid metadata in an associated constant is a compile
/// error when the implementation is used. A generic implementation can remain
/// unevaluated until a concrete use selects it; no runtime path reaches that
/// constant evaluation panic.
#[proc_macro_attribute]
pub fn cbor(args: TokenStream, item: TokenStream) -> TokenStream {
    codec::expand(args.into(), item.into()).into()
}

/// Declare one checked, immutable structural document and its private canonical wire.
///
/// Fixed schema evidence is checked on first use in debug builds. An associated
/// constant for each generated profile is evaluated when the declaration is used;
/// a malformed constant produces a compile error, not a release panic.
#[proc_macro_attribute]
pub fn document(args: TokenStream, item: TokenStream) -> TokenStream {
    document::expand(args.into(), item.into()).into()
}

/// Declare one exact stamped envelope over a checked structural body.
#[proc_macro_attribute]
pub fn envelope(args: TokenStream, item: TokenStream) -> TokenStream {
    envelope::expand(args.into(), item.into()).into()
}
