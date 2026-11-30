#![cfg(feature = "serde")]

use pn_cbor_serde::serde::de::{self, MapAccess, SeqAccess, Visitor};
use pn_cbor_serde::serde::ser::SerializeStruct;
use pn_cbor_serde::serde::{Deserialize, Serialize};
use pn_cbor_serde::{
    CodecProfile, DecodeError, ErrorKind, Frame, Key, Layout, Limits, Member, Mode, NonePolicy, Profile, Ref, Repr,
    encoded_profiled_len, from_profiled_slice, from_slice, to_profiled_slice, to_slice,
};
#[cfg(feature = "alloc")]
use pn_cbor_serde::{from_owned, to_vec};

fn limits() -> Limits {
    Limits {
        bytes: 128,
        items: 32,
        depth: 8,
        scratch: 1024,
        work: 512,
    }
}

/// General spelling accepts a wider head while canonical spelling refuses it.
/// ´test:integration:strict-and-general´
#[test]
fn strict_and_general() {
    let canonical = Profile::new(Mode::Canonical, Repr::Array, NonePolicy::Explicit);
    let general = Profile::new(Mode::General, Repr::Array, NonePolicy::Explicit);
    let mut frames = [Frame::empty(); 16];
    assert_eq!(
        from_slice::<u8>(&[0x18, 0x01], &general, &mut frames, limits()).expect("wide one"),
        1
    );
    assert_eq!(
        from_slice::<u8>(&[0x18, 0x01], &canonical, &mut frames, limits())
            .expect_err("nonpreferred")
            .kind(),
        ErrorKind::Canonical
    );
    assert_eq!(
        from_slice::<u8>(&[0x01, 0x02], &general, &mut frames, limits())
            .expect_err("trailing")
            .kind(),
        ErrorKind::Canonical
    );
    assert_eq!(
        from_slice::<u8>(&[0x18], &general, &mut frames, limits())
            .expect_err("truncated")
            .kind(),
        ErrorKind::Canonical
    );
    assert_eq!(
        from_slice::<u8>(&[0xff], &general, &mut frames, limits())
            .expect_err("break")
            .kind(),
        ErrorKind::Canonical
    );
    for error in [
        from_slice::<&str>(&[0x7f, 0x61, b'a', 0xff], &general, &mut frames, limits()).expect_err("chunked text"),
        from_slice::<&[u8]>(&[0x5f, 0x41, b'a', 0xff], &general, &mut frames, limits()).expect_err("chunked bytes"),
    ] {
        assert_eq!(error.kind(), ErrorKind::Unsupported);
        assert_eq!(error.offset(), Some(0));
        assert!(matches!(
            error.decode_cause(),
            Some(DecodeError::IndefiniteLength { offset: 0 })
        ));
    }
}

