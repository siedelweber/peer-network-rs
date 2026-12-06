//! Refusals of the declared one-case envelope route.

use crate::internal::read::{Stage, stage_allows};
use crate::{Version, label::scan_label};
use pn_cbor_serde::decode::view::ItemCursor;
use pn_document::{FieldError, ResourceFailure};
use std::fmt;

/// A malformed received envelope header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HeaderFault {
    /// The root was not the declared map.
    Map,
    /// The map lacked a required key or had an unknown key.
    Key,
    /// The namespace was absent or malformed.
    Namespace,
    /// The version was absent or malformed.
    Version,
}

/// The requested or received case does not belong to this declaration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PairFault {
    /// The namespace disagreed.
    Namespace,
    /// The nominal major disagreed.
    Major,
    /// The minor was not offered.
    Minor,
    /// The operation does not offer the requested case.
    UnofferedCase,
}

/// A declaration's compiled relation between its nominal major and offered stamp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StampRelation {
    /// Only a stamp with the nominal major is paired.
    SameMajor,
    /// The nominal major also pairs with exact 0.0.0 when it is one.
    InitialReleasePair,
}

/// Construction refusal before a stamped document escapes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DeclaredConstructError {
    /// Fixed case or operation refusal.
    Case(PairFault),
    /// Field or predicate refusal.
    Fields(FieldError),
    /// Resource admission or reservation refusal.
    Resource(ResourceFailure),
}

/// Read refusal before a stamped document escapes.
#[derive(Debug)]
#[non_exhaustive]
pub enum DeclaredReadError {
    /// Resource admission or reservation refusal.
    Resource(ResourceFailure),
    /// Complete canonical validation refused.
    Canonical(pn_cbor_serde::DecodeError),
    /// Envelope header refusal.
    Header(HeaderFault),
    /// Namespace, major, minor or operation refusal.
    Pair(PairFault),
    /// Field or predicate refusal.
    Fields(FieldError),
    /// A received patch had no exact offered case.
    Patch(Version),
}

impl From<FieldError> for DeclaredConstructError {
    fn from(value: FieldError) -> Self {
        Self::Fields(value)
    }
}
impl From<ResourceFailure> for DeclaredConstructError {
    fn from(value: ResourceFailure) -> Self {
        Self::Resource(value)
    }
}
impl From<FieldError> for DeclaredReadError {
    fn from(value: FieldError) -> Self {
        Self::Fields(value)
    }
}
impl From<ResourceFailure> for DeclaredReadError {
    fn from(value: ResourceFailure) -> Self {
        Self::Resource(value)
    }
}

impl fmt::Display for DeclaredConstructError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "envelope construction refusal: {self:?}")
    }
}
impl std::error::Error for DeclaredConstructError {}

impl fmt::Display for DeclaredReadError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "declared envelope read refusal: {self:?}")
    }
}
impl std::error::Error for DeclaredReadError {}

/// A checked header and the body that still awaits field validation.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct DeclaredHeader<'a> {
    /// The complete validated body value cursor.
    pub body: ItemCursor<'a>,
    /// The exact received stamp; its patch is checked after the body.
    pub stamp: Version,
}

/// Inspect only the fixed key-zero/key-one/key-two envelope after canonical validation.
///
/// The returned body has not yet been accepted. The caller must validate it
/// before comparing the patch and before materializing any field.
///
/// # Errors
/// Returns the first malformed header or received namespace/major/minor refusal.
#[doc(hidden)]
pub fn declared_header<'a>(
    root: ItemCursor<'a>,
    namespace: &str,
    major: u64,
    minor: u64,
    relation: StampRelation,
) -> Result<DeclaredHeader<'a>, DeclaredReadError> {
    declared_header_inner(root, namespace, major, minor, relation, None)
}

/// Select a header with traversal charged to the current validation operation.
///
/// # Errors
/// Returns the first resource, header or pair refusal.
#[doc(hidden)]
pub fn declared_header_with_work<'a>(
    root: ItemCursor<'a>,
    namespace: &str,
    major: u64,
    minor: u64,
    relation: StampRelation,
    work: &mut pn_document::PredicateWork,
) -> Result<DeclaredHeader<'a>, DeclaredReadError> {
    declared_header_inner(root, namespace, major, minor, relation, Some(work))
}

