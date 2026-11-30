//! Bounded serde events written through the shared CBOR head grammar.

use serde_core::Serialize;
use serde_core::ser::{
    self, SerializeMap, SerializeSeq, SerializeStruct, SerializeStructVariant, SerializeTuple, SerializeTupleStruct,
    SerializeTupleVariant,
};

use crate::frame::{Account, Frame};
use crate::grammar::write_head_with;
use crate::profile::{CodecProfile, Error, ErrorKind, EventKind, Layout, Limits, Mode, Profile, Repr};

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
    profile: Profile,
    kind_pending: bool,
    plans: &'s [Frame],
    next_plan: usize,
}

struct WordOnly<'w, 'a, 's> {
    writer: &'w mut Encoder<'a, 's>,
    seen: &'w mut bool,
}

impl WordOnly<'_, '_, '_> {
    fn refuse() -> Error {
        Error::new(ErrorKind::Shape, None)
    }
}

impl ser::Serializer for WordOnly<'_, '_, '_> {
    type Ok = ();
    type Error = Error;
    type SerializeSeq = ser::Impossible<(), Error>;
    type SerializeTuple = ser::Impossible<(), Error>;
    type SerializeTupleStruct = ser::Impossible<(), Error>;
    type SerializeTupleVariant = ser::Impossible<(), Error>;
    type SerializeMap = ser::Impossible<(), Error>;
    type SerializeStruct = ser::Impossible<(), Error>;
    type SerializeStructVariant = ser::Impossible<(), Error>;

    fn serialize_bytes(self, value: &[u8]) -> Result<(), Error> {
        if value.len() != 32 {
            return Err(Self::refuse());
        }
        ser::Serializer::serialize_bytes(self.writer, value)?;
        *self.seen = true;
        Ok(())
    }
    fn serialize_none(self) -> Result<(), Error> {
        Err(Self::refuse())
    }
    fn serialize_some<T: Serialize + ?Sized>(self, _: &T) -> Result<(), Error> {
        Err(Self::refuse())
    }
    crate::option_event::reject_events!();
}

impl<'a, 's> Encoder<'a, 's> {
    fn check_kind(&mut self, kind: EventKind) -> Result<(), Error> {
        if !self.profile.layout().admits(kind) {
            return Err(self.account.fail(ErrorKind::Shape, None));
        }
        if self.kind_pending {
            self.profile.validate_local(&mut self.account, None)?;
            self.kind_pending = false;
        }
        Ok(())
    }

    fn child<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        value.serialize(&mut *self).inspect_err(|error| {
            self.account.failure.get_or_insert(error.kind());
        })
    }

    fn child_profile<T: Serialize + ?Sized>(&mut self, value: &T, child: Profile) -> Result<(), Error> {
        let next = self.profile.descend(child).map_err(|kind| self.account.fail(kind, None))?;
        let previous = std::mem::replace(&mut self.profile, next);
        let pending = std::mem::replace(&mut self.kind_pending, true);
        let result = self.child(value);
        self.profile = previous;
        self.kind_pending = pending;
        result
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
        let layout = *self.profile.layout();
        self.begin_layout(major, count, is_map, layout)
    }

    fn begin_layout<'w>(
        &'w mut self,
        major: u8,
        mut count: Option<usize>,
        is_map: bool,
        layout: Layout,
    ) -> Result<Compound<'w, 'a, 's>, Error> {
        let source_expected = count;
        if matches!(layout, Layout::Struct(_)) && self.profile.none_policy() == crate::NonePolicy::Omit {
            count = self
                .plans
                .get(self.next_plan)
                .and_then(|frame| frame.expected)
                .ok_or_else(|| self.account.fail(ErrorKind::Shape, None))
                .map(Some)?;
            self.next_plan = self
                .next_plan
                .checked_add(1)
                .ok_or_else(|| self.account.fail(ErrorKind::Overflow, None))?;
        }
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
            layout,
            omitted: false,
            source_expected,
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

    fn variant_layout(&mut self, index: u32, name: &'static str) -> Result<Option<&'static Layout>, Error> {
        if let Layout::Enum(variants) = self.profile.layout() {
            for variant in *variants {
                self.account.count(1, None)?;
                if variant.index() == index && variant.serde_name() == name {
                    return Ok(Some(variant.payload()));
                }
            }
            Err(self.account.fail(ErrorKind::Shape, None))
        } else {
            Ok(None)
        }
    }
}

