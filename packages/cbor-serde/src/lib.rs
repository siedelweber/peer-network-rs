//! CBOR values, validation, byte encoding, and raw explicit serde profiles.
//!
//! Document construction and typed profile metadata remain later work.

#![warn(missing_docs, missing_debug_implementations)]

mod error;
pub use error::DecodeError;

#[cfg(feature = "serde")]
#[doc(hidden)]
pub use serde_core as serde;

#[cfg(feature = "serde")]
mod count;
#[cfg(feature = "serde")]
mod de;
#[cfg(feature = "serde")]
mod frame;
#[cfg(feature = "serde")]
mod key;
#[cfg(feature = "serde")]
mod option_event;
#[cfg(feature = "serde")]
mod profile;
#[cfg(feature = "serde")]
mod reference;
#[cfg(feature = "serde")]
mod ser;
#[cfg(feature = "serde")]
#[doc(hidden)]
pub use count::LengthPlan;
#[cfg(all(feature = "serde", feature = "alloc"))]
pub use de::from_owned;
#[cfg(feature = "serde")]
pub use de::{from_profiled_slice, from_seed, from_slice};
#[cfg(feature = "serde")]
pub use frame::Frame;
#[cfg(feature = "serde")]
#[doc(hidden)]
pub use profile::{ChildProfile, Key, Layout, Member, Variant};
#[cfg(feature = "serde")]
pub use profile::{CodecProfile, Error, ErrorKind, Limits, Mode, NonePolicy, Profile, Repr};
#[cfg(feature = "serde")]
pub use reference::{Ref, RefValue};
#[cfg(all(feature = "serde", feature = "alloc"))]
pub use ser::to_vec;
#[cfg(feature = "serde")]
pub use ser::{encoded_profiled_len, to_profiled_slice, to_slice};

#[cfg(feature = "value")]
#[doc(hidden)]
pub mod decode;
#[cfg(feature = "value")]
#[doc(hidden)]
pub mod encode;
#[cfg(any(feature = "value", feature = "serde"))]
mod grammar;
#[cfg(feature = "value")]
mod observe;
#[cfg(any(feature = "value", feature = "serde"))]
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
