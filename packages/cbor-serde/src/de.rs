//! Typed visits over the shared checked CBOR item grammar.

use serde_core::Deserialize;
use serde_core::de::{self, DeserializeSeed, EnumAccess, IntoDeserializer, MapAccess, SeqAccess, VariantAccess, Visitor};

use crate::frame::{Account, Frame};
use crate::grammar::{ItemHead, MajorSeven, item_head, read_head_with, read_major_seven, read_payload};
use crate::profile::{CodecProfile, Error, ErrorKind, EventKind, Key, Layout, Limits, Mode, Profile, Repr};

struct Decoder<'de, 's> {
    input: &'de [u8],
    position: usize,
    frames: &'s mut [Frame],
    account: Account,
    profile: Profile,
    kind_pending: bool,
    active: Option<usize>,
}

impl<'de, 's> Decoder<'de, 's> {
    fn check_kind(&mut self, kind: EventKind) -> Result<(), Error> {
        if !self.profile.layout().admits(kind) {
            return Err(self.fail(ErrorKind::Shape));
        }
        self.validate_pending()
    }

    fn validate_pending(&mut self) -> Result<(), Error> {
        if self.kind_pending {
            self.profile.validate_local(&mut self.account, Some(self.position))?;
            self.kind_pending = false;
        }
        Ok(())
    }

    fn track(&mut self, error: Error) -> Error {
        self.account.failure.get_or_insert(error.kind());
        error
    }

    fn fail(&mut self, kind: ErrorKind) -> Error {
        self.account.fail(kind, Some(self.position))
    }

    fn lower(&mut self, cause: crate::DecodeError) -> Error {
        let error = Error::lower(cause);
        self.account.failure.get_or_insert(error.kind);
        error
    }

    fn unsupported_indefinite(&mut self, offset: usize) -> Error {
        self.track(Error {
            kind: ErrorKind::Unsupported,
            offset: Some(offset),
            cause: Some(crate::DecodeError::IndefiniteLength { offset }),
        })
    }

    fn direct_count(&self) -> usize {
        self.active.map_or(self.account.roots, |index| self.frames[index].direct)
    }

    fn read_one<R>(&mut self, read: impl FnOnce(&mut Self) -> Result<R, Error>) -> Result<R, Error> {
        let active = self.active;
        let expected = self
            .direct_count()
            .checked_add(1)
            .ok_or_else(|| self.fail(ErrorKind::Overflow))?;
        let value = read(self).map_err(|error| self.track(error))?;
        if self.active != active || self.direct_count() != expected {
            return Err(self.fail(ErrorKind::Shape));
        }
        Ok(value)
    }

    fn read_one_profile<R>(&mut self, child: Profile, read: impl FnOnce(&mut Self) -> Result<R, Error>) -> Result<R, Error> {
        let next = self.profile.descend(child).map_err(|kind| self.fail(kind))?;
        let previous = std::mem::replace(&mut self.profile, next);
        let pending = std::mem::replace(&mut self.kind_pending, true);
        let result = self.read_one(read);
        self.profile = previous;
        self.kind_pending = pending;
        result
    }

    fn declared_key(&mut self, members: &'static [crate::Member]) -> Result<usize, Error> {
        let head = self.next()?;
        let (number, text) = match head {
            ItemHead::Unsigned(value) => (Some(value), None),
            ItemHead::Text(count) => {
                let bytes = self.payload(count)?;
                let text = std::str::from_utf8(bytes).map_err(|_| self.fail(ErrorKind::Canonical))?;
                (None, Some(text))
            }
            _ => return Err(self.fail(ErrorKind::Shape)),
        };
        for (index, member) in members.iter().enumerate() {
            self.account.count(1, Some(self.position))?;
            if match member.key() {
                Key::Unsigned(value) => number == Some(value),
                Key::Text(value) => text == Some(value),
            } {
                return Ok(index);
            }
        }
        Err(self.fail(ErrorKind::Shape))
    }

    fn next(&mut self) -> Result<ItemHead, Error> {
        let start = self.position;
        self.account.item(Some(start))?;
        if let Some(index) = self.active {
            self.frames[index].direct = self.frames[index]
                .direct
                .checked_add(1)
                .ok_or_else(|| self.fail(ErrorKind::Overflow))?;
        }
        let general = self.profile.mode() == Mode::General;
        let result = read_head_with(self.input, &mut self.position, general, |amount, offset| {
            self.account
                .count(amount, Some(offset))
                .map_err(|_| crate::DecodeError::TransportLimit {
                    resource: "work",
                    limit: self.account.limits.work,
                    offset,
                })
        });
        let head = result.map_err(|cause| self.lower(cause))?;
        let item = item_head(&head, general, start).map_err(|cause| self.lower(cause))?;
        match item {
            #[cfg(feature = "value")]
            ItemHead::Tag(_) => Err(self.lower(crate::DecodeError::TransportValue { offset: start })),
            ItemHead::Scalar { additional, argument } => {
                let value = read_major_seven(additional, argument, start, general, |number| {
                    let (width, bits) = crate::scalar::reduce_f64(number)
                        .ok_or(crate::DecodeError::TransportValue { offset: start })?
                        .parts();
                    Ok((number, width, bits))
                })
                .map_err(|cause| self.lower(cause))?;
                if matches!(&value, MajorSeven::Simple(_)) || (!general && matches!(&value, MajorSeven::Float(_))) {
                    return Err(self.lower(crate::DecodeError::TransportValue { offset: start }));
                }
                Ok(item)
            }
            _ => Ok(item),
        }
    }

