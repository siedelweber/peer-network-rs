#![cfg(feature = "derive")]

#[cfg(debug_assertions)]
use pn_cddl_serde::{Schema, SchemaLimits, parse_schema};
use pn_document::{InstanceLimits, ResourceFailure};
use pn_envelope::{CaseSpec, Namespace, NamespaceLiteral, Operation, Version, envelope};
#[cfg(debug_assertions)]
use pn_envelope::{Coordinate, NamespaceLabel, Registry, Theory};
#[cfg(debug_assertions)]
use std::sync::OnceLock;

struct ExampleNamespace;
impl Namespace for ExampleNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example");
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExampleCase {
    Base,
    Other,
}
const CASES: &[CaseSpec<ExampleCase>] = &[CaseSpec {
    case: ExampleCase::Base,
    stamp: Version::new(0, 0, 0),
}];
struct ExampleOperation;
impl Operation<ExampleCase> for ExampleOperation {
    fn read_cases(&self) -> &[ExampleCase] {
        &[ExampleCase::Base]
    }
    fn write_cases(&self) -> &[ExampleCase] {
        &[ExampleCase::Base]
    }
}

#[cfg(debug_assertions)]
fn schema() -> Result<&'static Schema, pn_document::__private::SchemaEvidenceError> {
    static SCHEMA: OnceLock<Schema> = OnceLock::new();
    let _ = SCHEMA.get_or_init(|| {
        let limits = SchemaLimits { source_bytes: 4096, output_bytes: 4096, allocation_bytes: 4 * 1024 * 1024, work: 4096, depth: 16 };
        parse_schema("; @pn-envelope 1\n; @pn-namespace \"com.example\"\n; @pn-version 0 0 0\nroot = {0 => \"com.example\", 1 => [0, 0, uint], 2 => [bool]}", limits)
            .expect("fixed schema parses")
            .into_builder(limits).expect("fixed schema builder")
            .finish().expect("fixed schema resolves")
    });
    SCHEMA.get().ok_or(pn_document::__private::SchemaEvidenceError::Provider)
}

#[cfg(debug_assertions)]
fn assignment() -> Result<&'static Registry, pn_envelope::AssignmentEvidenceError> {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    let _ = REGISTRY.get_or_init(|| {
        let mut registry = Registry::new();
        let label = NamespaceLabel::parse("com.example").expect("fixed label");
        let coordinate = Coordinate::new(label, 0, 0);
        let theory = Theory::parse("root = {0 => \"com.example\", 1 => [0, 0, uint], 2 => [bool]}").expect("fixed theory");
        registry.acquire(coordinate, theory).expect("fixed assignment");
        registry
    });
    REGISTRY.get().ok_or(pn_envelope::AssignmentEvidenceError::Unavailable)
}

#[cfg(debug_assertions)]
const SCHEMAS: &[pn_envelope::CaseEvidence<ExampleCase>] = &[pn_envelope::CaseEvidence {
    case: ExampleCase::Base,
    schema,
}];

#[cfg(debug_assertions)]
const EVIDENCE: pn_document::internal::limits::ReadLimits = pn_document::internal::limits::ReadLimits {
    input_bytes: 4096,
    canonical_allocation_bytes: 4096,
    evaluation: pn_document::internal::limits::EvalLimits {
        scratch_bytes: 4096,
        work: 4096,
    },
    typed_allocation_bytes: 4096,
    output_bytes: 4096,
    schema: pn_document::internal::limits::SchemaLimits {
        source_bytes: 4096,
        output_bytes: 4096,
        allocation_bytes: 4 * 1024 * 1024,
        evaluation: pn_document::internal::limits::EvalLimits {
            scratch_bytes: 4096,
            work: 4096,
        },
    },
};

#[envelope(owner = "ENVELOPE", namespace = ExampleNamespace, major = 0, cases = CASES, schemas = SCHEMAS, case_type = ExampleCase, operation = ExampleOperation, assignment = assignment, evidence = EVIDENCE)]
struct ExampleDoc {
    #[field(body = 0)]
    active: bool,
}

struct CollisionNamespace;
impl Namespace for CollisionNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example");
}

#[envelope(owner = "ENVELOPE", namespace = CollisionNamespace, major = 0, cases = CASES, schemas = SCHEMAS, case_type = ExampleCase, operation = ExampleOperation, assignment = assignment, evidence = EVIDENCE)]
struct CollisionEnvelope {
    #[field(body = 0)]
    __item: bool,
}

