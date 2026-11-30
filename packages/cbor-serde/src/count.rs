//! Bounded byte and frame counting over the same serde events as emission.

use serde_core::Serialize;
use serde_core::ser::{
    self, SerializeMap, SerializeSeq, SerializeStruct, SerializeStructVariant, SerializeTuple, SerializeTupleStruct,
    SerializeTupleVariant,
};

use crate::frame::{Account, Frame};
use crate::grammar::write_head_with;
use crate::profile::{Error, ErrorKind, EventKind, Layout, Limits, Mode, Profile, Repr};

/// A conditional size and peak-frame plan for one pure typed traversal.
///
/// A plan proves neither duplicate freedom nor publication. An independently
/// completed writer checks its actual events and may refuse a changed value.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct LengthPlan {
    output_bytes: usize,
    frame_slots: usize,
    pub(crate) plan_slots: usize,
    pub(crate) work_used: usize,
}

impl LengthPlan {
    /// Bytes a later successful emission writes for the same pure traversal.
    #[must_use]
    pub const fn output_bytes(&self) -> usize {
        self.output_bytes
    }
    /// Maximum simultaneous caller frame slots for that emission.
    #[must_use]
    pub const fn frame_slots(&self) -> usize {
        self.frame_slots
    }
}

enum PlanStorage<'a> {
    Borrowed(&'a mut [Frame]),
    #[cfg(feature = "alloc")]
    Owned(Vec<Frame>, usize),
    Counting,
}

impl PlanStorage<'_> {
    fn reserve_slot(&mut self, index: usize) -> Result<(), ErrorKind> {
        match self {
            Self::Borrowed(frames) => {
                let slot = frames.get_mut(index).ok_or(ErrorKind::Scratch)?;
                *slot = Frame::empty();
            }
            #[cfg(feature = "alloc")]
            Self::Owned(frames, limit) => {
                if frames.len() == frames.capacity() {
                    let target = frames.capacity().saturating_mul(2).max(1).min(*limit);
                    frames
                        .try_reserve_exact(target.saturating_sub(frames.len()))
                        .map_err(|_| ErrorKind::Output)?;
                }
                frames.push(Frame::empty());
            }
            Self::Counting => {}
        }
        Ok(())
    }

    fn set_count(&mut self, index: usize, count: usize) {
        match self {
            Self::Borrowed(frames) => frames[index].expected = Some(count),
            #[cfg(feature = "alloc")]
            Self::Owned(frames, _) => frames[index].expected = Some(count),
            Self::Counting => {}
        }
    }
}

struct Counter<'a> {
    storage: PlanStorage<'a>,
    plans: usize,
    account: Account,
    profile: Profile,
    kind_pending: bool,
    bytes: usize,
    active: usize,
    peak: usize,
}

impl<'a> Counter<'a> {
    fn check_kind(&mut self, kind: EventKind) -> Result<(), Error> {
        if !self.profile.layout().admits(kind) {
            return Err(self.fail(ErrorKind::Shape));
        }
        if self.kind_pending {
            self.profile.validate_local(&mut self.account, None)?;
            self.kind_pending = false;
        }
        Ok(())
    }

    fn fail(&mut self, kind: ErrorKind) -> Error {
        self.account.fail(kind, None)
    }

    fn write(&mut self, amount: usize) -> Result<(), Error> {
        let next = self.bytes.checked_add(amount).ok_or_else(|| self.fail(ErrorKind::Overflow))?;
        if next > self.account.limits.bytes {
            return Err(self.fail(ErrorKind::Limit));
        }
        self.account.count(amount, None)?;
        self.bytes = next;
        Ok(())
    }

    fn head(&mut self, major: u8, argument: u64) -> Result<(), Error> {
        write_head_with(major, argument, |head| self.write(head.len()))
    }

    fn item(&mut self) -> Result<(), Error> {
        self.account.item(None)
    }

    fn open(&mut self) -> Result<(), Error> {
        self.account.enter()?;
        self.active = self.active.checked_add(1).ok_or_else(|| self.fail(ErrorKind::Overflow))?;
        self.peak = self.peak.max(self.active);
        Ok(())
    }