/// Scalar admission differs by profile while preserving the unsigned boundary.
/// ´test:integration:scalar-boundary´
#[test]
fn scalar_boundary() {
    let canonical = Profile::new(Mode::Canonical, Repr::Array, NonePolicy::Explicit);
    let general = Profile::new(Mode::General, Repr::Array, NonePolicy::Explicit);
    let mut out = [0u8; 32];
    let mut frames = [Frame::empty(); 4];
    let used = to_slice(&u64::MAX, &canonical, &mut out, &mut frames, limits()).expect("unsigned");
    assert_eq!(&out[..used], &[0x1b, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]);
    assert_eq!(
        from_slice::<u64>(&out[..used], &canonical, &mut frames, limits()).expect("read"),
        u64::MAX
    );
    assert_eq!(
        to_slice(&-1i64, &canonical, &mut out, &mut frames, limits())
            .expect_err("signed")
            .kind(),
        ErrorKind::Unsupported
    );
    let used = to_slice(&-1i64, &general, &mut out, &mut frames, limits()).expect("signed general");
    assert_eq!(&out[..used], &[0x20]);
    assert_eq!(
        from_slice::<i64>(&out[..used], &general, &mut frames, limits()).expect("read"),
        -1
    );
    let used = to_slice(&1.0f64, &general, &mut out, &mut frames, limits()).expect("finite float");
    assert_eq!(&out[..used], &[0xf9, 0x3c, 0x00]);
    assert_eq!(
        from_slice::<f64>(&out[..used], &general, &mut frames, limits()).expect("float read"),
        1.0
    );
    assert_eq!(
        to_slice(&1.0f64, &canonical, &mut out, &mut frames, limits())
            .expect_err("canonical float")
            .kind(),
        ErrorKind::Unsupported
    );
    assert_eq!(
        to_slice(&f64::INFINITY, &general, &mut out, &mut frames, limits())
            .expect_err("nonfinite")
            .kind(),
        ErrorKind::Unsupported
    );
    assert_eq!(
        to_slice(&'x', &general, &mut out, &mut frames, limits())
            .expect_err("char")
            .kind(),
        ErrorKind::Unsupported
    );
    for bytes in [&[0xc0, 0x00][..], &[0xe0][..], &[0xf9, 0x3c, 0x00][..]] {
        let error = from_slice::<u8>(bytes, &canonical, &mut frames, limits()).expect_err("unsupported scalar or tag");
        assert_eq!(error.kind(), ErrorKind::Unsupported);
        assert_eq!(error.offset(), Some(0));
        assert!(matches!(
            error.decode_cause(),
            Some(DecodeError::TransportValue { offset: 0 })
        ));
    }
    assert_eq!(
        from_slice::<()>(&[0xf6], &canonical, &mut frames, limits()).expect("null"),
        ()
    );
}

fn child_u8() -> Profile {
    <u8 as CodecProfile>::PROFILE
}
fn child_option_u8() -> Profile {
    <Option<u8> as CodecProfile>::PROFILE
}

#[derive(Debug, PartialEq)]
struct Maybe {
    a: u8,
    b: Option<u8>,
}

impl CodecProfile for Maybe {
    const PROFILE: Profile = match Profile::declared(
        Mode::Canonical,
        Repr::Map,
        NonePolicy::Omit,
        &Layout::Struct(&[
            Member::new("a", Key::Unsigned(1), child_u8),
            Member::new("b", Key::Unsigned(2), child_option_u8),
        ]),
    ) {
        Some(profile) => profile,
        None => panic!("invalid Maybe layout"),
    };
}

impl Serialize for Maybe {
    fn serialize<S: pn_cbor_serde::serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut fields = serializer.serialize_struct("Maybe", 2)?;
        fields.serialize_field("a", &self.a)?;
        fields.serialize_field("b", &self.b)?;
        fields.end()
    }
}

impl<'de> Deserialize<'de> for Maybe {
    fn deserialize<D: de::Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        struct Fields;
        impl<'de> Visitor<'de> for Fields {
            type Value = Maybe;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a declared map")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Maybe, A::Error> {
                let mut a = None;
                let mut b = None;
                while let Some(key) = map.next_key::<&str>()? {
                    match key {
                        "a" => a = Some(map.next_value()?),
                        "b" => b = Some(map.next_value()?),
                        _ => return Err(de::Error::custom("unknown field")),
                    }
                }
                Ok(Maybe {
                    a: a.unwrap_or_default(),
                    b: b.unwrap_or(None),
                })
            }
        }
        decoder.deserialize_struct("Maybe", &["a", "b"], Fields)
    }
}

