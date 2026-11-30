#![cfg(feature = "serde")]

use pn_cbor_serde::serde::Deserialize;
use pn_cbor_serde::serde::Serialize;
use pn_cbor_serde::serde::de::{self, DeserializeSeed, SeqAccess, Visitor};
use pn_cbor_serde::serde::ser::SerializeSeq;
use pn_cbor_serde::{ErrorKind, Frame, Limits, Mode, NonePolicy, Profile, Repr, from_seed, from_slice, to_slice};

fn profile() -> Profile {
    Profile::new(Mode::Canonical, Repr::Array, NonePolicy::Explicit)
}
fn limits() -> Limits {
    Limits {
        bytes: 64,
        items: 16,
        depth: 8,
        scratch: 512,
        work: 256,
    }
}

struct Swallow;
impl Serialize for Swallow {
    fn serialize<S: pn_cbor_serde::serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(1))?;
        drop(seq.serialize_element(&'x'));
        seq.end()
    }
}

struct Abandon;
impl Serialize for Abandon {
    fn serialize<S: pn_cbor_serde::serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_seq(Some(1))?.end()
    }
}

struct CustomFailure;
impl Serialize for CustomFailure {
    fn serialize<S: pn_cbor_serde::serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
        Err(pn_cbor_serde::serde::ser::Error::custom("caller refusal"))
    }
}

struct SwallowCustom;
impl Serialize for SwallowCustom {
    fn serialize<S: pn_cbor_serde::serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(0))?;
        drop(seq.serialize_element(&CustomFailure));
        seq.end()
    }
}

struct Unwind;
impl Serialize for Unwind {
    fn serialize<S: pn_cbor_serde::serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(2))?;
        seq.serialize_element(&1u8)?;
        panic!("caller panic");
    }
}

struct EmptySeed;
impl<'de> DeserializeSeed<'de> for EmptySeed {
    type Value = ();
    fn deserialize<D: de::Deserializer<'de>>(self, _: D) -> Result<Self::Value, D::Error> {
        Ok(())
    }
}

#[derive(Debug)]
struct EmptySequence;
impl<'de> Deserialize<'de> for EmptySequence {
    fn deserialize<D: de::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visit;
        impl<'de> Visitor<'de> for Visit {
            type Value = EmptySequence;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a sequence with one child")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut access: A) -> Result<Self::Value, A::Error> {
                let _ = access.next_element_seed(EmptySeed)?;
                Ok(EmptySequence)
            }
        }
        deserializer.deserialize_seq(Visit)
    }
}

/// A swallowed child refusal does not publish its partial prefix.
/// ´test:integration:limits-and-completion´
#[test]
fn limits_and_completion() {
    let mut out = [0xaau8; 32];
    let mut frames = [Frame::empty(); 8];
    assert_eq!(
        to_slice(&Swallow, &profile(), &mut out, &mut frames, limits())
            .expect_err("sticky")
            .kind(),
        ErrorKind::Unsupported
    );
    assert_eq!(out[0], 0);
    assert_eq!(out[1], 0xaa);
    assert_eq!(
        to_slice(&SwallowCustom, &profile(), &mut out, &mut frames, limits())
            .expect_err("custom sticky")
            .kind(),
        ErrorKind::Shape
    );
    assert_eq!(
        to_slice(&Abandon, &profile(), &mut out, &mut frames, limits())
            .expect_err("abandoned")
            .kind(),
        ErrorKind::Shape
    );
    let mut zero = limits();
    zero.items = 0;
    assert_eq!(
        to_slice(&1u8, &profile(), &mut out, &mut frames, zero)
            .expect_err("zero")
            .kind(),
        ErrorKind::Limit
    );
    zero = limits();
    zero.bytes = 0;
    assert_eq!(
        to_slice(&1u8, &profile(), &mut out, &mut frames, zero)
            .expect_err("bytes")
            .kind(),
        ErrorKind::Limit
    );
    zero = limits();
    zero.depth = 0;
    assert_eq!(
        to_slice(&1u8, &profile(), &mut out, &mut frames, zero)
            .expect_err("depth")
            .kind(),
        ErrorKind::Limit
    );
    zero = limits();
    zero.work = 0;
    assert_eq!(
        to_slice(&1u8, &profile(), &mut out, &mut frames, zero)
            .expect_err("work")
            .kind(),
        ErrorKind::Limit
    );
    zero = limits();
    zero.scratch = 0;
    assert_eq!(
        to_slice(&(1u8,), &profile(), &mut out, &mut frames, zero)
            .expect_err("scratch")
            .kind(),
        ErrorKind::Scratch
    );
    let mut short = [0xabu8; 2];
    assert_eq!(
        to_slice(&(1u8, 1000u16), &profile(), &mut short, &mut frames, limits())
            .expect_err("output")
            .kind(),
        ErrorKind::Output
    );
    assert_eq!(short, [0, 0]);
}

/// A seed must consume one item before a container can count it.
/// ´test:integration:empty-seed-refuses´
#[test]
fn empty_seed_refuses() {
    let mut frames = [Frame::empty(); 8];
    for (bytes, mode) in [(&[0x81, 0x01][..], Mode::Canonical), (&[0x9f, 0x01, 0xff][..], Mode::General)] {
        let profile = Profile::new(mode, Repr::Array, NonePolicy::Explicit);
        let error = from_slice::<EmptySequence>(bytes, &profile, &mut frames, limits()).expect_err("seed read nothing");
        assert_eq!(error.kind(), ErrorKind::Shape);
    }
    let error = from_seed(&[0x01], EmptySeed, &profile(), &mut frames, limits()).expect_err("root seed read nothing");
    assert_eq!(error.kind(), ErrorKind::Shape);
}

/// The cleanup guard clears exactly the written prefix during unwinding.
/// ´test:integration:unwind-clears-prefix´
#[test]
fn unwind_clears_prefix() {
    let mut out = [0xaau8; 32];
    let mut frames = [Frame::empty(); 8];
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = to_slice(&Unwind, &profile(), &mut out, &mut frames, limits());
    }));
    assert!(caught.is_err());
    assert_eq!(&out[..2], &[0, 0]);
    assert_eq!(out[2], 0xaa);
}
