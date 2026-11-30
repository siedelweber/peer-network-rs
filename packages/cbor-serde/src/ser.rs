//! Bounded serde events written through the shared CBOR head grammar.

use serde_core::Serialize;
use serde_core::ser::{
    self, SerializeMap, SerializeSeq, SerializeStruct, SerializeStructVariant, SerializeTuple, SerializeTupleStruct,
    SerializeTupleVariant,
};

use crate::frame::{Account, Frame};
use crate::grammar::write_head_with;
use crate::profile::{Error, ErrorKind, Limits, Mode, Profile, Repr};

struct Output<'a> {
    bytes: &'a mut [u8],
    written: usize,
    armed: bool,
}

impl Drop for Output<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.bytes[..self.written].fill(0);
        }
    }
}

struct Encoder<'a, 's> {
    output: Output<'a>,
    frames: &'s mut [Frame],
    account: Account,
    profile: &'s Profile,
}

impl<'a, 's> Encoder<'a, 's> {
    fn child<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        value.serialize(&mut *self).inspect_err(|error| {
            self.account.failure.get_or_insert(error.kind());
        })
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let Some(end) = self.output.written.checked_add(bytes.len()) else {
            return Err(self.account.fail(ErrorKind::Overflow, None));
        };
        if end > self.account.limits.bytes {
            return Err(self.account.fail(ErrorKind::Limit, None));
        }
        if end > self.output.bytes.len() {
            return Err(self.account.fail(ErrorKind::Output, None));
        }
        self.account.count(bytes.len(), None)?;
        self.output.bytes[self.output.written..end].copy_from_slice(bytes);
        self.output.written = end;
        Ok(())
    }

    fn head(&mut self, major: u8, argument: u64) -> Result<(), Error> {
        write_head_with(major, argument, |head| self.write(head))
    }

    fn item(&mut self) -> Result<(), Error> {
        self.account.item(None)
    }

    fn scalar(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.item()?;
        self.write(bytes)
    }

    fn unsigned(&mut self, value: u64) -> Result<(), Error> {
        self.item()?;
        self.head(0, value)
    }

    fn begin<'w>(&'w mut self, major: u8, count: Option<usize>, is_map: bool) -> Result<Compound<'w, 'a, 's>, Error> {
        self.item()?;
        if count.is_none() && self.profile.mode() == Mode::Canonical {
            return Err(self.account.fail(ErrorKind::Shape, None));
        }
        let index = self.account.reserve(1, self.frames.len())?;
        self.frames[index] = Frame::empty();
        self.frames[index].expected = count;
        self.account.enter()?;
        match count {
            Some(count) => {
                let count = u64::try_from(count).map_err(|_| self.account.fail(ErrorKind::Overflow, None))?;
                self.head(major, count)?;
            }
            None => self.write(&[(major << 5) | 31])?,
        }
        Ok(Compound {
            writer: self,
            index,
            is_map,
            indefinite: count.is_none(),
            outer: None,
        })
    }

    fn finish_frame(&mut self, index: usize, is_map: bool, indefinite: bool) -> Result<(), Error> {
        let frame = self.frames[index];
        if frame.pending || frame.expected.is_some_and(|expected| expected != frame.seen) {
            self.account.counts_agree = false;
            return Err(self.account.fail(ErrorKind::Shape, None));
        }
        if is_map && frame.pending {
            return Err(self.account.fail(ErrorKind::Shape, None));
        }
        if indefinite {
            self.write(&[0xff])?;
        }
        self.account.used = index;
        self.account.leave()?;
        Ok(())
    }

    fn key_complete(&mut self, index: usize, start: usize) -> Result<(), Error> {
        let end = self.output.written;
        if self.profile.mode() == Mode::Canonical {
            if let Some((from, to)) = self.frames[index].prior {
                match self.output.bytes[from..to].cmp(&self.output.bytes[start..end]) {
                    std::cmp::Ordering::Less => {}
                    std::cmp::Ordering::Equal => return Err(self.account.fail(ErrorKind::DuplicateKey, None)),
                    std::cmp::Ordering::Greater => return Err(self.account.fail(ErrorKind::Canonical, None)),
                }
            }
        } else {
            for slot in index + 1..self.account.used {
                if let Some((from, to)) = self.frames[slot].key
                    && crate::key::equal(
                        self.output.bytes,
                        (from, to),
                        (start, end),
                        &mut self.frames[self.account.used..],
                        self.account.used,
                        &mut self.account,
                    )?
                {
                    return Err(self.account.fail(ErrorKind::DuplicateKey, None));
                }
            }
            let slot = self.account.reserve(1, self.frames.len())?;
            self.frames[slot] = Frame {
                key: Some((start, end)),
                ..Frame::empty()
            };
        }
        self.frames[index].prior = Some((start, end));
        self.frames[index].pending = true;
        Ok(())
    }
}

