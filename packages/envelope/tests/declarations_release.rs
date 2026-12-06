#![cfg(all(feature = "derive", not(debug_assertions)))]

use pn_document::{InstanceLimits, PredicateFailure, PredicateWork, Rows};
use pn_envelope::{CaseSpec, Namespace, NamespaceLiteral, Version, envelope};
#[cfg(feature = "naming")]
use pn_hash::{Blake3Hasher, Hasher};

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
#[envelope(owner = "ENVELOPE", namespace = ReleaseNamespace, major = 0, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = CASES, schemas = ABSENT_IN_RELEASE, case_type = ReleaseCase, operation = ReleaseOperation, assignment = ABSENT_IN_RELEASE, evidence = ABSENT_IN_RELEASE)]
struct ReleaseDoc {
    #[field(body = 0)]
    active: bool,
}

struct NonzeroNamespace;
impl Namespace for NonzeroNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example.release.nonzero");
}
const NONZERO_CASES: &[CaseSpec<ReleaseCase>] = &[CaseSpec {
    case: ReleaseCase::Base,
    stamp: Version::new(0, 0, 1),
}];
#[envelope(owner = "ENVELOPE", namespace = NonzeroNamespace, major = 0, cases = NONZERO_CASES, schemas = ABSENT_IN_RELEASE, case_type = ReleaseCase, operation = ReleaseOperation, assignment = ABSENT_IN_RELEASE, evidence = ABSENT_IN_RELEASE)]
struct NonzeroDoc {
    #[field(body = 0)]
    active: bool,
}

struct StableNamespace;
impl Namespace for StableNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example.release.stable");
}
const STABLE_CASES: &[CaseSpec<ReleaseCase>] = &[CaseSpec {
    case: ReleaseCase::Base,
    stamp: Version::new(1, 0, 0),
}];
#[envelope(owner = "ENVELOPE", namespace = StableNamespace, major = 1, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = STABLE_CASES, schemas = ABSENT_IN_RELEASE, case_type = ReleaseCase, operation = ReleaseOperation, assignment = ABSENT_IN_RELEASE, evidence = ABSENT_IN_RELEASE)]
struct StableDoc {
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

#[envelope(owner = "ENVELOPE", namespace = ReleaseRowsNamespace, major = 0, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = CASES, schemas = ABSENT_IN_RELEASE, case_type = ReleaseCase, operation = ReleaseOperation, assignment = ABSENT_IN_RELEASE, evidence = ABSENT_IN_RELEASE)]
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
    let nonzero = NonzeroDoc::try_new(ReleaseCase::Base, true, limits).expect("nonzero same-major case");
    assert_eq!(NonzeroDoc::OFFERED_CASE.stamp, Version::new(0, 0, 1));
    assert_eq!(
        NonzeroDoc::read(nonzero.bytes().as_ref(), limits).expect("nonzero same-major bytes"),
        nonzero
    );
    let stable = StableDoc::try_new(ReleaseCase::Base, true, limits).expect("stable case");
    assert_eq!(StableDoc::OFFERED_CASE.stamp, Version::new(1, 0, 0));
    let mut unoffered = stable.bytes().as_ref().to_vec();
    let stamp_at = unoffered
        .windows(4)
        .position(|window| window == [0x83, 1, 0, 0])
        .expect("stable version head");
    unoffered[stamp_at + 1] = 0;
    assert!(
        matches!(StableDoc::read(&unoffered, limits), Err(pn_envelope::DeclaredReadError::Patch(stamp)) if stamp == Version::new(0, 0, 0))
    );
    let last = unoffered.len() - 1;
    unoffered[last] = 0xf6;
    assert!(matches!(
        StableDoc::read(&unoffered, limits),
        Err(pn_envelope::DeclaredReadError::Fields(_))
    ));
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

#[envelope(owner = "ENVELOPE", namespace = ReleaseByteMapNamespace, major = 0, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = CASES, schemas = ABSENT_IN_RELEASE, case_type = ReleaseCase, operation = ReleaseOperation, assignment = ABSENT_IN_RELEASE, evidence = ABSENT_IN_RELEASE)]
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

struct ReleaseSequenceNamespace;
impl Namespace for ReleaseSequenceNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> =
        NamespaceLiteral::checked("com.example.release.sequence");
}

