#![cfg(feature = "derive")]

#[cfg(debug_assertions)]
use pn_cddl_serde::{Schema, SchemaLimits, parse_schema};
use pn_document::{FieldValue, InstanceLimits, PredicateFailure, PredicateWork, ResourceFailure};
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

struct RowsNamespace;
impl Namespace for RowsNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example.rows");
}
#[cfg(debug_assertions)]
fn rows_schema() -> Result<&'static Schema, pn_document::__private::SchemaEvidenceError> {
    static CELL: OnceLock<Schema> = OnceLock::new();
    let _ = CELL.get_or_init(|| {
        let limits = SchemaLimits { source_bytes: 4096, output_bytes: 4096, allocation_bytes: 4 * 1024 * 1024, work: 4096, depth: 16 };
        parse_schema(
            "; @pn-envelope 1\n; @pn-namespace \"com.example.rows\"\n; @pn-version 0 0 0\n; @pn-instance-rule rule:identity:common-document-reading\nroot = {0 => \"com.example.rows\", 1 => [0, 0, uint], 2 => [* [first, second]]}\nfirst = bstr .size 32\nsecond = bstr .size 32\n",
            limits,
        )
        .expect("rows schema parses")
        .into_builder(limits).expect("rows schema builder")
        .finish().expect("rows schema resolves")
    });
    CELL.get().ok_or(pn_document::__private::SchemaEvidenceError::Provider)
}
#[cfg(debug_assertions)]
fn rows_assignment() -> Result<&'static Registry, pn_envelope::AssignmentEvidenceError> {
    static CELL: OnceLock<Registry> = OnceLock::new();
    let _ = CELL.get_or_init(|| {
        let mut registry = Registry::new();
        let label = NamespaceLabel::parse("com.example.rows").expect("rows label");
        let theory = Theory::parse("root = {0 => \"com.example.rows\", 1 => [0, 0, uint], 2 => [* [first, second]]}\nfirst = bstr .size 32\nsecond = bstr .size 32").expect("rows theory");
        registry.acquire(Coordinate::new(label, 0, 0), theory).expect("rows assignment");
        registry
    });
    CELL.get().ok_or(pn_envelope::AssignmentEvidenceError::Unavailable)
}
#[cfg(debug_assertions)]
const ROWS_SCHEMAS: &[pn_envelope::CaseEvidence<ExampleCase>] = &[pn_envelope::CaseEvidence {
    case: ExampleCase::Base,
    schema: rows_schema,
}];

fn distinct_first(values: &[FieldValue<'_>], work: &mut PredicateWork) -> Result<bool, PredicateFailure> {
    work.charge(1)?;
    let [FieldValue::Rows(rows)] = values else {
        // (´[PEERNETWORK-inv:xchg:declaration-correspondence]´) The checked descriptor supplies one row operand.
        debug_assert!(false, "inv:xchg:declaration-correspondence: rows operand");
        unreachable!("the generated row descriptor supplies only its checked sole operand");
    };
    rows.unique_first_references(work)
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "inv:xchg:declaration-correspondence: rows operand")]
/// ´test:integration:rows-predicate-operand-assertion´
fn rows_predicate_operand_assertion() {
    let mut work = PredicateWork::with_scratch(16, 8, 16);
    let _ = distinct_first(&[FieldValue::Boolean(false)], &mut work);
}

#[envelope(owner = "ENVELOPE", namespace = RowsNamespace, major = 0, cases = CASES, schemas = ROWS_SCHEMAS, case_type = ExampleCase, operation = ExampleOperation, assignment = rows_assignment, evidence = EVIDENCE)]
#[body_rule(label = "rule:identity:common-document-reading", fields(pairs), check = distinct_first)]
struct RowsDoc {
    #[field(body, rows(arrays, cells(reference, reference)))]
    pairs: Vec<([u8; 32], [u8; 32])>,
}

