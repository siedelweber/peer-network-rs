use pn_interchange::Value;

/// The facade and leaf have identical public value and decoder error types.
/// ´test:integration:facade-value-identity´
#[test]
fn facade_value_identity() {
    let lower = pn_cbor_serde::Value::Unsigned(7);
    let facade: pn_interchange::Value = lower;
    assert_eq!(facade.to_canonical_bytes(), [0x07]);

    let lower_error = pn_cbor_serde::DecodeError::Truncated { offset: 1 };
    let facade_error: pn_interchange::DecodeError = lower_error;
    assert_eq!(facade_error.to_string(), "input ends inside an item at byte 1");
}

/// The facade retains the leaf's nominal carriers across the envelope boundary.
/// ´test:integration:facade-nominal-types´
#[test]
fn facade_nominal_types() {
    use std::any::TypeId;

    assert_eq!(
        TypeId::of::<pn_envelope::NamespaceLabel>(),
        TypeId::of::<pn_interchange::NamespaceLabel>()
    );
    assert_eq!(TypeId::of::<pn_envelope::Version>(), TypeId::of::<pn_interchange::Version>());
    assert_eq!(
        TypeId::of::<pn_envelope::Coordinate>(),
        TypeId::of::<pn_interchange::Coordinate>()
    );
    assert_eq!(TypeId::of::<pn_envelope::Theory>(), TypeId::of::<pn_interchange::Theory>());
    assert_eq!(
        TypeId::of::<pn_envelope::Registry>(),
        TypeId::of::<pn_interchange::Registry>()
    );
    assert_eq!(
        TypeId::of::<pn_envelope::Document>(),
        TypeId::of::<pn_interchange::Document>()
    );
    assert_eq!(
        TypeId::of::<pn_envelope::Envelope>(),
        TypeId::of::<pn_interchange::Envelope>()
    );
    assert_eq!(
        TypeId::of::<pn_envelope::TheoryError>(),
        TypeId::of::<pn_interchange::TheoryError>()
    );
    assert_eq!(
        TypeId::of::<pn_envelope::EnvelopeError>(),
        TypeId::of::<pn_interchange::EnvelopeError>()
    );
}

/// Claim: Prefix decoding exposes exactly the first value's extent while strict decoding refuses trailing bytes.
/// ´claim:vectors:public-prefix-extent´
/// ´test:integration:prefix-extent´
#[test]
fn prefix_extent() {
    let bytes = [24, 42, 255];
    let (value, consumed) = Value::from_canonical_prefix(&bytes).expect("one canonical integer prefix");
    assert_eq!(value, Value::Unsigned(42));
    assert_eq!(consumed, 2);
    assert_eq!(value.to_canonical_bytes(), bytes[..consumed]);
    assert!(Value::from_canonical_bytes(&bytes).is_err());
}

/// Claim: Debug retains every nested tag and the terminal value across ten thousand levels without the call stack, so enabling observation cannot introduce recursive formatting failure for a valid deep value.
/// ´claim:vectors:deep-debug-retains-public-structure´
/// ´test:integration:deep-debug´
#[test]
fn deep_debug() {
    let mut value = Value::Unsigned(42);
    for _ in 0..10_000 {
        value = Value::Tag(pn_interchange::Tag::new(24, value));
    }
    let text = format!("{value:?}");
    assert_eq!(text.matches("Tag(Tag { number: 24, item: ").count(), 10_000);
    assert_eq!(text.matches("Unsigned(42)").count(), 1);
    assert_eq!(text.matches(" })").count(), 10_000);
    let map = pn_interchange::Map::new([(
        Value::Unsigned(1),
        Value::Array(pn_interchange::Array::new([Value::Bool(true), Value::Null])),
    )])
    .unwrap();
    assert_eq!(
        format!("{:?}", Value::Map(map)),
        "Map(Map([(Unsigned(1), Array(Array([Bool(true), Null])))]))"
    );
}

/// The facade retains one library target while document naming has its own owner.
/// ´test:integration:facade-manifest-surface´
#[test]
fn facade_manifest_surface() {
    let output = std::process::Command::new("cargo")
        .args(["metadata", "--no-deps", "--format-version", "1", "--offline", "--locked"])
        .output()
        .expect("cargo metadata runs");
    assert!(output.status.success(), "cargo metadata refused the workspace");
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let package = metadata["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "pn-interchange")
        .expect("interchange package is present");
    let targets = package["targets"].as_array().unwrap();
    assert_eq!(
        targets
            .iter()
            .filter(|target| target["kind"] == serde_json::json!(["lib"]))
            .count(),
        1
    );
    assert!(!targets.iter().any(|target| target["kind"] == serde_json::json!(["bin"])));
    assert!(package["features"].get("naming").is_none());
    assert!(package["features"].get("hash-protocol").is_none());
    assert!(
        !package["dependencies"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["name"] == "blake3")
    );
    let document = metadata["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "pn-document")
        .unwrap();
    assert_eq!(
        document["features"]["naming"],
        serde_json::json!(["hash-protocol", "pn-hash/blake3"])
    );
    assert_eq!(document["features"]["hash-protocol"], serde_json::json!(["dep:pn-hash"]));
}