/// Optional map members change the head count and expose no Option marker.
/// ´test:integration:omit-members´
#[test]
fn omit_members() {
    let mut raw_out = [0xaa; 16];
    let mut raw_frames = [Frame::empty(); 8];
    assert_eq!(
        to_slice(
            &Maybe { a: 7, b: None },
            &Maybe::PROFILE,
            &mut raw_out,
            &mut raw_frames,
            limits()
        )
        .expect_err("omitting declared shape needs a count pass")
        .kind(),
        ErrorKind::Shape
    );
    assert!(raw_out.iter().all(|byte| *byte == 0xaa));
    for (value, expected) in [
        (Maybe { a: 7, b: None }, &[0xa1, 0x01, 0x07][..]),
        (Maybe { a: 7, b: Some(9) }, &[0xa2, 0x01, 0x07, 0x02, 0x09][..]),
    ] {
        let mut out = [0xaa; 32];
        let mut frames = [Frame::empty(); 16];
        let plan = encoded_profiled_len(&value, limits()).expect("plan");
        assert_eq!(plan.output_bytes(), expected.len());
        let written = to_profiled_slice(&value, &mut out, &mut frames, limits()).expect("write");
        assert_eq!(&out[..written], expected);
        assert_eq!(out[written], 0xaa);
        assert_eq!(
            from_profiled_slice::<Maybe>(expected, &mut frames, limits()).expect("read"),
            value
        );
    }
}

/// A declared map accepts a missing option only under omission, in either mode.
/// ´test:integration:declared-map-requires-members´
#[test]
fn declared_map_requires_members() {
    #[derive(Debug, PartialEq)]
    struct Middle {
        b: Option<u8>,
        a: u8,
    }
    impl<'de> Deserialize<'de> for Middle {
        fn deserialize<D: de::Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
            struct Fields;
            impl<'de> Visitor<'de> for Fields {
                type Value = Middle;
                fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                    f.write_str("a declared map with an optional first member")
                }
                fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Middle, A::Error> {
                    let mut a = None;
                    let mut b = None;
                    while let Some(key) = map.next_key::<&str>()? {
                        match key {
                            "a" => a = Some(map.next_value()?),
                            "b" => b = Some(map.next_value()?),
                            _ => return Err(de::Error::custom("unknown field")),
                        }
                    }
                    Ok(Middle {
                        b: b.unwrap_or(None),
                        a: a.unwrap_or_default(),
                    })
                }
            }
            decoder.deserialize_struct("Middle", &["b", "a"], Fields)
        }
    }
    static LAYOUT: Layout = Layout::Struct(&[
        Member::new("a", Key::Unsigned(1), child_u8),
        Member::new("b", Key::Unsigned(2), child_option_u8),
    ]);
    static MIDDLE: Layout = Layout::Struct(&[
        Member::new("b", Key::Unsigned(1), child_option_u8),
        Member::new("a", Key::Unsigned(2), child_u8),
    ]);
    let mut frames = [Frame::empty(); 16];
    for mode in [Mode::Canonical, Mode::General] {
        for none in [NonePolicy::Explicit, NonePolicy::Omit] {
            let profile = Profile::declared(mode, Repr::Map, none, &LAYOUT).expect("valid layout");
            if mode == Mode::Canonical && none == NonePolicy::Omit {
                let order_profile = Profile::declared(mode, Repr::Map, none, &MIDDLE).expect("valid layout");
                for (bytes, cause) in [
                    (&[0xa2, 0x02, 0x09, 0x02, 0x08][..], true),
                    (&[0xa2, 0x02, 0x09, 0x01, 0x07][..], false),
                ] {
                    let error = from_slice::<Middle>(bytes, &order_profile, &mut frames, limits()).expect_err("key order");
                    assert!(
                        matches!(
                            (cause, error.decode_cause()),
                            (true, Some(DecodeError::DuplicateMapKey { .. }))
                                | (false, Some(DecodeError::UnsortedMapKeys { .. }))
                        ),
                        "mode={mode:?} none={none:?} cause={cause} error={error:?}"
                    );
                }
            }
            let result = from_slice::<Maybe>(&[0xa1, 0x01, 0x07], &profile, &mut frames, limits());
            if none == NonePolicy::Omit {
                assert_eq!(result.expect("omitted option"), Maybe { a: 7, b: None });
            } else {
                assert_eq!(result.expect_err("missing explicit option").kind(), ErrorKind::Shape);
            }
            let missing_a: &[u8] = if none == NonePolicy::Omit {
                &[0xa1, 0x02, 0x07]
            } else {
                &[0xa1, 0x02, 0x81, 0x00]
            };
            assert_eq!(
                from_slice::<Maybe>(missing_a, &profile, &mut frames, limits())
                    .expect_err("missing required member")
                    .kind(),
                ErrorKind::Shape
            );
            let middle = Profile::declared(mode, Repr::Map, none, &MIDDLE).expect("valid middle layout");
            let result = from_slice::<Middle>(&[0xa1, 0x02, 0x07], &middle, &mut frames, limits());
            if none == NonePolicy::Omit {
                assert_eq!(result.expect("skipped option"), Middle { a: 7, b: None });
            } else {
                assert_eq!(result.expect_err("missing explicit middle").kind(), ErrorKind::Shape);
            }
            let missing_required: &[u8] = if none == NonePolicy::Omit {
                &[0xa1, 0x01, 0x09]
            } else {
                &[0xa1, 0x01, 0x82, 0x01, 0x09]
            };
            assert_eq!(
                from_slice::<Middle>(missing_required, &middle, &mut frames, limits())
                    .expect_err("missing trailing required member")
                    .kind(),
                ErrorKind::Shape
            );
        }
    }
}

