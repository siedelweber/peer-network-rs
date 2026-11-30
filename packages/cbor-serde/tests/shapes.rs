#![cfg(feature = "serde")]

use pn_cbor_serde::serde::de::{self, EnumAccess, MapAccess, SeqAccess, VariantAccess, Visitor};
use pn_cbor_serde::serde::ser::{SerializeMap, SerializeSeq, SerializeStruct, SerializeStructVariant, SerializeTupleVariant};
use pn_cbor_serde::serde::{Deserialize, Serialize};
use pn_cbor_serde::{ErrorKind, Frame, Limits, Mode, NonePolicy, Profile, Repr, from_slice, to_slice};

fn limits() -> Limits {
    Limits {
        bytes: 256,
        items: 64,
        depth: 16,
        scratch: 4096,
        work: 2048,
    }
}

#[derive(Debug, PartialEq)]
struct Pair {
    a: u8,
    b: bool,
}

#[derive(Debug, PartialEq)]
enum Four {
    Unit,
    New(u8),
    Tuple(u8, bool),
    Struct { a: u8, b: bool },
}

impl Serialize for Four {
    fn serialize<S: pn_cbor_serde::serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Unit => serializer.serialize_unit_variant("Four", 0, "Unit"),
            Self::New(value) => serializer.serialize_newtype_variant("Four", 1, "New", value),
            Self::Tuple(a, b) => {
                let mut tuple = serializer.serialize_tuple_variant("Four", 2, "Tuple", 2)?;
                tuple.serialize_field(a)?;
                tuple.serialize_field(b)?;
                tuple.end()
            }
            Self::Struct { a, b } => {
                let mut fields = serializer.serialize_struct_variant("Four", 3, "Struct", 2)?;
                fields.serialize_field("a", a)?;
                fields.serialize_field("b", b)?;
                fields.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for Four {
    fn deserialize<D: de::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct FourVisitor;
        struct PairVisitor;
        impl<'de> Visitor<'de> for PairVisitor {
            type Value = (u8, bool);
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("two members")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let a = seq.next_element()?.ok_or_else(|| de::Error::custom("a"))?;
                let b = seq.next_element()?.ok_or_else(|| de::Error::custom("b"))?;
                Ok((a, b))
            }
        }
        impl<'de> Visitor<'de> for FourVisitor {
            type Value = Four;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("four forms")
            }
            fn visit_enum<A: EnumAccess<'de>>(self, data: A) -> Result<Self::Value, A::Error> {
                let (index, variant) = data.variant::<u32>()?;
                match index {
                    0 => {
                        variant.unit_variant()?;
                        Ok(Four::Unit)
                    }
                    1 => Ok(Four::New(variant.newtype_variant()?)),
                    2 => {
                        let (a, b) = variant.tuple_variant(2, PairVisitor)?;
                        Ok(Four::Tuple(a, b))
                    }
                    3 => {
                        let (a, b) = variant.struct_variant(&["a", "b"], PairVisitor)?;
                        Ok(Four::Struct { a, b })
                    }
                    _ => Err(de::Error::custom("variant")),
                }
            }
        }
        deserializer.deserialize_enum("Four", &["Unit", "New", "Tuple", "Struct"], FourVisitor)
    }
}

impl Serialize for Pair {
    fn serialize<S: pn_cbor_serde::serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut fields = serializer.serialize_struct("Pair", 2)?;
        fields.serialize_field("a", &self.a)?;
        fields.serialize_field("b", &self.b)?;
        fields.end()
    }
}

impl<'de> Deserialize<'de> for Pair {
    fn deserialize<D: de::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct PairVisitor;
        impl<'de> Visitor<'de> for PairVisitor {
            type Value = Pair;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a pair")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Pair, A::Error> {
                let a = seq.next_element()?.ok_or_else(|| de::Error::custom("a"))?;
                let b = seq.next_element()?.ok_or_else(|| de::Error::custom("b"))?;
                Ok(Pair { a, b })
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Pair, A::Error> {
                let mut a = None;
                let mut b = None;
                while let Some(key) = map.next_key::<&str>()? {
                    match key {
                        "a" => a = Some(map.next_value()?),
                        "b" => b = Some(map.next_value()?),
                        _ => return Err(de::Error::custom("key")),
                    }
                }
                Ok(Pair {
                    a: a.ok_or_else(|| de::Error::custom("a"))?,
                    b: b.ok_or_else(|| de::Error::custom("b"))?,
                })
            }
        }
        deserializer.deserialize_struct("Pair", &["a", "b"], PairVisitor)
    }
}