    fn payload(&mut self, count: u64) -> Result<&'de [u8], Error> {
        let start = self.position;
        let bytes = read_payload(self.input, &mut self.position, count).map_err(|cause| self.lower(cause))?;
        self.account.count(bytes.len(), Some(start))?;
        Ok(bytes)
    }

    fn unsigned(&mut self) -> Result<u64, Error> {
        match self.next()? {
            ItemHead::Unsigned(value) => Ok(value),
            _ => Err(self.fail(ErrorKind::Shape)),
        }
    }

    fn signed(&mut self) -> Result<i64, Error> {
        if self.profile.mode() == Mode::Canonical {
            return Err(self.fail(ErrorKind::Unsupported));
        }
        match self.next()? {
            ItemHead::Unsigned(value) => i64::try_from(value).map_err(|_| self.fail(ErrorKind::Shape)),
            ItemHead::Negative(value) => {
                let n = -(i128::from(value) + 1);
                i64::try_from(n).map_err(|_| self.fail(ErrorKind::Shape))
            }
            _ => Err(self.fail(ErrorKind::Shape)),
        }
    }

    fn float(&mut self) -> Result<f64, Error> {
        if self.profile.mode() == Mode::Canonical {
            return Err(self.fail(ErrorKind::Unsupported));
        }
        let start = self.position;
        match self.next()? {
            ItemHead::Scalar { additional, argument } => {
                let value = read_major_seven(additional, argument, start, true, |number| {
                    let (width, bits) = crate::scalar::reduce_f64(number)
                        .ok_or(crate::DecodeError::TransportValue { offset: start })?
                        .parts();
                    Ok((number, width, bits))
                })
                .map_err(|cause| self.lower(cause))?;
                match value {
                    MajorSeven::Float(number) => Ok(number),
                    MajorSeven::Bool(value) => {
                        let _ = value;
                        Err(self.fail(ErrorKind::Shape))
                    }
                    MajorSeven::Simple(value) => {
                        let _ = value;
                        Err(self.lower(crate::DecodeError::TransportValue { offset: start }))
                    }
                    MajorSeven::Null => Err(self.fail(ErrorKind::Shape)),
                }
            }
            _ => Err(self.fail(ErrorKind::Shape)),
        }
    }

    fn bool_value(&mut self) -> Result<bool, Error> {
        match self.next()? {
            ItemHead::Scalar { additional: 20, .. } => Ok(false),
            ItemHead::Scalar { additional: 21, .. } => Ok(true),
            _ => Err(self.fail(ErrorKind::Shape)),
        }
    }

    fn null(&mut self) -> Result<(), Error> {
        match self.next()? {
            ItemHead::Scalar { additional: 22, .. } => Ok(()),
            _ => Err(self.fail(ErrorKind::Shape)),
        }
    }

    fn text(&mut self) -> Result<&'de str, Error> {
        let head_start = self.position;
        match self.next()? {
            ItemHead::Text(count) => {
                if self.input.get(head_start) == Some(&0x7f) {
                    return Err(self.unsupported_indefinite(head_start));
                }
                let start = self.position;
                let bytes = self.payload(count)?;
                std::str::from_utf8(bytes).map_err(|e| self.account.fail(ErrorKind::Canonical, Some(start + e.valid_up_to())))
            }
            _ => Err(self.fail(ErrorKind::Shape)),
        }
    }

    fn bytes(&mut self) -> Result<&'de [u8], Error> {
        let head_start = self.position;
        match self.next()? {
            ItemHead::Bytes(count) => {
                if self.input.get(head_start) == Some(&0x5f) {
                    return Err(self.unsupported_indefinite(head_start));
                }
                self.payload(count)
            }
            _ => Err(self.fail(ErrorKind::Shape)),
        }
    }

    fn begin<'a>(&'a mut self, kind: u8) -> Result<Access<'a, 'de, 's>, Error> {
        let layout = *self.profile.layout();
        let start = self.position;
        let head = self.next()?;
        let ((4, ItemHead::Array { count, indefinite }) | (5, ItemHead::Map { count, indefinite })) = (kind, head) else {
            return Err(self.fail(ErrorKind::Shape));
        };
        if indefinite && self.profile.mode() == Mode::Canonical {
            return Err(self.account.fail(ErrorKind::Canonical, Some(start)));
        }
        let remaining = if indefinite {
            None
        } else {
            Some(usize::try_from(count).map_err(|_| self.fail(ErrorKind::Overflow))?)
        };
        let index = self.account.reserve(1, self.frames.len())?;
        self.frames[index] = Frame::empty();
        self.frames[index].expected = remaining;
        self.account.enter()?;
        let outer = self.active.replace(index);
        Ok(Access {
            decoder: self,
            index,
            remaining,
            indefinite,
            status: AccessStatus::Open,
            pending: false,
            outer,
            layout,
            pending_member: None,
            logical: 0,
        })
    }

    fn sequence_body<V: Visitor<'de>>(&mut self, visitor: V) -> Result<V::Value, Error> {
        let mut access = self.begin(4)?;
        let value = visitor.visit_seq(&mut access)?;
        access.finish()?;
        Ok(value)
    }

    fn tuple_body<V: Visitor<'de>>(&mut self, len: usize, visitor: V) -> Result<V::Value, Error> {
        let mut access = self.begin(4)?;
        if access.remaining != Some(len) {
            return Err(access.decoder.fail(ErrorKind::Shape));
        }
        let value = visitor.visit_seq(&mut access)?;
        access.finish()?;
        Ok(value)
    }

    fn map_body<V: Visitor<'de>>(&mut self, visitor: V) -> Result<V::Value, Error> {
        let mut access = self.begin(5)?;
        let value = visitor.visit_map(&mut access)?;
        access.finish()?;
        Ok(value)
    }

    fn final_result(&mut self) -> Result<(), Error> {
        if self.position != self.input.len() {
            return Err(Error::lower(crate::DecodeError::TrailingBytes {
                offset: self.position,
                count: self.input.len() - self.position,
            }));
        }
        self.account.finish()
    }
}

