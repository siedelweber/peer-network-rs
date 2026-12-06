//! The initial complete act document.

#[cfg(all(debug_assertions, not(doc)))]
use crate::CommonOperation;
#[cfg(all(debug_assertions, not(doc)))]
use crate::FIXED_READ_LIMITS;
use crate::{CASES, CommonCase, DECLARED_BLAKE3_AUXILIARY_BYTES, DeclaredBlake3State};
use pn_document::{ByteLease, DeclaredNameRole, InstanceLimits, Name, NameRecipe, NameRole};
use pn_envelope::{DeclaredConstructError, DeclaredReadError, LabelScanError, Namespace, NamespaceLiteral, envelope};

/// The act document's fixed namespace.
#[derive(Debug)]
pub struct ActNamespace;
impl Namespace for ActNamespace {
    const LABEL: Result<NamespaceLiteral, LabelScanError> = NamespaceLiteral::checked("org.peer-network.test.act");
}

/// The act document's complete-byte name role.
#[derive(Debug)]
pub struct ActRole;
impl NameRole for ActRole {}
impl DeclaredNameRole for ActRole {
    type Recipe = ActRecipe;
}

/// Ordinary complete-byte recipe of an act document.
#[derive(Debug)]
pub struct ActRecipe;
impl NameRecipe for ActRecipe {
    type State = DeclaredBlake3State;
    const ID: &'static str = "pn-act-authentication/common-act/v0";
    const WORK_PER_BYTE: usize = 2;
    const FIXED_WORK: usize = 1;
    const AUXILIARY_BYTES: usize = DECLARED_BLAKE3_AUXILIARY_BYTES;
    #[tracing::instrument(
        name = "def:identity:common-document-replacements",
        fields(
            execution_owner = "DOMAIN",
            claim_owner = "PEERNETWORK",
            claim_label = "def:identity:common-document-replacements",
            source_item = "ActRecipe::start"
        ),
        ret
    )]
    fn start() -> Self::State {
        DeclaredBlake3State::new()
    }
}

/// A name of an act document, never a name of another family.
pub type ActName = Name<ActRole>;

#[cfg(all(debug_assertions, not(doc)))]
const SCHEMAS: &[pn_envelope::CaseEvidence<CommonCase>] = &[pn_envelope::CaseEvidence {
    case: CommonCase::Initial,
    schema: crate::__schema::act_schema,
}];
#[cfg(all(debug_assertions, not(doc)))]
const EVIDENCE: pn_document::internal::limits::ReadLimits = FIXED_READ_LIMITS;

#[envelope(owner = "DOMAIN", namespace = ActNamespace, major = 1, stamp_relation = crate::DECLARED_STAMP_RELATION, cases = CASES, schemas = SCHEMAS,
    case_type = CommonCase, operation = CommonOperation, assignment = crate::held_assignment,
    evidence = EVIDENCE, name_role = ActRole)]
pub struct ActDocV1 {
    #[field(body = 0)]
    author: [u8; 32],
    #[field(body = 1)]
    sequence: [u8; 32],
    #[field(body = 2)]
    act_type: [u8; 32],
    #[field(body = 3, reference)]
    typed_document: [u8; 32],
    #[field(body = 4, reference)]
    parents_document: [u8; 32],
    #[field(body = 5, reference)]
    content_document: [u8; 32],
    #[field(body = 6, reference)]
    dependency_document: [u8; 32],
}
assert_initial_offer!(ActDocV1);

/// The exhaustive currently admitted act majors.
#[derive(Debug, PartialEq, Eq)]
pub enum ActDoc {
    /// Nominal major one at its initial experimental stamp.
    V1(ActDocV1),
}

impl ActDoc {
    /// Construct the initial act from its seven fixed words.
    ///
    /// # Errors
    /// Returns the declaration's first field or resource refusal.
    // Justified: the seven ordered words are the declared body, each with a distinct role.
    #[allow(clippy::too_many_arguments)]
    pub fn try_new(
        author: [u8; 32],
        sequence: [u8; 32],
        act_type: [u8; 32],
        typed_document: [u8; 32],
        parents_document: [u8; 32],
        content_document: [u8; 32],
        dependency_document: [u8; 32],
        limits: InstanceLimits,
    ) -> Result<Self, DeclaredConstructError> {
        ActDocV1::try_new(
            CommonCase::Initial,
            author,
            sequence,
            act_type,
            typed_document,
            parents_document,
            content_document,
            dependency_document,
            limits,
        )
        .map(Self::V1)
    }

    /// Read one complete canonical act under caller-supplied limits.
    ///
    /// # Errors
    /// Returns the declaration's first resource, canonical, header, pair, body or patch refusal.
    pub fn read(bytes: &[u8], limits: InstanceLimits) -> Result<Self, DeclaredReadError> {
        ActDocV1::read(bytes, limits).map(Self::V1)
    }

