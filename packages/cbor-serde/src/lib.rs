//! Canonical CBOR values, validation, and byte encoding.
//!
//! General serde mapping and document construction belong to later layers.

#![warn(missing_docs, missing_debug_implementations)]

mod error;
pub use error::DecodeError;

#[cfg(feature = "serde")]
#[doc(hidden)]
pub use serde_core as serde;

#[cfg(feature = "value")]
#[doc(hidden)]
pub mod decode;
#[cfg(feature = "value")]
#[doc(hidden)]
pub mod encode;
#[cfg(feature = "value")]
mod grammar;
#[cfg(feature = "value")]
mod observe;
#[cfg(feature = "value")]
mod scalar;
#[cfg(feature = "value")]
#[doc(hidden)]
pub mod value;

#[cfg(feature = "value")]
pub use decode::{CanonicalItem, CanonicalUsage, TransportLimits, TransportUsage};
#[cfg(feature = "value")]
pub use encode::{EncodingError, EncodingUsage};
#[cfg(feature = "value")]
pub use error::ValueError;
#[cfg(feature = "value")]
pub use value::{Array, Bytes, Float, FloatWidth, Map, Negative, Simple, Tag, Text, TransferError, Value};

#[cfg(all(feature = "value", any(test, feature = "test-support")))]
#[doc(hidden)]
pub mod test_support;