/// Invalid runtime declarations refuse without panicking.
/// ´test:integration:runtime-layout-refuses-without-panicking´
#[test]
fn runtime_layout_refuses_without_panicking() {
    static DUPLICATE: Layout = Layout::Struct(&[
        Member::new("a", Key::Unsigned(1), child_u8),
        Member::new("a", Key::Unsigned(2), child_u8),
    ]);
    assert!(Profile::declared(Mode::Canonical, Repr::Map, NonePolicy::Explicit, &DUPLICATE).is_none());
    assert!(
        Profile::new(Mode::Canonical, Repr::Map, NonePolicy::Explicit)
            .with_layout(&DUPLICATE)
            .is_none()
    );
}

/// A box uses the contained struct's map and array declarations directly.
/// ´test:integration:boxed-declared-struct´
#[test]
fn boxed_declared_struct() {
    let mut out = [0xaa; 32];
    let mut frames = [Frame::empty(); 16];
    let map = Box::new(Maybe { a: 7, b: None });
    let written = to_profiled_slice(&map, &mut out, &mut frames, limits()).expect("boxed map");
    assert_eq!(&out[..written], &[0xa1, 0x01, 0x07]);
    assert_eq!(
        from_profiled_slice::<Box<Maybe>>(&out[..written], &mut frames, limits()).expect("boxed map read"),
        map
    );
    let array = Box::new(MaybeArray(7, None));
    let written = to_profiled_slice(&array, &mut out, &mut frames, limits()).expect("boxed array");
    assert_eq!(&out[..written], &[0x81, 0x07]);
    assert_eq!(
        from_profiled_slice::<Box<MaybeArray>>(&out[..written], &mut frames, limits()).expect("boxed array read"),
        array
    );
}

#[derive(Debug, PartialEq)]
struct MaybeArray(u8, Option<u8>);

impl CodecProfile for MaybeArray {
    const PROFILE: Profile = match Profile::declared(
        Mode::Canonical,
        Repr::Array,
        NonePolicy::Omit,
        &Layout::Struct(&[
            Member::new("a", Key::Unsigned(1), child_u8),
            Member::new("b", Key::Unsigned(2), child_option_u8),
        ]),
    ) {
        Some(profile) => profile,
        None => panic!("invalid MaybeArray layout"),
    };
}

impl Serialize for MaybeArray {
    fn serialize<S: pn_cbor_serde::serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut fields = serializer.serialize_struct("MaybeArray", 2)?;
        fields.serialize_field("a", &self.0)?;
        fields.serialize_field("b", &self.1)?;
        fields.end()
    }
}