fn declared_header_inner<'a>(
    root: ItemCursor<'a>,
    namespace: &str,
    major: u64,
    minor: u64,
    relation: StampRelation,
    mut work: Option<&mut pn_document::PredicateWork>,
) -> Result<DeclaredHeader<'a>, DeclaredReadError> {
    if let Some(meter) = work.as_deref_mut() {
        let (start, end) = root.range();
        meter.charge_field(end - start)?;
    }
    let head = root
        .head()
        .unwrap_or_else(|_| unreachable!("complete canonical validation gave the root a readable head"));
    if head.major != 5 {
        return Err(DeclaredReadError::Header(HeaderFault::Map));
    }
    let mut children = root
        .children()
        .unwrap_or_else(|_| unreachable!("validated map has complete key/value pairs"));
    let mut namespace_value = None;
    let mut version_value = None;
    let mut body = None;
    let mut unknown_key = false;
    while let Some(key) = children.next() {
        let key = key.unwrap_or_else(|_| unreachable!("validated map key remains readable"));
        let value = children
            .next()
            .unwrap_or_else(|| unreachable!("validated map head includes a value for every key"))
            .unwrap_or_else(|_| unreachable!("validated map value remains readable"));
        let key_head = key
            .head()
            .unwrap_or_else(|_| unreachable!("validated map key has a readable head"));
        if key_head.major != 0 {
            return Err(DeclaredReadError::Header(HeaderFault::Key));
        }
        match key_head.argument {
            0 => namespace_value = Some(value),
            1 => version_value = Some(value),
            2 => body = Some(value),
            _ => unknown_key = true,
        }
    }
    let namespace_value = namespace_value.ok_or(DeclaredReadError::Header(HeaderFault::Key))?;
    let version_value = version_value.ok_or(DeclaredReadError::Header(HeaderFault::Key))?;
    if namespace_value
        .head()
        .unwrap_or_else(|_| unreachable!("validated namespace item has a readable head"))
        .major
        != 3
    {
        return Err(DeclaredReadError::Header(HeaderFault::Namespace));
    }
    let namespace_bytes = namespace_value
        .payload()
        .unwrap_or_else(|_| unreachable!("validated namespace text has complete payload"));
    let received = std::str::from_utf8(namespace_bytes)
        .unwrap_or_else(|_| unreachable!("complete canonical validation established UTF-8 text"));
    if scan_label(received).is_err() {
        return Err(DeclaredReadError::Header(HeaderFault::Namespace));
    }
    if received != namespace {
        return Err(DeclaredReadError::Pair(PairFault::Namespace));
    }
    let version_head = version_value
        .head()
        .unwrap_or_else(|_| unreachable!("validated version item has a readable head"));
    if version_head.major != 4 || version_head.argument != 3 {
        return Err(DeclaredReadError::Header(HeaderFault::Version));
    }
    if let Some(meter) = work {
        let (start, end) = version_value.range();
        meter.charge_field(end - start)?;
    }
    let mut parts = version_value
        .children()
        .unwrap_or_else(|_| unreachable!("validated version array has children"));
    let mut component = || -> Result<u64, DeclaredReadError> {
        let item = parts
            .next()
            .unwrap_or_else(|| unreachable!("three-element version array supplies its component"))
            .unwrap_or_else(|_| unreachable!("validated version component remains readable"));
        let head = item
            .head()
            .unwrap_or_else(|_| unreachable!("validated version component has a readable head"));
        (head.major == 0)
            .then_some(head.argument)
            .ok_or(DeclaredReadError::Header(HeaderFault::Version))
    };
    let stamp = Version::new(component()?, component()?, component()?);
    if !declared_pair_accepts(major, stamp, relation) {
        return Err(DeclaredReadError::Pair(PairFault::Major));
    }
    if stamp.minor() != minor {
        return Err(DeclaredReadError::Pair(PairFault::Minor));
    }
    if head.argument != 3 {
        return Err(DeclaredReadError::Header(HeaderFault::Map));
    }
    if unknown_key {
        return Err(DeclaredReadError::Header(HeaderFault::Key));
    }
    let body = body.ok_or(DeclaredReadError::Header(HeaderFault::Key))?;
    Ok(DeclaredHeader { body, stamp })
}

/// Advance the shared reading stage after its preceding check completed.
#[doc(hidden)]
#[must_use]
pub fn advance_declared(current: Stage, next: Stage) -> Stage {
    // (´[PEERNETWORK-inv:xchg:document-stage]´) The generated reader advances only after the preceding stage.
    debug_assert!(stage_allows(current, next), "inv:xchg:document-stage: ordered transition");
    next
}

/// A selected initial-release relation pairs nominal major one with exact 0.0.0.
/// A declaration without an initial-release selection cannot pair nominal one with 0.0.0:
///
/// ```compile_fail,E0080
/// use pn_envelope::Version;
/// const _: () = assert!(
///     pn_envelope::__private::declared_pair_accepts(1, Version::new(0, 0, 0), pn_envelope::StampRelation::SameMajor),
///     "inv:xchg:declared-envelope-pair: offered stamp belongs to the nominal major",
/// );
/// ```
///
/// A pre-v1 declaration cannot offer a changed patch:
///
/// ```compile_fail,E0080
/// use pn_envelope::Version;
/// const STAMP: Version = Version::new(0, 0, 1);
/// const _: () = assert!(
///     STAMP.major() == 0 && STAMP.minor() == 0 && STAMP.patch() == 0,
///     "inv:xchg:declared-envelope-pair: pre-v1 declaration offers 0.0.0",
/// );
/// ```
#[cfg_attr(
    feature = "derive",
    doc = r#"