struct ReleaseReferenceSequenceNamespace;
impl Namespace for ReleaseReferenceSequenceNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> =
        NamespaceLiteral::checked("com.example.release.references");
}

#[envelope(owner = "ENVELOPE", namespace = ReleaseSequenceNamespace, major = 0, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = CASES, schemas = ABSENT_IN_RELEASE, case_type = ReleaseCase, operation = ReleaseOperation, assignment = ABSENT_IN_RELEASE, evidence = ABSENT_IN_RELEASE)]
struct ReleaseSequencePlain {
    #[field(body, sequence(cell = bytes(width = 32), order = ascending_bytes, distinct = true, nonempty = true, rule = "rule:xchg:document-sequences"))]
    words: Vec<[u8; 32]>,
}

#[envelope(owner = "ENVELOPE", namespace = ReleaseReferenceSequenceNamespace, major = 0, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = CASES, schemas = ABSENT_IN_RELEASE, case_type = ReleaseCase, operation = ReleaseOperation, assignment = ABSENT_IN_RELEASE, evidence = ABSENT_IN_RELEASE)]
struct ReleaseSequenceReferences {
    #[field(body, sequence(cell = reference, order = ascending_bytes, distinct = true, nonempty = false, rule = "rule:xchg:document-sequences"))]
    words: Vec<[u8; 32]>,
}

fn sequence_release_limits() -> InstanceLimits {
    InstanceLimits::new(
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
    )
}

fn release_sequence_words(count: usize) -> Vec<[u8; 32]> {
    (0..count)
        .map(|index| {
            let mut word = [0; 32];
            word[28..].copy_from_slice(&u32::try_from(index).expect("fixture index").to_be_bytes());
            word
        })
        .collect()
}

fn release_sequence_wire(namespace: &str, words: &[[u8; 32]]) -> Vec<u8> {
    let mut bytes = vec![0xa3, 0x00, 0x78, u8::try_from(namespace.len()).expect("namespace width")];
    bytes.extend_from_slice(namespace.as_bytes());
    bytes.extend_from_slice(&[0x01, 0x83, 0x00, 0x00, 0x00, 0x02]);
    if words.len() < 24 {
        bytes.push(0x80 + u8::try_from(words.len()).expect("short count"));
    } else {
        bytes.extend_from_slice(&[0x98, u8::try_from(words.len()).expect("one-byte count")]);
    }
    for word in words {
        bytes.extend_from_slice(&[0x58, 0x20]);
        bytes.extend_from_slice(word);
    }
    bytes
}