/// Serialize one value into caller-owned storage, returning only a completed prefix length.
///
/// On refusal or unwinding, the prefix written by this call is cleared. Bytes after
/// that prefix are never touched. The caller supplies every bound and frame slot.
///
/// # Errors
/// Refuses unsupported events, inconsistent counts, exhausted ceilings or output,
/// and incomplete traversal without publishing a length.
///
/// # Panics
/// A panic in a caller's `Serialize` implementation propagates after prefix cleanup.
pub fn to_slice<T: Serialize + ?Sized>(
    value: &T,
    profile: &Profile,
    out: &mut [u8],
    scratch: &mut [Frame],
    limits: Limits,
) -> Result<usize, Error> {
    let mut writer = Encoder {
        output: Output {
            bytes: out,
            written: 0,
            armed: true,
        },
        frames: scratch,
        account: Account::new(limits),
        profile,
    };
    let result = value.serialize(&mut writer);
    if let Some(kind) = writer.account.failure {
        return Err(Error::new(kind, None));
    }
    result?;
    writer.account.finish()?;
    let written = writer.output.written;
    writer.output.armed = false;
    Ok(written)
}

struct Compound<'w, 'a, 's> {
    writer: &'w mut Encoder<'a, 's>,
    index: usize,
    is_map: bool,
    indefinite: bool,
    outer: Option<usize>,
}

impl Compound<'_, '_, '_> {
    fn element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.writer.child(value)?;
        let Some(next) = self.writer.frames[self.index].seen.checked_add(1) else {
            return Err(self.writer.account.fail(ErrorKind::Overflow, None));
        };
        self.writer.frames[self.index].seen = next;
        Ok(())
    }

    fn key<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        if self.writer.frames[self.index].pending {
            return Err(self.writer.account.fail(ErrorKind::Shape, None));
        }
        let start = self.writer.output.written;
        self.writer.child(value)?;
        self.writer.key_complete(self.index, start)
    }

    fn map_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        if !self.writer.frames[self.index].pending {
            return Err(self.writer.account.fail(ErrorKind::Shape, None));
        }
        self.writer.child(value)?;
        self.writer.frames[self.index].pending = false;
        self.element_count()
    }

    fn element_count(&mut self) -> Result<(), Error> {
        self.writer.frames[self.index].seen = self.writer.frames[self.index]
            .seen
            .checked_add(1)
            .ok_or_else(|| self.writer.account.fail(ErrorKind::Overflow, None))?;
        Ok(())
    }

    fn end(self) -> Result<(), Error> {
        self.writer.finish_frame(self.index, self.is_map, self.indefinite)?;
        if let Some(outer) = self.outer {
            self.writer.finish_frame(outer, false, false)?;
        }
        Ok(())
    }
}

impl SerializeSeq for Compound<'_, '_, '_> {
    type Ok = ();
    type Error = Error;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.element(value)
    }
    fn end(self) -> Result<(), Error> {
        self.end()
    }
}

impl SerializeTuple for Compound<'_, '_, '_> {
    type Ok = ();
    type Error = Error;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.element(value)
    }
    fn end(self) -> Result<(), Error> {
        self.end()
    }
}

impl SerializeTupleStruct for Compound<'_, '_, '_> {
    type Ok = ();
    type Error = Error;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.element(value)
    }
    fn end(self) -> Result<(), Error> {
        self.end()
    }
}

