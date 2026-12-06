//! The unnamed epoch document and its two ordered reference comparisons.
//!
//! The root-name operation is held; this Doc has no name method:
//! ```compile_fail
//! use pn_domain_types::EpochDoc;
//! fn unavailable(doc: &EpochDoc) { doc.name(); }
//! ```

use crate::{Acts, ActsName, CASES, CommonCase, FrameDoc, FrameName};
#[cfg(all(debug_assertions, not(doc)))]
use crate::{CommonOperation, FIXED_READ_LIMITS};
use pn_document::{ByteLease, InstanceLimits, Name};
use pn_envelope::{DeclaredConstructError, DeclaredReadError, LabelScanError, Namespace, NamespaceLiteral, envelope};

/// The epoch document's fixed namespace.
#[derive(Debug)]
pub struct EpochNamespace;
impl Namespace for EpochNamespace {
    const LABEL: Result<NamespaceLiteral, LabelScanError> = NamespaceLiteral::checked("org.peer-network.test.epoch");
}

#[cfg(all(debug_assertions, not(doc)))]
const SCHEMAS: &[pn_envelope::CaseEvidence<CommonCase>] = &[pn_envelope::CaseEvidence {
    case: CommonCase::Initial,
    schema: crate::__schema::epoch_schema,
}];
#[cfg(all(debug_assertions, not(doc)))]
const EVIDENCE: pn_document::internal::limits::ReadLimits = FIXED_READ_LIMITS;

#[envelope(owner = "DOMAIN", namespace = EpochNamespace, major = 1, stamp_relation = crate::DECLARED_STAMP_RELATION, cases = CASES, schemas = SCHEMAS,
    case_type = CommonCase, operation = CommonOperation, assignment = crate::held_assignment,
    evidence = EVIDENCE)]
pub struct EpochDocV1 {
    #[field(body = 0, reference)]
    acts: [u8; 32],
    #[field(body = 1, reference)]
    frame: [u8; 32],
}

/// The exhaustive currently admitted unnamed epoch majors.
#[derive(Debug, PartialEq, Eq)]
pub enum EpochDoc {
    /// Nominal major one at its initial experimental stamp.
    V1(EpochDocV1),
}

impl EpochDoc {
    /// Construct the two-reference epoch under caller limits.
    /// # Errors
    /// Returns the declaration's first field or resource refusal.
    pub fn try_new(acts: ActsName, frame: FrameName, limits: InstanceLimits) -> Result<Self, DeclaredConstructError> {
        EpochDocV1::try_new(CommonCase::Initial, acts.into_bytes(), frame.into_bytes(), limits).map(Self::V1)
    }

    /// Read one complete canonical unnamed epoch.
    /// # Errors
    /// Returns the declaration's first resource, canonical, header, pair, body or patch refusal.
    pub fn read(bytes: &[u8], limits: InstanceLimits) -> Result<Self, DeclaredReadError> {
        EpochDocV1::read(bytes, limits).map(Self::V1)
    }

    /// Copy the recorded acts-list name under its role.
    #[must_use]
    pub fn acts(&self) -> ActsName {
        match self {
            Self::V1(doc) => Name::from_bytes(*doc.acts()),
        }
    }
    /// Copy the recorded frame name under its role.
    #[must_use]
    pub fn frame(&self) -> FrameName {
        match self {
            Self::V1(doc) => Name::from_bytes(*doc.frame()),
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

    /// Compare the acts-list and frame names in that order, retaining the supplied opened association.
    /// # Errors
    /// Returns `ActsName` before `FrameName` on mismatches.
    #[tracing::instrument(
        name = "inv:identity:document-reference",
        fields(
            execution_owner = "DOMAIN",
            claim_owner = "PEERNETWORK",
            claim_label = "inv:identity:document-reference",
            operation = "epoch-open",
            source_item = "EpochDoc::open"
        ),
        ret
    )]
    pub fn open<'a, 'acts, 'frame>(
        &'a self,
        acts: &'acts Acts<'acts, 'acts>,
        frame: &'frame FrameDoc,
    ) -> Result<Epoch<'a, 'acts, 'frame>, EpochOpenError> {
        if self.acts() != *acts.doc().name() {
            crate::observe::association_refusal("EpochDoc::open", "epoch-open");
            return Err(EpochOpenError::ActsName);
        }
        if self.frame() != *frame.name() {
            crate::observe::association_refusal("EpochDoc::open", "epoch-open");
            return Err(EpochOpenError::FrameName);
        }
        Ok(Epoch { doc: self, acts, frame })
    }
}

/// Refusal of the two-reference epoch association.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EpochOpenError {
    /// The recorded acts-list name differs from the supplied opened list.
    ActsName,
    /// The recorded frame name differs from the supplied frame Doc.
    FrameName,
}

/// The epoch Doc borrowed with its opened acts and frame subjects.
#[derive(Debug)]
pub struct Epoch<'a, 'acts, 'frame> {
    doc: &'a EpochDoc,
    acts: &'acts Acts<'acts, 'acts>,
    frame: &'frame FrameDoc,
}
impl<'a, 'acts, 'frame> Epoch<'a, 'acts, 'frame> {
    /// Borrow the unnamed epoch Doc for its original lifetime.
    #[must_use]
    pub const fn doc(&self) -> &'a EpochDoc {
        self.doc
    }
    /// Borrow the opened acts association for its original lifetime.
    #[must_use]
    pub const fn acts(&self) -> &'acts Acts<'acts, 'acts> {
        self.acts
    }
    /// Borrow the frame Doc for its original lifetime.
    #[must_use]
    pub const fn frame(&self) -> &'frame FrameDoc {
        self.frame
    }
}

assert_initial_offer!(EpochDocV1);