impl<'de> Deserialize<'de> for MaybeArray {
    fn deserialize<D: de::Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        struct Fields;
        impl<'de> Visitor<'de> for Fields {
            type Value = MaybeArray;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a declared array")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<MaybeArray, A::Error> {
                let a = seq.next_element()?.ok_or_else(|| de::Error::custom("missing a"))?;
                let b = seq.next_element()?.ok_or_else(|| de::Error::custom("missing b"))?;
                Ok(MaybeArray(a, b))
            }
        }
        decoder.deserialize_struct("MaybeArray", &["a", "b"], Fields)
    }
}

/// A trailing absent array member shortens the head while the typed visitor sees None.
/// ´test:integration:trailing-array-omission´
#[test]
fn trailing_array_omission() {
    for (value, expected) in [
        (MaybeArray(7, None), &[0x81, 0x07][..]),
        (MaybeArray(7, Some(9)), &[0x82, 0x07, 0x09][..]),
    ] {
        let mut out = [0xaa; 16];
        let mut frames = [Frame::empty(); 8];
        let written = to_profiled_slice(&value, &mut out, &mut frames, limits()).expect("write");
        assert_eq!(&out[..written], expected);
        assert_eq!(
            from_profiled_slice::<MaybeArray>(expected, &mut frames, limits()).expect("read"),
            value
        );
    }
}

struct GeneralChild(u8);
impl CodecProfile for GeneralChild {
    const PROFILE: Profile = match Profile::declared(Mode::General, Repr::Array, NonePolicy::Explicit, &Layout::Newtype(child_u8))
    {
        Some(profile) => profile,
        None => panic!("invalid GeneralChild layout"),
    };
}
impl Serialize for GeneralChild {
    fn serialize<S: pn_cbor_serde::serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_newtype_struct("GeneralChild", &self.0)
    }
}

impl<'de> Deserialize<'de> for GeneralChild {
    fn deserialize<D: de::Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        struct Newtype;

        impl<'de> de::Visitor<'de> for Newtype {
            type Value = GeneralChild;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a GeneralChild newtype")
            }

            fn visit_newtype_struct<D: de::Deserializer<'de>>(self, decoder: D) -> Result<Self::Value, D::Error> {
                u8::deserialize(decoder).map(GeneralChild)
            }
        }

        decoder.deserialize_newtype_struct("GeneralChild", Newtype)
    }
}

/// A hand-written reader cannot request a scalar while its profile declares a newtype.
/// ´test:integration:mislabelled-newtype-reader-refuses´
#[test]
fn mislabelled_newtype_reader_refuses() {
    #[derive(Debug)]
    struct Mislabeled;

    impl CodecProfile for Mislabeled {
        const PROFILE: Profile = GeneralChild::PROFILE;
    }

    impl<'de> Deserialize<'de> for Mislabeled {
        fn deserialize<D: de::Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
            u8::deserialize(decoder).map(|_| Self)
        }
    }

    let mut frames = [Frame::empty(); 4];
    assert_eq!(
        from_profiled_slice::<Mislabeled>(&[0x09], &mut frames, limits())
            .expect_err("scalar event under newtype layout")
            .kind(),
        ErrorKind::Shape
    );
}

/// A canonical parent cannot be weakened by a declared general child.
/// ´test:integration:recursive-profile-conflict´
#[test]
fn recursive_profile_conflict() {
    let value = (1u8, GeneralChild(2));
    let mut out = [0xaa; 32];
    let mut frames = [Frame::empty(); 16];
    assert_eq!(
        to_profiled_slice(&value, &mut out, &mut frames, limits())
            .expect_err("conflict")
            .kind(),
        ErrorKind::ProfileConflict
    );
    assert!(out.iter().all(|byte| *byte == 0xaa));
    assert_eq!(
        from_profiled_slice::<(u8, GeneralChild)>(&[0x82, 0x01, 0x02], &mut frames, limits())
            .err()
            .expect("read conflict")
            .kind(),
        ErrorKind::ProfileConflict
    );
}