impl SerializeTupleVariant for Compound<'_, '_, '_> {
    type Ok = ();
    type Error = Error;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.element(value)
    }
    fn end(self) -> Result<(), Error> {
        self.end()
    }
}

impl SerializeMap for Compound<'_, '_, '_> {
    type Ok = ();
    type Error = Error;
    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), Error> {
        self.key(key)
    }
    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.map_value(value)
    }
    fn end(self) -> Result<(), Error> {
        self.end()
    }
}

impl SerializeStruct for Compound<'_, '_, '_> {
    type Ok = ();
    type Error = Error;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, key: &'static str, value: &T) -> Result<(), Error> {
        if self.is_map {
            self.key(key)?;
            self.map_value(value)
        } else {
            self.element(value)
        }
    }
    fn end(self) -> Result<(), Error> {
        self.end()
    }
}

impl SerializeStructVariant for Compound<'_, '_, '_> {
    type Ok = ();
    type Error = Error;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, _: &'static str, value: &T) -> Result<(), Error> {
        self.element(value)
    }
    fn end(self) -> Result<(), Error> {
        self.end()
    }
}

impl<'w, 'a, 's> ser::Serializer for &'w mut Encoder<'a, 's> {
    type Ok = ();
    type Error = Error;
    type SerializeSeq = Compound<'w, 'a, 's>;
    type SerializeTuple = Compound<'w, 'a, 's>;
    type SerializeTupleStruct = Compound<'w, 'a, 's>;
    type SerializeTupleVariant = Compound<'w, 'a, 's>;
    type SerializeMap = Compound<'w, 'a, 's>;
    type SerializeStruct = Compound<'w, 'a, 's>;
    type SerializeStructVariant = Compound<'w, 'a, 's>;