    fn close(&mut self, slots: usize) -> Result<(), Error> {
        self.account.leave()?;
        self.active = self.active.checked_sub(slots).ok_or_else(|| self.fail(ErrorKind::Overflow))?;
        Ok(())
    }

    fn child<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        value.serialize(&mut *self).inspect_err(|error| {
            self.account.failure.get_or_insert(error.kind());
        })
    }

    fn child_profile<T: Serialize + ?Sized>(&mut self, value: &T, profile: Profile) -> Result<(), Error> {
        let next = self.profile.descend(profile).map_err(|kind| self.fail(kind))?;
        let old = std::mem::replace(&mut self.profile, next);
        let pending = std::mem::replace(&mut self.kind_pending, true);
        let result = self.child(value);
        self.profile = old;
        self.kind_pending = pending;
        result
    }

    fn begin<'w>(&'w mut self, major: u8, expected: Option<usize>, is_map: bool) -> Result<Compound<'w, 'a>, Error> {
        let layout = *self.profile.layout();
        self.begin_layout(major, expected, is_map, layout)
    }

    fn begin_layout<'w>(
        &'w mut self,
        major: u8,
        expected: Option<usize>,
        is_map: bool,
        layout: Layout,
    ) -> Result<Compound<'w, 'a>, Error> {
        self.item()?;
        if expected.is_none() && self.profile.mode() == Mode::Canonical {
            return Err(self.fail(ErrorKind::Shape));
        }
        let plan_index = if matches!(layout, Layout::Struct(_)) && self.profile.none_policy() == crate::NonePolicy::Omit {
            let index = self.plans;
            self.plans = self.plans.checked_add(1).ok_or_else(|| self.fail(ErrorKind::Overflow))?;
            if self.plans > self.account.limits.scratch {
                return Err(self.fail(ErrorKind::Scratch));
            }
            self.storage.reserve_slot(index).map_err(|kind| self.fail(kind))?;
            Some(index)
        } else {
            None
        };
        self.open()?;
        Ok(Compound {
            counter: self,
            major,
            expected,
            is_map,
            seen: 0,
            source_seen: 0,
            pending: false,
            omitted: false,
            key_slots: 0,
            layout,
            plan_index,
            outer: 0,
        })
    }

    fn variant_layout(&mut self, index: u32, name: &'static str) -> Result<Option<&'static Layout>, Error> {
        if let Layout::Enum(variants) = self.profile.layout() {
            for variant in *variants {
                self.account.count(1, None)?;
                if variant.index() == index && variant.serde_name() == name {
                    return Ok(Some(variant.payload()));
                }
            }
            Err(self.fail(ErrorKind::Shape))
        } else {
            Ok(None)
        }
    }

    fn finish(&mut self) -> Result<LengthPlan, Error> {
        if let Some(kind) = self.account.failure {
            return Err(Error::new(kind, None));
        }
        if self.account.roots != 1 || self.account.open != 0 || !self.account.counts_agree {
            return Err(self.fail(ErrorKind::Shape));
        }
        let frame_slots = self
            .plans
            .checked_add(self.peak)
            .ok_or_else(|| self.fail(ErrorKind::Overflow))?;
        if frame_slots > self.account.limits.scratch {
            return Err(self.fail(ErrorKind::Scratch));
        }
        Ok(LengthPlan {
            output_bytes: self.bytes,
            frame_slots,
            plan_slots: self.plans,
            work_used: self.account.work,
        })
    }
}

/// Count a typed traversal into caller-owned plan slots, without publishing bytes.
fn count_with<T: Serialize + ?Sized>(
    value: &T,
    profile: Profile,
    storage: PlanStorage<'_>,
    limits: Limits,
) -> Result<LengthPlan, Error> {
    let mut counter = Counter {
        storage,
        plans: 0,
        account: Account::new(limits),
        profile,
        kind_pending: true,
        bytes: 0,
        active: 0,
        peak: 0,
    };
    let result = value.serialize(&mut counter);
    if let Some(kind) = counter.account.failure {
        return Err(Error::new(kind, None));
    }
    result?;
    counter.finish()
}