#[cfg(debug_assertions)]
fn wrong_rule_schema() -> Result<&'static Schema, pn_document::__private::SchemaEvidenceError> {
    static CELL: OnceLock<Schema> = OnceLock::new();
    let _ = CELL.get_or_init(|| {
        let limits = SchemaLimits { source_bytes: 4096, output_bytes: 4096, allocation_bytes: 4 * 1024 * 1024, work: 4096, depth: 16 };
        parse_schema(
            "; @pn-envelope 1\n; @pn-namespace \"com.example.rows\"\n; @pn-version 0 0 0\n; @pn-instance-rule rule:identity:another-rule\nroot = {0 => \"com.example.rows\", 1 => [0, 0, uint], 2 => [* [first, second]]}\nfirst = bstr .size 32\nsecond = bstr .size 32\n",
            limits,
        )
        .expect("wrong-rule syntax")
        .into_builder(limits).expect("wrong-rule builder")
        .finish().expect("wrong-rule resolves")
    });
    CELL.get().ok_or(pn_document::__private::SchemaEvidenceError::Provider)
}

#[cfg(debug_assertions)]
fn missing_rule_schema() -> Result<&'static Schema, pn_document::__private::SchemaEvidenceError> {
    static CELL: OnceLock<Schema> = OnceLock::new();
    let _ = CELL.get_or_init(|| {
        let limits = SchemaLimits { source_bytes: 4096, output_bytes: 4096, allocation_bytes: 4 * 1024 * 1024, work: 4096, depth: 16 };
        parse_schema(
            "; @pn-envelope 1\n; @pn-namespace \"com.example.rows\"\n; @pn-version 0 0 0\nroot = {0 => \"com.example.rows\", 1 => [0, 0, uint], 2 => [* [first, second]]}\nfirst = bstr .size 32\nsecond = bstr .size 32\n",
            limits,
        )
        .expect("missing-rule syntax")
        .into_builder(limits).expect("missing-rule builder")
        .finish().expect("missing-rule resolves")
    });
    CELL.get().ok_or(pn_document::__private::SchemaEvidenceError::Provider)
}

#[cfg(debug_assertions)]
const WRONG_RULE_SCHEMAS: &[pn_envelope::CaseEvidence<ExampleCase>] = &[pn_envelope::CaseEvidence {
    case: ExampleCase::Base,
    schema: wrong_rule_schema,
}];
#[cfg(debug_assertions)]
const MISSING_RULE_SCHEMAS: &[pn_envelope::CaseEvidence<ExampleCase>] = &[pn_envelope::CaseEvidence {
    case: ExampleCase::Base,
    schema: missing_rule_schema,
}];

struct WrongRuleNamespace;
impl Namespace for WrongRuleNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example.rows");
}
struct MissingRuleNamespace;
impl Namespace for MissingRuleNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example.rows");
}

#[envelope(owner = "ENVELOPE", namespace = WrongRuleNamespace, major = 0, cases = CASES, schemas = WRONG_RULE_SCHEMAS, case_type = ExampleCase, operation = ExampleOperation, assignment = rows_assignment, evidence = EVIDENCE)]
#[body_rule(label = "rule:identity:common-document-reading", fields(pairs), check = distinct_first)]
struct WrongRuleRowsDoc {
    #[field(body, rows(arrays, cells(reference, reference)))]
    pairs: Vec<([u8; 32], [u8; 32])>,
}

#[envelope(owner = "ENVELOPE", namespace = MissingRuleNamespace, major = 0, cases = CASES, schemas = MISSING_RULE_SCHEMAS, case_type = ExampleCase, operation = ExampleOperation, assignment = rows_assignment, evidence = EVIDENCE)]
#[body_rule(label = "rule:identity:common-document-reading", fields(pairs), check = distinct_first)]
struct MissingRuleRowsDoc {
    #[field(body, rows(arrays, cells(reference, reference)))]
    pairs: Vec<([u8; 32], [u8; 32])>,
}

struct HeaderRowsNamespace;
impl Namespace for HeaderRowsNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example.rows");
}