/// A pure mixed traversal's plan matches its emitted bytes and frame bound.
/// ´test:integration:length-plan-matches-success´
#[test]
fn length_plan_matches_success() {
    let value = (3u8, Some(5u8));
    let plan = encoded_profiled_len(&value, limits()).expect("plan");
    let mut out = [0xaa; 32];
    let mut frames = [Frame::empty(); 16];
    let written = to_profiled_slice(&value, &mut out, &mut frames, limits()).expect("write");
    assert_eq!(written, plan.output_bytes());
    assert_eq!(&out[..written], &[0x82, 0x03, 0x82, 0x01, 0x05]);
    assert!(plan.frame_slots() <= frames.len());
    let mixed = (Maybe { a: 7, b: None }, Ref::from_word([0x5a; 32]));
    let mixed_plan = encoded_profiled_len(&mixed, limits()).expect("mixed plan");
    let mut mixed_out = [0xaa; 64];
    let mixed_written = to_profiled_slice(&mixed, &mut mixed_out, &mut frames, limits()).expect("mixed write");
    assert_eq!(mixed_plan.output_bytes(), 38);
    assert_eq!(mixed_written, mixed_plan.output_bytes());
    assert_eq!(&mixed_out[..5], &[0x82, 0xa1, 0x01, 0x07, 0x58]);
    assert_eq!(mixed_out[5], 0x20);
    assert_eq!(&mixed_out[6..38], &[0x5a; 32]);
    assert!(mixed_plan.frame_slots() <= frames.len());
    #[cfg(feature = "alloc")]
    {
        let raw = Profile::new(Mode::Canonical, Repr::Array, NonePolicy::Explicit);
        assert_eq!(to_vec(&value, &raw, limits()).expect("owned write"), out[..written]);
        assert_eq!(
            from_owned::<(u8, Option<u8>)>(&out[..written], &raw, limits()).expect("owned read"),
            value
        );
    }
}

struct ChangingOption(std::cell::Cell<bool>);

impl CodecProfile for ChangingOption {
    const PROFILE: Profile = match Profile::declared(
        Mode::Canonical,
        Repr::Map,
        NonePolicy::Omit,
        &Layout::Struct(&[Member::new("b", Key::Unsigned(1), child_option_u8)]),
    ) {
        Some(profile) => profile,
        None => panic!("invalid changing option layout"),
    };
}

impl Serialize for ChangingOption {
    fn serialize<S: pn_cbor_serde::serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut fields = serializer.serialize_struct("ChangingOption", 1)?;
        if self.0.replace(true) {
            fields.serialize_field("b", &Option::<u8>::None)?;
        } else {
            fields.serialize_field("b", &Some(9u8))?;
        }
        fields.end()
    }
}

/// A changed omission count refuses and clears the written prefix.
/// ´test:integration:changed-omission-clears-prefix´
#[test]
fn changed_omission_clears_prefix() {
    let mut out = [0xaa; 16];
    let mut frames = [Frame::empty(); 8];
    let error = to_profiled_slice(&ChangingOption(std::cell::Cell::new(false)), &mut out, &mut frames, limits())
        .expect_err("changed omission");
    assert_eq!(error.kind(), ErrorKind::Shape);
    assert_eq!(out[0], 0);
    assert!(out[1..].iter().all(|byte| *byte == 0xaa));
}

fn panicking_child() -> Profile {
    panic!("child profile")
}

struct PanickingChild;

impl CodecProfile for PanickingChild {
    const PROFILE: Profile = match Profile::declared(
        Mode::Canonical,
        Repr::Map,
        NonePolicy::Explicit,
        &Layout::Struct(&[Member::new("x", Key::Unsigned(1), panicking_child)]),
    ) {
        Some(profile) => profile,
        None => panic!("invalid panic witness layout"),
    };
}