/// Serialize one value into caller-owned storage, returning only a completed prefix length.
///
/// On refusal or unwinding, the prefix written by this call is cleared. Bytes after
/// that prefix are never touched. The caller supplies every bound and frame slot.
/// A declared struct with omitted members needs a count pass and is refused,
/// with any written prefix cleared; use `to_profiled_slice` or `to_vec`.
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
    if profile.none_policy() == crate::NonePolicy::Omit && matches!(profile.layout(), Layout::Struct(_)) {
        return Err(Error::new(ErrorKind::Shape, None));
    }
    write_with_plan(value, *profile, out, scratch, &[], limits, None)
}

fn write_with_plan<T: Serialize + ?Sized>(
    value: &T,
    profile: Profile,
    out: &mut [u8],
    scratch: &mut [Frame],
    plans: &[Frame],
    limits: Limits,
    plan: Option<(usize, usize)>,
) -> Result<usize, Error> {
    let mut account = Account::new(limits);
    account.work = plan.map_or(0, |(_, work)| work);
    let mut writer = Encoder {
        output: Output {
            bytes: out,
            written: 0,
            armed: true,
        },
        frames: scratch,
        account,
        profile,
        kind_pending: true,
        plans,
        next_plan: 0,
    };
    let result = value.serialize(&mut writer);
    if let Some(kind) = writer.account.failure {
        return Err(Error::new(kind, None));
    }
    result?;
    writer.account.finish()?;
    if writer.next_plan != plans.len() || plan.is_some_and(|(bytes, _)| bytes != writer.output.written) {
        return Err(writer.account.fail(ErrorKind::Shape, None));
    }
    let written = writer.output.written;
    writer.output.armed = false;
    Ok(written)
}

/// Write a type through its immutable profile metadata into caller-owned storage.
///
/// One work limit covers both the count and emission passes; for a pure value
/// this can require about twice the work of the single-pass raw `to_slice`.
/// Item, byte and depth bounds apply separately to each pass.
///
/// # Errors
/// Refuses the same byte, shape and resource failures as `to_slice`, including
/// an explicitly general child beneath a canonical parent.
///
/// # Panics
/// A panic in a caller's `Serialize` implementation propagates after prefix cleanup.
pub fn to_profiled_slice<T: Serialize + CodecProfile + ?Sized>(
    value: &T,
    out: &mut [u8],
    scratch: &mut [Frame],
    limits: Limits,
) -> Result<usize, Error> {
    let plan = crate::count::count(value, T::PROFILE, scratch, limits)?;
    if plan.frame_slots() > scratch.len() {
        return Err(Error::new(ErrorKind::Scratch, None));
    }
    let (plans, frames) = scratch.split_at_mut(plan.plan_slots);
    write_with_plan(
        value,
        T::PROFILE,
        out,
        frames,
        plans,
        limits,
        Some((plan.output_bytes(), plan.work_used)),
    )
}

/// Count a pure typed traversal without publishing output or demanding references.
///
/// The plan promises neither duplicate freedom nor success of a later write.
///
/// # Errors
/// Refuses unsupported events, inconsistent counts, exhausted bounds, or
/// failure to reserve bounded plan storage.
#[doc(hidden)]
pub fn encoded_profiled_len<T: Serialize + CodecProfile + ?Sized>(value: &T, limits: Limits) -> Result<crate::LengthPlan, Error> {
    crate::count::length(value, T::PROFILE, limits)
}

/// Serialize a raw explicit profile into fallibly reserved owned storage.
///
/// One work limit covers counting and emission together, while item, byte and
/// depth bounds apply to each pass. A pure value can need about twice the
/// work of the single-pass raw `to_slice`.
///
/// # Errors
/// Refuses unsupported events, inconsistent counts, exhausted bounds or an
/// allocation request that cannot be satisfied.
///
/// # Panics
/// A panic in a caller's `Serialize` implementation propagates after cleanup.
#[cfg(feature = "alloc")]
pub fn to_vec<T: Serialize + ?Sized>(value: &T, profile: &Profile, limits: Limits) -> Result<Vec<u8>, Error> {
    let (plan, plans) = crate::count::owned(value, *profile, limits)?;
    let mut out = Vec::new();
    out.try_reserve_exact(plan.output_bytes())
        .map_err(|_| Error::new(ErrorKind::Output, None))?;
    out.resize(plan.output_bytes(), 0);
    let frame_count = plan
        .frame_slots()
        .checked_sub(plan.plan_slots)
        .ok_or_else(|| Error::new(ErrorKind::Overflow, None))?;
    let mut frames = Vec::new();
    frames
        .try_reserve_exact(frame_count)
        .map_err(|_| Error::new(ErrorKind::Output, None))?;
    frames.resize(frame_count, Frame::empty());
    let written = write_with_plan(
        value,
        *profile,
        &mut out,
        &mut frames,
        &plans,
        limits,
        Some((plan.output_bytes(), plan.work_used)),
    )?;
    out.truncate(written);
    Ok(out)
}

