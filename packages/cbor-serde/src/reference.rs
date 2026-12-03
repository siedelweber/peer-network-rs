//! Opaque reference words for the typed CBOR profile.

use serde_core::de::{self, Visitor};
use serde_core::{Deserialize, Deserializer, Serialize, Serializer};

pub(crate) const REFERENCE_NAME: &str = "pn.cbor.ref32.v1";

/// Supplies the immutable word written for a reference occurrence.
pub trait RefValue {
    /// Return the word without resolving or opening its referent.
    fn reference_word(&self) -> [u8; 32];
}

impl RefValue for [u8; 32] {
    fn reference_word(&self) -> [u8; 32] {
        *self
    }
}

/// An opaque reference whose emitted form is a 32-byte CBOR byte string.
pub struct Ref<R> {
    value: R,
}

impl<R> Ref<R> {
    /// Hold a word or deferred immutable word provider.
    pub const fn new(value: R) -> Self {
        Self { value }
    }
}

impl<R: RefValue> Ref<R> {
    /// Demand the provider's word for this occurrence.
    pub fn word(&self) -> [u8; 32] {
        self.value.reference_word()
    }
}

impl Ref<[u8; 32]> {
    /// Marks this known-word serializer as a reference adapter for generated bindings.
    #[doc(hidden)]
    pub const IS_REFERENCE: bool = true;

    /// Hold an already known word.
    #[must_use]
    pub const fn from_word(word: [u8; 32]) -> Self {
        Self::new(word)
    }
}

impl<R: std::fmt::Debug> std::fmt::Debug for Ref<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Ref").field(&self.value).finish()
    }
}

impl From<[u8; 32]> for Ref<[u8; 32]> {
    fn from(word: [u8; 32]) -> Self {
        Self::from_word(word)
    }
}

impl From<Ref<[u8; 32]>> for [u8; 32] {
    fn from(reference: Ref<[u8; 32]>) -> Self {
        reference.value
    }
}

struct Word<'a, R>(&'a R);

impl<R: RefValue> Serialize for Word<'_, R> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(&self.0.reference_word())
    }
}

impl<R: RefValue> Serialize for Ref<R> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_newtype_struct(REFERENCE_NAME, &Word(&self.value))
    }
}

struct ReferenceVisitor;

impl<'de> Visitor<'de> for ReferenceVisitor {
    type Value = Ref<[u8; 32]>;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a 32-byte reference word")
    }

    fn visit_newtype_struct<D: Deserializer<'de>>(self, decoder: D) -> Result<Self::Value, D::Error> {
        decoder.deserialize_bytes(self)
    }

    fn visit_borrowed_bytes<E: de::Error>(self, bytes: &'de [u8]) -> Result<Self::Value, E> {
        let word = <[u8; 32]>::try_from(bytes).map_err(|_| E::invalid_length(bytes.len(), &self))?;
        Ok(Ref::from_word(word))
    }

    fn visit_bytes<E: de::Error>(self, bytes: &[u8]) -> Result<Self::Value, E> {
        let word = <[u8; 32]>::try_from(bytes).map_err(|_| E::invalid_length(bytes.len(), &self))?;
        Ok(Ref::from_word(word))
    }
}

impl<'de> Deserialize<'de> for Ref<[u8; 32]> {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        decoder.deserialize_newtype_struct(REFERENCE_NAME, ReferenceVisitor)
    }
}
