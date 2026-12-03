//! Private wire adapters used by generated declared projections.

use pn_cbor_serde::{CodecProfile, Layout, Mode, NonePolicy, Profile, Repr};
use serde_core::{Serialize, Serializer};

static BYTES_LAYOUT: Layout = Layout::Scalar;

/// A borrowed byte string, rather than serde's integer-array representation.
#[doc(hidden)]
#[derive(Debug)]
pub struct BytesWire<T: AsRef<[u8]>>(pub T);

impl<T: AsRef<[u8]>> BytesWire<T> {
    /// Marks this serializer as a plain byte-string adapter for generated bindings.
    #[doc(hidden)]
    pub const IS_REFERENCE: bool = false;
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
