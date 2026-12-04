//! Bounded canonical events sent to a caller-owned sink through `StreamFrame`; the slice bridge uses `Frame`.

use core::convert::Infallible;
use core::fmt;
use core::ops::{Deref, DerefMut};

use crate::frame::{Account, Frame};
use crate::grammar::write_head_with;
use crate::profile::{Error, ErrorKind, EventKind, Key, Layout, Limits, Mode, NonePolicy, Profile, Repr};

static SCALAR: Layout = Layout::Scalar;

/// One sink frame with the slice bridge's structural slot and the selected stream metadata.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct StreamFrame {
    base: Frame,
    stream_profile: Option<Profile>,
    stream_map: bool,
}

impl StreamFrame {
    /// An unused sink scratch slot.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            base: Frame::empty(),
            stream_profile: None,
            stream_map: false,
        }
    }
}

impl Deref for StreamFrame {
    type Target = Frame;

    fn deref(&self) -> &Self::Target {
        &self.base
    }
}

impl DerefMut for StreamFrame {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.base
    }
}

/// An append-only destination for one encoded byte chunk.
#[doc(hidden)]
pub trait ByteSink {
    /// The destination's refusal.
    type Error;

    /// Append all supplied bytes on success.
    fn append_all(&mut self, bytes: &[u8]) -> Result<(), Self::Error>;
}

/// The first codec or destination refusal, or a later use of the failed encoder.
#[doc(hidden)]
#[derive(Debug)]
pub enum StreamError<E> {
    /// The canonical event grammar or a codec allowance refused.
    Codec(Error),
    /// The destination refused an append; its possible prefix remains the caller's responsibility.
    Sink(E),
    /// A prior event failed and no further event can complete this traversal.
    Latched,
}

/// Counters returned only for one complete root traversal.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamCompletion {
    bytes: usize,
    items: usize,
}

impl StreamCompletion {
    /// Complete encoded extent.
    #[must_use]
    pub const fn bytes(self) -> usize {
        self.bytes
    }

    /// Complete item count.
    #[must_use]
    pub const fn items(self) -> usize {
        self.items
    }
}

/// One single-pass canonical event traversal with caller-owned frame and key scratch.
#[doc(hidden)]
pub struct StreamEncoder<'a, S: ByteSink> {
    sink: &'a mut S,
    profile: Profile,
    frames: &'a mut [StreamFrame],
    keys: &'a mut [u8],
    account: Account,
    written: usize,
    failed: bool,
}

impl<S: ByteSink> fmt::Debug for StreamEncoder<'_, S> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("StreamEncoder")
            .field("profile", &self.profile)
            .field("written", &self.written)
            .field("failed", &self.failed)
            .finish()
    }
}

fn finite_child(parent: Profile, next: Profile, depth: usize, maximum: usize, account: &mut Account) -> Result<bool, Error> {
    match parent.descend(next) {
        Ok(selected) => finite_profile(selected, depth + 1, maximum, account),
        Err(_) => Ok(false),
    }
}