/// Decode a complete root from caller-owned input and frame storage.
///
/// The input may be borrowed by the result. Every limit is a caller-supplied
/// bound; there is no production default.
///
/// # Errors
/// Refuses malformed or unsupported items, incomplete visitors, trailing input,
/// and exhausted caller declarations without returning a partial result.
pub fn from_slice<'de, T: Deserialize<'de>>(
    bytes: &'de [u8],
    profile: &Profile,
    scratch: &mut [Frame],
    limits: Limits,
) -> Result<T, Error> {
    from_seed(bytes, std::marker::PhantomData::<T>, profile, scratch, limits)
}

/// Decode through a type's immutable profile metadata.
///
/// # Errors
/// Refuses malformed or unsupported bytes, profile conflicts, incomplete
/// visitors and exhausted caller bounds without returning a partial value.
pub fn from_profiled_slice<'de, T: Deserialize<'de> + CodecProfile>(
    bytes: &'de [u8],
    scratch: &mut [Frame],
    limits: Limits,
) -> Result<T, Error> {
    from_seed_with_work(bytes, std::marker::PhantomData::<T>, &T::PROFILE, scratch, limits, 0)
}

/// Decode into a type that owns all of its returned data.
///
/// This driver accepts the same grammar as `from_slice`; chunked strings
/// remain unsupported until staged reading is admitted.
///
/// # Errors
/// Refuses malformed or unsupported bytes, exhausted limits, or failure to
/// reserve the bounded internal frame storage.
#[cfg(feature = "alloc")]
pub fn from_owned<T: serde_core::de::DeserializeOwned>(bytes: &[u8], profile: &Profile, limits: Limits) -> Result<T, Error> {
    if bytes.len() > limits.bytes {
        return Err(Error::new(ErrorKind::Limit, Some(0)));
    }
    let slots = limits.scratch.min(bytes.len().saturating_mul(2));
    let mut frames = Vec::new();
    frames
        .try_reserve_exact(slots)
        .map_err(|_| Error::new(ErrorKind::Output, None))?;
    frames.resize(slots, Frame::empty());
    from_slice(bytes, profile, &mut frames, limits)
}

/// Decode one root through a caller-supplied seed, preserving input borrows.
///
/// # Errors
/// Refuses the same grammar, shape, completion and resource failures as `from_slice`.
pub fn from_seed<'de, S: DeserializeSeed<'de>>(
    bytes: &'de [u8],
    seed: S,
    profile: &Profile,
    scratch: &mut [Frame],
    limits: Limits,
) -> Result<S::Value, Error> {
    from_seed_with_work(bytes, seed, profile, scratch, limits, 0)
}