#[envelope(owner = "ENVELOPE", namespace = HeaderRowsNamespace, major = 0, cases = CASES, schemas = ROWS_SCHEMAS, case_type = ExampleCase, operation = ExampleOperation, assignment = rows_assignment, evidence = EVIDENCE)]
#[body_rule(label = "rule:identity:common-document-reading", fields(header), check = distinct_first)]
struct HeaderRowsDoc {
    #[field(body, rows(arrays, cells(reference, reference)))]
    header: Vec<([u8; 32], [u8; 32])>,
}

/// ´test:integration:rows-generated-local-hygiene´
#[test]
fn rows_generated_local_hygiene() {
    let rows = vec![([1; 32], [2; 32])];
    let doc = HeaderRowsDoc::try_new(ExampleCase::Base, rows.clone(), limits()).expect("typed rows");
    let read = HeaderRowsDoc::read(doc.bytes().as_ref(), limits()).expect("borrowed rows");
    assert_eq!(read.header(), &rows);
}

/// ´test:integration:rows-wrong-rule-label-refuses-evidence´
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "envelope binding incomplete")]
fn rows_wrong_rule_label_refuses_evidence() {
    drop(WrongRuleRowsDoc::try_new(ExampleCase::Base, vec![], limits()));
}

/// ´test:integration:rows-missing-rule-refuses-evidence´
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "envelope binding incomplete")]
fn rows_missing_rule_refuses_evidence() {
    drop(MissingRuleRowsDoc::try_new(ExampleCase::Base, vec![], limits()));
}

#[test]
/// ´test:integration:rows-direct-body´
fn rows_direct_body() {
    for (pairs, expected_len) in [
        (vec![], 26),
        (vec![([1; 32], [2; 32])], 95),
        (vec![([2; 32], [1; 32]), ([1; 32], [2; 32])], 164),
        (vec![([3; 32], [1; 32]), ([1; 32], [2; 32]), ([2; 32], [3; 32])], 233),
    ] {
        let doc = RowsDoc::try_new(ExampleCase::Base, pairs.clone(), limits()).expect("typed rows");
        let bytes = doc.bytes();
        assert_eq!(bytes.as_ref().len(), expected_len);
        let read = RowsDoc::read(bytes.as_ref(), limits()).expect("borrowed rows");
        assert_eq!(read.pairs(), &pairs);
        assert_eq!(read.bytes().as_ref(), bytes.as_ref());
    }
}

fn rows_prefix() -> Vec<u8> {
    let doc = RowsDoc::try_new(ExampleCase::Base, vec![], limits()).expect("empty rows");
    let mut prefix = doc.bytes().as_ref().to_vec();
    assert_eq!(prefix.pop(), Some(0x80));
    prefix
}

fn reference_cell(word: u8) -> Vec<u8> {
    let mut cell = vec![0x58, 0x20];
    cell.extend_from_slice(&[word; 32]);
    cell
}

fn pair_row(first: u8, second: u8) -> Vec<u8> {
    let mut row = vec![0x82];
    row.extend(reference_cell(first));
    row.extend(reference_cell(second));
    row
}

fn with_rows_body(body: &[u8]) -> Vec<u8> {
    let mut bytes = rows_prefix();
    bytes.extend_from_slice(body);
    bytes
}