fn finite_profile(profile: Profile, depth: usize, maximum: usize, account: &mut Account) -> Result<bool, Error> {
    account.count(1, None)?;
    if depth > maximum || profile.mode() != Mode::Canonical || profile.none_policy() != NonePolicy::Explicit {
        return Ok(false);
    }
    match profile.layout() {
        Layout::Scalar => Ok(true),
        Layout::Sequence(next) => finite_child(profile, next(), depth, maximum, account),
        Layout::Tuple(next) => {
            for element in *next {
                if !finite_child(profile, element(), depth, maximum, account)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        Layout::Struct(next) => {
            for member in *next {
                if !finite_child(profile, member.child()(), depth, maximum, account)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        Layout::Map { key, value } => {
            let key_profile = key();
            if !finite_child(profile, key_profile, depth, maximum, account)? || !matches!(key_profile.layout(), Layout::Scalar) {
                return Ok(false);
            }
            finite_child(profile, value(), depth, maximum, account)
        }
        _ => Ok(false),
    }
}

/// Start one canonical generated event traversal without writing bytes.
///
/// Unsupported or recursive metadata is refused before a sink call. The caller owns
/// sink frame slots and two encoded-key slots per possible map depth. The entry
/// profile walk charges one work unit per visited layout; each map key later
/// charges its encoded length plus one for canonical comparison.
///
/// # Errors
/// Returns a codec refusal for unsupported metadata or insufficient key scratch.
#[doc(hidden)]
pub fn begin_profiled_stream<'a, S: ByteSink>(
    sink: &'a mut S,
    profile: &'a Profile,
    frames: &'a mut [StreamFrame],
    keys: &'a mut [u8],
    limits: Limits,
) -> Result<StreamEncoder<'a, S>, StreamError<S::Error>> {
    let mut account = Account::new(limits);
    if !finite_profile(
        *profile,
        1,
        limits.depth.min(frames.len().min(limits.scratch).saturating_add(1)),
        &mut account,
    )
    .map_err(StreamError::Codec)?
    {
        return Err(StreamError::Codec(Error::new(ErrorKind::Unsupported, None)));
    }
    let Some(slots) = frames.len().checked_mul(2) else {
        return Err(StreamError::Codec(Error::new(ErrorKind::Overflow, None)));
    };
    if slots == 0 || keys.len() / slots == 0 {
        return Err(StreamError::Codec(Error::new(ErrorKind::Scratch, None)));
    }
    Ok(StreamEncoder {
        sink,
        profile: *profile,
        frames,
        keys,
        account,
        written: 0,
        failed: false,
    })
}

impl<S: ByteSink> StreamEncoder<'_, S> {
    fn codec<T>(&mut self, kind: ErrorKind) -> Result<T, StreamError<S::Error>> {
        self.failed = true;
        Err(StreamError::Codec(self.account.fail(kind, None)))
    }

    fn admit<T>(&mut self, result: Result<T, Error>) -> Result<T, StreamError<S::Error>> {
        result.map_err(|error| {
            self.failed = true;
            StreamError::Codec(error)
        })
    }

    fn ready(&self) -> Result<(), StreamError<S::Error>> {
        if self.failed { Err(StreamError::Latched) } else { Ok(()) }
    }

    fn selected(&mut self, kind: EventKind) -> Result<Profile, StreamError<S::Error>> {
        self.ready()?;
        let selected = if self.account.used == 0 {
            if self.account.roots != 0 {
                return self.codec(ErrorKind::Shape);
            }
            self.profile
        } else {
            let frame = self.frames[self.account.used - 1];
            let parent = frame.stream_profile.ok_or_else(|| {
                self.failed = true;
                StreamError::Codec(self.account.fail(ErrorKind::Shape, None))
            })?;
            if frame.expected.is_some_and(|expected| frame.seen >= expected) {
                return self.codec(ErrorKind::Shape);
            }
            let child = if frame.stream_map {
                match parent.layout() {
                    Layout::Struct(members) if parent.repr() == Repr::Map => {
                        if frame.pending {
                            members[frame.seen].child()()
                        } else {
                            Profile::inherited(&SCALAR)
                        }
                    }
                    Layout::Map { key, value } => {
                        if frame.pending {
                            value()
                        } else {
                            key()
                        }
                    }
                    _ => return self.codec(ErrorKind::Shape),
                }
            } else {
                match parent.layout() {
                    Layout::Sequence(child) => child(),
                    Layout::Tuple(children) => children.get(frame.seen).ok_or_else(|| {
                        self.failed = true;
                        StreamError::Codec(self.account.fail(ErrorKind::Shape, None))
                    })?(),
                    Layout::Struct(members) if parent.repr() == Repr::Array => members
                        .get(frame.seen)
                        .ok_or_else(|| {
                            self.failed = true;
                            StreamError::Codec(self.account.fail(ErrorKind::Shape, None))
                        })?
                        .child()(),
                    _ => return self.codec(ErrorKind::Shape),
                }
            };
            match parent.descend(child) {
                Ok(selected) => selected,
                Err(kind) => return self.codec(kind),
            }
        };
        let admitted = selected.layout().admits(kind)
            || matches!(kind, EventKind::Map) && matches!(selected.layout(), Layout::Struct(_)) && selected.repr() == Repr::Map
            || matches!(kind, EventKind::Sequence)
                && (matches!(selected.layout(), Layout::Tuple(_))
                    || matches!(selected.layout(), Layout::Struct(_)) && selected.repr() == Repr::Array);
        if !admitted {
            return self.codec(ErrorKind::Shape);
        }
        let result = selected.validate_local(&mut self.account, None);
        self.admit(result)?;
        Ok(selected)
    }

    fn complete_child(&mut self) -> Result<(), StreamError<S::Error>> {
        if self.account.used == 0 {
            return Ok(());
        }
        let index = self.account.used - 1;
        let frame = self.frames[index];
        if frame.stream_map {
            if frame.pending {
                let Some(next) = frame.seen.checked_add(1) else {
                    return self.codec(ErrorKind::Overflow);
                };
                self.frames[index].pending = false;
                self.frames[index].seen = next;
            } else {
                self.frames[index].pending = true;
            }
        } else {
            let Some(next) = frame.seen.checked_add(1) else {
                return self.codec(ErrorKind::Overflow);
            };
            self.frames[index].seen = next;
        }
        Ok(())
    }

    fn charge_write(&mut self, length: usize) -> Result<usize, StreamError<S::Error>> {
        let Some(end) = self.written.checked_add(length) else {
            return self.codec(ErrorKind::Overflow);
        };
        if end > self.account.limits.bytes {
            return self.codec(ErrorKind::Limit);
        }
        let result = self.account.count(length, None);
        self.admit(result)?;
        Ok(end)
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), StreamError<S::Error>> {
        let end = self.charge_write(bytes.len())?;
        if let Err(error) = self.sink.append_all(bytes) {
            self.failed = true;
            return Err(StreamError::Sink(error));
        }
        self.written = end;
        Ok(())
    }

    fn head(&mut self, major: u8, value: u64) -> Result<(), StreamError<S::Error>> {
        write_head_with(major, value, |head| self.write(head))
    }

    fn key(&mut self, major: u8, value: u64, payload: &[u8]) -> Result<(), StreamError<S::Error>> {
        let index = self.account.used - 1;
        let frame = self.frames[index];
        if let Some(parent) = frame.stream_profile
            && let Layout::Struct(members) = parent.layout()
        {
            let matches = match (members[frame.seen].key(), major) {
                (Key::Unsigned(expected), 0) => expected == value,
                (Key::Text(expected), 3) => expected.as_bytes() == payload,
                _ => false,
            };
            if !matches {
                return self.codec(ErrorKind::Shape);
            }
        }
        let Some(slots) = self.frames.len().checked_mul(2) else {
            return self.codec(ErrorKind::Overflow);
        };
        let width = self.keys.len() / slots;
        let base = index * 2 * width;
        let current = base + width;
        let mut head = [0; 9];
        let mut head_len = 0;
        let written: Result<(), Infallible> = write_head_with(major, value, |encoded| {
            head[..encoded.len()].copy_from_slice(encoded);
            head_len = encoded.len();
            Ok(())
        });
        match written {
            Ok(()) => {}
            Err(never) => match never {},
        }
        let Some(length) = head_len.checked_add(payload.len()) else {
            return self.codec(ErrorKind::Overflow);
        };
        if length > width {
            return self.codec(ErrorKind::Scratch);
        }
        let Some(comparison_work) = length.checked_add(1) else {
            return self.codec(ErrorKind::Overflow);
        };
        let result = self.account.count(comparison_work, None);
        self.admit(result)?;
        self.keys[current..current + head_len].copy_from_slice(&head[..head_len]);
        self.keys[current + head_len..current + length].copy_from_slice(payload);
        if let Some((from, to)) = frame.prior {
            match self.keys[from..to].cmp(&self.keys[current..current + length]) {
                core::cmp::Ordering::Less => {}
                core::cmp::Ordering::Equal => return self.codec(ErrorKind::DuplicateKey),
                core::cmp::Ordering::Greater => return self.codec(ErrorKind::Canonical),
            }
        }
        let end = self.charge_write(length)?;
        if let Err(error) = self.sink.append_all(&self.keys[current..current + length]) {
            self.failed = true;
            return Err(StreamError::Sink(error));
        }
        self.written = end;
        self.keys.copy_within(current..current + length, base);
        self.frames[index].prior = Some((base, base + length));
        Ok(())
    }

    fn scalar(&mut self, kind: EventKind, major: u8, value: u64, payload: &[u8]) -> Result<(), StreamError<S::Error>> {
        self.selected(kind)?;
        let result = self.account.item(None);
        self.admit(result)?;
        let key =
            self.account.used > 0 && self.frames[self.account.used - 1].stream_map && !self.frames[self.account.used - 1].pending;
        if key {
            self.key(major, value, payload)?;
        } else {
            self.head(major, value)?;
            if !payload.is_empty() {
                self.write(payload)?;
            }
        }
        self.complete_child()
    }

    fn begin(&mut self, kind: EventKind, major: u8, count: usize, map: bool) -> Result<(), StreamError<S::Error>> {
        let selected = self.selected(kind)?;
        let Ok(count_word) = u64::try_from(count) else {
            return self.codec(ErrorKind::Overflow);
        };
        let valid = match (selected.layout(), map, selected.repr()) {
            (Layout::Struct(members), true, Repr::Map) | (Layout::Struct(members), false, Repr::Array) => count == members.len(),
            (Layout::Map { .. }, true, _) | (Layout::Sequence(_), false, _) => true,
            (Layout::Tuple(children), false, _) => count == children.len(),
            _ => false,
        };
        if !valid {
            return self.codec(ErrorKind::Shape);
        }
        let result = self.account.item(None);
        self.admit(result)?;
        self.complete_child()?;
        let result = self.account.reserve(1, self.frames.len());
        let index = self.admit(result)?;
        self.frames[index] = StreamFrame {
            base: Frame {
                expected: Some(count),
                ..Frame::empty()
            },
            stream_profile: Some(selected),
            stream_map: map,
        };
        let result = self.account.enter();
        self.admit(result)?;
        self.head(major, count_word)
    }

    /// Begin a definite canonical map with a checked supplied count.
    ///
    /// # Errors
    /// Returns a codec, sink or latched refusal.
    pub fn begin_map(&mut self, count: usize) -> Result<(), StreamError<S::Error>> {
        self.begin(EventKind::Map, 5, count, true)
    }

    /// Begin a definite canonical array with a checked supplied count.
    ///
    /// # Errors
    /// Returns a codec, sink or latched refusal.
    pub fn begin_array(&mut self, count: usize) -> Result<(), StreamError<S::Error>> {
        self.begin(EventKind::Sequence, 4, count, false)
    }

    /// Emit one unsigned integer.
    ///
    /// # Errors
    /// Returns a codec, sink or latched refusal.
    pub fn unsigned(&mut self, value: u64) -> Result<(), StreamError<S::Error>> {
        self.scalar(EventKind::Scalar, 0, value, &[])
    }

    /// Emit one UTF-8 text value.
    ///
    /// # Errors
    /// Returns a codec, sink or latched refusal.
    pub fn text(&mut self, value: &str) -> Result<(), StreamError<S::Error>> {
        let Ok(length) = u64::try_from(value.len()) else {
            return self.codec(ErrorKind::Overflow);
        };
        self.scalar(EventKind::Scalar, 3, length, value.as_bytes())
    }

    /// Emit one byte string.
    ///
    /// # Errors
    /// Returns a codec, sink or latched refusal.
    pub fn bytes(&mut self, value: &[u8]) -> Result<(), StreamError<S::Error>> {
        let Ok(length) = u64::try_from(value.len()) else {
            return self.codec(ErrorKind::Overflow);
        };
        self.scalar(EventKind::Scalar, 2, length, value)
    }

    /// Emit one known reference word as a 32-byte string.
    ///
    /// # Errors
    /// Returns a codec, sink or latched refusal.
    pub fn reference_word(&mut self, word: &[u8; 32]) -> Result<(), StreamError<S::Error>> {
        self.scalar(EventKind::Reference, 2, 32, word)
    }

    /// Close the current compound after checking its declared count.
    ///
    /// # Errors
    /// Returns a codec or latched refusal.
    pub fn end(&mut self) -> Result<(), StreamError<S::Error>> {
        self.ready()?;
        let Some(index) = self.account.used.checked_sub(1) else {
            return self.codec(ErrorKind::Shape);
        };
        let frame = self.frames[index];
        if frame.pending || frame.expected != Some(frame.seen) {
            self.account.counts_agree = false;
            return self.codec(ErrorKind::Shape);
        }
        self.account.used = index;
        let result = self.account.leave();
        self.admit(result)
    }

    /// Accept one fully closed root and return its exact byte and item counters.
    ///
    /// # Errors
    /// Returns a codec or latched refusal; no completion follows a sink failure.
    pub fn finish(mut self) -> Result<StreamCompletion, StreamError<S::Error>> {
        self.ready()?;
        if self.account.used != 0 {
            return self.codec(ErrorKind::Shape);
        }
        let result = self.account.finish();
        self.admit(result)?;
        Ok(StreamCompletion {
            bytes: self.written,
            items: self.account.items,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::Member;

    static MAP: Layout = Layout::Map {
        key: scalar_profile,
        value: scalar_profile,
    };
    static SEQUENCE: Layout = Layout::Sequence(scalar_profile);
    static NESTED_SEQUENCE: Layout = Layout::Sequence(sequence_profile);
    static OPTION: Layout = Layout::Option(scalar_profile);
    static COMPOUND_KEY_MAP: Layout = Layout::Map {
        key: sequence_profile,
        value: scalar_profile,
    };
    static DEEP_MAP_SEQUENCE: Layout = Layout::Sequence(compound_key_map_profile);
    static DEEP_OUTER_SEQUENCE: Layout = Layout::Sequence(deep_map_sequence_profile);
    static STRUCT_MEMBERS: [Member; 2] = [
        Member::new("first", Key::Unsigned(0), scalar_profile),
        Member::new("second", Key::Text("b"), scalar_profile),
    ];
    static STRUCT_MAP: Layout = Layout::Struct(&STRUCT_MEMBERS);

    fn scalar_profile() -> Profile {
        Profile::declared(Mode::Canonical, Repr::Array, NonePolicy::Explicit, &SCALAR).expect("scalar metadata")
    }

    fn map_profile() -> Profile {
        Profile::declared(Mode::Canonical, Repr::Map, NonePolicy::Explicit, &MAP).expect("map metadata")
    }

    fn sequence_profile() -> Profile {
        Profile::declared(Mode::Canonical, Repr::Array, NonePolicy::Explicit, &SEQUENCE).expect("sequence metadata")
    }

    fn compound_key_map_profile() -> Profile {
        Profile::declared(Mode::Canonical, Repr::Map, NonePolicy::Explicit, &COMPOUND_KEY_MAP).expect("compound-key map metadata")
    }

    fn deep_map_sequence_profile() -> Profile {
        Profile::declared(Mode::Canonical, Repr::Array, NonePolicy::Explicit, &DEEP_MAP_SEQUENCE)
            .expect("inner sequence metadata")
    }

    fn deep_outer_sequence_profile() -> Profile {
        Profile::declared(Mode::Canonical, Repr::Array, NonePolicy::Explicit, &DEEP_OUTER_SEQUENCE)
            .expect("outer sequence metadata")
    }

    fn nested_sequence_profile() -> Profile {
        Profile::declared(Mode::Canonical, Repr::Array, NonePolicy::Explicit, &NESTED_SEQUENCE).expect("nested metadata")
    }

    fn struct_map_profile() -> Profile {
        Profile::declared(Mode::Canonical, Repr::Map, NonePolicy::Explicit, &STRUCT_MAP).expect("struct-map metadata")
    }

    fn limits() -> Limits {
        Limits {
            bytes: 128,
            items: 16,
            depth: 3,
            scratch: 3,
            work: 256,
        }
    }

    #[derive(Default)]
    struct TestSink {
        bytes: Vec<u8>,
        calls: usize,
        fail_at: Option<usize>,
    }

    impl ByteSink for TestSink {
        type Error = &'static str;

        fn append_all(&mut self, bytes: &[u8]) -> Result<(), Self::Error> {
            self.calls += 1;
            if self.fail_at == Some(self.calls) {
                self.bytes.extend_from_slice(&bytes[..bytes.len().min(1)]);
                return Err("sink refused");
            }
            self.bytes.extend_from_slice(bytes);
            Ok(())
        }
    }

    fn compound_map_key_refusal(second: u64) {
        let mut sink = TestSink::default();
        let mut frames = [StreamFrame::empty(); 3];
        let mut keys = [0; 96];
        let profile = compound_key_map_profile();
        match begin_profiled_stream(&mut sink, &profile, &mut frames, &mut keys, limits()) {
            Err(StreamError::Codec(error)) if error.kind() == ErrorKind::Unsupported => {}
            Ok(mut encoder) => {
                encoder.begin_map(2).expect("map head");
                for key in [1, second] {
                    encoder.begin_array(1).expect("key array");
                    encoder.unsigned(key).expect("key content");
                    encoder.end().expect("key end");
                    encoder.unsigned(0).expect("value");
                }
                encoder.end().expect("map end");
                assert!(encoder.finish().is_err(), "duplicate or descending compound key completed");
                panic!("compound map profile was admitted");
            }
            Err(error) => panic!("compound map refused with the wrong cause: {error:?}"),
        }
        assert_eq!(sink.calls, 0, "compound keys are refused before delivery");
        assert!(sink.bytes.is_empty(), "compound keys leave no byte prefix");
    }

    /// ´test:unit:profiled-sink-duplicate-compound-key-refused´
    #[test]
    fn profiled_sink_duplicate_compound_key_refused() {
        compound_map_key_refusal(1);
    }

    /// ´test:unit:profiled-sink-descending-compound-key-refused´
    #[test]
    fn profiled_sink_descending_compound_key_refused() {
        compound_map_key_refusal(0);
    }

    /// ´test:unit:profiled-sink-deep-compound-key-refused´
    #[test]
    fn profiled_sink_deep_compound_key_refused() {
        let mut sink = TestSink::default();
        let mut frames = [StreamFrame::empty(); 4];
        let mut keys = [0; 128];
        let mut admitted = limits();
        admitted.depth = 5;
        admitted.scratch = 4;
        assert!(matches!(
            begin_profiled_stream(&mut sink, &deep_outer_sequence_profile(), &mut frames, &mut keys, admitted),
            Err(StreamError::Codec(error)) if error.kind() == ErrorKind::Unsupported
        ));
        assert_eq!(sink.calls, 0, "deep compound keys are refused before delivery");
        assert!(sink.bytes.is_empty(), "deep compound keys leave no prefix");
    }

    /// ´test:unit:profiled-sink-walk-work-before-delivery´
    #[test]
    fn profiled_sink_walk_work_before_delivery() {
        let mut sink = TestSink::default();
        let mut frames = [StreamFrame::empty(); 3];
        let mut keys = [0; 96];
        let profile = map_profile();
        let mut short = limits();
        short.work = 2;
        assert!(matches!(
            begin_profiled_stream(&mut sink, &profile, &mut frames, &mut keys, short),
            Err(StreamError::Codec(error)) if error.kind() == ErrorKind::Limit
        ));
        assert_eq!(sink.calls, 0, "walk limit is checked before sink delivery");
        short.work = 3;
        let encoder = begin_profiled_stream(&mut sink, &profile, &mut frames, &mut keys, short).expect("exact walk work");
        assert_eq!(encoder.account.work, 3, "root, key and value layouts were charged");
        assert_eq!(sink.calls, 0, "admission has not delivered bytes");
    }

    /// ´test:unit:profiled-sink-unsupported-before-delivery´
    #[test]
    fn profiled_sink_unsupported_before_delivery() {
        for profile in [
            Profile::declared(Mode::Canonical, Repr::Array, NonePolicy::Explicit, &OPTION).expect("option profile"),
            nested_sequence_profile(),
        ] {
            let mut sink = TestSink::default();
            let mut frames = [StreamFrame::empty(); 3];
            let mut keys = [0; 96];
            let mut tight = limits();
            tight.scratch = 1;
            assert!(matches!(
                begin_profiled_stream(&mut sink, &profile, &mut frames, &mut keys, tight),
                Err(StreamError::Codec(error)) if error.kind() == ErrorKind::Unsupported
            ));
            assert_eq!(sink.calls, 0, "unsupported profile cannot call sink");
            assert!(sink.bytes.is_empty(), "unsupported profile leaves no prefix");
        }
    }

    /// ´test:unit:profiled-sink-struct-map-root´
    #[test]
    fn profiled_sink_struct_map_root() {
        let mut sink = TestSink::default();
        let mut frames = [StreamFrame::empty(); 3];
        let mut keys = [0; 96];
        let profile = struct_map_profile();
        let mut encoder = begin_profiled_stream(&mut sink, &profile, &mut frames, &mut keys, limits()).expect("entry");
        encoder.begin_map(2).expect("struct map");
        encoder.unsigned(0).expect("first key");
        encoder.unsigned(1).expect("first value");
        encoder.text("b").expect("second key");
        encoder.unsigned(2).expect("second value");
        encoder.end().expect("struct map end");
        assert_eq!(encoder.finish().expect("complete").items(), 5);
        assert_eq!(sink.bytes, [0xa2, 0, 1, 0x61, b'b', 2]);

        let mut sink = TestSink::default();
        let mut encoder = begin_profiled_stream(&mut sink, &profile, &mut frames, &mut keys, limits()).expect("entry");
        encoder.begin_map(2).expect("struct map");
        assert!(matches!(encoder.unsigned(1), Err(StreamError::Codec(error)) if error.kind() == ErrorKind::Shape));
        assert_eq!(sink.bytes, [0xa2], "wrong declared key is not dispatched");
    }

    /// ´test:unit:profiled-sink-canonical-keys´
    #[test]
    fn profiled_sink_canonical_keys() {
        let mut sink = TestSink::default();
        let mut frames = [StreamFrame::empty(); 3];
        let mut keys = [0; 96];
        let profile = map_profile();
        let mut encoder = begin_profiled_stream(&mut sink, &profile, &mut frames, &mut keys, limits()).expect("entry");
        encoder.begin_map(2).expect("map");
        encoder.text("ab").expect("first key");
        encoder.unsigned(1).expect("first value");
        encoder.text("ac").expect("second key");
        encoder.unsigned(2).expect("second value");
        encoder.end().expect("closed map");
        assert_eq!(encoder.finish().expect("complete"), StreamCompletion { bytes: 9, items: 5 });
        assert_eq!(sink.bytes, [0xa2, 0x62, b'a', b'b', 1, 0x62, b'a', b'c', 2]);

        let mut sink = TestSink::default();
        let profile = map_profile();
        let mut encoder = begin_profiled_stream(&mut sink, &profile, &mut frames, &mut keys, limits()).expect("entry");
        encoder.begin_map(2).expect("map");
        encoder.text("ac").expect("first key");
        encoder.unsigned(1).expect("first value");
        assert!(matches!(encoder.text("ab"), Err(StreamError::Codec(error)) if error.kind() == ErrorKind::Canonical));
        assert!(matches!(encoder.finish(), Err(StreamError::Latched)));

        let mut sink = TestSink::default();
        let mut encoder = begin_profiled_stream(&mut sink, &profile, &mut frames, &mut keys, limits()).expect("entry");
        encoder.begin_map(2).expect("map");
        encoder.unsigned(1).expect("first key");
        encoder.unsigned(2).expect("first value");
        assert!(matches!(encoder.unsigned(1), Err(StreamError::Codec(error)) if error.kind() == ErrorKind::DuplicateKey));
        assert!(matches!(encoder.finish(), Err(StreamError::Latched)));
    }

    /// ´test:unit:profiled-sink-failure-latches´
    #[test]
    fn profiled_sink_failure_latches() {
        let mut sink = TestSink {
            fail_at: Some(2),
            ..TestSink::default()
        };
        let mut frames = [StreamFrame::empty(); 3];
        let mut keys = [0; 96];
        let profile = map_profile();
        let mut encoder = begin_profiled_stream(&mut sink, &profile, &mut frames, &mut keys, limits()).expect("entry");
        encoder.begin_map(1).expect("map head");
        assert!(matches!(encoder.unsigned(0), Err(StreamError::Sink("sink refused"))));
        assert!(matches!(encoder.unsigned(1), Err(StreamError::Latched)));
        assert!(matches!(encoder.finish(), Err(StreamError::Latched)));
        assert!(!sink.bytes.is_empty(), "the sink may keep a failed prefix");
    }

    /// ´test:unit:profiled-sink-count-and-scratch-refusals´
    #[test]
    fn profiled_sink_count_and_scratch_refusals() {
        let mut sink = TestSink::default();
        let mut frames = [StreamFrame::empty(); 3];
        let mut keys = [0; 96];
        let profile = map_profile();
        let mut encoder = begin_profiled_stream(&mut sink, &profile, &mut frames, &mut keys, limits()).expect("entry");
        encoder.begin_map(2).expect("map");
        encoder.unsigned(0).expect("key");
        encoder.unsigned(1).expect("value");
        assert!(matches!(encoder.end(), Err(StreamError::Codec(error)) if error.kind() == ErrorKind::Shape));
        assert!(matches!(encoder.finish(), Err(StreamError::Latched)));

        let mut short_keys = [0; 6];
        let mut sink = TestSink::default();
        let profile = map_profile();
        let mut encoder = begin_profiled_stream(&mut sink, &profile, &mut frames, &mut short_keys, limits()).expect("entry");
        encoder.begin_map(1).expect("map");
        assert!(matches!(encoder.text("ab"), Err(StreamError::Codec(error)) if error.kind() == ErrorKind::Scratch));
        assert!(matches!(encoder.finish(), Err(StreamError::Latched)));
    }

    /// ´test:unit:profiled-sink-extra-count-and-open-compound´
    #[test]
    fn profiled_sink_extra_count_and_open_compound() {
        let profile = sequence_profile();
        let mut frames = [StreamFrame::empty(); 3];
        let mut keys = [0; 96];
        let mut sink = TestSink::default();
        let mut encoder = begin_profiled_stream(&mut sink, &profile, &mut frames, &mut keys, limits()).expect("entry");
        encoder.begin_array(1).expect("array head");
        encoder.unsigned(1).expect("declared element");
        assert!(matches!(encoder.unsigned(2), Err(StreamError::Codec(error)) if error.kind() == ErrorKind::Shape));
        assert_eq!(sink.bytes, [0x81, 1], "extra element is not dispatched");

        let mut sink = TestSink::default();
        let mut encoder = begin_profiled_stream(&mut sink, &profile, &mut frames, &mut keys, limits()).expect("entry");
        encoder.begin_array(1).expect("array head");
        encoder.unsigned(1).expect("declared element");
        assert!(matches!(encoder.finish(), Err(StreamError::Codec(error)) if error.kind() == ErrorKind::Shape));
        assert_eq!(sink.bytes, [0x81, 1], "unfinished compound has no completion");
    }

    /// ´test:unit:profiled-sink-sequence-and-bounds´
    #[test]
    fn profiled_sink_sequence_and_bounds() {
        let profile = sequence_profile();
        let mut frames = [StreamFrame::empty(); 1];
        let mut keys = [0; 32];
        let mut sink = TestSink::default();
        let mut encoder = begin_profiled_stream(&mut sink, &profile, &mut frames, &mut keys, limits()).expect("entry");
        encoder.begin_array(2).expect("array head");
        encoder.bytes(&[3, 4]).expect("byte word");
        encoder.reference_word(&[7; 32]).expect("reference word");
        encoder.end().expect("closed array");
        assert_eq!(encoder.finish().expect("complete"), StreamCompletion { bytes: 38, items: 3 });
        assert_eq!(&sink.bytes[..5], &[0x82, 0x42, 3, 4, 0x58]);
        assert_eq!(&sink.bytes[5..7], &[0x20, 7]);

        let mut tight = limits();
        tight.bytes = 37;
        let mut sink = TestSink::default();
        let mut encoder = begin_profiled_stream(&mut sink, &profile, &mut frames, &mut keys, tight).expect("entry");
        encoder.begin_array(2).expect("array head");
        encoder.bytes(&[3, 4]).expect("byte word");
        assert!(matches!(encoder.reference_word(&[7; 32]), Err(StreamError::Codec(error)) if error.kind() == ErrorKind::Limit));
        assert!(matches!(encoder.finish(), Err(StreamError::Latched)));
        assert_eq!(sink.bytes.len(), 6, "the refused payload is not dispatched");

        let mut tight = limits();
        tight.items = 1;
        let mut sink = TestSink::default();
        let mut encoder = begin_profiled_stream(&mut sink, &profile, &mut frames, &mut keys, tight).expect("entry");
        encoder.begin_array(1).expect("array head");
        assert!(matches!(encoder.bytes(&[3]), Err(StreamError::Codec(error)) if error.kind() == ErrorKind::Limit));
        assert_eq!(sink.bytes, [0x81]);

        let mut tight = limits();
        tight.depth = 1;
        let mut sink = TestSink::default();
        assert!(
            matches!(begin_profiled_stream(&mut sink, &profile, &mut frames, &mut keys, tight), Err(StreamError::Codec(error)) if error.kind() == ErrorKind::Unsupported)
        );
        assert!(sink.bytes.is_empty(), "the refused profile is not dispatched");

        let mut tight = limits();
        tight.work = 2;
        let mut sink = TestSink::default();
        let mut encoder = begin_profiled_stream(&mut sink, &profile, &mut frames, &mut keys, tight).expect("entry");
        assert!(matches!(encoder.begin_array(1), Err(StreamError::Codec(error)) if error.kind() == ErrorKind::Limit));
        assert!(sink.bytes.is_empty(), "the refused head is not dispatched");
    }
}