fn from_seed_with_work<'de, S: DeserializeSeed<'de>>(
    bytes: &'de [u8],
    seed: S,
    profile: &Profile,
    scratch: &mut [Frame],
    limits: Limits,
    initial_work: usize,
) -> Result<S::Value, Error> {
    if bytes.len() > limits.bytes {
        return Err(Error::new(ErrorKind::Limit, Some(0)));
    }
    let mut account = Account::new(limits);
    account.work = initial_work;
    let mut decoder = Decoder {
        input: bytes,
        position: 0,
        frames: scratch,
        account,
        profile: *profile,
        kind_pending: true,
        active: None,
    };
    let value = decoder.read_one(|decoder| seed.deserialize(decoder))?;
    decoder.final_result()?;
    Ok(value)
}

struct Access<'a, 'de, 's> {
    decoder: &'a mut Decoder<'de, 's>,
    index: usize,
    remaining: Option<usize>,
    indefinite: bool,
    status: AccessStatus,
    pending: bool,
    outer: Option<usize>,
    layout: Layout,
    pending_member: Option<usize>,
    logical: usize,
}

struct Absent;

impl<'de> de::Deserializer<'de> for Absent {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Error> {
        Err(Error::new(ErrorKind::Shape, None))
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_none()
    }

    serde_core::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf unit unit_struct newtype_struct seq tuple tuple_struct map struct enum
        identifier ignored_any
    }
}

struct Present<'a, 'de, 's> {
    decoder: &'a mut Decoder<'de, 's>,
    child: Profile,
}

impl<'de> de::Deserializer<'de> for Present<'_, 'de, '_> {
    type Error = Error;

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.decoder
            .read_one_profile(self.child, |decoder| visitor.visit_some(decoder))
    }

    fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Error> {
        Err(self.decoder.fail(ErrorKind::Shape))
    }

    serde_core::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf unit unit_struct newtype_struct seq tuple tuple_struct map
        struct enum identifier ignored_any
    }
}

#[derive(PartialEq, Eq)]
enum AccessStatus {
    Open,
    Ended,
    Closed,
}

impl Access<'_, '_, '_> {
    fn next_available(&mut self) -> Result<bool, Error> {
        if self.status != AccessStatus::Open {
            return Ok(false);
        }
        if let Some(0) = self.remaining {
            self.status = AccessStatus::Ended;
            return Ok(false);
        }
        if self.indefinite {
            self.decoder.account.count(1, Some(self.decoder.position))?;
            if self.decoder.input.get(self.decoder.position) == Some(&0xff) {
                self.decoder.position = self
                    .decoder
                    .position
                    .checked_add(1)
                    .ok_or_else(|| self.decoder.fail(ErrorKind::Overflow))?;
                self.status = AccessStatus::Ended;
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn count(&mut self) -> Result<(), Error> {
        if let Some(remaining) = &mut self.remaining {
            *remaining = remaining
                .checked_sub(1)
                .ok_or_else(|| self.decoder.fail(ErrorKind::Overflow))?;
        }
        self.decoder.frames[self.index].seen = self.decoder.frames[self.index]
            .seen
            .checked_add(1)
            .ok_or_else(|| self.decoder.fail(ErrorKind::Overflow))?;
        Ok(())
    }

    fn finish(mut self) -> Result<(), Error> {
        if !self.next_available()? && !self.pending {
            if let Layout::Struct(members) = self.layout
                && self.decoder.profile.repr() == Repr::Map
            {
                if self.decoder.profile.mode() == Mode::Canonical {
                    self.check_missing(members, members.len())?;
                } else if self.decoder.profile.none_policy() == crate::NonePolicy::Explicit {
                    if self.decoder.frames[self.index].seen != members.len() {
                        return Err(self.decoder.fail(ErrorKind::Shape));
                    }
                } else {
                    for (member_index, member) in members.iter().enumerate() {
                        self.decoder.account.count(1, Some(self.decoder.position))?;
                        if !matches!(member.child()().layout(), Layout::Option(_)) {
                            let mut found = false;
                            for slot in self.index + 1..self.decoder.account.used {
                                self.decoder.account.count(1, Some(self.decoder.position))?;
                                if self.decoder.frames[slot].direct == member_index {
                                    found = true;
                                    break;
                                }
                            }
                            if !found {
                                return Err(self.decoder.fail(ErrorKind::Shape));
                            }
                        }
                    }
                }
            }
            self.status = AccessStatus::Closed;
            return Ok(());
        }
        Err(self.decoder.fail(ErrorKind::Shape))
    }

    fn check_missing(&mut self, members: &[crate::Member], until: usize) -> Result<(), Error> {
        for member in &members[self.logical..until] {
            self.decoder.account.count(1, Some(self.decoder.position))?;
            if self.decoder.profile.none_policy() != crate::NonePolicy::Omit
                || !matches!(member.child()().layout(), Layout::Option(_))
            {
                return Err(self.decoder.fail(ErrorKind::Shape));
            }
        }
        self.logical = until;
        Ok(())
    }
}

impl Drop for Access<'_, '_, '_> {
    fn drop(&mut self) {
        if self.status != AccessStatus::Closed {
            self.decoder.account.counts_agree = false;
        }
        self.decoder.account.used = self.index;
        self.decoder.active = self.outer;
        if let Some(open) = self.decoder.account.open.checked_sub(1) {
            self.decoder.account.open = open;
        } else {
            self.decoder.account.counts_agree = false;
        }
    }
}

impl<'de> SeqAccess<'de> for Access<'_, 'de, '_> {
    type Error = Error;
    fn next_element_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>, Error> {
        if let Layout::Struct(members) = self.layout
            && self.decoder.profile.none_policy() == crate::NonePolicy::Omit
            && self.remaining == Some(0)
            && let Some(member) = members.get(self.logical)
        {
            if !matches!(member.child()().layout(), Layout::Option(_)) {
                return Err(self.decoder.fail(ErrorKind::Shape));
            }
            self.logical = self
                .logical
                .checked_add(1)
                .ok_or_else(|| self.decoder.fail(ErrorKind::Overflow))?;
            return seed.deserialize(Absent).map(Some).map_err(|error| self.decoder.track(error));
        }
        if !self.next_available()? {
            return Ok(None);
        }
        let at = self.logical;
        self.logical = self
            .logical
            .checked_add(1)
            .ok_or_else(|| self.decoder.fail(ErrorKind::Overflow))?;
        let child = match self.layout {
            Layout::Sequence(child) => Some(child()),
            Layout::Tuple(children) => Some(children.get(at).ok_or_else(|| self.decoder.fail(ErrorKind::Shape))?()),
            Layout::Struct(members) => Some(members.get(at).ok_or_else(|| self.decoder.fail(ErrorKind::Shape))?.child()()),
            Layout::Option(child) if at == 1 => Some(child()),
            Layout::Option(_) | Layout::Dynamic => None,
            _ => return Err(self.decoder.fail(ErrorKind::Shape)),
        };
        let value = if let Layout::Struct(members) = self.layout
            && self.decoder.profile.none_policy() == crate::NonePolicy::Omit
            && let Some(member) = members.get(at)
            && let Layout::Option(inner) = member.child()().layout()
        {
            seed.deserialize(Present {
                decoder: self.decoder,
                child: inner(),
            })
            .map_err(|error| self.decoder.track(error))?
        } else if let Some(child) = child {
            self.decoder.read_one_profile(child, |decoder| seed.deserialize(decoder))?
        } else {
            self.decoder.read_one(|decoder| seed.deserialize(decoder))?
        };
        self.count()?;
        Ok(Some(value))
    }
    fn size_hint(&self) -> Option<usize> {
        self.remaining
    }
}