#[test]
/// ´test:integration:rows-shape-before-predicate-and-patch´
fn rows_shape_before_predicate_and_patch() {
    use pn_document::{FieldError, ShapeKind};
    let mut wrong_row = vec![0x81, 0xf4];
    let mut wrong_count = vec![0x81, 0x81];
    wrong_count.extend(reference_cell(1));
    let mut wrong_type = vec![0x81, 0x82, 0xf4];
    wrong_type.extend(reference_cell(2));
    let mut wrong_width = vec![0x81, 0x82, 0x58, 0x1f];
    wrong_width.extend_from_slice(&[1; 31]);
    wrong_width.extend(reference_cell(2));
    for (body, row, cell, kind) in [
        (&mut wrong_row, 0, None, ShapeKind::Type),
        (&mut wrong_count, 0, None, ShapeKind::Count),
        (&mut wrong_type, 0, Some(0), ShapeKind::Type),
        (&mut wrong_width, 0, Some(0), ShapeKind::ByteWidth),
    ] {
        let bytes = with_rows_body(body);
        let Err(pn_envelope::DeclaredReadError::Fields(FieldError::Rows(cause))) = RowsDoc::read(&bytes, limits()) else {
            panic!("expected row shape refusal");
        };
        assert_eq!((cause.row, cause.cell, cause.kind), (row, cell, kind));
    }
    let mut late = vec![0x83];
    late.extend(pair_row(1, 2));
    late.extend(pair_row(1, 3));
    late.push(0xf4);
    let mut bytes = with_rows_body(&late);
    let patch = rows_prefix().len() - 2;
    bytes[patch] = 1;
    let mut short_storage = limits();
    short_storage.typed_bytes = 0;
    let Err(pn_envelope::DeclaredReadError::Fields(FieldError::Rows(cause))) = RowsDoc::read(&bytes, short_storage) else {
        panic!("late malformed row should precede patch and storage");
    };
    assert_eq!((cause.row, cause.kind), (2, ShapeKind::Type));
    let mut duplicate = vec![0x82];
    duplicate.extend(pair_row(1, 2));
    duplicate.extend(pair_row(1, 3));
    let bytes = with_rows_body(&duplicate);
    assert!(matches!(
        RowsDoc::read(&bytes, limits()),
        Err(pn_envelope::DeclaredReadError::Fields(FieldError::Rule(_)))
    ));
    let nonadjacent = vec![([1; 32], [2; 32]), ([2; 32], [3; 32]), ([1; 32], [4; 32])];
    assert!(matches!(
        RowsDoc::try_new(ExampleCase::Base, nonadjacent.clone(), limits()),
        Err(pn_envelope::DeclaredConstructError::Fields(FieldError::Rule(_)))
    ));
    let mut body = vec![0x83];
    for (first, second) in [(1, 2), (2, 3), (1, 4)] {
        body.extend(pair_row(first, second));
    }
    assert!(matches!(
        RowsDoc::read(&with_rows_body(&body), limits()),
        Err(pn_envelope::DeclaredReadError::Fields(FieldError::Rule(_)))
    ));
}

#[test]
/// ´test:integration:rows-budget-boundaries´
fn rows_budget_boundaries() {
    let pair = vec![([1; 32], [2; 32])];
    let doc = RowsDoc::try_new(ExampleCase::Base, pair.clone(), limits()).expect("one row");
    let bytes = doc.bytes();
    let mut short = limits();
    short.validation_work = 0;
    assert!(matches!(
        RowsDoc::read(bytes.as_ref(), short),
        Err(pn_envelope::DeclaredReadError::Resource(ResourceFailure::Limit))
    ));
    let mut short = limits();
    short.scratch_bytes = 0;
    assert!(matches!(
        RowsDoc::try_new(ExampleCase::Base, pair.clone(), short),
        Err(pn_envelope::DeclaredConstructError::Fields(
            pn_document::FieldError::Predicate {
                cause: PredicateFailure::Resource(ResourceFailure::Limit),
                ..
            }
        ))
    ));
    let mut short = limits();
    short.typed_bytes = 0;
    assert!(matches!(
        RowsDoc::read(bytes.as_ref(), short),
        Err(pn_envelope::DeclaredReadError::Resource(ResourceFailure::Limit))
    ));
    let mut short = limits();
    short.output_bytes = bytes.as_ref().len() - 1;
    assert!(matches!(
        RowsDoc::try_new(ExampleCase::Base, pair.clone(), short),
        Err(pn_envelope::DeclaredConstructError::Resource(ResourceFailure::Limit))
    ));
    let mut spare = Vec::with_capacity(16);
    spare.extend(pair);
    let mut short = limits();
    short.typed_bytes = 512;
    assert!(matches!(
        RowsDoc::try_new(ExampleCase::Base, spare, short),
        Err(pn_envelope::DeclaredConstructError::Resource(ResourceFailure::Limit))
    ));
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
