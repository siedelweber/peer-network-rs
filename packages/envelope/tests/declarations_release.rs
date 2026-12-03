#![cfg(all(feature = "derive", not(debug_assertions)))]

use pn_document::{InstanceLimits, PredicateFailure, PredicateWork, Rows};
use pn_envelope::{CaseSpec, Namespace, NamespaceLiteral, Version, envelope};

struct ReleaseNamespace;
impl Namespace for ReleaseNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example.release");
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReleaseCase {
    Base,
}
const CASES: &[CaseSpec<ReleaseCase>] = &[CaseSpec {
    case: ReleaseCase::Base,
    stamp: Version::new(0, 0, 0),
}];
#[envelope(owner = "ENVELOPE", namespace = ReleaseNamespace, major = 0, cases = CASES, schemas = ABSENT_IN_RELEASE, case_type = ReleaseCase, operation = ReleaseOperation, assignment = ABSENT_IN_RELEASE, evidence = ABSENT_IN_RELEASE)]
struct ReleaseDoc {
    #[field(body = 0)]
    active: bool,
}

fn distinct_first(rows: Rows<'_>, work: &mut PredicateWork) -> Result<bool, PredicateFailure> {
    work.charge(1)?;
    rows.unique_first_references(work)
}

struct ReleaseRowsNamespace;
impl Namespace for ReleaseRowsNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example.release.rows");
}

#[envelope(owner = "ENVELOPE", namespace = ReleaseRowsNamespace, major = 0, cases = CASES, schemas = ABSENT_IN_RELEASE, case_type = ReleaseCase, operation = ReleaseOperation, assignment = ABSENT_IN_RELEASE, evidence = ABSENT_IN_RELEASE)]
#[body_rule(label = "rule:identity:common-document-reading", fields(pairs), check = distinct_first)]
struct ReleaseRows {
    #[field(body, rows(arrays, cells(reference, reference)))]
    pairs: Vec<([u8; 32], [u8; 32])>,
}

#[test]
/// ´test:integration:release-needs-no-schema-assignment-or-evidence´
fn release_needs_no_schema_assignment_or_evidence() {
    let limits = InstanceLimits::new(
        256,
        4096,
        4096,
        256,
        4096,
        4096,
        16,
        pn_cbor_serde::Limits {
            bytes: 256,
            items: 256,
            depth: 16,
            scratch: 4096,
            work: 4096,
        },
    );
    let doc = ReleaseDoc::try_new(ReleaseCase::Base, true, limits).expect("fixed release case");
    let lease = doc.bytes();
    let read = ReleaseDoc::read(lease.as_ref(), limits).expect("fixed release bytes");
    assert_eq!(doc, read);
}

#[test]
/// ´test:integration:rows-release-needs-no-evidence´
fn rows_release_needs_no_evidence() {
    let limits = InstanceLimits::new(
        512,
        4096,
        4096,
        512,
        4096,
        4096,
        16,
        pn_cbor_serde::Limits {
            bytes: 512,
            items: 256,
            depth: 16,
            scratch: 4096,
            work: 4096,
        },
    );
    let rows = vec![([1; 32], [2; 32])];
    let doc = ReleaseRows::try_new(ReleaseCase::Base, rows.clone(), limits).expect("release rows");
    let bytes = doc.bytes();
    let read = ReleaseRows::read(bytes.as_ref(), limits).expect("release row read");
    assert_eq!(read.pairs(), &rows);
    let duplicate = vec![([1; 32], [2; 32]), ([1; 32], [3; 32])];
    assert!(matches!(
        ReleaseRows::try_new(ReleaseCase::Base, duplicate, limits),
        Err(pn_envelope::DeclaredConstructError::Fields(pn_document::FieldError::Rule(_)))
    ));
}

struct ReleaseByteMapNamespace;
impl Namespace for ReleaseByteMapNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> =
        NamespaceLiteral::checked("com.example.release.byte-map");
}

#[envelope(owner = "ENVELOPE", namespace = ReleaseByteMapNamespace, major = 0, cases = CASES, schemas = ABSENT_IN_RELEASE, case_type = ReleaseCase, operation = ReleaseOperation, assignment = ABSENT_IN_RELEASE, evidence = ABSENT_IN_RELEASE)]
struct ReleaseByteMap {
    #[field(body, rows(maps, cells(bytes(width = 32), bytes(width = 32))))]
    entries: Vec<([u8; 32], [u8; 32])>,
}