/// Count with caller-owned plan slots.
pub(crate) fn count<T: Serialize + ?Sized>(
    value: &T,
    profile: Profile,
    frames: &mut [Frame],
    limits: Limits,
) -> Result<LengthPlan, Error> {
    count_with(value, profile, PlanStorage::Borrowed(frames), limits)
}

/// Count with fallible, bounded internal plan storage.
pub(crate) fn length<T: Serialize + ?Sized>(value: &T, profile: Profile, limits: Limits) -> Result<LengthPlan, Error> {
    count_with(value, profile, PlanStorage::Counting, limits)
}

/// Count and retain the recorded member counts for an allocating writer.
#[cfg(feature = "alloc")]
pub(crate) fn owned<T: Serialize + ?Sized>(
    value: &T,
    profile: Profile,
    limits: Limits,
) -> Result<(LengthPlan, Vec<Frame>), Error> {
    let mut counter = Counter {
        storage: PlanStorage::Owned(Vec::new(), limits.scratch),
        plans: 0,
        account: Account::new(limits),
        profile,
        kind_pending: true,
        bytes: 0,
        active: 0,
        peak: 0,
    };
    let result = value.serialize(&mut counter);
    if let Some(kind) = counter.account.failure {
        return Err(Error::new(kind, None));
    }
    result?;
    let plan = counter.finish()?;
    // This counter was constructed with Owned storage, and no method replaces its storage kind.
    let PlanStorage::Owned(frames, _) = counter.storage else {
        unreachable!("owned plan storage changed kind")
    };
    Ok((plan, frames))
}

struct Compound<'w, 'a> {
    counter: &'w mut Counter<'a>,
    major: u8,
    expected: Option<usize>,
    is_map: bool,
    seen: usize,
    source_seen: usize,
    pending: bool,
    omitted: bool,
    key_slots: usize,
    layout: Layout,
    plan_index: Option<usize>,
    outer: usize,
}

struct CountOptional<'c, 'w, 'a> {
    compound: &'c mut Compound<'w, 'a>,
    key: crate::Key,
    child: crate::ChildProfile,
}

impl crate::option_event::OptionalMember for CountOptional<'_, '_, '_> {
    fn none(&mut self) -> Result<(), Error> {
        self.compound.omitted = true;
        self.compound.source_seen = self
            .compound
            .source_seen
            .checked_add(1)
            .ok_or_else(|| self.compound.counter.fail(ErrorKind::Overflow))?;
        Ok(())
    }

    fn some<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        if !self.compound.is_map && self.compound.omitted {
            return Err(self.compound.counter.fail(ErrorKind::Shape));
        }
        if self.compound.is_map {
            self.compound.key(&self.key)?;
        }
        self.compound.counter.child_profile(value, (self.child)())?;
        self.compound.pending = false;
        self.compound.increment()?;
        self.compound.source_seen = self
            .compound
            .source_seen
            .checked_add(1)
            .ok_or_else(|| self.compound.counter.fail(ErrorKind::Overflow))?;
        Ok(())
    }
}

impl Compound<'_, '_> {
    fn increment(&mut self) -> Result<(), Error> {
        self.seen = self
            .seen
            .checked_add(1)
            .ok_or_else(|| self.counter.fail(ErrorKind::Overflow))?;
        Ok(())
    }