fn sequence_release_refusals(limits: InstanceLimits) {
    use pn_document::{FieldError, ShapeKind};
    for (words, row) in [
        (vec![[1; 32], [1; 32]], 1),
        (vec![[2; 32], [1; 32]], 1),
        (vec![[1; 32], [3; 32], [2; 32]], 2),
        (vec![[1; 32], [2; 32], [2; 32]], 2),
    ] {
        assert!(
            matches!(ReleaseSequencePlain::try_new(ReleaseCase::Base, words.clone(), limits),
            Err(pn_envelope::DeclaredConstructError::Fields(FieldError::Rows(cause)))
                if (cause.row, cause.cell, cause.kind) == (row, Some(0), ShapeKind::Order))
        );
        assert!(
            matches!(ReleaseSequencePlain::read(&release_sequence_wire("com.example.release.sequence", &words), limits),
            Err(pn_envelope::DeclaredReadError::Fields(FieldError::Rows(cause)))
                if (cause.row, cause.cell, cause.kind) == (row, Some(0), ShapeKind::Order))
        );
        assert!(
            matches!(ReleaseSequenceReferences::try_new(ReleaseCase::Base, words.clone(), limits),
            Err(pn_envelope::DeclaredConstructError::Fields(FieldError::Rows(cause)))
                if (cause.row, cause.cell, cause.kind) == (row, Some(0), ShapeKind::Order))
        );
        assert!(
            matches!(ReleaseSequenceReferences::read(&release_sequence_wire("com.example.release.references", &words), limits),
            Err(pn_envelope::DeclaredReadError::Fields(FieldError::Rows(cause)))
                if (cause.row, cause.cell, cause.kind) == (row, Some(0), ShapeKind::Order))
        );
    }
    assert!(matches!(ReleaseSequencePlain::try_new(ReleaseCase::Base, vec![], limits),
        Err(pn_envelope::DeclaredConstructError::Fields(FieldError::Rows(cause))) if cause.kind == ShapeKind::Empty));
    assert!(
        matches!(ReleaseSequencePlain::read(&release_sequence_wire("com.example.release.sequence", &[]), limits),
        Err(pn_envelope::DeclaredReadError::Fields(FieldError::Rows(cause))) if cause.kind == ShapeKind::Empty)
    );
}

fn sequence_release_read_faults(limits: InstanceLimits) {
    use pn_document::{FieldError, ShapeKind};
    let words = release_sequence_words(1);
    let valid = release_sequence_wire("com.example.release.sequence", &words);
    let mut width = valid.clone();
    let cell = width.len() - 34;
    width[cell + 1] = 31;
    width.remove(cell + 33);
    assert!(matches!(ReleaseSequencePlain::read(&width, limits),
        Err(pn_envelope::DeclaredReadError::Fields(FieldError::Rows(cause)))
            if (cause.row, cause.cell, cause.kind) == (0, Some(0), ShapeKind::ByteWidth)));
    let words = release_sequence_words(3);
    let mut last_width = release_sequence_wire("com.example.release.sequence", &words);
    let last = last_width.len() - 34;
    last_width[last + 1] = 31;
    last_width.pop();
    assert!(matches!(ReleaseSequencePlain::read(&last_width, limits),
        Err(pn_envelope::DeclaredReadError::Fields(FieldError::Rows(cause)))
            if (cause.row, cause.cell, cause.kind) == (2, Some(0), ShapeKind::ByteWidth)));
    let mut patch = valid;
    let stamp = patch.iter().position(|byte| *byte == 0x83).expect("stamp head");
    patch[stamp + 3] = 1;
    assert!(matches!(
        ReleaseSequencePlain::read(&patch, limits),
        Err(pn_envelope::DeclaredReadError::Patch(_))
    ));
}

fn sequence_release_typed_limits(limits: InstanceLimits, words: &[[u8; 32]], bytes: &[u8]) {
    use pn_document::ResourceFailure;
    let base = std::mem::size_of::<__release_sequence_plain_accounting_layout>() + pn_envelope::__private::shared_owner_size();
    let mut exact = limits;
    exact.typed_bytes = base + words.len() * 32;
    assert!(
        ReleaseSequencePlain::read(bytes, exact).is_ok(),
        "release read exact typed threshold"
    );
    exact.typed_bytes -= 1;
    assert!(matches!(
        ReleaseSequencePlain::read(bytes, exact),
        Err(pn_envelope::DeclaredReadError::Resource(ResourceFailure::Limit))
    ));
    let make_spare = || {
        let mut spare = Vec::with_capacity(32);
        spare.extend_from_slice(words);
        spare
    };
    let retained = make_spare().capacity() * 32;
    exact.typed_bytes = base + retained;
    assert!(ReleaseSequencePlain::try_new(ReleaseCase::Base, make_spare(), exact).is_ok());
    exact.typed_bytes -= 1;
    assert!(matches!(
        ReleaseSequencePlain::try_new(ReleaseCase::Base, make_spare(), exact),
        Err(pn_envelope::DeclaredConstructError::Resource(ResourceFailure::Limit))
    ));
}