impl Serialize for PanickingChild {
    fn serialize<S: pn_cbor_serde::serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut fields = serializer.serialize_struct("PanickingChild", 1)?;
        fields.serialize_field("x", &7u8)?;
        fields.end()
    }
}

/// A child accessor panic cannot publish a partial output.
/// ´test:integration:child-accessor-unwind-publishes-nothing´
#[test]
fn child_accessor_unwind_publishes_nothing() {
    let mut out = [0xaa; 16];
    let mut frames = [Frame::empty(); 8];
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = to_slice(&PanickingChild, &PanickingChild::PROFILE, &mut out, &mut frames, limits());
    }));
    assert!(result.is_err());
    assert_eq!(&out[..2], &[0, 0]);
    assert!(out[2..].iter().all(|byte| *byte == 0xaa));
}

struct OptionalOnce(std::cell::Cell<usize>);

impl CodecProfile for OptionalOnce {
    const PROFILE: Profile =
        match Profile::declared(Mode::Canonical, Repr::Array, NonePolicy::Explicit, &Layout::Option(child_u8)) {
            Some(profile) => profile,
            None => panic!("invalid optional witness layout"),
        };
}

impl Serialize for OptionalOnce {
    fn serialize<S: pn_cbor_serde::serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.set(self.0.get() + 1);
        serializer.serialize_some(&9u8)
    }
}

fn child_optional_once() -> Profile {
    OptionalOnce::PROFILE
}

struct OnceStruct(OptionalOnce);

impl CodecProfile for OnceStruct {
    const PROFILE: Profile = match Profile::declared(
        Mode::Canonical,
        Repr::Map,
        NonePolicy::Omit,
        &Layout::Struct(&[Member::new("b", Key::Unsigned(1), child_optional_once)]),
    ) {
        Some(profile) => profile,
        None => panic!("invalid once witness layout"),
    };
}

impl Serialize for OnceStruct {
    fn serialize<S: pn_cbor_serde::serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut fields = serializer.serialize_struct("OnceStruct", 1)?;
        fields.serialize_field("b", &self.0)?;
        fields.end()
    }
}

/// Each optional member is visited once per pass.
/// ´test:integration:optional-member-has-one-event-per-pass´
#[test]
fn optional_member_has_one_event_per_pass() {
    let value = OnceStruct(OptionalOnce(std::cell::Cell::new(0)));
    let mut out = [0xaa; 16];
    let mut frames = [Frame::empty(); 8];
    let written = to_profiled_slice(&value, &mut out, &mut frames, limits()).expect("write");
    assert_eq!(&out[..written], &[0xa1, 0x01, 0x09]);
    assert_eq!(value.0.0.get(), 2);
}

struct ChangingCount(std::cell::Cell<bool>);

impl Serialize for ChangingCount {
    fn serialize<S: pn_cbor_serde::serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.0.replace(true) {
            [1u8, 2].serialize(serializer)
        } else {
            [1u8].serialize(serializer)
        }
    }
}

impl CodecProfile for ChangingCount {
    const PROFILE: Profile = Profile::new(Mode::Canonical, Repr::Array, NonePolicy::Explicit);
}

/// A changed traversal count cannot publish a prefix from the first pass.
/// ´test:integration:changed-count-clears-prefix´
#[test]
fn changed_count_clears_prefix() {
    let value = ChangingCount(std::cell::Cell::new(false));
    let mut out = [0xaa; 16];
    let mut frames = [Frame::empty(); 8];
    let error = to_profiled_slice(&value, &mut out, &mut frames, limits()).expect_err("changed count");
    assert_eq!(error.kind(), ErrorKind::Shape);
    assert!(out[..3].iter().all(|byte| *byte == 0));
    assert!(out[3..].iter().all(|byte| *byte == 0xaa));
}