struct Compound<'w, 'a, 's> {
    writer: &'w mut Encoder<'a, 's>,
    index: usize,
    is_map: bool,
    indefinite: bool,
    outer: Option<usize>,
    layout: Layout,
    omitted: bool,
    source_expected: Option<usize>,
}

struct WriterOptional<'c, 'w, 'a, 's> {
    compound: &'c mut Compound<'w, 'a, 's>,
    key: crate::Key,
    child: crate::ChildProfile,
}

impl crate::option_event::OptionalMember for WriterOptional<'_, '_, '_, '_> {
    fn none(&mut self) -> Result<(), Error> {
        let frame = &mut self.compound.writer.frames[self.compound.index];
        frame.direct = frame
            .direct
            .checked_add(1)
            .ok_or_else(|| self.compound.writer.account.fail(ErrorKind::Overflow, None))?;
        self.compound.omitted = true;
        Ok(())
    }

    fn some<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        let frame = &mut self.compound.writer.frames[self.compound.index];
        frame.direct = frame
            .direct
            .checked_add(1)
            .ok_or_else(|| self.compound.writer.account.fail(ErrorKind::Overflow, None))?;
        if !self.compound.is_map && self.compound.omitted {
            return Err(self.compound.writer.account.fail(ErrorKind::Shape, None));
        }
        if self.compound.is_map {
            self.compound.key(&self.key)?;
        }
        self.compound.writer.child_profile(value, (self.child)())?;
        if self.compound.is_map {
            self.compound.writer.frames[self.compound.index].pending = false;
        }
        self.compound.element_count()
    }
}

