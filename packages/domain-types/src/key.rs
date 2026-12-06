//! The initial complete key document.

use crate::{CASES, CommonCase, DECLARED_BLAKE3_AUXILIARY_BYTES, DeclaredBlake3State};
#[cfg(all(debug_assertions, not(doc)))]
use crate::{CommonOperation, FIXED_READ_LIMITS};
use pn_document::{ByteLease, DeclaredNameRole, InstanceLimits, Name, NameRecipe, NameRole};
use pn_envelope::{DeclaredConstructError, DeclaredReadError, LabelScanError, Namespace, NamespaceLiteral, envelope};

/// The key document's fixed namespace.
#[derive(Debug)]
pub struct KeyNamespace;
impl Namespace for KeyNamespace {
    const LABEL: Result<NamespaceLiteral, LabelScanError> = NamespaceLiteral::checked("org.peer-network.test.key");
}

/// The key document's complete-byte name role.
#[derive(Debug)]
pub struct KeyRole;
impl NameRole for KeyRole {}
impl DeclaredNameRole for KeyRole {
    type Recipe = KeyRecipe;
}

/// Ordinary complete-byte recipe of a key document.
#[derive(Debug)]
pub struct KeyRecipe;
impl NameRecipe for KeyRecipe {
    type State = DeclaredBlake3State;
    const ID: &'static str = "pn-domain-types/key-document/v0";
    const WORK_PER_BYTE: usize = 2;
    const FIXED_WORK: usize = 1;
    const AUXILIARY_BYTES: usize = DECLARED_BLAKE3_AUXILIARY_BYTES;
    #[tracing::instrument(
        name = "def:identity:key-document-recipe",
        fields(
            execution_owner = "DOMAIN",
            claim_owner = "PEERNETWORK",
            claim_label = "def:identity:key-document-recipe",
            source_item = "KeyRecipe::start"
        ),
        ret
    )]
    fn start() -> Self::State {
        DeclaredBlake3State::new()
    }
}
/// A name of a complete key document.
pub type KeyDocumentName = Name<KeyRole>;

#[cfg(all(debug_assertions, not(doc)))]
const SCHEMAS: &[pn_envelope::CaseEvidence<CommonCase>] = &[pn_envelope::CaseEvidence {
    case: CommonCase::Initial,
    schema: crate::__schema::key_schema,
}];
#[cfg(all(debug_assertions, not(doc)))]
const EVIDENCE: pn_document::internal::limits::ReadLimits = FIXED_READ_LIMITS;

#[envelope(owner = "DOMAIN", namespace = KeyNamespace, major = 1, stamp_relation = crate::DECLARED_STAMP_RELATION, cases = CASES, schemas = SCHEMAS,
    case_type = CommonCase, operation = CommonOperation, assignment = crate::held_assignment,
    evidence = EVIDENCE, name_role = KeyRole)]
pub struct KeyDocV1 {
    #[field(body = 0)]
    base_key: [u8; 32],
    #[field(body = 1)]
    blinder: [u8; 32],
}

/// The exhaustive currently admitted key document majors.
#[derive(Debug, PartialEq, Eq)]
pub enum KeyDoc {
    /// Nominal major one at its initial experimental stamp.
    V1(KeyDocV1),
}
/// Dependency-free alias for a key document.
pub type Key = KeyDoc;

impl KeyDoc {
    /// Construct the initial key document from its two public words.
    /// # Errors
    /// Returns the declaration's first field or resource refusal.
    pub fn try_new(base_key: [u8; 32], blinder: [u8; 32], limits: InstanceLimits) -> Result<Self, DeclaredConstructError> {
        KeyDocV1::try_new(CommonCase::Initial, base_key, blinder, limits).map(Self::V1)
    }

    /// Read one complete canonical key document.
    /// # Errors
    /// Returns the declaration's first resource, canonical, header, pair, body or patch refusal.
    pub fn read(bytes: &[u8], limits: InstanceLimits) -> Result<Self, DeclaredReadError> {
        KeyDocV1::read(bytes, limits).map(Self::V1)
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
    pub fn name(&self) -> &KeyDocumentName {
        match self {
            Self::V1(doc) => doc.name(),
        }
    }

    /// Borrow the base x-only public key word without validating it as a curve point.
    #[must_use]
    pub fn base_key(&self) -> &[u8; 32] {
        match self {
            Self::V1(doc) => doc.base_key(),
        }
    }

    /// Borrow the public blinder word.
    #[must_use]
    pub fn blinder(&self) -> &[u8; 32] {
        match self {
            Self::V1(doc) => doc.blinder(),
        }
    }
}

assert_initial_offer!(KeyDocV1);