The sole-row callback receives typed Rows; a slice callback has the wrong type:

```compile_fail,E0308
use pn_envelope::{envelope, CaseSpec, Namespace, NamespaceLiteral, Operation, Version};
use pn_document::{FieldValue, PredicateFailure, PredicateWork};
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Case { Base }
const CASES: &[CaseSpec<Case>] = &[CaseSpec { case: Case::Base, stamp: Version::new(0, 0, 0) }];
struct Ns;
impl Namespace for Ns {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example.typed-rows");
}
struct Op;
impl Operation<Case> for Op {
    fn read_cases(&self) -> &[Case] { &[Case::Base] }
    fn write_cases(&self) -> &[Case] { &[Case::Base] }
}
#[cfg(debug_assertions)]
fn schema() -> Result<&'static pn_cddl_serde::Schema, pn_document::__private::SchemaEvidenceError> {
    Err(pn_document::__private::SchemaEvidenceError::Provider)
}
#[cfg(debug_assertions)]
fn assignment() -> Result<&'static pn_envelope::Registry, pn_envelope::AssignmentEvidenceError> {
    Err(pn_envelope::AssignmentEvidenceError::Unavailable)
}
#[cfg(debug_assertions)]
const SCHEMAS: &[pn_envelope::CaseEvidence<Case>] = &[pn_envelope::CaseEvidence { case: Case::Base, schema }];
#[cfg(debug_assertions)]
const EVIDENCE: pn_document::internal::limits::ReadLimits = pn_document::internal::limits::ReadLimits {
    input_bytes: 4096, canonical_allocation_bytes: 4096,
    evaluation: pn_document::internal::limits::EvalLimits { scratch_bytes: 4096, work: 4096 },
    typed_allocation_bytes: 4096, output_bytes: 4096,
    schema: pn_document::internal::limits::SchemaLimits { source_bytes: 4096, output_bytes: 4096,
        allocation_bytes: 4096, evaluation: pn_document::internal::limits::EvalLimits { scratch_bytes: 4096, work: 4096 } },
};
fn wrong(values: &[FieldValue<'_>], _: &mut PredicateWork) -> Result<bool, PredicateFailure> { Ok(values.is_empty()) }
#[envelope(owner = "ENVELOPE", namespace = Ns, major = 0, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = CASES, schemas = SCHEMAS,
    case_type = Case, operation = Op, assignment = assignment, evidence = EVIDENCE)]
#[body_rule(label = "rule:identity:common-document-reading", fields(pairs), check = wrong)]
struct Doc {
    #[field(body, rows(arrays, cells(reference, reference)))]
    pairs: Vec<([u8; 32], [u8; 32])>,
}
fn main() {}
```
"#
)]
#[cfg_attr(
    feature = "derive",
    doc = r#"
The same declaration compiles when the callback accepts typed Rows:

```no_run
use pn_envelope::{envelope, CaseSpec, Namespace, NamespaceLiteral, Operation, Version};
use pn_document::{PredicateFailure, PredicateWork, Rows};
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Case { Base }
const CASES: &[CaseSpec<Case>] = &[CaseSpec { case: Case::Base, stamp: Version::new(0, 0, 0) }];
struct Ns;
impl Namespace for Ns {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example.typed-rows");
}
struct Op;
impl Operation<Case> for Op {
    fn read_cases(&self) -> &[Case] { &[Case::Base] }
    fn write_cases(&self) -> &[Case] { &[Case::Base] }
}
#[cfg(debug_assertions)]
fn schema() -> Result<&'static pn_cddl_serde::Schema, pn_document::__private::SchemaEvidenceError> {
    Err(pn_document::__private::SchemaEvidenceError::Provider)
}
#[cfg(debug_assertions)]
fn assignment() -> Result<&'static pn_envelope::Registry, pn_envelope::AssignmentEvidenceError> {
    Err(pn_envelope::AssignmentEvidenceError::Unavailable)
}
#[cfg(debug_assertions)]
const SCHEMAS: &[pn_envelope::CaseEvidence<Case>] = &[pn_envelope::CaseEvidence { case: Case::Base, schema }];
#[cfg(debug_assertions)]
const EVIDENCE: pn_document::internal::limits::ReadLimits = pn_document::internal::limits::ReadLimits {
    input_bytes: 4096, canonical_allocation_bytes: 4096,
    evaluation: pn_document::internal::limits::EvalLimits { scratch_bytes: 4096, work: 4096 },
    typed_allocation_bytes: 4096, output_bytes: 4096,
    schema: pn_document::internal::limits::SchemaLimits { source_bytes: 4096, output_bytes: 4096,
        allocation_bytes: 4096, evaluation: pn_document::internal::limits::EvalLimits { scratch_bytes: 4096, work: 4096 } },
};
fn right(_: Rows<'_>, _: &mut PredicateWork) -> Result<bool, PredicateFailure> { Ok(true) }
#[envelope(owner = "ENVELOPE", namespace = Ns, major = 0, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = CASES, schemas = SCHEMAS,
    case_type = Case, operation = Op, assignment = assignment, evidence = EVIDENCE)]
#[body_rule(label = "rule:identity:common-document-reading", fields(pairs), check = right)]
struct Doc {
    #[field(body, rows(arrays, cells(reference, reference)))]
    pairs: Vec<([u8; 32], [u8; 32])>,
}
fn main() {}
```
"#
)]
#[doc(hidden)]
#[must_use]
pub const fn declared_pair_accepts(major: u64, stamp: Version, relation: StampRelation) -> bool {
    stamp.major() == major
        || (matches!(relation, StampRelation::InitialReleasePair)
            && major == 1
            && stamp.major() == 0
            && stamp.minor() == 0
            && stamp.patch() == 0)
}

