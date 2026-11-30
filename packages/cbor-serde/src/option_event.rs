//! Dispatch one declared optional-member event to its enclosing compound.

use serde_core::Serialize;
use serde_core::ser::{self, Serializer};

use crate::profile::{Error, ErrorKind};

pub(crate) trait OptionalMember {
    fn none(&mut self) -> Result<(), Error>;
    fn some<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error>;
}

macro_rules! reject_events {
    () => {
        fn serialize_bool(self, _: bool) -> Result<Self::Ok, Self::Error> {
            Err(Self::refuse())
        }
        fn serialize_i8(self, _: i8) -> Result<Self::Ok, Self::Error> {
            Err(Self::refuse())
        }
        fn serialize_i16(self, _: i16) -> Result<Self::Ok, Self::Error> {
            Err(Self::refuse())
        }
        fn serialize_i32(self, _: i32) -> Result<Self::Ok, Self::Error> {
            Err(Self::refuse())
        }
        fn serialize_i64(self, _: i64) -> Result<Self::Ok, Self::Error> {
            Err(Self::refuse())
        }
        fn serialize_i128(self, _: i128) -> Result<Self::Ok, Self::Error> {
            Err(Self::refuse())
        }
        fn serialize_u8(self, _: u8) -> Result<Self::Ok, Self::Error> {
            Err(Self::refuse())
        }
        fn serialize_u16(self, _: u16) -> Result<Self::Ok, Self::Error> {
            Err(Self::refuse())
        }
        fn serialize_u32(self, _: u32) -> Result<Self::Ok, Self::Error> {
            Err(Self::refuse())
        }
        fn serialize_u64(self, _: u64) -> Result<Self::Ok, Self::Error> {
            Err(Self::refuse())
        }
        fn serialize_u128(self, _: u128) -> Result<Self::Ok, Self::Error> {
            Err(Self::refuse())
        }
        fn serialize_f32(self, _: f32) -> Result<Self::Ok, Self::Error> {
            Err(Self::refuse())
        }
        fn serialize_f64(self, _: f64) -> Result<Self::Ok, Self::Error> {
            Err(Self::refuse())
        }
        fn serialize_char(self, _: char) -> Result<Self::Ok, Self::Error> {
            Err(Self::refuse())
        }
        fn serialize_str(self, _: &str) -> Result<Self::Ok, Self::Error> {
            Err(Self::refuse())
        }
        fn serialize_unit(self) -> Result<Self::Ok, Self::Error> {
            Err(Self::refuse())
        }
        fn serialize_unit_struct(self, _: &'static str) -> Result<Self::Ok, Self::Error> {
            Err(Self::refuse())
        }
        fn serialize_unit_variant(self, _: &'static str, _: u32, _: &'static str) -> Result<Self::Ok, Self::Error> {
            Err(Self::refuse())
        }
        fn serialize_newtype_struct<T: Serialize + ?Sized>(self, _: &'static str, _: &T) -> Result<Self::Ok, Self::Error> {
            Err(Self::refuse())
        }
        fn serialize_newtype_variant<T: Serialize + ?Sized>(
            self,
            _: &'static str,
            _: u32,
            _: &'static str,
            _: &T,
        ) -> Result<Self::Ok, Self::Error> {
            Err(Self::refuse())
        }
        fn serialize_seq(self, _: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
            Err(Self::refuse())
        }
        fn serialize_tuple(self, _: usize) -> Result<Self::SerializeTuple, Self::Error> {
            Err(Self::refuse())
        }
        fn serialize_tuple_struct(self, _: &'static str, _: usize) -> Result<Self::SerializeTupleStruct, Self::Error> {
            Err(Self::refuse())
        }
        fn serialize_tuple_variant(
            self,
            _: &'static str,
            _: u32,
            _: &'static str,
            _: usize,
        ) -> Result<Self::SerializeTupleVariant, Self::Error> {
            Err(Self::refuse())
        }
        fn serialize_map(self, _: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
            Err(Self::refuse())
        }
        fn serialize_struct(self, _: &'static str, _: usize) -> Result<Self::SerializeStruct, Self::Error> {
            Err(Self::refuse())
        }
        fn serialize_struct_variant(
            self,
            _: &'static str,
            _: u32,
            _: &'static str,
            _: usize,
        ) -> Result<Self::SerializeStructVariant, Self::Error> {
            Err(Self::refuse())
        }
        fn collect_str<T: std::fmt::Display + ?Sized>(self, _: &T) -> Result<Self::Ok, Self::Error> {
            Err(Self::refuse())
        }
    };
}

pub(crate) use reject_events;

pub(crate) struct Event<'a, C>(pub(crate) &'a mut C);

impl<C: OptionalMember> Event<'_, C> {
    fn refuse() -> Error {
        Error::new(ErrorKind::Shape, None)
    }
}

impl<C: OptionalMember> Serializer for Event<'_, C> {
    type Ok = ();
    type Error = Error;
    type SerializeSeq = ser::Impossible<(), Error>;
    type SerializeTuple = ser::Impossible<(), Error>;
    type SerializeTupleStruct = ser::Impossible<(), Error>;
    type SerializeTupleVariant = ser::Impossible<(), Error>;
    type SerializeMap = ser::Impossible<(), Error>;
    type SerializeStruct = ser::Impossible<(), Error>;
    type SerializeStructVariant = ser::Impossible<(), Error>;

    fn serialize_none(self) -> Result<(), Error> {
        self.0.none()
    }
    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<(), Error> {
        self.0.some(value)
    }
    fn serialize_bytes(self, _: &[u8]) -> Result<(), Error> {
        Err(Self::refuse())
    }
    reject_events!();
}
