#![cfg(feature = "derive")]

use pn_cbor_serde::{ErrorKind, Frame, Limits, cbor, from_profiled_slice, to_profiled_slice};
use serde::{Deserialize, Serialize};

fn limits() -> Limits {
    Limits {
        bytes: 128,
        items: 32,
        depth: 8,
        scratch: 32,
        work: 512,
    }
}

#[cbor(mode = "canonical", repr = "map", none = "explicit")]
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Inner {
    #[field(key = 1)]
    value: u8,
}

#[cbor(mode = "canonical", repr = "map", none = "explicit")]
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Outer {
    #[field(key = 1)]
    first: u8,
    #[field(key = 2)]
    inner: Inner,
}

#[cbor(mode = "canonical", repr = "array", none = "explicit")]
#[derive(Debug, PartialEq, Serialize, Deserialize)]
enum Choice {
    Unit,
    New(u8),
    Pair(u8, u8),
    Record { a: u8, b: u8 },
}

#[cbor(mode = "canonical", repr = "array", none = "explicit")]
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Generic<T>(T);

#[cbor(mode = "canonical", repr = "map", none = "explicit")]
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Borrowed<'a> {
    #[field(key = 1)]
    value: &'a str,
}

#[cbor(mode = "general", repr = "map", none = "explicit")]
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct GeneralChild {
    #[field(key = 1)]
    value: u8,
}

#[cbor(mode = "canonical", repr = "map", none = "explicit")]
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct CanonicalParent {
    #[field(key = 1)]
    child: GeneralChild,
}

#[cbor(mode = "canonical", repr = "array", none = "omit")]
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct ArrayTail {
    head: u8,
    tail: Option<u8>,
}

#[cbor(mode = "canonical", repr = "map", none = "explicit")]
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct RawName {
    r#type: u8,
}

#[cbor(mode = "canonical", repr = "array", none = "explicit")]
#[derive(Debug, PartialEq, Serialize, Deserialize)]
enum RawVariant {
    r#Type,
}

#[cbor(mode = "canonical", repr = "map", none = "omit")]
#[derive(Debug, PartialEq, Serialize, Deserialize)]
enum MapVariant {
    Record { head: u8, tail: Option<u8> },
}

/// Serde's derives and the attribute agree on unsigned keys and nested profiles.
/// ´test:integration:derived-unsigned-and-nested-profile´
#[test]
fn derived_unsigned_and_nested_profile() {
    let value = Outer {
        first: 7,
        inner: Inner { value: 9 },
    };
    let mut output = [0u8; 128];
    let mut frames = [Frame::empty(); 32];
    let used = to_profiled_slice(&value, &mut output, &mut frames, limits()).expect("write");
    assert_eq!(&output[..used], &[0xa2, 0x01, 0x07, 0x02, 0xa1, 0x01, 0x09]);
    assert_eq!(
        from_profiled_slice::<Outer>(&output[..used], &mut frames, limits()).expect("read"),
        value
    );
    for choice in [
        Choice::Unit,
        Choice::New(2),
        Choice::Pair(3, 4),
        Choice::Record { a: 5, b: 6 },
    ] {
        let used = to_profiled_slice(&choice, &mut output, &mut frames, limits()).expect("write variant");
        assert_eq!(
            from_profiled_slice::<Choice>(&output[..used], &mut frames, limits()).expect("read variant"),
            choice
        );
    }
    let generic = Generic(17u8);
    let used = to_profiled_slice(&generic, &mut output, &mut frames, limits()).expect("write generic");
    assert_eq!(
        from_profiled_slice::<Generic<u8>>(&output[..used], &mut frames, limits()).expect("read generic"),
        generic
    );
    let borrowed = Borrowed { value: "word" };
    let used = to_profiled_slice(&borrowed, &mut output, &mut frames, limits()).expect("write borrow");
    assert_eq!(
        from_profiled_slice::<Borrowed<'_>>(&output[..used], &mut frames, limits()).expect("read borrow"),
        borrowed
    );
    let conflict = CanonicalParent {
        child: GeneralChild { value: 1 },
    };
    assert_eq!(
        to_profiled_slice(&conflict, &mut output, &mut frames, limits())
            .expect_err("general child under canonical parent")
            .kind(),
        ErrorKind::ProfileConflict
    );
    let tail = ArrayTail { head: 3, tail: None };
    let used = to_profiled_slice(&tail, &mut output, &mut frames, limits()).expect("omit trailing option");
    assert_eq!(&output[..used], &[0x81, 0x03]);
    assert_eq!(
        from_profiled_slice::<ArrayTail>(&output[..used], &mut frames, limits()).expect("read omitted tail"),
        tail
    );
}

/// Raw identifiers use serde's unraw names, and struct-variant payloads are arrays.
/// ´test:integration:derived-raw-names-and-variant-arrays´
#[test]
fn derived_raw_names_and_variant_arrays() {
    let mut output = [0u8; 128];
    let mut frames = [Frame::empty(); 32];
    let name = RawName { r#type: 5 };
    let used = to_profiled_slice(&name, &mut output, &mut frames, limits()).expect("raw field");
    assert_eq!(&output[..used], &[0xa1, 0x64, b't', b'y', b'p', b'e', 0x05]);
    assert_eq!(
        from_profiled_slice::<RawName>(&output[..used], &mut frames, limits()).expect("read raw field"),
        name
    );

    let variant = RawVariant::r#Type;
    let used = to_profiled_slice(&variant, &mut output, &mut frames, limits()).expect("raw variant");
    assert_eq!(&output[..used], &[0x81, 0x00]);
    assert_eq!(
        from_profiled_slice::<RawVariant>(&output[..used], &mut frames, limits()).expect("read raw variant"),
        variant
    );

    let map_variant = MapVariant::Record { head: 5, tail: None };
    let used = to_profiled_slice(&map_variant, &mut output, &mut frames, limits()).expect("array payload");
    assert_eq!(&output[..used], &[0x82, 0x00, 0x81, 0x05]);
    assert_eq!(
        from_profiled_slice::<MapVariant>(&output[..used], &mut frames, limits()).expect("read array payload"),
        map_variant
    );
}
