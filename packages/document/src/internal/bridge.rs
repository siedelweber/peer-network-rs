//! Private serde events mapped to the existing canonical head writer.
//!
//! This is an internal structural facility, not a document codec or public
//! serde surface. Family use waits for the later declaration admissions.
//! The reverse seed reads booleans, unsigned 64-bit integers, borrowed text
//! and bytes and counted tuples only; maps, narrower integers and owned strings refuse.

use std::fmt;

use pn_cbor_serde::serde;
use serde::de::{DeserializeSeed, SeqAccess, Visitor};
use serde::ser::{Impossible, Serialize, SerializeMap, SerializeTuple};

use super::budget::{ReservedBytes, ResourceFailure, WriteError};
use pn_cbor_serde::decode::{self, view::ValidatedView};
use pn_cbor_serde::encode::write_head_with;

/// Closed internal failures; no family error class is assigned here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BridgeError {
    Unsupported,
    Shape,
    Resource(ResourceFailure),
    Unreserved,
}

impl From<WriteError> for BridgeError {
    fn from(error: WriteError) -> Self {
        match error {
            WriteError::Resource(reason) => Self::Resource(reason),
            WriteError::Unreserved => Self::Unreserved,
        }
    }
}

impl fmt::Display for BridgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for BridgeError {}

impl serde::ser::Error for BridgeError {
    fn custom<T: fmt::Display>(_message: T) -> Self {
        Self::Shape
    }
}

impl serde::de::Error for BridgeError {
    fn custom<T: fmt::Display>(_message: T) -> Self {
        Self::Shape
    }
}

struct BridgeSession<'a> {
    output: &'a mut ReservedBytes,
    failure: Option<BridgeError>,
}

impl BridgeSession<'_> {
    fn remember(&mut self, failure: BridgeError) {
        self.failure.get_or_insert(failure);
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), BridgeError> {
        self.output.write(bytes).map_err(|error| {
            let failure = BridgeError::from(error);
            self.remember(failure);
            failure
        })
    }
}

struct Writer<'s, 'a> {
    session: &'s mut BridgeSession<'a>,
}

impl Writer<'_, '_> {
    fn head(&mut self, major: u8, argument: u64) -> Result<(), BridgeError> {
        write_head_with(major, argument, |head| self.session.write(head))
    }

    fn payload(&mut self, bytes: &[u8]) -> Result<(), BridgeError> {
        self.session.write(bytes)
    }

    fn refuse<T>(self, failure: BridgeError) -> Result<T, BridgeError> {
        self.session.remember(failure);
        Err(failure)
    }

    fn argument(&mut self, length: usize) -> Result<u64, BridgeError> {
        u64::try_from(length).map_err(|_| {
            let failure = BridgeError::Resource(ResourceFailure::Representation);
            self.session.remember(failure);
            failure
        })
    }
}

/// A complete internal value is written within an earlier admitted output reservation.
// Justified: only the private bridge tests call this entry until document construction or reading supplies a library caller.
#[allow(dead_code)]
pub(crate) fn serialize_reserved<T: Serialize + ?Sized>(wire: &T, output: &mut ReservedBytes) -> Result<(), BridgeError> {
    output.clear();
    let mut session = BridgeSession { output, failure: None };
    let result = wire.serialize(Writer { session: &mut session });
    let result = match session.failure {
        Some(failure) => Err(failure),
        None => result,
    };
    if result.is_err() {
        session.output.clear();
    }
    result
}

struct TupleWriter<'s, 'a> {
    session: &'s mut BridgeSession<'a>,
    remaining: usize,
}

impl SerializeTuple for TupleWriter<'_, '_> {
    type Ok = ();
    type Error = BridgeError;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Self::Error> {
        if self.remaining == 0 {
            self.session.remember(BridgeError::Shape);
            return Err(BridgeError::Shape);
        }
        value
            .serialize(Writer { session: self.session })
            .inspect_err(|failure| self.session.remember(*failure))?;
        self.remaining -= 1;
        Ok(())
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        if self.remaining == 0 {
            Ok(())
        } else {
            self.session.remember(BridgeError::Shape);
            Err(BridgeError::Shape)
        }
    }
}

