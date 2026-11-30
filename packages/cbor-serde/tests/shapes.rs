#![cfg(feature = "serde")]

use pn_cbor_serde::serde::de::{self, EnumAccess, MapAccess, SeqAccess, VariantAccess, Visitor};
use pn_cbor_serde::serde::ser::{
    SerializeMap, SerializeSeq, SerializeStruct, SerializeStructVariant, SerializeTuple, SerializeTupleStruct,
    SerializeTupleVariant,
};
use pn_cbor_serde::serde::{Deserialize, Serialize};
use pn_cbor_serde::{
    CodecProfile, ErrorKind, Frame, Key, Layout, Limits, Member, Mode, NonePolicy, Profile, Repr, Variant, encoded_profiled_len,
    from_profiled_slice, from_slice, to_profiled_slice, to_slice,
};

fn limits() -> Limits {
    Limits {
        bytes: 256,
        items: 64,
        depth: 16,
        scratch: 4096,
        work: 2048,
    }
}

#[derive(Clone, Copy, Debug)]
enum WrongEvent {
    Scalar,
    Reference,
    Option,
    Sequence,
    Tuple,
    TupleStruct,
    Map,
    Struct,
    Newtype,
    UnitVariant,
    NewtypeVariant,
    TupleVariant,
    StructVariant,
}

impl CodecProfile for WrongEvent {
    const PROFILE: Profile = match Profile::declared(Mode::Canonical, Repr::Array, NonePolicy::Explicit, &Layout::Unit) {
        Some(profile) => profile,
        None => panic!("invalid unit layout"),
    };
}

impl Serialize for WrongEvent {
    fn serialize<S: pn_cbor_serde::serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Scalar => serializer.serialize_u8(0),
            Self::Reference => pn_cbor_serde::Ref::from_word([0; 32]).serialize(serializer),
            Self::Option => serializer.serialize_none(),
            Self::Sequence => serializer.serialize_seq(Some(0))?.end(),
            Self::Tuple => serializer.serialize_tuple(0)?.end(),
            Self::TupleStruct => serializer.serialize_tuple_struct("T", 0)?.end(),
            Self::Map => serializer.serialize_map(Some(0))?.end(),
            Self::Struct => serializer.serialize_struct("S", 0)?.end(),
            Self::Newtype => serializer.serialize_newtype_struct("N", &()),
            Self::UnitVariant => serializer.serialize_unit_variant("E", 0, "U"),
            Self::NewtypeVariant => serializer.serialize_newtype_variant("E", 1, "N", &0u8),
            Self::TupleVariant => serializer.serialize_tuple_variant("E", 2, "T", 0)?.end(),
            Self::StructVariant => serializer.serialize_struct_variant("E", 3, "S", 0)?.end(),
        }
    }
}

/// Each event kind is refused by a different declared layout before either writer pass emits bytes.
/// ´test:integration:wrong-event-kinds-refuse-in-both-passes´
#[test]
fn wrong_event_kinds_refuse_in_both_passes() {
    let mut out = [0xaa; 64];
    let mut frames = [Frame::empty(); 8];
    for event in [
        WrongEvent::Scalar,
        WrongEvent::Reference,
        WrongEvent::Option,
        WrongEvent::Sequence,
        WrongEvent::Tuple,
        WrongEvent::TupleStruct,
        WrongEvent::Map,
        WrongEvent::Struct,
        WrongEvent::Newtype,
        WrongEvent::UnitVariant,
        WrongEvent::NewtypeVariant,
        WrongEvent::TupleVariant,
        WrongEvent::StructVariant,
    ] {
        assert_eq!(
            to_slice(&event, &WrongEvent::PROFILE, &mut out, &mut frames, limits())
                .expect_err("single-pass wrong event")
                .kind(),
            ErrorKind::Shape,
            "{event:?}"
        );
        assert_eq!(
            encoded_profiled_len(&event, limits())
                .expect_err("count-pass wrong event")
                .kind(),
            ErrorKind::Shape,
            "{event:?}"
        );
        assert_eq!(
            to_profiled_slice(&event, &mut out, &mut frames, limits())
                .expect_err("count-pass wrong event")
                .kind(),
            ErrorKind::Shape,
            "{event:?}"
        );
        assert_eq!(out, [0xaa; 64], "{event:?}");
    }
    let scalar =
        Profile::declared(Mode::Canonical, Repr::Array, NonePolicy::Explicit, &Layout::Scalar).expect("valid scalar layout");
    assert_eq!(
        to_slice(&(), &scalar, &mut out, &mut frames, limits())
            .expect_err("unit under scalar layout")
            .kind(),
        ErrorKind::Shape
    );
    assert_eq!(out, [0xaa; 64]);
}

