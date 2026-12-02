#![cfg(all(feature = "derive", not(debug_assertions)))]

use pn_document::{FieldValue, InstanceLimits, PredicateFailure, PredicateWork};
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

fn distinct_first(values: &[FieldValue<'_>], work: &mut PredicateWork) -> Result<bool, PredicateFailure> {
    work.charge(1)?;
    let [FieldValue::Rows(rows)] = values else {
        unreachable!("the generated sole rows descriptor supplies its checked operand");
    };
    rows.unique_first_references(work)
}

struct ReleaseRowsNamespace;
impl Namespace for ReleaseRowsNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example.release");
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
}