impl Compound<'_, '_, '_> {
    fn element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        let at = if matches!(self.layout, Layout::Struct(_)) {
            self.writer.frames[self.index].direct
        } else {
            self.writer.frames[self.index].seen
        };
        let child = match self.layout {
            Layout::Sequence(child) => Some(child()),
            Layout::Tuple(children) => Some(children
                .get(at)
                .ok_or_else(|| self.writer.account.fail(ErrorKind::Shape, None))?(
            )),
            Layout::Struct(members) => Some(members
                .get(at)
                .ok_or_else(|| self.writer.account.fail(ErrorKind::Shape, None))?
                .child()()),
            Layout::Option(child) if at == 1 => Some(child()),
            Layout::Option(_) | Layout::Dynamic => None,
            _ => return Err(self.writer.account.fail(ErrorKind::Shape, None)),
        };
        // The option marker and declared variant index are internal scalar words, not
        // events sent by the profiled value.
        let marker = at == 0
            && (matches!(self.layout, Layout::Option(_))
                || (matches!(self.layout, Layout::Dynamic) && matches!(self.writer.profile.layout(), Layout::Enum(_))));
        if marker {
            self.writer.child_profile(value, Profile::inherited(&Layout::Scalar))?;
        } else if let Some(child) = child {
            self.writer.child_profile(value, child)?;
        } else {
            self.writer.child(value)?;
        }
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
        if let Layout::Map { key, .. } = self.layout {
            self.writer.child_profile(value, key())?;
        } else if matches!(self.layout, Layout::Struct(_)) {
            // A declared member key is an internal scalar, not a struct event.
            self.writer.child_profile(value, Profile::inherited(&Layout::Scalar))?;
        } else {
            self.writer.child(value)?;
        }
        self.writer.key_complete(self.index, start)
    }

    fn map_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        if !self.writer.frames[self.index].pending {
            return Err(self.writer.account.fail(ErrorKind::Shape, None));
        }
        match self.layout {
            Layout::Map { value: child, .. } => self.writer.child_profile(value, child())?,
            Layout::Struct(members) => {
                let at = self.writer.frames[self.index].direct;
                let member = members
                    .get(at)
                    .ok_or_else(|| self.writer.account.fail(ErrorKind::Shape, None))?;
                self.writer.child_profile(value, member.child()())?;
            }
            _ => self.writer.child(value)?,
        }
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
        if let Layout::Struct(members) = self.layout
            && (self.writer.frames[self.index].direct != members.len() || self.source_expected != Some(members.len()))
        {
            return Err(self.writer.account.fail(ErrorKind::Shape, None));
        }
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
        if let Layout::Struct(members) = self.layout {
            let at = self.writer.frames[self.index].direct;
            let member = members
                .get(at)
                .ok_or_else(|| self.writer.account.fail(ErrorKind::Shape, None))?;
            if member.serde_name() != key {
                return Err(self.writer.account.fail(ErrorKind::Shape, None));
            }
            if self.writer.profile.none_policy() == crate::NonePolicy::Omit
                && let Layout::Option(inner) = member.child()().layout()
            {
                let mut event = WriterOptional {
                    compound: self,
                    key: member.key(),
                    child: *inner,
                };
                return value.serialize(crate::option_event::Event(&mut event));
            }
            if !self.is_map && self.omitted {
                return Err(self.writer.account.fail(ErrorKind::Shape, None));
            }
            if self.is_map {
                self.key(&member.key())?;
                self.map_value(value)?;
            } else {
                self.element(value)?;
            }
            self.writer.frames[self.index].direct = self.writer.frames[self.index]
                .direct
                .checked_add(1)
                .ok_or_else(|| self.writer.account.fail(ErrorKind::Overflow, None))?;
            Ok(())
        } else if self.is_map {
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
    fn serialize_field<T: Serialize + ?Sized>(&mut self, key: &'static str, value: &T) -> Result<(), Error> {
        SerializeStruct::serialize_field(self, key, value)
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
        self.check_kind(EventKind::Scalar)?;
        self.scalar(&[if value { 0xf5 } else { 0xf4 }])
    }
    fn serialize_u8(self, value: u8) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
        self.unsigned(u64::from(value))
    }
    fn serialize_u16(self, value: u16) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
        self.unsigned(u64::from(value))
    }
    fn serialize_u32(self, value: u32) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
        self.unsigned(u64::from(value))
    }
    fn serialize_u64(self, value: u64) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
        self.unsigned(value)
    }
    fn serialize_u128(self, value: u128) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
        let value = u64::try_from(value).map_err(|_| self.account.fail(ErrorKind::Unsupported, None))?;
        self.unsigned(value)
    }
    fn serialize_i8(self, value: i8) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
        self.serialize_i64(i64::from(value))
    }
    fn serialize_i16(self, value: i16) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
        self.serialize_i64(i64::from(value))
    }
    fn serialize_i32(self, value: i32) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
        self.serialize_i64(i64::from(value))
    }
    fn serialize_i64(self, value: i64) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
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
        self.check_kind(EventKind::Scalar)?;
        let value = i64::try_from(value).map_err(|_| self.account.fail(ErrorKind::Unsupported, None))?;
        self.serialize_i64(value)
    }
    fn serialize_f32(self, value: f32) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
        self.serialize_f64(f64::from(value))
    }
    fn serialize_f64(self, value: f64) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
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
        self.check_kind(EventKind::Scalar)?;
        self.item()?;
        let len = u64::try_from(value.len()).map_err(|_| self.account.fail(ErrorKind::Overflow, None))?;
        self.head(3, len)?;
        self.write(value.as_bytes())
    }
    fn serialize_bytes(self, value: &[u8]) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
        self.item()?;
        let len = u64::try_from(value.len()).map_err(|_| self.account.fail(ErrorKind::Overflow, None))?;
        self.head(2, len)?;
        self.write(value)
    }
    fn serialize_none(self) -> Result<(), Error> {
        self.check_kind(EventKind::Option)?;
        let mut compound = self.begin(4, Some(1), false)?;
        compound.element(&0u8)?;
        compound.end()
    }
    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<(), Error> {
        self.check_kind(EventKind::Option)?;
        let mut compound = self.begin(4, Some(2), false)?;
        compound.element(&1u8)?;
        compound.element(value)?;
        compound.end()
    }
    fn serialize_unit(self) -> Result<(), Error> {
        self.check_kind(EventKind::Unit)?;
        self.scalar(&[0xf6])
    }
    fn serialize_unit_struct(self, _: &'static str) -> Result<(), Error> {
        self.check_kind(EventKind::Unit)?;
        self.serialize_unit()
    }
    fn serialize_unit_variant(self, _: &'static str, index: u32, name: &'static str) -> Result<(), Error> {
        self.check_kind(EventKind::UnitVariant)?;
        if let Some(payload) = self.variant_layout(index, name)?
            && !matches!(payload, Layout::Unit)
        {
            return Err(self.account.fail(ErrorKind::Shape, None));
        }
        let mut compound = self.begin(4, Some(1), false)?;
        compound.layout = Layout::Dynamic;
        compound.element(&index)?;
        compound.end()
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(self, name: &'static str, value: &T) -> Result<(), Error> {
        self.check_kind(if name == crate::reference::REFERENCE_NAME {
            EventKind::Reference
        } else {
            EventKind::Newtype
        })?;
        if name == crate::reference::REFERENCE_NAME {
            let mut seen = false;
            value.serialize(WordOnly {
                writer: self,
                seen: &mut seen,
            })?;
            if !seen {
                return Err(self.account.fail(ErrorKind::Shape, None));
            }
            return Ok(());
        }
        if let Layout::Newtype(child) = self.profile.layout() {
            self.child_profile(value, child())
        } else {
            value.serialize(self)
        }
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        index: u32,
        variant_name: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        self.check_kind(EventKind::NewtypeVariant)?;
        let payload = self.variant_layout(index, variant_name)?;
        if payload.is_some_and(|layout| !matches!(layout, Layout::Newtype(_))) {
            return Err(self.account.fail(ErrorKind::Shape, None));
        }
        let mut compound = self.begin(4, Some(2), false)?;
        compound.layout = Layout::Dynamic;
        compound.element(&index)?;
        if let Some(Layout::Newtype(child)) = payload {
            compound.writer.child_profile(value, child())?;
            compound.element_count()?;
        } else {
            compound.element(value)?;
        }
        compound.end()
    }
    fn serialize_seq(self, len: Option<usize>) -> Result<Self::SerializeSeq, Error> {
        self.check_kind(EventKind::Sequence)?;
        self.begin(4, len, false)
    }
    fn serialize_tuple(self, len: usize) -> Result<Self::SerializeTuple, Error> {
        self.check_kind(EventKind::Tuple)?;
        self.begin(4, Some(len), false)
    }
    fn serialize_tuple_struct(self, _: &'static str, len: usize) -> Result<Self::SerializeTupleStruct, Error> {
        self.check_kind(EventKind::TupleStruct)?;
        self.begin(4, Some(len), false)
    }
    fn serialize_tuple_variant(
        self,
        _: &'static str,
        index: u32,
        variant_name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleVariant, Error> {
        self.check_kind(EventKind::TupleVariant)?;
        let payload = self.variant_layout(index, variant_name)?;
        if payload.is_some_and(|layout| !matches!(layout, Layout::Tuple(_))) {
            return Err(self.account.fail(ErrorKind::Shape, None));
        }
        let mut outer = self.begin(4, Some(2), false)?;
        outer.layout = Layout::Dynamic;
        outer.element(&index)?;
        outer.element_count()?;
        let outer_index = outer.index;
        let inner_layout = payload.copied().unwrap_or(Layout::Dynamic);
        let mut inner = outer.writer.begin_layout(4, Some(len), false, inner_layout)?;
        inner.outer = Some(outer_index);
        Ok(inner)
    }
    fn serialize_map(self, len: Option<usize>) -> Result<Self::SerializeMap, Error> {
        self.check_kind(EventKind::Map)?;
        self.begin(5, len, true)
    }
    fn serialize_struct(self, _: &'static str, len: usize) -> Result<Self::SerializeStruct, Error> {
        self.check_kind(EventKind::Struct)?;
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
        variant_name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeStructVariant, Error> {
        self.check_kind(EventKind::StructVariant)?;
        let payload = self.variant_layout(index, variant_name)?;
        if payload.is_some_and(|layout| !matches!(layout, Layout::Struct(_))) {
            return Err(self.account.fail(ErrorKind::Shape, None));
        }
        let mut outer = self.begin(4, Some(2), false)?;
        outer.layout = Layout::Dynamic;
        outer.element(&index)?;
        outer.element_count()?;
        let outer_index = outer.index;
        let inner_layout = payload.copied().unwrap_or(Layout::Dynamic);
        let mut inner = outer.writer.begin_layout(4, Some(len), false, inner_layout)?;
        inner.outer = Some(outer_index);
        Ok(inner)
    }
    fn collect_str<T: std::fmt::Display + ?Sized>(self, _: &T) -> Result<(), Error> {
        Err(self.account.fail(ErrorKind::Unsupported, None))
    }
}
