#[path = "support/family.rs"]
mod family;

use family::{fixture, hex, limits, pairs, row, word};
use pn_document::{FieldError, InstanceLimits, ResourceFailure, RowCause, ShapeKind};
use pn_domain_types::{CommonCase, FrameDoc, FrameName, FrameRole, GrossAmount};
use pn_envelope::{DeclaredConstructError, DeclaredReadError, PairFault, Version};

type FrameAccounting = (
    Vec<([u8; 32], [u8; 32])>,
    CommonCase,
    Version,
    pn_envelope::__private::Publication,
    pn_envelope::__private::NameCell<FrameRole>,
);

/// The complete canonical map agrees with four literal preimages.
/// ´claim:domain:frame-document-round-trip´
/// ´test:integration:frame-zero-bytes´
#[test]
fn frame_zero_bytes() {
    let values = fixture();
    for label in ["frame-empty", "frame-zero", "frame-max", "frame-two"] {
        let expected = row(&values, label);
        let entries = pairs(expected);
        let bytes = hex(expected["canonical"].as_str().expect("canonical"));
        let doc = FrameDoc::try_new(entries.clone(), limits()).expect("construct");
        assert_eq!(doc.entries(), entries);
        assert_eq!(doc.bytes().as_ref(), bytes);
        assert_eq!(FrameDoc::read(&bytes, limits()).expect("read").bytes().as_ref(), bytes);
    }
}

/// Four complete-byte names agree with the independent literal producer.
/// ´claim:domain:frame-document-name´
/// ´test:integration:frame-names´
#[test]
fn frame_names() {
    let values = fixture();
    for label in ["frame-empty", "frame-zero", "frame-max", "frame-two"] {
        let expected = row(&values, label);
        let doc = FrameDoc::try_new(pairs(expected), limits()).expect("construct");
        assert_eq!(doc.name().as_bytes(), &word(expected["name"].as_str().expect("name")));
    }
    assert_ne!(
        std::any::TypeId::of::<FrameName>(),
        std::any::TypeId::of::<pn_domain_types::ActsName>()
    );
}

/// Distinct typed map order, duplicate, width and canonical neighbors refuse.
/// ´claim:domain:frame-document-refusal´
/// ´test:integration:frame-refusals´
#[test]
fn frame_refusals() {
    let values = fixture();
    let mut reversed = pairs(row(&values, "frame-two"));
    reversed.reverse();
    assert!(matches!(FrameDoc::try_new(reversed, limits()),
        Err(DeclaredConstructError::Fields(FieldError::Rows(cause)))
        if (cause.field, cause.row, cause.cell, cause.kind, cause.offset)
            == (0, 1, Some(0), ShapeKind::Order, None)));
    let mut duplicate = pairs(row(&values, "frame-zero"));
    duplicate.push(duplicate[0]);
    assert!(matches!(FrameDoc::try_new(duplicate, limits()),
        Err(DeclaredConstructError::Fields(FieldError::Rows(cause)))
        if (cause.field, cause.row, cause.cell, cause.kind, cause.offset)
            == (0, 1, Some(0), ShapeKind::Order, None)));
    let original = hex(row(&values, "frame-two")["canonical"].as_str().expect("canonical"));
    let mut wire_duplicate = original.clone();
    wire_duplicate[114..146].copy_from_slice(&original[46..78]);
    assert!(matches!(
        FrameDoc::read(&wire_duplicate, limits()),
        Err(DeclaredReadError::Canonical(
            pn_document::__private::pn_cbor_serde::DecodeError::DuplicateMapKey { .. }
        ))
    ));
    let mut wire_descending = original.clone();
    wire_descending[44..112].copy_from_slice(&original[112..180]);
    wire_descending[112..180].copy_from_slice(&original[44..112]);
    assert!(matches!(
        FrameDoc::read(&wire_descending, limits()),
        Err(DeclaredReadError::Canonical(
            pn_document::__private::pn_cbor_serde::DecodeError::UnsortedMapKeys { .. }
        ))
    ));
    let mut short = hex(row(&values, "frame-zero")["canonical"].as_str().expect("canonical"));
    let cell = short.len() - 34;
    short[cell + 1] = 31;
    short.pop();
    assert!(matches!(FrameDoc::read(&short, limits()),
        Err(DeclaredReadError::Fields(FieldError::Rows(cause)))
        if (cause.field, cause.row, cause.cell, cause.kind)
            == (0, 0, Some(1), ShapeKind::ByteWidth)));
}