#[envelope(owner = "ENVELOPE", namespace = ExampleNamespace, major = 1, cases = CASES, schemas = SCHEMAS, case_type = ExampleCase, operation = ExampleOperation, assignment = assignment, evidence = EVIDENCE)]
struct NominalMajorOne {
    #[field(body = 0)]
    active: bool,
}

struct WordsNamespace;
impl Namespace for WordsNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example.words");
}
#[cfg(debug_assertions)]
fn words_schema() -> Result<&'static Schema, pn_document::__private::SchemaEvidenceError> {
    static CELL: OnceLock<Schema> = OnceLock::new();
    let _ = CELL.get_or_init(|| {
        let limits = SchemaLimits { source_bytes: 4096, output_bytes: 4096, allocation_bytes: 4 * 1024 * 1024, work: 4096, depth: 16 };
        parse_schema("; @pn-envelope 1\n; @pn-namespace \"com.example.words\"\n; @pn-version 0 0 0\nroot = {0 => \"com.example.words\", 1 => [0, 0, uint], 2 => [bstr .size 32]}", limits)
            .expect("word schema parses")
            .into_builder(limits).expect("word schema builder")
            .finish().expect("word schema resolves")
    });
    CELL.get().ok_or(pn_document::__private::SchemaEvidenceError::Provider)
}
#[cfg(debug_assertions)]
fn words_assignment() -> Result<&'static Registry, pn_envelope::AssignmentEvidenceError> {
    static CELL: OnceLock<Registry> = OnceLock::new();
    let _ = CELL.get_or_init(|| {
        let mut registry = Registry::new();
        let label = NamespaceLabel::parse("com.example.words").expect("word label");
        let coordinate = Coordinate::new(label, 0, 0);
        let theory =
            Theory::parse("root = {0 => \"com.example.words\", 1 => [0, 0, uint], 2 => [bstr .size 32]}").expect("word theory");
        registry.acquire(coordinate, theory).expect("word assignment");
        registry
    });
    CELL.get().ok_or(pn_envelope::AssignmentEvidenceError::Unavailable)
}
#[cfg(debug_assertions)]
const WORDS_SCHEMAS: &[pn_envelope::CaseEvidence<ExampleCase>] = &[pn_envelope::CaseEvidence {
    case: ExampleCase::Base,
    schema: words_schema,
}];

#[envelope(owner = "ENVELOPE", namespace = WordsNamespace, major = 0, cases = CASES, schemas = WORDS_SCHEMAS, case_type = ExampleCase, operation = ExampleOperation, assignment = words_assignment, evidence = EVIDENCE)]
struct WordsDoc {
    #[field(body = 0, reference)]
    child: [u8; 32],
}

fn limits() -> InstanceLimits {
    InstanceLimits::new(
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
    )
}