/// ´test:integration:sequence-release-needs-no-evidence´
#[test]
fn sequence_release_needs_no_evidence() {
    assert_eq!(
        std::mem::size_of::<ReleaseSequencePlain>(),
        std::mem::size_of::<__release_sequence_plain_accounting_layout>()
    );
    let limits = sequence_release_limits();
    for count in [23, 24] {
        let words = release_sequence_words(count);
        let expected = release_sequence_wire("com.example.release.sequence", &words);
        let doc = ReleaseSequencePlain::try_new(ReleaseCase::Base, words.clone(), limits).expect("release sequence");
        assert_eq!(doc.bytes().as_ref(), expected);
        assert_eq!(
            ReleaseSequencePlain::read(&expected, limits)
                .expect("release sequence read")
                .words(),
            &words
        );
        if count == 24 {
            sequence_release_typed_limits(limits, &words, &expected);
        }
    }
    let empty = ReleaseSequenceReferences::try_new(ReleaseCase::Base, vec![], limits).expect("empty references");
    let expected = release_sequence_wire("com.example.release.references", &[]);
    assert_eq!(empty.bytes().as_ref(), expected);
    assert_eq!(
        ReleaseSequenceReferences::read(&expected, limits)
            .expect("read empty references")
            .words(),
        &[] as &[[u8; 32]]
    );
    let words = release_sequence_words(24);
    let expected = release_sequence_wire("com.example.release.references", &words);
    let doc = ReleaseSequenceReferences::try_new(ReleaseCase::Base, words.clone(), limits).expect("references");
    assert_eq!(doc.bytes().as_ref(), expected);
    assert_eq!(
        ReleaseSequenceReferences::read(&expected, limits)
            .expect("read references")
            .words(),
        &words
    );
    sequence_release_refusals(limits);
    sequence_release_read_faults(limits);
}

#[cfg(feature = "naming")]
struct ReleaseByteMapNameRole;
#[cfg(feature = "naming")]
impl pn_envelope::NameRole for ReleaseByteMapNameRole {}
#[cfg(feature = "naming")]
impl pn_envelope::DeclaredNameRole for ReleaseByteMapNameRole {
    type Recipe = ReleaseByteMapRecipe;
}
#[cfg(feature = "naming")]
struct ReleaseByteMapState(Blake3Hasher);
#[cfg(feature = "naming")]
impl Hasher for ReleaseByteMapState {
    fn write(&mut self, bytes: &[u8]) {
        for slice in bytes.chunks(64) {
            self.0.write(slice);
        }
    }
    fn finish(&self) -> [u8; 32] {
        self.0.finish()
    }
}
#[cfg(feature = "naming")]
struct ReleaseByteMapRecipe;
#[cfg(feature = "naming")]
impl pn_document::NameRecipe for ReleaseByteMapRecipe {
    type State = ReleaseByteMapState;
    const ID: &'static str = "test:envelope:release-byte-map/v0";
    const WORK_PER_BYTE: usize = 2;
    const FIXED_WORK: usize = 1;
    const AUXILIARY_BYTES: usize = 4096;
    fn start() -> Self::State {
        ReleaseByteMapState(Blake3Hasher::new())
    }
}
#[cfg(feature = "naming")]
struct ReleaseNamedByteMapNamespace;
#[cfg(feature = "naming")]
impl Namespace for ReleaseNamedByteMapNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> =
        NamespaceLiteral::checked("com.example.release.byte-map.named");
}
#[cfg(feature = "naming")]
#[envelope(owner = "ENVELOPE", namespace = ReleaseNamedByteMapNamespace, major = 0, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = CASES, schemas = ABSENT_IN_RELEASE, case_type = ReleaseCase, operation = ReleaseOperation, assignment = ABSENT_IN_RELEASE, evidence = ABSENT_IN_RELEASE, name_role = ReleaseByteMapNameRole)]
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