    fn element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        let at = if matches!(self.layout, Layout::Struct(_)) {
            self.source_seen
        } else {
            self.seen
        };
        let child = match self.layout {
            Layout::Sequence(child) => Some(child()),
            Layout::Tuple(children) => Some(children.get(at).ok_or_else(|| self.counter.fail(ErrorKind::Shape))?()),
            Layout::Struct(members) => Some(members.get(at).ok_or_else(|| self.counter.fail(ErrorKind::Shape))?.child()()),
            Layout::Option(child) if at == 1 => Some(child()),
            Layout::Option(_) | Layout::Dynamic => None,
            _ => return Err(self.counter.fail(ErrorKind::Shape)),
        };
        // The option marker and declared variant index are internal scalar words, not
        // events sent by the profiled value.
        let marker = at == 0
            && (matches!(self.layout, Layout::Option(_))
                || (matches!(self.layout, Layout::Dynamic) && matches!(self.counter.profile.layout(), Layout::Enum(_))));
        if marker {
            self.counter.child_profile(value, Profile::inherited(&Layout::Scalar))?;
        } else if let Some(child) = child {
            self.counter.child_profile(value, child)?;
        } else {
            self.counter.child(value)?;
        }
        self.increment()
    }

    fn key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), Error> {
        if self.pending {
            return Err(self.counter.fail(ErrorKind::Shape));
        }
        if let Layout::Map { key: child, .. } = self.layout {
            self.counter.child_profile(key, child())?;
        } else if matches!(self.layout, Layout::Struct(_)) {
            // A declared member key is an internal scalar, not a struct event.
            self.counter.child_profile(key, Profile::inherited(&Layout::Scalar))?;
        } else {
            self.counter.child(key)?;
        }
        if self.counter.profile.mode() == Mode::General {
            self.counter.active = self
                .counter
                .active
                .checked_add(1)
                .ok_or_else(|| self.counter.fail(ErrorKind::Overflow))?;
            self.key_slots = self
                .key_slots
                .checked_add(1)
                .ok_or_else(|| self.counter.fail(ErrorKind::Overflow))?;
            self.counter.peak = self.counter.peak.max(self.counter.active);
        }
        self.pending = true;
        Ok(())
    }

    fn value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        if !self.pending {
            return Err(self.counter.fail(ErrorKind::Shape));
        }
        match self.layout {
            Layout::Map { value: child, .. } => self.counter.child_profile(value, child())?,
            Layout::Struct(members) => {
                let member = members
                    .get(self.source_seen)
                    .ok_or_else(|| self.counter.fail(ErrorKind::Shape))?;
                self.counter.child_profile(value, member.child()())?;
            }
            _ => self.counter.child(value)?,
        }
        self.pending = false;
        self.increment()
    }

    fn field<T: Serialize + ?Sized>(&mut self, name: &'static str, value: &T) -> Result<(), Error> {
        if let Layout::Struct(members) = self.layout {
            let member = members
                .get(self.source_seen)
                .ok_or_else(|| self.counter.fail(ErrorKind::Shape))?;
            if member.serde_name() != name {
                return Err(self.counter.fail(ErrorKind::Shape));
            }
            if self.counter.profile.none_policy() == crate::NonePolicy::Omit
                && let Layout::Option(inner) = member.child()().layout()
            {
                let mut event = CountOptional {
                    compound: self,
                    key: member.key(),
                    child: *inner,
                };
                return value.serialize(crate::option_event::Event(&mut event));
            }
            if !self.is_map && self.omitted {
                return Err(self.counter.fail(ErrorKind::Shape));
            }
            if self.is_map {
                self.key(&member.key())?;
                self.value(value)?;
            } else {
                self.element(value)?;
            }
            self.source_seen = self
                .source_seen
                .checked_add(1)
                .ok_or_else(|| self.counter.fail(ErrorKind::Overflow))?;
            Ok(())
        } else if self.is_map {
            self.key(name)?;
            self.value(value)
        } else {
            self.element(value)
        }
    }

    fn end(self) -> Result<(), Error> {
        if self.pending {
            return Err(self.counter.fail(ErrorKind::Shape));
        }
        if let Layout::Struct(members) = self.layout {
            if self.source_seen != members.len() || self.expected != Some(members.len()) {
                return Err(self.counter.fail(ErrorKind::Shape));
            }
        } else if self.expected.is_some_and(|expected| expected != self.seen) {
            return Err(self.counter.fail(ErrorKind::Shape));
        }
        if let Some(index) = self.plan_index {
            self.counter.storage.set_count(index, self.seen);
        }
        if let Some(count) = self.expected {
            let output_count = if self.plan_index.is_some() { self.seen } else { count };
            let output_count = u64::try_from(output_count).map_err(|_| self.counter.fail(ErrorKind::Overflow))?;
            self.counter.head(self.major, output_count)?;
        } else {
            self.counter.write(2)?;
        }
        self.counter.close(1 + self.key_slots)?;
        if self.outer != 0 {
            self.counter.close(self.outer)?;
        }
        Ok(())
    }
}