    fn serialize_bool(self, value: bool) -> Result<(), Error> {
        self.scalar(&[if value { 0xf5 } else { 0xf4 }])
    }
    fn serialize_u8(self, value: u8) -> Result<(), Error> {
        self.unsigned(u64::from(value))
    }
    fn serialize_u16(self, value: u16) -> Result<(), Error> {
        self.unsigned(u64::from(value))
    }
    fn serialize_u32(self, value: u32) -> Result<(), Error> {
        self.unsigned(u64::from(value))
    }
    fn serialize_u64(self, value: u64) -> Result<(), Error> {
        self.unsigned(value)
    }
    fn serialize_u128(self, value: u128) -> Result<(), Error> {
        let value = u64::try_from(value).map_err(|_| self.account.fail(ErrorKind::Unsupported, None))?;
        self.unsigned(value)
    }
    fn serialize_i8(self, value: i8) -> Result<(), Error> {
        self.serialize_i64(i64::from(value))
    }
    fn serialize_i16(self, value: i16) -> Result<(), Error> {
        self.serialize_i64(i64::from(value))
    }
    fn serialize_i32(self, value: i32) -> Result<(), Error> {
        self.serialize_i64(i64::from(value))
    }
    fn serialize_i64(self, value: i64) -> Result<(), Error> {
        if self.profile.mode() == Mode::Canonical {
            return Err(self.account.fail(ErrorKind::Unsupported, None));
        }
        self.item()?;
        if value >= 0 {
            self.head(0, value.unsigned_abs())
        } else {
            self.head(1, value.unsigned_abs() - 1)
        }
    }
    fn serialize_i128(self, value: i128) -> Result<(), Error> {
        let value = i64::try_from(value).map_err(|_| self.account.fail(ErrorKind::Unsupported, None))?;
        self.serialize_i64(value)
    }
    fn serialize_f32(self, value: f32) -> Result<(), Error> {
        self.serialize_f64(f64::from(value))
    }
    fn serialize_f64(self, value: f64) -> Result<(), Error> {
        if self.profile.mode() == Mode::Canonical || !value.is_finite() {
            return Err(self.account.fail(ErrorKind::Unsupported, None));
        }
        let reduced = crate::scalar::reduce_f64(value).ok_or_else(|| self.account.fail(ErrorKind::Unsupported, None))?;
        self.item()?;
        match reduced {
            crate::scalar::ReducedFloat::Half(bits) => {
                self.write(&[0xf9])?;
                self.write(&bits.to_be_bytes())
            }
            crate::scalar::ReducedFloat::Single(bits) => {
                self.write(&[0xfa])?;
                self.write(&bits.to_be_bytes())
            }
            crate::scalar::ReducedFloat::Double(bits) => {
                self.write(&[0xfb])?;
                self.write(&bits.to_be_bytes())
            }
        }
    }
    fn serialize_char(self, _: char) -> Result<(), Error> {
        Err(self.account.fail(ErrorKind::Unsupported, None))
    }
    fn serialize_str(self, value: &str) -> Result<(), Error> {
        self.item()?;
        let len = u64::try_from(value.len()).map_err(|_| self.account.fail(ErrorKind::Overflow, None))?;
        self.head(3, len)?;
        self.write(value.as_bytes())
    }
    fn serialize_bytes(self, value: &[u8]) -> Result<(), Error> {
        self.item()?;
        let len = u64::try_from(value.len()).map_err(|_| self.account.fail(ErrorKind::Overflow, None))?;
        self.head(2, len)?;
        self.write(value)
    }
    fn serialize_none(self) -> Result<(), Error> {
        let mut compound = self.begin(4, Some(1), false)?;
        compound.element(&0u8)?;
        compound.end()
    }
    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<(), Error> {
        let mut compound = self.begin(4, Some(2), false)?;
        compound.element(&1u8)?;
        compound.element(value)?;
        compound.end()
    }
    fn serialize_unit(self) -> Result<(), Error> {
        self.scalar(&[0xf6])
    }
    fn serialize_unit_struct(self, _: &'static str) -> Result<(), Error> {
        self.serialize_unit()
    }
    fn serialize_unit_variant(self, _: &'static str, index: u32, _: &'static str) -> Result<(), Error> {
        let mut compound = self.begin(4, Some(1), false)?;
        compound.element(&index)?;
        compound.end()
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(self, _: &'static str, value: &T) -> Result<(), Error> {
        value.serialize(self)
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        index: u32,
        _: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        let mut compound = self.begin(4, Some(2), false)?;
        compound.element(&index)?;
        compound.element(value)?;
        compound.end()
    }
    fn serialize_seq(self, len: Option<usize>) -> Result<Self::SerializeSeq, Error> {
        self.begin(4, len, false)
    }
    fn serialize_tuple(self, len: usize) -> Result<Self::SerializeTuple, Error> {
        self.begin(4, Some(len), false)
    }
    fn serialize_tuple_struct(self, _: &'static str, len: usize) -> Result<Self::SerializeTupleStruct, Error> {
        self.begin(4, Some(len), false)
    }
    fn serialize_tuple_variant(
        self,
        _: &'static str,
        index: u32,
        _: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleVariant, Error> {
        let mut outer = self.begin(4, Some(2), false)?;
        outer.element(&index)?;
        outer.element_count()?;
        let outer_index = outer.index;
        let mut inner = outer.writer.begin(4, Some(len), false)?;
        inner.outer = Some(outer_index);
        Ok(inner)
    }
    fn serialize_map(self, len: Option<usize>) -> Result<Self::SerializeMap, Error> {
        self.begin(5, len, true)
    }
    fn serialize_struct(self, _: &'static str, len: usize) -> Result<Self::SerializeStruct, Error> {
        if self.profile.repr() == Repr::Map {
            self.begin(5, Some(len), true)
        } else {
            self.begin(4, Some(len), false)
        }
    }
    fn serialize_struct_variant(
        self,
        _: &'static str,
        index: u32,
        _: &'static str,
        len: usize,
    ) -> Result<Self::SerializeStructVariant, Error> {
        let mut outer = self.begin(4, Some(2), false)?;
        outer.element(&index)?;
        outer.element_count()?;
        let outer_index = outer.index;
        let mut inner = outer.writer.begin(4, Some(len), false)?;
        inner.outer = Some(outer_index);
        Ok(inner)
    }
    fn collect_str<T: std::fmt::Display + ?Sized>(self, _: &T) -> Result<(), Error> {
        Err(self.account.fail(ErrorKind::Unsupported, None))
    }
}