/// An exact selected stamp is all three components, including patch.
#[doc(hidden)]
#[must_use]
pub const fn exact_stamp(received: Version, held: Version) -> bool {
    received.major() == held.major() && received.minor() == held.minor() && received.patch() == held.patch()
}

/// Assert the fixed pair again at the point where a declared instance escapes.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn assert_declared_pair(major: u64, stamp: Version, relation: StampRelation) {
    // (´[PEERNETWORK-inv:xchg:declared-envelope-pair]´) The sealed instance's complete stamp belongs to its nominal pair.
    debug_assert!(
        declared_pair_accepts(major, stamp, relation),
        "inv:xchg:declared-envelope-pair: sealed pair"
    );
}

/// Assert the selected patch again at the point where a read instance escapes.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn assert_exact_stamp(received: Version, held: Version) {
    // (´[PEERNETWORK-inv:xchg:exact-document-version]´) The retained complete stamp is the selected case's stamp.
    debug_assert!(exact_stamp(received, held), "inv:xchg:exact-document-version: sealed stamp");
}

#[cfg(test)]
mod stage_tests {
    use super::{Stage, StampRelation, advance_declared, declared_pair_accepts};
    use crate::Version;

    #[test]
    /// ´test:unit:stage-sequence-advances´
    fn stage_sequence_advances() {
        assert_eq!(advance_declared(Stage::Header, Stage::Minor), Stage::Minor);
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "inv:xchg:document-stage: ordered transition")]
    /// ´test:unit:materialized-before-patch´
    fn materialized_before_patch() {
        let _ = advance_declared(Stage::Instance, Stage::Materialize);
    }

    #[test]
    /// ´test:unit:declared-stamp-relation-matrix´
    fn declared_stamp_relation_matrix() {
        let zero = Version::new(0, 0, 0);
        let one = Version::new(1, 0, 0);
        assert!(!declared_pair_accepts(1, zero, StampRelation::SameMajor));
        assert!(declared_pair_accepts(1, zero, StampRelation::InitialReleasePair));
        assert!(declared_pair_accepts(1, one, StampRelation::InitialReleasePair));
        assert!(!declared_pair_accepts(
            1,
            Version::new(0, 0, 1),
            StampRelation::InitialReleasePair
        ));
        assert!(!declared_pair_accepts(
            1,
            Version::new(0, 1, 0),
            StampRelation::InitialReleasePair
        ));
        assert!(!declared_pair_accepts(2, zero, StampRelation::InitialReleasePair));
        assert!(declared_pair_accepts(2, Version::new(2, 4, 9), StampRelation::SameMajor));
    }
}

#[cfg(all(test, debug_assertions))]
mod seal_tests {
    use super::{StampRelation, assert_declared_pair, assert_exact_stamp};
    use crate::Version;

    #[test]
    #[should_panic(expected = "inv:xchg:declared-envelope-pair: sealed pair")]
    /// ´test:unit:changed-pair-at-seal´
    fn changed_pair_at_seal() {
        assert_declared_pair(1, Version::new(2, 0, 0), StampRelation::InitialReleasePair);
    }

    #[test]
    #[should_panic(expected = "inv:xchg:exact-document-version: sealed stamp")]
    /// ´test:unit:substituted-patch-at-seal´
    fn substituted_patch_at_seal() {
        assert_exact_stamp(Version::new(0, 0, 1), Version::new(0, 0, 0));
    }
}