impl<'de> MapAccess<'de> for Access<'_, 'de, '_> {
    type Error = Error;
    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Error> {
        if self.pending {
            return Err(self.decoder.fail(ErrorKind::Shape));
        }
        if !self.next_available()? {
            return Ok(None);
        }
        let start = self.decoder.position;
        let key = if let Layout::Struct(members) = self.layout {
            let member = self.decoder.read_one(|decoder| decoder.declared_key(members))?;
            if self.decoder.profile.mode() == Mode::Canonical {
                if member < self.logical {
                    let end = self.decoder.position;
                    if let Some((from, to)) = self.decoder.frames[self.index].prior {
                        let cause = if self.decoder.input[from..to] == self.decoder.input[start..end] {
                            crate::DecodeError::DuplicateMapKey { offset: start }
                        } else {
                            crate::DecodeError::UnsortedMapKeys { offset: start }
                        };
                        return Err(self.decoder.lower(cause));
                    }
                    return Err(self.decoder.fail(ErrorKind::Shape));
                }
                self.check_missing(members, member)?;
                self.logical = member.checked_add(1).ok_or_else(|| self.decoder.fail(ErrorKind::Overflow))?;
            }
            self.pending_member = Some(member);
            seed.deserialize(serde_core::de::value::BorrowedStrDeserializer::<Error>::new(
                members[member].serde_name(),
            ))
            .map_err(|error| self.decoder.track(error))?
        } else if let Layout::Map { key: child, .. } = self.layout {
            self.decoder.read_one_profile(child(), |decoder| seed.deserialize(decoder))?
        } else {
            self.decoder.read_one(|decoder| seed.deserialize(decoder))?
        };
        let end = self.decoder.position;
        if self.decoder.profile.mode() == Mode::Canonical {
            if let Some((from, to)) = self.decoder.frames[self.index].prior {
                let cause = match self.decoder.input[from..to].cmp(&self.decoder.input[start..end]) {
                    std::cmp::Ordering::Less => None,
                    std::cmp::Ordering::Equal => Some(crate::DecodeError::DuplicateMapKey { offset: start }),
                    std::cmp::Ordering::Greater => Some(crate::DecodeError::UnsortedMapKeys { offset: start }),
                };
                if let Some(cause) = cause {
                    return Err(self.decoder.lower(cause));
                }
            }
        } else {
            for slot in self.index + 1..self.decoder.account.used {
                if let Some((from, to)) = self.decoder.frames[slot].key
                    && crate::key::equal(
                        self.decoder.input,
                        (from, to),
                        (start, end),
                        &mut self.decoder.frames[self.decoder.account.used..],
                        self.decoder.account.used,
                        &mut self.decoder.account,
                    )?
                {
                    return Err(self.decoder.fail(ErrorKind::DuplicateKey));
                }
            }
            let slot = self.decoder.account.reserve(1, self.decoder.frames.len())?;
            // A general map's retained key slot also remembers the declared member for completeness.
            self.decoder.frames[slot] = Frame {
                key: Some((start, end)),
                direct: self.pending_member.unwrap_or(0),
                ..Frame::empty()
            };
        }
        self.decoder.frames[self.index].prior = Some((start, end));
        self.pending = true;
        Ok(Some(key))
    }
    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Error> {
        if !self.pending {
            return Err(self.decoder.fail(ErrorKind::Shape));
        }
        let value = match self.layout {
            Layout::Map { value: child, .. } => self.decoder.read_one_profile(child(), |decoder| seed.deserialize(decoder))?,
            Layout::Struct(members) => {
                let index = self
                    .pending_member
                    .take()
                    .ok_or_else(|| self.decoder.fail(ErrorKind::Shape))?;
                if self.decoder.profile.none_policy() == crate::NonePolicy::Omit
                    && let Layout::Option(inner) = members[index].child()().layout()
                {
                    seed.deserialize(Present {
                        decoder: self.decoder,
                        child: inner(),
                    })
                    .map_err(|error| self.decoder.track(error))?
                } else {
                    self.decoder
                        .read_one_profile(members[index].child()(), |decoder| seed.deserialize(decoder))?
                }
            }
            _ => self.decoder.read_one(|decoder| seed.deserialize(decoder))?,
        };
        self.pending = false;
        self.count()?;
        Ok(value)
    }
    fn size_hint(&self) -> Option<usize> {
        self.remaining
    }
}

