//! The complete exact-amount frame document.

use crate::{CASES, CommonCase, DECLARED_BLAKE3_AUXILIARY_BYTES, DeclaredBlake3State};
#[cfg(all(debug_assertions, not(doc)))]
use crate::{CommonOperation, FIXED_READ_LIMITS};
use pn_document::{ByteLease, DeclaredNameRole, InstanceLimits, Name, NameRecipe, NameRole};
use pn_envelope::{DeclaredConstructError, DeclaredReadError, LabelScanError, Namespace, NamespaceLiteral, envelope};

/// A passive unsigned big-endian amount with all 256-bit patterns admitted.
/// (´[PEERNETWORK-def:identity:frame-amount]´)
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct GrossAmount([u8; 32]);
impl GrossAmount {
    /// Retain the supplied exact bytes without calculation.
    #[tracing::instrument(
        name = "amend:identity:frame-document-design",
        fields(
            execution_owner = "DOMAIN",
            claim_owner = "PEERNETWORK",
            claim_label = "amend:identity:frame-document-design",
            operation = "gross-amount-from-be-bytes",
            source_item = "frame::GrossAmount::from_be_bytes"
        ),
        ret
    )]
    #[must_use]
    pub fn from_be_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }
    /// Borrow the original exact bytes.
    #[must_use]
    pub const fn bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// The frame document's fixed namespace.
#[derive(Debug)]
pub struct FrameNamespace;
impl Namespace for FrameNamespace {
    const LABEL: Result<NamespaceLiteral, LabelScanError> = NamespaceLiteral::checked("org.peer-network.test.epoch.frame");
}
/// The frame document's complete-byte name role.
#[derive(Debug)]
pub struct FrameRole;
impl NameRole for FrameRole {}
impl DeclaredNameRole for FrameRole {
    type Recipe = FrameRecipe;
}

/// Ordinary complete-byte recipe of a frame document.
#[derive(Debug)]
pub struct FrameRecipe;
impl NameRecipe for FrameRecipe {
    type State = DeclaredBlake3State;
    const ID: &'static str = "pn-epoch/frame-document/v0";
    const WORK_PER_BYTE: usize = 2;
    const FIXED_WORK: usize = 1;
    const AUXILIARY_BYTES: usize = DECLARED_BLAKE3_AUXILIARY_BYTES;
    #[tracing::instrument(
        name = "def:identity:frame-document-replacement",
        fields(
            execution_owner = "DOMAIN",
            claim_owner = "PEERNETWORK",
            claim_label = "def:identity:frame-document-replacement",
            source_item = "FrameRecipe::start"
        ),
        ret
    )]
    fn start() -> Self::State {
        DeclaredBlake3State::new()
    }
}
/// A name of a complete frame document.
pub type FrameName = Name<FrameRole>;

#[cfg(all(debug_assertions, not(doc)))]
const SCHEMAS: &[pn_envelope::CaseEvidence<CommonCase>] = &[pn_envelope::CaseEvidence {
    case: CommonCase::Initial,
    schema: crate::__schema::frame_schema,
}];
#[cfg(all(debug_assertions, not(doc)))]
const EVIDENCE: pn_document::internal::limits::ReadLimits = FIXED_READ_LIMITS;

#[envelope(owner = "DOMAIN", namespace = FrameNamespace, major = 1, stamp_relation = crate::DECLARED_STAMP_RELATION, cases = CASES, schemas = SCHEMAS,
    case_type = CommonCase, operation = CommonOperation, assignment = crate::held_assignment,
    evidence = EVIDENCE, name_role = FrameRole)]
pub struct FrameDocV1 {
    #[field(body, rows(maps, cells(bytes(width = 32), bytes(width = 32))))]
    entries: Vec<([u8; 32], [u8; 32])>,
}

/// The exhaustive currently admitted frame majors.
#[derive(Debug, PartialEq, Eq)]
pub enum FrameDoc {
    /// Nominal major one at its initial experimental stamp.
    V1(FrameDocV1),
}
/// Dependency-free alias of the complete frame Doc.
pub type Frame = FrameDoc;

impl FrameDoc {
    /// Construct a canonical frame without sorting or changing entries.
    /// # Errors
    /// Returns the declaration's first order, field or resource refusal.
    pub fn try_new(entries: Vec<([u8; 32], [u8; 32])>, limits: InstanceLimits) -> Result<Self, DeclaredConstructError> {
        FrameDocV1::try_new(CommonCase::Initial, entries, limits).map(Self::V1)
    }

    /// Read one complete canonical frame under caller limits.
    /// # Errors
    /// Returns the declaration's first resource, canonical, header, pair, body or patch refusal.
    pub fn read(bytes: &[u8], limits: InstanceLimits) -> Result<Self, DeclaredReadError> {
        FrameDocV1::read(bytes, limits).map(Self::V1)
    }

    /// Borrow the immutable ordered exact entries.
    #[must_use]
    pub fn entries(&self) -> &[([u8; 32], [u8; 32])] {
        match self {
            Self::V1(doc) => doc.entries().as_slice(),
        }
    }

    /// Return the immutable complete canonical bytes.
    /// # Panics
    /// A defect of the fixed generated writer or a poisoned one-shot latch can panic.
    #[must_use]
    pub fn bytes(&self) -> ByteLease {
        match self {
            Self::V1(doc) => doc.bytes(),
        }
    }

    /// Borrow the retained complete-byte name.
    /// # Panics
    /// A defect of the fixed generated writer or a poisoned one-shot latch can panic.
    #[must_use]
    pub fn name(&self) -> &FrameName {
        match self {
            Self::V1(doc) => doc.name(),
        }
    }
}

assert_initial_offer!(FrameDocV1);