/// A wrong read event is refused at its start, even with no work allowance to spend.
/// ´test:integration:wrong-reader-event-precedes-work´
#[test]
fn wrong_reader_event_precedes_work() {
    let unit = Profile::declared(Mode::Canonical, Repr::Array, NonePolicy::Explicit, &Layout::Unit).expect("valid unit layout");
    let scalar =
        Profile::declared(Mode::Canonical, Repr::Array, NonePolicy::Explicit, &Layout::Scalar).expect("valid scalar layout");
    let mut frames = [Frame::empty(); 8];
    let no_work = Limits { work: 0, ..limits() };
    assert_eq!(
        from_slice::<u8>(&[0], &unit, &mut frames, no_work)
            .expect_err("scalar under unit layout")
            .kind(),
        ErrorKind::Shape
    );
    assert_eq!(
        from_slice::<()>(&[0xf6], &scalar, &mut frames, no_work)
            .expect_err("unit under scalar layout")
            .kind(),
        ErrorKind::Shape
    );
    assert_eq!(
        from_slice::<Vec<u8>>(&[0x80], &unit, &mut frames, no_work)
            .expect_err("sequence under unit layout")
            .kind(),
        ErrorKind::Shape
    );
    assert_eq!(
        from_slice::<Four>(&[0x81, 0], &unit, &mut frames, no_work)
            .expect_err("enum under unit layout")
            .kind(),
        ErrorKind::Shape
    );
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

fn child_u8() -> Profile {
    <u8 as CodecProfile>::PROFILE
}

fn child_bool() -> Profile {
    <bool as CodecProfile>::PROFILE
}

fn child_option_u8() -> Profile {
    <Option<u8> as CodecProfile>::PROFILE
}

/// A struct variant's body validates omission order before reading its first member.
/// ´test:integration:variant-body-validates-before-members´
#[test]
fn variant_body_validates_before_members() {
    const PROFILE: Profile = match Profile::declared(
        Mode::Canonical,
        Repr::Array,
        NonePolicy::Omit,
        &Layout::Enum(&[Variant::new(
            "Struct",
            3,
            &Layout::Struct(&[
                Member::new("a", Key::Unsigned(0), child_option_u8),
                Member::new("b", Key::Unsigned(1), child_bool),
            ]),
        )]),
    ) {
        Some(profile) => profile,
        None => panic!("invalid variant metadata"),
    };
    let mut frames = [Frame::empty(); 8];
    let error = from_slice::<Four>(&[0x82, 0x03, 0x82, 0x01, 0xf5], &PROFILE, &mut frames, limits())
        .expect_err("optional member before required member");
    assert_eq!(error.kind(), ErrorKind::Shape);
    assert_eq!(error.offset(), Some(2));
}

impl CodecProfile for Four {
    const PROFILE: Profile = match Profile::declared(
        Mode::Canonical,
        Repr::Array,
        NonePolicy::Explicit,
        &Layout::Enum(&[
            Variant::new("Unit", 0, &Layout::Unit),
            Variant::new("New", 1, &Layout::Newtype(child_u8)),
            Variant::new("Tuple", 2, &Layout::Tuple(&[child_u8, child_bool])),
            Variant::new(
                "Struct",
                3,
                &Layout::Struct(&[
                    Member::new("a", Key::Unsigned(0), child_u8),
                    Member::new("b", Key::Unsigned(1), child_bool),
                ]),
            ),
        ]),
    ) {
        Some(profile) => profile,
        None => panic!("invalid Four layout"),
    };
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
        struct VariantId(u32);
        impl<'de> Deserialize<'de> for VariantId {
            fn deserialize<D: de::Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
                struct IdVisitor;
                impl Visitor<'_> for IdVisitor {
                    type Value = VariantId;
                    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        f.write_str("a declared variant")
                    }
                    fn visit_u32<E: de::Error>(self, index: u32) -> Result<Self::Value, E> {
                        Ok(VariantId(index))
                    }
                    fn visit_str<E: de::Error>(self, name: &str) -> Result<Self::Value, E> {
                        match name {
                            "Unit" => Ok(VariantId(0)),
                            "New" => Ok(VariantId(1)),
                            "Tuple" => Ok(VariantId(2)),
                            "Struct" => Ok(VariantId(3)),
                            _ => Err(E::custom("variant")),
                        }
                    }
                }
                decoder.deserialize_identifier(IdVisitor)
            }
        }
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
                let (VariantId(index), variant) = data.variant::<VariantId>()?;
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
    let mut out = [0u8; 32];
    let mut frames = [Frame::empty(); 16];
    for (value, literal) in [
        (Four::Unit, &[0x81, 0x00][..]),
        (Four::New(7), &[0x82, 0x01, 0x07][..]),
        (Four::Tuple(7, true), &[0x82, 0x02, 0x82, 0x07, 0xf5][..]),
        (Four::Struct { a: 7, b: true }, &[0x82, 0x03, 0x82, 0x07, 0xf5][..]),
    ] {
        let written = to_profiled_slice(&value, &mut out, &mut frames, limits()).expect("typed enum write");
        assert_eq!(&out[..written], literal);
        assert_eq!(
            from_profiled_slice::<Four>(literal, &mut frames, limits()).expect("typed enum read"),
            value
        );
    }
}