/// Header and body failures retain their declared precedence.
/// ´claim:domain:frame-document-precedence´
/// ´test:integration:frame-precedence´
#[test]
fn frame_precedence() {
    let values = fixture();
    let bytes = hex(row(&values, "frame-two")["canonical"].as_str().expect("canonical"));
    let stamp = bytes.windows(5).position(|w| w == [0x01, 0x83, 0, 0, 0]).expect("stamp");
    let first_key_head = 44;
    let first_amount_head = 78;
    assert_eq!(&bytes[first_key_head..first_key_head + 2], &[0x58, 0x20]);
    assert_eq!(&bytes[first_amount_head..first_amount_head + 2], &[0x58, 0x20]);

    // Nonpreferred outer head outranks the valid but wrong namespace.
    let mut wrong_namespace = bytes.clone();
    wrong_namespace[4] ^= 1;
    let mut nonpreferred = wrong_namespace.clone();
    nonpreferred.splice(0..1, [0xb8, 0x03]);
    assert!(matches!(
        FrameDoc::read(&nonpreferred, limits()),
        Err(DeclaredReadError::Canonical(
            pn_document::__private::pn_cbor_serde::DecodeError::NonPreferredHead { offset: 0 }
        ))
    ));

    // Shorten the first amount while retaining a valid, sorted canonical map.
    let mut short_amount = bytes.clone();
    short_amount[first_amount_head + 1] = 31;
    short_amount.remove(first_amount_head + 33);
    let mut wrong_pair = short_amount.clone();
    wrong_pair[4] ^= 1;
    assert!(matches!(
        FrameDoc::read(&wrong_pair, limits()),
        Err(DeclaredReadError::Pair(PairFault::Namespace))
    ));

    // Pre-v1 patch one fails the pair before the borrowed body is examined.
    let mut pre_v1_patch = short_amount.clone();
    pre_v1_patch[stamp + 4] = 1;
    assert!(matches!(
        FrameDoc::read(&pre_v1_patch, limits()),
        Err(DeclaredReadError::Pair(PairFault::Major))
    ));

    // Nominal-major patch one passes pair selection; its malformed body wins.
    let mut major_one_short = short_amount;
    major_one_short[stamp + 2] = 1;
    major_one_short[stamp + 4] = 1;
    let expected_amount = RowCause {
        field: 0,
        row: 0,
        cell: Some(1),
        offset: Some(first_amount_head),
        kind: ShapeKind::ByteWidth,
    };
    assert!(matches!(FrameDoc::read(&major_one_short, limits()),
        Err(DeclaredReadError::Fields(FieldError::Rows(cause))) if cause == expected_amount));

    // After valid body shape, exact stamp refusal precedes owned storage.
    let mut major_one = bytes.clone();
    major_one[stamp + 2] = 1;
    major_one[stamp + 4] = 1;
    let mut storage_zero = limits();
    storage_zero.typed_bytes = 0;
    assert!(matches!(FrameDoc::read(&major_one, storage_zero),
        Err(DeclaredReadError::Patch(version)) if version == Version::new(1, 0, 1)));
    assert!(matches!(
        FrameDoc::read(&bytes, storage_zero),
        Err(DeclaredReadError::Resource(ResourceFailure::Limit))
    ));

    // The epoch opener requires a FrameDoc; a refused read cannot supply one.
    assert!(matches!(FrameDoc::read(&major_one, limits()),
        Err(DeclaredReadError::Patch(version)) if version == Version::new(1, 0, 1)));

    // The first short key outranks the first short amount.
    let mut both_short = bytes;
    both_short[first_key_head + 1] = 31;
    both_short.remove(first_key_head + 33);
    let shifted_amount_head = first_amount_head - 1;
    both_short[shifted_amount_head + 1] = 31;
    both_short.remove(shifted_amount_head + 33);
    let expected_key = RowCause {
        field: 0,
        row: 0,
        cell: Some(0),
        offset: Some(first_key_head),
        kind: ShapeKind::ByteWidth,
    };
    assert!(matches!(FrameDoc::read(&both_short, limits()),
        Err(DeclaredReadError::Fields(FieldError::Rows(cause))) if cause == expected_key));
}