#[test]
/// ´test:integration:declared-roundtrip-and-precedence´
fn declared_roundtrip_and_precedence() {
    let doc = ExampleDoc::try_new(ExampleCase::Base, true, limits()).expect("fixed case");
    let lease = doc.bytes();
    assert_eq!(lease.as_ref(), b"\xa3\x00\x6bcom.example\x01\x83\x00\x00\x00\x02\x81\xf5");
    let read = ExampleDoc::read(lease.as_ref(), limits()).expect("fixed bytes");
    assert_eq!(doc, read);
    assert_eq!(read.bytes().as_ref(), lease.as_ref());
    assert_eq!(read.version(), Version::new(0, 0, 0));
    assert_eq!(read.namespace().as_str(), "com.example");
    assert!(matches!(
        ExampleDoc::read(&[], limits()),
        Err(pn_envelope::DeclaredReadError::Canonical(_))
    ));
    assert!(matches!(
        ExampleDoc::try_new(ExampleCase::Other, true, limits()),
        Err(pn_envelope::DeclaredConstructError::Case(
            pn_envelope::PairFault::UnofferedCase
        ))
    ));
    let mut unknown_patch = lease.as_ref().to_vec();
    unknown_patch[18] = 1;
    assert!(
        matches!(ExampleDoc::read(&unknown_patch, limits()), Err(pn_envelope::DeclaredReadError::Patch(version)) if version == Version::new(0,0,1))
    );
    unknown_patch[21] = 0xf6;
    assert!(matches!(
        ExampleDoc::read(&unknown_patch, limits()),
        Err(pn_envelope::DeclaredReadError::Fields(_))
    ));
    let mut bad_minor = lease.as_ref().to_vec();
    bad_minor[17] = 1;
    bad_minor[21] = 0xf6;
    assert!(matches!(
        ExampleDoc::read(&bad_minor, limits()),
        Err(pn_envelope::DeclaredReadError::Pair(pn_envelope::PairFault::Minor))
    ));
    let mut bad_namespace = lease.as_ref().to_vec();
    bad_namespace[3] = b'd';
    assert!(matches!(
        ExampleDoc::read(&bad_namespace, limits()),
        Err(pn_envelope::DeclaredReadError::Pair(pn_envelope::PairFault::Namespace))
    ));
    let mut bad_major = lease.as_ref().to_vec();
    bad_major[16] = 1;
    assert!(matches!(
        ExampleDoc::read(&bad_major, limits()),
        Err(pn_envelope::DeclaredReadError::Pair(pn_envelope::PairFault::Major))
    ));
    let mut extra_key = lease.as_ref().to_vec();
    extra_key[0] = 0xa4;
    extra_key.extend_from_slice(&[3, 0xf4]);
    assert!(matches!(
        ExampleDoc::read(&extra_key, limits()),
        Err(pn_envelope::DeclaredReadError::Header(pn_envelope::HeaderFault::Map))
    ));
    let mut extra_key_bad_minor = extra_key.clone();
    extra_key_bad_minor[17] = 1;
    assert!(matches!(
        ExampleDoc::read(&extra_key_bad_minor, limits()),
        Err(pn_envelope::DeclaredReadError::Pair(pn_envelope::PairFault::Minor))
    ));
    let mut unknown_key = lease.as_ref().to_vec();
    unknown_key[19] = 3;
    assert!(matches!(
        ExampleDoc::read(&unknown_key, limits()),
        Err(pn_envelope::DeclaredReadError::Header(pn_envelope::HeaderFault::Key))
    ));
    let mut unknown_key_bad_namespace = unknown_key.clone();
    unknown_key_bad_namespace[3] = b'd';
    assert!(matches!(
        ExampleDoc::read(&unknown_key_bad_namespace, limits()),
        Err(pn_envelope::DeclaredReadError::Pair(pn_envelope::PairFault::Namespace))
    ));
    let mut missing_body = lease.as_ref().to_vec();
    missing_body.truncate(19);
    missing_body[0] = 0xa2;
    assert!(matches!(
        ExampleDoc::read(&missing_body, limits()),
        Err(pn_envelope::DeclaredReadError::Header(pn_envelope::HeaderFault::Map))
    ));
    assert!(matches!(
        ExampleDoc::read(&[0x80], limits()),
        Err(pn_envelope::DeclaredReadError::Header(pn_envelope::HeaderFault::Map))
    ));
    let mut small = limits();
    small.input_bytes = 0;
    assert!(matches!(
        ExampleDoc::read(lease.as_ref(), small),
        Err(pn_envelope::DeclaredReadError::Resource(ResourceFailure::Limit))
    ));
}

#[test]
/// ´test:integration:envelope-generated-looking-field-roundtrips´
fn envelope_generated_looking_field_roundtrips() {
    let built = CollisionEnvelope::try_new(ExampleCase::Base, true, limits()).expect("generated-looking field admitted");
    let bytes = built.bytes();
    let read = CollisionEnvelope::read(bytes.as_ref(), limits()).expect("generated-looking field read");
    assert!(read.__item());
    assert_eq!(read.bytes().as_ref(), bytes.as_ref());
}

#[test]
/// ´test:integration:same-namespace-different-major´
fn same_namespace_different_major() {
    let doc = NominalMajorOne::try_new(ExampleCase::Base, true, limits()).expect("initial pair case");
    assert_eq!(doc.version(), Version::new(0, 0, 0));
    let lease = doc.bytes();
    assert_eq!(NominalMajorOne::read(lease.as_ref(), limits()).expect("initial case"), doc);
}

#[test]
/// ´test:integration:exact-word-roundtrip´
fn exact_word_roundtrip() {
    let word = [7; 32];
    let doc = WordsDoc::try_new(ExampleCase::Base, word, limits()).expect("fixed word");
    let lease = doc.bytes();
    let mut tail = vec![0x58, 0x20];
    tail.extend_from_slice(&word);
    assert!(lease.as_ref().ends_with(&tail));
    assert_eq!(WordsDoc::read(lease.as_ref(), limits()).expect("word bytes"), doc);
}