impl<'de> de::Deserializer<'de> for &mut Decoder<'de, '_> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Error> {
        Err(self.fail(ErrorKind::Unsupported))
    }
    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.check_kind(EventKind::Scalar)?;
        visitor.visit_bool(self.bool_value()?)
    }
    fn deserialize_i8<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.check_kind(EventKind::Scalar)?;
        visitor.visit_i8(i8::try_from(self.signed()?).map_err(|_| self.fail(ErrorKind::Shape))?)
    }
    fn deserialize_i16<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.check_kind(EventKind::Scalar)?;
        visitor.visit_i16(i16::try_from(self.signed()?).map_err(|_| self.fail(ErrorKind::Shape))?)
    }
    fn deserialize_i32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.check_kind(EventKind::Scalar)?;
        visitor.visit_i32(i32::try_from(self.signed()?).map_err(|_| self.fail(ErrorKind::Shape))?)
    }
    fn deserialize_i64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.check_kind(EventKind::Scalar)?;
        visitor.visit_i64(self.signed()?)
    }
    fn deserialize_i128<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.check_kind(EventKind::Scalar)?;
        visitor.visit_i128(i128::from(self.signed()?))
    }
    fn deserialize_u8<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.check_kind(EventKind::Scalar)?;
        visitor.visit_u8(u8::try_from(self.unsigned()?).map_err(|_| self.fail(ErrorKind::Shape))?)
    }
    fn deserialize_u16<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.check_kind(EventKind::Scalar)?;
        visitor.visit_u16(u16::try_from(self.unsigned()?).map_err(|_| self.fail(ErrorKind::Shape))?)
    }
    fn deserialize_u32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.check_kind(EventKind::Scalar)?;
        visitor.visit_u32(u32::try_from(self.unsigned()?).map_err(|_| self.fail(ErrorKind::Shape))?)
    }
    fn deserialize_u64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.check_kind(EventKind::Scalar)?;
        visitor.visit_u64(self.unsigned()?)
    }
    fn deserialize_u128<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.check_kind(EventKind::Scalar)?;
        visitor.visit_u128(u128::from(self.unsigned()?))
    }
    // Justified: the typed f32 visitor deliberately narrows a finite decoded float.
    #[allow(clippy::cast_possible_truncation)]
    fn deserialize_f32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.check_kind(EventKind::Scalar)?;
        let number = self.float()?;
        let narrow = number as f32;
        if !narrow.is_finite() {
            return Err(self.fail(ErrorKind::Shape));
        }
        visitor.visit_f32(narrow)
    }
    fn deserialize_f64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.check_kind(EventKind::Scalar)?;
        visitor.visit_f64(self.float()?)
    }
    fn deserialize_char<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Error> {
        Err(self.fail(ErrorKind::Unsupported))
    }
    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.check_kind(EventKind::Scalar)?;
        visitor.visit_borrowed_str(self.text()?)
    }
    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.check_kind(EventKind::Scalar)?;
        visitor.visit_borrowed_str(self.text()?)
    }
    fn deserialize_bytes<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.check_kind(EventKind::Scalar)?;
        visitor.visit_borrowed_bytes(self.bytes()?)
    }
    fn deserialize_byte_buf<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.check_kind(EventKind::Scalar)?;
        visitor.visit_borrowed_bytes(self.bytes()?)
    }
    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.check_kind(EventKind::Option)?;
        let mut access = self.begin(4)?;
        let Some(count) = access.remaining else {
            return Err(access.decoder.fail(ErrorKind::Shape));
        };
        if count != 1 && count != 2 {
            return Err(access.decoder.fail(ErrorKind::Shape));
        }
        let marker = access.decoder.unsigned()?;
        access.count()?;
        let value = match (count, marker) {
            (1, 0) => visitor.visit_none()?,
            (2, 1) => {
                let value = if let Layout::Option(child) = access.layout {
                    access
                        .decoder
                        .read_one_profile(child(), |decoder| visitor.visit_some(decoder))?
                } else {
                    access.decoder.read_one(|decoder| visitor.visit_some(decoder))?
                };
                access.count()?;
                value
            }
            _ => return Err(access.decoder.fail(ErrorKind::Shape)),
        };
        access.finish()?;
        Ok(value)
    }
    fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.check_kind(EventKind::Unit)?;
        self.null()?;
        visitor.visit_unit()
    }
    fn deserialize_unit_struct<V: Visitor<'de>>(self, _: &'static str, visitor: V) -> Result<V::Value, Error> {
        self.check_kind(EventKind::Unit)?;
        self.deserialize_unit(visitor)
    }
    fn deserialize_newtype_struct<V: Visitor<'de>>(self, name: &'static str, visitor: V) -> Result<V::Value, Error> {
        self.check_kind(if name == crate::reference::REFERENCE_NAME {
            EventKind::Reference
        } else {
            EventKind::Newtype
        })?;
        if let Layout::Newtype(child) = self.profile.layout() {
            self.read_one_profile(child(), |decoder| visitor.visit_newtype_struct(decoder))
        } else {
            self.read_one(|decoder| visitor.visit_newtype_struct(decoder))
        }
    }
    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.check_kind(EventKind::Sequence)?;
        self.sequence_body(visitor)
    }
    fn deserialize_tuple<V: Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value, Error> {
        self.check_kind(EventKind::Tuple)?;
        self.tuple_body(len, visitor)
    }
    fn deserialize_tuple_struct<V: Visitor<'de>>(self, _: &'static str, len: usize, visitor: V) -> Result<V::Value, Error> {
        self.check_kind(EventKind::TupleStruct)?;
        self.deserialize_tuple(len, visitor)
    }
    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.check_kind(EventKind::Map)?;
        self.map_body(visitor)
    }
    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.check_kind(EventKind::Struct)?;
        if let Layout::Struct(members) = self.profile.layout() {
            if members.len() != fields.len() {
                return Err(self.fail(ErrorKind::Shape));
            }
            for (member, name) in members.iter().zip(fields) {
                self.account.count(1, Some(self.position))?;
                if member.serde_name() != *name {
                    return Err(self.fail(ErrorKind::Shape));
                }
            }
        }
        if self.profile.repr() == Repr::Map {
            self.map_body(visitor)
        } else if self.profile.none_policy() == crate::NonePolicy::Omit {
            self.sequence_body(visitor)
        } else {
            self.tuple_body(fields.len(), visitor)
        }
    }
    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        names: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.check_kind(EventKind::Enum)?;
        if let Layout::Enum(variants) = self.profile.layout() {
            for variant in *variants {
                self.account.count(1, Some(self.position))?;
                if usize::try_from(variant.index())
                    .ok()
                    .and_then(|index| names.get(index))
                    .copied()
                    != Some(variant.serde_name())
                {
                    return Err(self.fail(ErrorKind::Shape));
                }
            }
        }
        let mut access = self.begin(4)?;
        let Some(count) = access.remaining else {
            return Err(access.decoder.fail(ErrorKind::Shape));
        };
        if count != 1 && count != 2 {
            return Err(access.decoder.fail(ErrorKind::Shape));
        }
        let variant = u32::try_from(access.decoder.unsigned()?).map_err(|_| access.decoder.fail(ErrorKind::Shape))?;
        let (payload, name) = if let Layout::Enum(variants) = access.layout {
            let found = variants
                .iter()
                .find(|candidate| candidate.index() == variant)
                .ok_or_else(|| access.decoder.fail(ErrorKind::Shape))?;
            (Some(found.payload()), Some(found.serde_name()))
        } else {
            (None, None)
        };
        access.count()?;
        let value = visitor.visit_enum(EnumValue {
            access: &mut access,
            variant,
            payload,
            name,
        })?;
        access.finish()?;
        Ok(value)
    }
    fn deserialize_identifier<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.check_kind(EventKind::Scalar)?;
        self.deserialize_str(visitor)
    }
    fn deserialize_ignored_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Error> {
        Err(self.fail(ErrorKind::Unsupported))
    }
}

