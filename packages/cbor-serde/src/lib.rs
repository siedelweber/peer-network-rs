//! CBOR values, validation, byte encoding, and raw explicit serde profiles.
//!
//! Document construction remains later work.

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
mod stream;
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
#[cfg(feature = "serde")]
#[doc(hidden)]
pub use stream::{ByteSink, StreamCompletion, StreamEncoder, StreamError, StreamFrame, begin_profiled_stream};

#[cfg(feature = "derive")]
/// Generate immutable profile metadata beside serde's Serialize and Deserialize derives.
///
/// Settings `mode`, `repr`, and `none` are mandatory. The attribute accepts
/// `#[field(key = N)]` or `#[field(key = "text")]` on named map members.
/// It rejects serde customizations `rename`, `rename_all`, `skip`, `default`,
/// `flatten`, `tag`, `with`, and every other `#[serde(...)]` setting because
/// the metadata cannot silently disagree with serde's derive for this type
/// when `#[cbor]` is the last attribute macro; member types answer for their
/// own profiles. Generic
/// parameters and lifetimes are accepted when their concrete child types
/// implement [`CodecProfile`]. A declared array with omission rejects a field
/// whose optional shape cannot be seen in its type syntax.
/// Put `#[cbor]` last among attribute macros before serde's derives, so no
/// later macro can change the item after its profile has been computed.
///
/// The generated associated constant validates its metadata during const
/// evaluation, so its panic produces a compile error and cannot be reached
/// by a running program. A generic implementation may be checked only when
/// a concrete use evaluates that constant.
///
/// ```compile_fail
/// use pn_cbor_serde::cbor;
/// #[cbor(mode = "canonical", repr = "map", none = "explicit")]
/// #[derive(serde::Serialize)]
/// struct Missing { value: u8 }
/// ```
/// ```compile_fail
/// use pn_cbor_serde::cbor;
/// #[cbor(mode = "canonical", repr = "map", none = "explicit")]
/// #[derive(serde::Serialize, serde::Deserialize)]
/// struct Duplicate { #[field(key = 1)] a: u8, #[field(key = 1)] b: u8 }
/// ```
/// ```compile_fail
/// use pn_cbor_serde::cbor;
/// #[cbor(mode = "canonical", repr = "map", none = "explicit")]
/// #[derive(serde::Serialize, serde::Deserialize)]
/// struct OutOfOrder { #[field(key = 2)] a: u8, #[field(key = 1)] b: u8 }
/// ```
/// ```compile_fail
/// use pn_cbor_serde::cbor;
/// #[cbor(mode = "canonical", repr = "map", none = "explicit")]
/// #[derive(serde::Serialize, serde::Deserialize)]
/// struct Renamed { #[serde(rename = "x")] value: u8 }
/// ```
/// ```compile_fail
/// use pn_cbor_serde::cbor;
/// #[cbor(mode = "canonical", repr = "map", none = "explicit")]
/// #[derive(serde::Serialize, serde::Deserialize)]
/// #[serde(rename_all = "camelCase")]
/// struct RenameAll { value: u8 }
/// ```
/// ```compile_fail
/// use pn_cbor_serde::cbor;
/// #[cbor(mode = "canonical", repr = "map", none = "explicit")]
/// #[derive(serde::Serialize, serde::Deserialize)]
/// struct Skipped { #[serde(skip)] value: u8 }
/// ```
/// ```compile_fail
/// use pn_cbor_serde::cbor;
/// #[cbor(mode = "canonical", repr = "map", none = "explicit")]
/// #[derive(serde::Serialize, serde::Deserialize)]
/// struct Defaulted { #[serde(default)] value: u8 }
/// ```
/// ```compile_fail
/// use pn_cbor_serde::cbor;
/// #[cbor(mode = "canonical", repr = "map", none = "explicit")]
/// #[derive(serde::Serialize, serde::Deserialize)]
/// struct Flattened { #[serde(flatten)] value: std::collections::BTreeMap<String, u8> }
/// ```
/// ```compile_fail
/// use pn_cbor_serde::cbor;
/// #[cbor(mode = "canonical", repr = "map", none = "explicit")]
/// #[derive(serde::Serialize, serde::Deserialize)]
/// #[serde(tag = "kind")]
/// enum Tagged { One }
/// ```
/// ```compile_fail
/// use pn_cbor_serde::cbor;
/// mod custom {
///     pub fn serialize<S: serde::Serializer>(value: &u8, serializer: S) -> Result<S::Ok, S::Error> {
///         serializer.serialize_u8(*value)
///     }
///     pub fn deserialize<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u8, D::Error> {
///         <u8 as serde::Deserialize>::deserialize(deserializer)
///     }
/// }
/// #[cbor(mode = "canonical", repr = "map", none = "explicit")]
/// #[derive(serde::Serialize, serde::Deserialize)]
/// struct With { #[serde(with = "custom")] value: u8 }
/// ```
/// ```compile_fail
/// use pn_cbor_serde::cbor;
/// #[cbor(mode = "canonical", repr = "map", none = "explicit")]
/// #[derive(serde::Serialize, serde::Deserialize)]
/// #[serde(deny_unknown_fields)]
/// struct Unknown { value: u8 }
/// ```
/// ```compile_fail
/// use pn_cbor_serde::cbor;
/// #[cbor(mode = "canonical", repr = "map", none = "explicit")]
/// #[derive(serde::Serialize, serde::Deserialize)]
/// #[cfg_attr(all(), cfg_attr(all(), serde(transparent)))]
/// struct Configured(u8);
/// ```
/// ```compile_fail
/// use pn_cbor_serde::cbor;
/// #[cbor(mode = "canonical", repr = "array", none = "explicit")]
/// #[derive(serde::Serialize, serde::Deserialize)]
/// struct Conditional { #[cfg(any())] field: u8 }
/// ```
/// ```compile_fail
/// use pn_cbor_serde::cbor;
/// #[cbor(mode = "canonical", repr = "array", none = "explicit")]
/// #[derive(serde::Serialize, serde::Deserialize)]
/// struct NestedConditional { #[cfg_attr(all(), cfg(any()))] field: u8 }
/// ```
/// ```compile_fail
/// use pn_cbor_serde::cbor;
/// #[cbor(mode = "canonical", repr = "array", none = "explicit")]
/// #[derive(serde::Serialize, serde::Deserialize)]
/// enum ConditionalVariant { #[cfg(any())] Missing, Present }
/// ```
/// ```compile_fail
/// use pn_cbor_serde::cbor;
/// type MaybeByte = Option<u8>;
/// #[cbor(mode = "canonical", repr = "array", none = "omit")]
/// #[derive(serde::Serialize, serde::Deserialize)]
/// struct HiddenOption { value: MaybeByte }
/// ```
pub use pn_document_derive::cbor;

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
