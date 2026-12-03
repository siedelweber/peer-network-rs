//! Private wire adapters used by generated declared projections.

use pn_cbor_serde::{CodecProfile, Layout, Mode, NonePolicy, Profile, Repr};
use serde_core::{Serialize, Serializer};

static BYTES_LAYOUT: Layout = Layout::Scalar;

/// A borrowed byte string, rather than serde's integer-array representation.
#[doc(hidden)]
#[derive(Debug)]
pub struct BytesWire<T: AsRef<[u8]>>(pub T);

/// Supplies the adapter kind read by a generated sequence binding.
#[doc(hidden)]
pub trait __WireCellKind {
    /// True when the adapter writes a reference word.
    const IS_REFERENCE: bool;
}

impl<T: AsRef<[u8]>> __WireCellKind for BytesWire<T> {
    const IS_REFERENCE: bool = false;
}

impl __WireCellKind for pn_cbor_serde::Ref<[u8; 32]> {
    const IS_REFERENCE: bool = true;
}

impl<T: AsRef<[u8]>> Serialize for BytesWire<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(self.0.as_ref())
    }
}

impl<T: AsRef<[u8]>> CodecProfile for BytesWire<T> {
    const PROFILE: Profile = match Profile::declared(Mode::Canonical, Repr::Array, NonePolicy::Explicit, &BYTES_LAYOUT) {
        Some(profile) => profile,
        // A scalar layout with explicit absence is an admitted constant profile.
        None => panic!("bytes wire profile is invalid"),
    };
}