struct EnumValue<'a, 'b, 'de, 's> {
    access: &'a mut Access<'b, 'de, 's>,
    variant: u32,
    payload: Option<&'static Layout>,
    name: Option<&'static str>,
}

impl<'de> EnumAccess<'de> for EnumValue<'_, '_, 'de, '_> {
    type Error = Error;
    type Variant = Self;
    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Self::Variant), Error> {
        let value = if let Some(name) = self.name {
            seed.deserialize(serde_core::de::value::BorrowedStrDeserializer::<Error>::new(name))
        } else {
            seed.deserialize(self.variant.into_deserializer())
        }
        .map_err(|error| self.access.decoder.track(error))?;
        Ok((value, self))
    }
}

impl<'de> VariantAccess<'de> for EnumValue<'_, '_, 'de, '_> {
    type Error = Error;
    fn unit_variant(self) -> Result<(), Error> {
        if self.payload.is_some_and(|layout| !matches!(layout, Layout::Unit)) {
            return Err(self.access.decoder.fail(ErrorKind::Shape));
        }
        if self.access.remaining != Some(0) {
            return Err(self.access.decoder.fail(ErrorKind::Shape));
        }
        Ok(())
    }
    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Error> {
        if self.payload.is_some_and(|layout| !matches!(layout, Layout::Newtype(_))) {
            return Err(self.access.decoder.fail(ErrorKind::Shape));
        }
        if self.access.remaining != Some(1) {
            return Err(self.access.decoder.fail(ErrorKind::Shape));
        }
        let value = if let Some(Layout::Newtype(child)) = self.payload {
            self.access
                .decoder
                .read_one_profile(child(), |decoder| seed.deserialize(decoder))?
        } else {
            self.access.decoder.read_one(|decoder| seed.deserialize(decoder))?
        };
        self.access.count()?;
        Ok(value)
    }
    fn tuple_variant<V: Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value, Error> {
        if self.payload.is_some_and(|layout| !matches!(layout, Layout::Tuple(_))) {
            return Err(self.access.decoder.fail(ErrorKind::Shape));
        }
        if self.access.remaining != Some(1) {
            return Err(self.access.decoder.fail(ErrorKind::Shape));
        }
        let value = if let Some(layout) = self.payload {
            let profile = self.access.decoder.profile.with_effective_layout(layout);
            self.access
                .decoder
                .read_one_profile(profile, |decoder| de::Deserializer::deserialize_tuple(decoder, len, visitor))?
        } else {
            self.access
                .decoder
                .read_one(|decoder| de::Deserializer::deserialize_tuple(decoder, len, visitor))?
        };
        self.access.count()?;
        Ok(value)
    }
    fn struct_variant<V: Visitor<'de>>(self, fields: &'static [&'static str], visitor: V) -> Result<V::Value, Error> {
        if let Some(layout) = self.payload {
            let Layout::Struct(members) = layout else {
                return Err(self.access.decoder.fail(ErrorKind::Shape));
            };
            if members.len() != fields.len() {
                return Err(self.access.decoder.fail(ErrorKind::Shape));
            }
            for (member, name) in members.iter().zip(fields) {
                self.access.decoder.account.count(1, Some(self.access.decoder.position))?;
                if member.serde_name() != *name {
                    return Err(self.access.decoder.fail(ErrorKind::Shape));
                }
            }
        }
        if self.access.remaining != Some(1) {
            return Err(self.access.decoder.fail(ErrorKind::Shape));
        }
        let value = if let Some(layout) = self.payload {
            let profile = self.access.decoder.profile.with_effective_layout(layout);
            self.access.decoder.read_one_profile(profile, |decoder| {
                decoder.validate_pending()?;
                if profile.none_policy() == crate::NonePolicy::Omit {
                    decoder.sequence_body(visitor)
                } else {
                    decoder.tuple_body(fields.len(), visitor)
                }
            })?
        } else {
            self.access
                .decoder
                .read_one(|decoder| de::Deserializer::deserialize_tuple(decoder, fields.len(), visitor))?
        };
        self.access.count()?;
        Ok(value)
    }
}