/// A manually authored serde shape uses the same literal bytes in both directions.
/// ´test:integration:shape-roundtrip´
#[test]
fn shape_roundtrip() {
    for (repr, expected) in [
        (Repr::Array, &[0x82, 0x07, 0xf5][..]),
        (Repr::Map, &[0xa2, 0x61, b'a', 0x07, 0x61, b'b', 0xf5][..]),
    ] {
        let profile = Profile::new(Mode::Canonical, repr, NonePolicy::Explicit);
        let mut out = [0xaau8; 256];
        let mut frames = [Frame::empty(); 32];
        let used = to_slice(&Pair { a: 7, b: true }, &profile, &mut out, &mut frames, limits()).expect("write");
        assert_eq!(&out[..used], expected);
        assert_eq!(out[used], 0xaa);
        let actual: Pair = from_slice(expected, &profile, &mut frames, limits()).expect("read");
        assert_eq!(actual, Pair { a: 7, b: true });
        if repr == Repr::Map {
            let duplicate = [0xa2, 0x61, b'a', 0x07, 0x61, b'a', 0x08];
            assert_eq!(
                from_slice::<Pair>(&duplicate, &profile, &mut frames, limits())
                    .expect_err("duplicate key")
                    .kind(),
                ErrorKind::DuplicateKey
            );
            let unsorted = [0xa2, 0x61, b'b', 0xf5, 0x61, b'a', 0x07];
            assert_eq!(
                from_slice::<Pair>(&unsorted, &profile, &mut frames, limits())
                    .expect_err("unsorted key")
                    .kind(),
                ErrorKind::Canonical
            );
        }
    }
    for mode in [Mode::Canonical, Mode::General] {
        let profile = Profile::new(mode, Repr::Array, NonePolicy::Explicit);
        let mut out = [0u8; 32];
        let mut frames = [Frame::empty(); 16];
        for (value, literal) in [
            (Four::Unit, &[0x81, 0x00][..]),
            (Four::New(7), &[0x82, 0x01, 0x07][..]),
            (Four::Tuple(7, true), &[0x82, 0x02, 0x82, 0x07, 0xf5][..]),
            (Four::Struct { a: 7, b: true }, &[0x82, 0x03, 0x82, 0x07, 0xf5][..]),
        ] {
            let size = to_slice(&value, &profile, &mut out, &mut frames, limits()).expect("enum write");
            assert_eq!(&out[..size], literal);
            assert_eq!(
                from_slice::<Four>(literal, &profile, &mut frames, limits()).expect("enum read"),
                value
            );
        }
    }
}

/// Explicit options preserve their two shapes at the root.
/// ´test:integration:explicit-option-root´
#[test]
fn explicit_option_root() {
    let profile = Profile::new(Mode::Canonical, Repr::Array, NonePolicy::Explicit);
    let mut out = [0u8; 16];
    let mut frames = [Frame::empty(); 4];
    let used = to_slice(&Some(9u8), &profile, &mut out, &mut frames, limits()).expect("some");
    assert_eq!(&out[..used], &[0x82, 0x01, 0x09]);
    assert_eq!(
        from_slice::<Option<u8>>(&out[..used], &profile, &mut frames, limits()).expect("read"),
        Some(9)
    );
    let used = to_slice(&Option::<u8>::None, &profile, &mut out, &mut frames, limits()).expect("none");
    assert_eq!(&out[..used], &[0x81, 0x00]);
}

struct IndefiniteKey;

impl Serialize for IndefiniteKey {
    fn serialize<S: pn_cbor_serde::serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(None)?;
        seq.serialize_element(&1u8)?;
        seq.serialize_element(&2u8)?;
        seq.end()
    }
}

struct EquivalentKeys;

impl Serialize for EquivalentKeys {
    fn serialize<S: pn_cbor_serde::serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(3))?;
        map.serialize_entry(&(1u8, 2u8), &0u8)?;
        map.serialize_entry("other", &0u8)?;
        map.serialize_entry(&IndefiniteKey, &1u8)?;
        map.end()
    }
}

/// General map keys are compared by meaning across definite and indefinite arrays.
/// ´test:integration:general-key-meaning´
#[test]
fn general_key_meaning() {
    let profile = Profile::new(Mode::General, Repr::Map, NonePolicy::Explicit);
    let mut out = [0xabu8; 64];
    let mut frames = [Frame::empty(); 32];
    let refusal = to_slice(&EquivalentKeys, &profile, &mut out, &mut frames, limits()).expect_err("duplicate");
    assert_eq!(refusal.kind(), ErrorKind::DuplicateKey);
    assert_eq!(&out[..16], &[0; 16]);
    assert_eq!(out[16], 0xab);
}