struct MapWriter<'s, 'a> {
    session: &'s mut BridgeSession<'a>,
    remaining: usize,
    previous: Option<u64>,
    pending: bool,
}

impl SerializeMap for MapWriter<'_, '_> {
    type Ok = ();
    type Error = BridgeError;

    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), Self::Error> {
        if self.pending || self.remaining == 0 {
            self.session.remember(BridgeError::Shape);
            return Err(BridgeError::Shape);
        }
        let start = self.session.output.as_slice().len();
        key.serialize(Writer { session: self.session })
            .inspect_err(|failure| self.session.remember(*failure))?;
        let mut position = 0;
        let (head, encoded_len) = {
            let encoded = &self.session.output.as_slice()[start..];
            (decode::read_head(encoded, &mut position), encoded.len())
        };
        let Ok(head) = head else {
            self.session.remember(BridgeError::Shape);
            return Err(BridgeError::Shape);
        };
        if head.major != 0 || position != encoded_len || self.previous.is_some_and(|last| last >= head.argument) {
            self.session.remember(BridgeError::Shape);
            return Err(BridgeError::Shape);
        }
        self.previous = Some(head.argument);
        self.pending = true;
        Ok(())
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Self::Error> {
        if !self.pending {
            self.session.remember(BridgeError::Shape);
            return Err(BridgeError::Shape);
        }
        value
            .serialize(Writer { session: self.session })
            .inspect_err(|failure| self.session.remember(*failure))?;
        self.pending = false;
        self.remaining -= 1;
        Ok(())
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        if self.remaining == 0 && !self.pending {
            Ok(())
        } else {
            self.session.remember(BridgeError::Shape);
            Err(BridgeError::Shape)
        }
    }
}

impl<'s, 'a> serde::Serializer for Writer<'s, 'a> {
    type Ok = ();
    type Error = BridgeError;
    type SerializeSeq = Impossible<(), BridgeError>;
    type SerializeTuple = TupleWriter<'s, 'a>;
    type SerializeTupleStruct = Impossible<(), BridgeError>;
    type SerializeTupleVariant = Impossible<(), BridgeError>;
    type SerializeMap = MapWriter<'s, 'a>;
    type SerializeStruct = Impossible<(), BridgeError>;
    type SerializeStructVariant = Impossible<(), BridgeError>;