impl SerializeSeq for Compound<'_, '_> {
    type Ok = ();
    type Error = Error;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<(), Error> {
        self.element(v)
    }
    fn end(self) -> Result<(), Error> {
        self.end()
    }
}
impl SerializeTuple for Compound<'_, '_> {
    type Ok = ();
    type Error = Error;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<(), Error> {
        self.element(v)
    }
    fn end(self) -> Result<(), Error> {
        self.end()
    }
}
impl SerializeTupleStruct for Compound<'_, '_> {
    type Ok = ();
    type Error = Error;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<(), Error> {
        self.element(v)
    }
    fn end(self) -> Result<(), Error> {
        self.end()
    }
}
impl SerializeTupleVariant for Compound<'_, '_> {
    type Ok = ();
    type Error = Error;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<(), Error> {
        self.element(v)
    }
    fn end(self) -> Result<(), Error> {
        self.end()
    }
}
impl SerializeMap for Compound<'_, '_> {
    type Ok = ();
    type Error = Error;
    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), Error> {
        self.key(key)
    }
    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.value(value)
    }
    fn end(self) -> Result<(), Error> {
        self.end()
    }
}
impl SerializeStruct for Compound<'_, '_> {
    type Ok = ();
    type Error = Error;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, name: &'static str, value: &T) -> Result<(), Error> {
        self.field(name, value)
    }
    fn end(self) -> Result<(), Error> {
        self.end()
    }
}
impl SerializeStructVariant for Compound<'_, '_> {
    type Ok = ();
    type Error = Error;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, name: &'static str, value: &T) -> Result<(), Error> {
        self.field(name, value)
    }
    fn end(self) -> Result<(), Error> {
        self.end()
    }
}

impl<'a, 'w> ser::Serializer for &'w mut Counter<'a> {
    type Ok = ();
    type Error = Error;
    type SerializeSeq = Compound<'w, 'a>;
    type SerializeTuple = Compound<'w, 'a>;
    type SerializeTupleStruct = Compound<'w, 'a>;
    type SerializeTupleVariant = Compound<'w, 'a>;
    type SerializeMap = Compound<'w, 'a>;
    type SerializeStruct = Compound<'w, 'a>;
    type SerializeStructVariant = Compound<'w, 'a>;