/// ´test:integration:byte-map-release-needs-no-evidence´
#[test]
fn byte_map_release_needs_no_evidence() {
    use pn_document::{FieldError, ShapeKind};
    let limits = InstanceLimits::new(
        1_048_576,
        8_388_608,
        8_388_608,
        1_048_576,
        8_388_608,
        2_000_000,
        32,
        pn_cbor_serde::Limits {
            bytes: 1_048_576,
            items: 16_384,
            depth: 32,
            scratch: 128,
            work: 2_000_000,
        },
    );
    let entries: Vec<_> = (0_u32..256)
        .map(|index| {
            let mut key = [0; 32];
            key[28..].copy_from_slice(&index.to_be_bytes());
            (key, [0; 32])
        })
        .collect();
    let doc = ReleaseByteMap::try_new(ReleaseCase::Base, entries.clone(), limits).expect("release map");
    let bytes = doc.bytes();
    let read = ReleaseByteMap::read(bytes.as_ref(), limits).expect("release map read");
    assert_eq!(read.entries(), &entries);
    assert_eq!(read.bytes().as_ref(), bytes.as_ref());
    let duplicate = vec![([1; 32], [0; 32]), ([1; 32], [0; 32])];
    let Err(pn_envelope::DeclaredConstructError::Fields(FieldError::Rows(cause))) =
        ReleaseByteMap::try_new(ReleaseCase::Base, duplicate, limits)
    else {
        panic!("release duplicate refusal")
    };
    assert_eq!(cause.kind, ShapeKind::Order);
    let mut short = limits;
    short.typed_bytes = 0;
    assert!(matches!(
        ReleaseByteMap::read(bytes.as_ref(), short),
        Err(pn_envelope::DeclaredReadError::Resource(pn_document::ResourceFailure::Limit))
    ));
    let descending = vec![([2; 32], [0; 32]), ([1; 32], [0; 32])];
    assert!(matches!(
        ReleaseByteMap::try_new(ReleaseCase::Base, descending, limits),
        Err(pn_envelope::DeclaredConstructError::Fields(FieldError::Rows(_)))
    ));
    let mut bad_patch = bytes.as_ref().to_vec();
    let stamp = bad_patch.iter().position(|byte| *byte == 0x83).expect("stamp array");
    bad_patch[stamp + 3] = 1;
    assert!(matches!(
        ReleaseByteMap::read(&bad_patch, limits),
        Err(pn_envelope::DeclaredReadError::Patch(_))
    ));
    let mut prefix = ReleaseByteMap::try_new(ReleaseCase::Base, vec![], limits)
        .expect("empty release map")
        .bytes()
        .as_ref()
        .to_vec();
    assert_eq!(prefix.pop(), Some(0xa0));
    prefix.extend([0xa1, 0x58, 0x20]);
    prefix.extend_from_slice(&[1; 32]);
    prefix.extend([0x58, 0x1f]);
    prefix.extend_from_slice(&[0; 31]);
    let Err(pn_envelope::DeclaredReadError::Fields(FieldError::Rows(cause))) = ReleaseByteMap::read(&prefix, limits) else {
        panic!("release width refusal")
    };
    assert_eq!((cause.row, cause.cell, cause.kind), (0, Some(1), ShapeKind::ByteWidth));
    let base = std::mem::size_of::<ReleaseByteMap>() + pn_envelope::__private::shared_owner_size();
    let pair = std::mem::size_of::<([u8; 32], [u8; 32])>();
    let mut exact = limits;
    exact.typed_bytes = base + 256 * pair;
    assert!(
        ReleaseByteMap::read(bytes.as_ref(), exact).is_ok(),
        "release actual retained layout"
    );
    exact.typed_bytes -= 1;
    assert!(matches!(
        ReleaseByteMap::read(bytes.as_ref(), exact),
        Err(pn_envelope::DeclaredReadError::Resource(pn_document::ResourceFailure::Limit))
    ));
}

#[cfg(feature = "naming")]
struct ReleaseByteMapNameRole;
#[cfg(feature = "naming")]
impl pn_envelope::NameRole for ReleaseByteMapNameRole {}
#[cfg(feature = "naming")]
struct ReleaseNamedByteMapNamespace;
#[cfg(feature = "naming")]
impl Namespace for ReleaseNamedByteMapNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> =
        NamespaceLiteral::checked("com.example.release.byte-map.named");
}
#[cfg(feature = "naming")]
#[envelope(owner = "ENVELOPE", namespace = ReleaseNamedByteMapNamespace, major = 0, cases = CASES, schemas = ABSENT_IN_RELEASE, case_type = ReleaseCase, operation = ReleaseOperation, assignment = ABSENT_IN_RELEASE, evidence = ABSENT_IN_RELEASE, name_role = ReleaseByteMapNameRole)]
struct ReleaseNamedByteMap {
    #[field(body, rows(maps, cells(bytes(width = 32), bytes(width = 32))))]
    entries: Vec<([u8; 32], [u8; 32])>,
}

/// ´test:integration:byte-map-release-naming´
#[cfg(feature = "naming")]
#[test]
fn byte_map_release_naming() {
    let limits = InstanceLimits::new(
        1024,
        4096,
        4096,
        1024,
        4096,
        4096,
        16,
        pn_cbor_serde::Limits {
            bytes: 1024,
            items: 128,
            depth: 16,
            scratch: 16,
            work: 4096,
        },
    );
    let entries = vec![([1; 32], [2; 32])];
    let doc = ReleaseNamedByteMap::try_new(ReleaseCase::Base, entries, limits).expect("release named map");
    let first = *doc.name().as_bytes();
    assert_eq!(doc.name().as_bytes(), &first);
    let bytes = doc.bytes();
    let read = ReleaseNamedByteMap::read(bytes.as_ref(), limits).expect("release named map read");
    assert_eq!(read.name().as_bytes(), &first);
}
