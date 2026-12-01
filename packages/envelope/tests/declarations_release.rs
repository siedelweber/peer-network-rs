#![cfg(all(feature = "derive", not(debug_assertions)))]

use pn_document::InstanceLimits;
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