    fn serialize_bool(self, _: bool) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
        self.item()?;
        self.write(1)
    }
    fn serialize_u8(self, v: u8) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
        self.serialize_u64(u64::from(v))
    }
    fn serialize_u16(self, v: u16) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
        self.serialize_u64(u64::from(v))
    }
    fn serialize_u32(self, v: u32) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
        self.serialize_u64(u64::from(v))
    }
    fn serialize_u64(self, v: u64) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
        self.item()?;
        self.head(0, v)
    }
    fn serialize_u128(self, v: u128) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
        let value = u64::try_from(v).map_err(|_| self.fail(ErrorKind::Unsupported))?;
        self.serialize_u64(value)
    }
    fn serialize_i8(self, v: i8) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
        self.serialize_i64(i64::from(v))
    }
    fn serialize_i16(self, v: i16) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
        self.serialize_i64(i64::from(v))
    }
    fn serialize_i32(self, v: i32) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
        self.serialize_i64(i64::from(v))
    }
    fn serialize_i64(self, v: i64) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
        if self.profile.mode() == Mode::Canonical {
            return Err(self.fail(ErrorKind::Unsupported));
        }
        self.item()?;
        if v >= 0 {
            self.head(0, v.unsigned_abs())
        } else {
            self.head(1, v.unsigned_abs() - 1)
        }
    }
    fn serialize_i128(self, v: i128) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
        let value = i64::try_from(v).map_err(|_| self.fail(ErrorKind::Unsupported))?;
        self.serialize_i64(value)
    }
    fn serialize_f32(self, v: f32) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
        self.serialize_f64(f64::from(v))
    }
    fn serialize_f64(self, v: f64) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
        if self.profile.mode() == Mode::Canonical {
            return Err(self.fail(ErrorKind::Unsupported));
        }
        let reduced = crate::scalar::reduce_f64(v).ok_or_else(|| self.fail(ErrorKind::Unsupported))?;
        self.item()?;
        match reduced {
            crate::scalar::ReducedFloat::Half(_) => self.write(3),
            crate::scalar::ReducedFloat::Single(_) => self.write(5),
            crate::scalar::ReducedFloat::Double(_) => self.write(9),
        }
    }
    fn serialize_char(self, _: char) -> Result<(), Error> {
        Err(self.fail(ErrorKind::Unsupported))
    }
    fn serialize_str(self, v: &str) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
        self.item()?;
        let count = u64::try_from(v.len()).map_err(|_| self.fail(ErrorKind::Overflow))?;
        self.head(3, count)?;
        self.write(v.len())
    }
    fn serialize_bytes(self, v: &[u8]) -> Result<(), Error> {
        self.check_kind(EventKind::Scalar)?;
        self.item()?;
        let count = u64::try_from(v.len()).map_err(|_| self.fail(ErrorKind::Overflow))?;
        self.head(2, count)?;
        self.write(v.len())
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
        self.item()?;
        self.write(1)
    }
    fn serialize_unit_struct(self, _: &'static str) -> Result<(), Error> {
        self.check_kind(EventKind::Unit)?;
        self.serialize_unit()
    }
    fn serialize_unit_variant(self, _: &'static str, index: u32, name: &'static str) -> Result<(), Error> {
        self.check_kind(EventKind::UnitVariant)?;
        if self
            .variant_layout(index, name)?
            .is_some_and(|layout| !matches!(layout, Layout::Unit))
        {
            return Err(self.fail(ErrorKind::Shape));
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
            self.item()?;
            self.head(2, 32)?;
            return self.write(32);
        }
        if let Layout::Newtype(child) = self.profile.layout() {
            self.child_profile(value, child())
        } else {
            self.child(value)
        }
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        index: u32,
        name: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        self.check_kind(EventKind::NewtypeVariant)?;
        let payload = self.variant_layout(index, name)?;
        if payload.is_some_and(|layout| !matches!(layout, Layout::Newtype(_))) {
            return Err(self.fail(ErrorKind::Shape));
        }
        let mut compound = self.begin(4, Some(2), false)?;
        compound.layout = Layout::Dynamic;
        compound.element(&index)?;
        if let Some(Layout::Newtype(child)) = payload {
            compound.counter.child_profile(value, child())?;
            compound.increment()?;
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
        name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleVariant, Error> {
        self.check_kind(EventKind::TupleVariant)?;
        let payload = self.variant_layout(index, name)?;
        if payload.is_some_and(|layout| !matches!(layout, Layout::Tuple(_))) {
            return Err(self.fail(ErrorKind::Shape));
        }
        self.item()?;
        self.open()?;
        self.head(4, 2)?;
        self.child_profile(&index, Profile::inherited(&Layout::Scalar))?;
        let inner_layout = payload.copied().unwrap_or(Layout::Dynamic);
        let mut inner = self.begin_layout(4, Some(len), false, inner_layout)?;
        inner.outer = 1;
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
        name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeStructVariant, Error> {
        self.check_kind(EventKind::StructVariant)?;
        let payload = self.variant_layout(index, name)?;
        if payload.is_some_and(|layout| !matches!(layout, Layout::Struct(_))) {
            return Err(self.fail(ErrorKind::Shape));
        }
        self.item()?;
        self.open()?;
        self.head(4, 2)?;
        self.child_profile(&index, Profile::inherited(&Layout::Scalar))?;
        let inner_layout = payload.copied().unwrap_or(Layout::Dynamic);
        let mut inner = self.begin_layout(4, Some(len), false, inner_layout)?;
        inner.outer = 1;
        Ok(inner)
    }
    fn collect_str<T: std::fmt::Display + ?Sized>(self, _: &T) -> Result<(), Error> {
        Err(self.fail(ErrorKind::Unsupported))
    }
}