    /// Return the immutable complete canonical bytes.
    ///
    /// # Panics
    /// A defect of the fixed generated writer or a poisoned one-shot latch can panic.
    #[must_use]
    pub fn bytes(&self) -> ByteLease {
        match self {
            Self::V1(doc) => doc.bytes(),
        }
    }

    /// Borrow the retained complete-byte name.
    ///
    /// # Panics
    /// A defect of the fixed generated writer or a poisoned one-shot latch can panic.
    #[must_use]
    pub fn name(&self) -> &ActName {
        match self {
            Self::V1(doc) => doc.name(),
        }
    }

    /// Borrow the author word.
    #[must_use]
    pub fn author(&self) -> &[u8; 32] {
        match self {
            Self::V1(doc) => doc.author(),
        }
    }
    /// Borrow the sequence word.
    #[must_use]
    pub fn sequence(&self) -> &[u8; 32] {
        match self {
            Self::V1(doc) => doc.sequence(),
        }
    }
    /// Borrow the act type word.
    #[must_use]
    pub fn act_type(&self) -> &[u8; 32] {
        match self {
            Self::V1(doc) => doc.act_type(),
        }
    }
    /// Borrow the typed-document reference word.
    #[must_use]
    pub fn typed_document(&self) -> &[u8; 32] {
        match self {
            Self::V1(doc) => doc.typed_document(),
        }
    }
    /// Borrow the parents-document reference word.
    #[must_use]
    pub fn parents_document(&self) -> &[u8; 32] {
        match self {
            Self::V1(doc) => doc.parents_document(),
        }
    }
    /// Borrow the content-document reference word.
    #[must_use]
    pub fn content_document(&self) -> &[u8; 32] {
        match self {
            Self::V1(doc) => doc.content_document(),
        }
    }
    /// Borrow the dependency-document reference word.
    #[must_use]
    pub fn dependency_document(&self) -> &[u8; 32] {
        match self {
            Self::V1(doc) => doc.dependency_document(),
        }
    }
}

#[cfg(test)]
mod accounting_tests {
    use super::*;

    struct BareActNamespace;
    impl Namespace for BareActNamespace {
        const LABEL: Result<NamespaceLiteral, LabelScanError> = NamespaceLiteral::checked("org.peer-network.test.act");
    }

    #[envelope(owner = "DOMAIN", namespace = BareActNamespace, major = 1, stamp_relation = crate::DECLARED_STAMP_RELATION, cases = CASES, schemas = SCHEMAS,
        case_type = CommonCase, operation = CommonOperation, assignment = crate::held_assignment,
        evidence = EVIDENCE)]
    struct BareActDocV1 {
        #[field(body = 0)]
        author: [u8; 32],
        #[field(body = 1)]
        sequence: [u8; 32],
        #[field(body = 2)]
        act_type: [u8; 32],
        #[field(body = 3, reference)]
        typed_document: [u8; 32],
        #[field(body = 4, reference)]
        parents_document: [u8; 32],
        #[field(body = 5, reference)]
        content_document: [u8; 32],
        #[field(body = 6, reference)]
        dependency_document: [u8; 32],
    }
    assert_initial_offer!(BareActDocV1);

    fn limits(typed: usize) -> InstanceLimits {
        InstanceLimits::new(
            4096,
            8_388_608,
            typed,
            4096,
            8_388_608,
            1_048_576,
            32,
            pn_document::__private::pn_cbor_serde::Limits {
                bytes: 4096,
                items: 128,
                depth: 32,
                scratch: 128,
                work: 1_048_576,
            },
        )
    }

    fn bare(typed: usize) -> bool {
        BareActDocV1::try_new(
            CommonCase::Initial,
            [0; 32],
            [0; 32],
            [0; 32],
            [0; 32],
            [0; 32],
            [0; 32],
            [0; 32],
            limits(typed),
        )
        .is_ok()
    }

    fn named(typed: usize) -> bool {
        ActDocV1::try_new(
            CommonCase::Initial,
            [0; 32],
            [0; 32],
            [0; 32],
            [0; 32],
            [0; 32],
            [0; 32],
            [0; 32],
            limits(typed),
        )
        .is_ok()
    }

    /// The named reservation needs more typed capacity than the same unnamed layout.
    /// ´test:unit:name-cell-accounting´
    #[test]
    fn name_cell_accounting() {
        let bare_minimum = (0..4096).find(|&typed| bare(typed)).unwrap();
        let named_minimum = (0..4096).find(|&typed| named(typed)).unwrap();
        assert!(named_minimum > bare_minimum);
        assert!(!named(bare_minimum));
        assert!(named(named_minimum));
        assert!(!named(named_minimum - 1));
    }
}
