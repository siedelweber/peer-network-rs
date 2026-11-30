//! Build-host attributes for CBOR codec metadata.
//!
//! The codec attribute emits metadata beside serde's derives. Document and
//! envelope attributes are separate later work.

#![warn(missing_docs, missing_debug_implementations)]

use proc_macro::TokenStream;

mod codec;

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