    fn serialize_bool(mut self, value: bool) -> Result<Self::Ok, Self::Error> {
        self.payload(&[if value { 0xf5 } else { 0xf4 }])
    }
    fn serialize_i8(self, _value: i8) -> Result<Self::Ok, Self::Error> {
        self.refuse(BridgeError::Unsupported)
    }
    fn serialize_i16(self, _value: i16) -> Result<Self::Ok, Self::Error> {
        self.refuse(BridgeError::Unsupported)
    }
    fn serialize_i32(self, _value: i32) -> Result<Self::Ok, Self::Error> {
        self.refuse(BridgeError::Unsupported)
    }
    fn serialize_i64(self, _value: i64) -> Result<Self::Ok, Self::Error> {
        self.refuse(BridgeError::Unsupported)
    }
    fn serialize_i128(self, _value: i128) -> Result<Self::Ok, Self::Error> {
        self.refuse(BridgeError::Unsupported)
    }
    fn serialize_u8(self, value: u8) -> Result<Self::Ok, Self::Error> {
        self.serialize_u64(u64::from(value))
    }
    fn serialize_u16(self, value: u16) -> Result<Self::Ok, Self::Error> {
        self.serialize_u64(u64::from(value))
    }
    fn serialize_u32(self, value: u32) -> Result<Self::Ok, Self::Error> {
        self.serialize_u64(u64::from(value))
    }
    fn serialize_u64(mut self, value: u64) -> Result<Self::Ok, Self::Error> {
        self.head(0, value)
    }
    fn serialize_u128(self, _value: u128) -> Result<Self::Ok, Self::Error> {
        self.refuse(BridgeError::Unsupported)
    }
    fn serialize_f32(self, _value: f32) -> Result<Self::Ok, Self::Error> {
        self.refuse(BridgeError::Unsupported)
    }
    fn serialize_f64(self, _value: f64) -> Result<Self::Ok, Self::Error> {
        self.refuse(BridgeError::Unsupported)
    }
    fn serialize_char(self, _value: char) -> Result<Self::Ok, Self::Error> {
        self.refuse(BridgeError::Unsupported)
    }
    fn serialize_str(mut self, value: &str) -> Result<Self::Ok, Self::Error> {
        let length = self.argument(value.len())?;
        self.head(3, length)?;
        self.payload(value.as_bytes())
    }
    fn serialize_bytes(mut self, value: &[u8]) -> Result<Self::Ok, Self::Error> {
        let length = self.argument(value.len())?;
        self.head(2, length)?;
        self.payload(value)
    }
    fn serialize_none(self) -> Result<Self::Ok, Self::Error> {
        self.refuse(BridgeError::Unsupported)
    }
    fn serialize_some<T: Serialize + ?Sized>(self, _value: &T) -> Result<Self::Ok, Self::Error> {
        self.refuse(BridgeError::Unsupported)
    }
    fn serialize_unit(self) -> Result<Self::Ok, Self::Error> {
        self.refuse(BridgeError::Unsupported)
    }
    fn serialize_unit_struct(self, _name: &'static str) -> Result<Self::Ok, Self::Error> {
        self.refuse(BridgeError::Unsupported)
    }
    fn serialize_unit_variant(self, _name: &'static str, _index: u32, _variant: &'static str) -> Result<Self::Ok, Self::Error> {
        self.refuse(BridgeError::Unsupported)
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(self, _name: &'static str, _value: &T) -> Result<Self::Ok, Self::Error> {
        self.refuse(BridgeError::Unsupported)
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        _index: u32,
        _variant: &'static str,
        _value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        self.refuse(BridgeError::Unsupported)
    }
    fn serialize_seq(self, _len: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
        self.refuse(BridgeError::Unsupported)
    }
    fn serialize_tuple(mut self, len: usize) -> Result<Self::SerializeTuple, Self::Error> {
        let length = self.argument(len)?;
        self.head(4, length)?;
        Ok(TupleWriter {
            session: self.session,
            remaining: len,
        })
    }
    fn serialize_tuple_struct(self, _name: &'static str, _len: usize) -> Result<Self::SerializeTupleStruct, Self::Error> {
        self.refuse(BridgeError::Unsupported)
    }
    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleVariant, Self::Error> {
        self.refuse(BridgeError::Unsupported)
    }
    fn serialize_map(mut self, len: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
        let Some(len) = len else {
            return self.refuse(BridgeError::Unsupported);
        };
        let length = self.argument(len)?;
        self.head(5, length)?;
        Ok(MapWriter {
            session: self.session,
            remaining: len,
            previous: None,
            pending: false,
        })
    }
    fn serialize_struct(self, _name: &'static str, _len: usize) -> Result<Self::SerializeStruct, Self::Error> {
        self.refuse(BridgeError::Unsupported)
    }
    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStructVariant, Self::Error> {
        self.refuse(BridgeError::Unsupported)
    }
    fn collect_str<T: fmt::Display + ?Sized>(self, _value: &T) -> Result<Self::Ok, Self::Error> {
        self.refuse(BridgeError::Unsupported)
    }
    fn is_human_readable(&self) -> bool {
        false
    }
}

struct Cursor<'de> {
    bytes: &'de [u8],
    position: usize,
}