/// Each published instance allowance has a first admitted neighbor.
/// ´claim:domain:frame-document-inability´
/// ´test:integration:frame-storage-boundary´
#[test]
fn frame_storage_boundary() {
    let values = fixture();
    let fixture_row = row(&values, "frame-two");
    let entries = pairs(fixture_row);
    let bytes = hex(fixture_row["canonical"].as_str().expect("canonical"));
    assert_eq!(bytes.len(), 180);
    read_limit(&bytes, bytes.len(), |cap, bound| cap.input_bytes = bound);

    // The validator charges each requested vector capacity, which can depend on
    // the allocator. Its reported total is the exact sum used by validate_view.
    let mut canonical_usage = pn_document::__private::pn_cbor_serde::decode::CanonicalUsage::default();
    pn_document::__private::pn_cbor_serde::decode::view::validate_view(&bytes, usize::MAX, &mut canonical_usage)
        .expect("literal canonical frame");
    let canonical = canonical_usage.allocation_bytes;
    assert!(canonical > 0);
    let mut at = limits();
    at.canonical_allocation_bytes = canonical;
    assert!(FrameDoc::read(&bytes, at).is_ok());
    at.canonical_allocation_bytes = canonical - 1;
    assert!(matches!(
        FrameDoc::read(&bytes, at),
        Err(DeclaredReadError::Canonical(
            pn_document::__private::pn_cbor_serde::DecodeError::CanonicalLimit { .. }
        ))
    ));

    // Read charges input + root + version + body + four cells + materialization.
    let read_work = 180 + 180 + 4 + 137 + 4 + (137 + 4 + 128);
    read_limit(&bytes, read_work, |cap, bound| cap.validation_work = bound);
    read_limit(&bytes, 3, |cap, bound| cap.depth = bound);
    read_limit(&bytes, bytes.len(), |cap, bound| cap.output_bytes = bound);

    // The generated map constructor charges four cells and one 33-unit key comparison.
    construct_limit(&entries, 37, |cap, bound| cap.validation_work = bound);
    construct_limit(&entries, bytes.len(), |cap, bound| cap.output_bytes = bound);
    construct_limit(&entries, 3, |cap, bound| cap.depth = bound);
    let frame_bytes = 2 * std::mem::size_of::<pn_document::__private::pn_cbor_serde::Frame>();
    construct_limit(&entries, frame_bytes, |cap, bound| cap.scratch_bytes = bound);

    let typed = std::mem::size_of::<FrameAccounting>()
        + entries.capacity() * std::mem::size_of::<([u8; 32], [u8; 32])>()
        + pn_envelope::__private::shared_owner_size();
    construct_limit(&entries, typed, |cap, bound| cap.typed_bytes = bound);

    construct_limit(&entries, bytes.len(), |cap, bound| cap.codec.bytes = bound);
    construct_limit(&entries, 14, |cap, bound| cap.codec.items = bound);
    construct_limit(&entries, 2, |cap, bound| cap.codec.scratch = bound);
    construct_limit(&entries, 3, |cap, bound| cap.codec.depth = bound);
    // Codec work is the 180 output bytes and 14 item visits plus one charge of the encoded key's
    // length plus one before each adjacent canonical key comparison: 2 + 2 for the second and third
    // one-byte root keys, and 35 for the second body key, 32 bytes behind a two-byte head. 233 in all.
    let codec_work = bytes.len() + 14 + 2 * (1 + 1) + (2 + 32 + 1);
    construct_limit(&entries, codec_work, |cap, bound| cap.codec.work = bound);
}

fn read_limit(bytes: &[u8], threshold: usize, set: fn(&mut InstanceLimits, usize)) {
    let mut cap = limits();
    set(&mut cap, threshold);
    assert!(FrameDoc::read(bytes, cap).is_ok(), "read at {threshold}");
    set(&mut cap, threshold - 1);
    assert!(
        matches!(
            FrameDoc::read(bytes, cap),
            Err(DeclaredReadError::Resource(ResourceFailure::Limit))
        ),
        "read below {threshold}"
    );
}

fn construct_limit(entries: &[([u8; 32], [u8; 32])], threshold: usize, set: fn(&mut InstanceLimits, usize)) {
    let mut cap = limits();
    set(&mut cap, threshold);
    assert!(FrameDoc::try_new(entries.to_vec(), cap).is_ok(), "construct at {threshold}");
    set(&mut cap, threshold - 1);
    assert!(
        matches!(
            FrameDoc::try_new(entries.to_vec(), cap),
            Err(DeclaredConstructError::Resource(ResourceFailure::Limit))
        ),
        "construct below {threshold}"
    );
}

/// A checked provider selects the same declared theory as its assignment.
/// ´claim:domain:frame-document-registry´
/// ´test:integration:frame-schema´
#[test]
fn frame_schema() {
    let values = fixture();
    let bytes = hex(row(&values, "frame-zero")["canonical"].as_str().expect("canonical"));
    assert!(FrameDoc::read(&bytes, limits()).is_ok());
}

/// The initial assignment admits only the experimental zero stamp.
/// ´claim:domain:frame-document-version´
/// ´test:integration:frame-version´
#[test]
fn frame_version() {
    let values = fixture();
    let mut bytes = hex(row(&values, "frame-zero")["canonical"].as_str().expect("canonical"));
    let stamp = bytes.windows(5).position(|w| w == [0x01, 0x83, 0, 0, 0]).expect("stamp");
    bytes[stamp + 4] = 1;
    assert!(matches!(
        FrameDoc::read(&bytes, limits()),
        Err(DeclaredReadError::Pair(PairFault::Major))
    ));
    bytes[stamp + 2] = 1;
    assert!(matches!(FrameDoc::read(&bytes, limits()),
        Err(DeclaredReadError::Patch(version)) if version == Version::new(1, 0, 1)));
    let amount = GrossAmount::from_be_bytes([255; 32]);
    assert_eq!(amount.bytes(), &[255; 32]);
}