/// Declared variants must agree with their serde visitors.
/// ´test:integration:declared-variant-layouts-match-their-visitors´
#[test]
fn declared_variant_layouts_match_their_visitors() {
    static WRONG_NAME: Layout = Layout::Enum(&[Variant::new("Other", 0, &Layout::Unit)]);
    static SWAPPED_NAMES: Layout = Layout::Enum(&[
        Variant::new("New", 0, &Layout::Unit),
        Variant::new("Unit", 1, &Layout::Newtype(child_u8)),
    ]);
    static WRONG_TUPLE: Layout = Layout::Enum(&[Variant::new(
        "Tuple",
        2,
        &Layout::Struct(&[
            Member::new("a", Key::Unsigned(0), child_u8),
            Member::new("b", Key::Unsigned(1), child_bool),
        ]),
    )]);
    static WRONG_STRUCT: Layout = Layout::Enum(&[Variant::new("Struct", 3, &Layout::Tuple(&[child_u8, child_bool]))]);
    static WRONG_FIELDS: Layout = Layout::Enum(&[Variant::new(
        "Struct",
        3,
        &Layout::Struct(&[
            Member::new("a", Key::Unsigned(0), child_u8),
            Member::new("c", Key::Unsigned(1), child_bool),
        ]),
    )]);
    static REPEATED_PAYLOAD: Layout = Layout::Enum(&[Variant::new(
        "Struct",
        3,
        &Layout::Struct(&[
            Member::new("a", Key::Unsigned(0), child_u8),
            Member::new("a", Key::Unsigned(1), child_bool),
        ]),
    )]);
    let mut frames = [Frame::empty(); 16];
    for (layout, bytes) in [
        (&WRONG_NAME, &[0x81, 0x00][..]),
        (&SWAPPED_NAMES, &[0x81, 0x00][..]),
        (&WRONG_TUPLE, &[0x82, 0x02, 0x82, 0x07, 0xf5][..]),
        (&WRONG_STRUCT, &[0x82, 0x03, 0x82, 0x07, 0xf5][..]),
        (&WRONG_FIELDS, &[0x82, 0x03, 0x82, 0x07, 0xf5][..]),
    ] {
        let profile = Profile::declared(Mode::Canonical, Repr::Array, NonePolicy::Explicit, layout).expect("local declaration");
        assert_eq!(
            from_slice::<Four>(bytes, &profile, &mut frames, limits())
                .expect_err("inconsistent variant")
                .kind(),
            ErrorKind::Shape
        );
    }
    assert!(Profile::declared(Mode::Canonical, Repr::Array, NonePolicy::Explicit, &REPEATED_PAYLOAD).is_none());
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