impl<'de> Cursor<'de> {
    fn head(&mut self) -> Result<decode::Head, BridgeError> {
        decode::read_head(self.bytes, &mut self.position).map_err(|_| BridgeError::Shape)
    }

    fn payload(&mut self, length: u64) -> Result<&'de [u8], BridgeError> {
        let length = usize::try_from(length).map_err(|_| BridgeError::Shape)?;
        let end = self.position.checked_add(length).ok_or(BridgeError::Shape)?;
        let bytes = self.bytes.get(self.position..end).ok_or(BridgeError::Shape)?;
        self.position = end;
        Ok(bytes)
    }
}

struct TupleItems<'a, 'de> {
    cursor: &'a mut Cursor<'de>,
    remaining: usize,
}

impl<'de> SeqAccess<'de> for TupleItems<'_, 'de> {
    type Error = BridgeError;

    fn next_element_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>, Self::Error> {
        if self.remaining == 0 {
            return Ok(None);
        }
        self.remaining -= 1;
        seed.deserialize(&mut *self.cursor).map(Some)
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.remaining)
    }
}

impl<'de> serde::Deserializer<'de> for &mut Cursor<'de> {
    type Error = BridgeError;

    fn deserialize_any<V: Visitor<'de>>(self, _visitor: V) -> Result<V::Value, Self::Error> {
        Err(BridgeError::Unsupported)
    }
    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        let head = self.head()?;
        match (head.major, head.additional) {
            (7, 20) => visitor.visit_bool(false),
            (7, 21) => visitor.visit_bool(true),
            _ => Err(BridgeError::Shape),
        }
    }
    fn deserialize_u64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        let head = self.head()?;
        if head.major != 0 {
            return Err(BridgeError::Shape);
        }
        visitor.visit_u64(head.argument)
    }
    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        let head = self.head()?;
        if head.major != 3 {
            return Err(BridgeError::Shape);
        }
        let text = std::str::from_utf8(self.payload(head.argument)?).map_err(|_| BridgeError::Shape)?;
        visitor.visit_borrowed_str(text)
    }
    fn deserialize_bytes<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        let head = self.head()?;
        if head.major != 2 {
            return Err(BridgeError::Shape);
        }
        visitor.visit_borrowed_bytes(self.payload(head.argument)?)
    }
    fn deserialize_tuple<V: Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value, Self::Error> {
        let head = self.head()?;
        if head.major != 4 || head.argument != u64::try_from(len).map_err(|_| BridgeError::Shape)? {
            return Err(BridgeError::Shape);
        }
        let mut items = TupleItems {
            cursor: self,
            remaining: len,
        };
        let value = visitor.visit_seq(&mut items)?;
        if items.remaining != 0 {
            return Err(BridgeError::Shape);
        }
        Ok(value)
    }
    serde::forward_to_deserialize_any! {
        i8 i16 i32 i64 i128 u8 u16 u32 u128 f32 f64 char string byte_buf option
        unit unit_struct newtype_struct seq tuple_struct map struct enum identifier ignored_any
    }
    fn is_human_readable(&self) -> bool {
        false
    }
}

/// A seed can consume only a decoder-minted, completely validated root.
// Justified: only the private bridge tests call this entry until document construction or reading supplies a library caller.
#[allow(dead_code)]
pub(crate) fn deserialize_validated<'de, S: DeserializeSeed<'de>>(
    seed: S,
    input: ValidatedView<'de>,
) -> Result<S::Value, BridgeError> {
    let mut cursor = Cursor {
        bytes: input.bytes(),
        position: 0,
    };
    let value = seed.deserialize(&mut cursor)?;
    if cursor.position != cursor.bytes.len() {
        return Err(BridgeError::Shape);
    }
    Ok(value)
}

#[cfg(test)]
mod tests;
