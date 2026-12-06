//! The initial witnessed act and its borrowed association.

#[cfg(all(debug_assertions, not(doc)))]
use crate::CommonOperation;
#[cfg(all(debug_assertions, not(doc)))]
use crate::FIXED_READ_LIMITS;
use crate::{ActDoc, ActName, CASES, CommonCase, DECLARED_BLAKE3_AUXILIARY_BYTES, DeclaredBlake3State};
use pn_document::{ByteLease, DeclaredNameRole, InstanceLimits, Name, NameRecipe, NameRole};
use pn_envelope::{DeclaredConstructError, DeclaredReadError, LabelScanError, Namespace, NamespaceLiteral, envelope};

/// The witnessed-act document's fixed namespace.
#[derive(Debug)]
pub struct WitnessNamespace;
impl Namespace for WitnessNamespace {
    const LABEL: Result<NamespaceLiteral, LabelScanError> = NamespaceLiteral::checked("org.peer-network.test.act.witness");
}

/// The witnessed-act document's complete-byte name role.
#[derive(Debug)]
pub struct WitnessRole;
impl NameRole for WitnessRole {}
impl DeclaredNameRole for WitnessRole {
    type Recipe = WitnessRecipe;
}

/// Ordinary complete-byte recipe of a witnessed act document.
#[derive(Debug)]
pub struct WitnessRecipe;
impl NameRecipe for WitnessRecipe {
    type State = DeclaredBlake3State;
    const ID: &'static str = "pn-act-authentication/witnessed-act/v0";
    const WORK_PER_BYTE: usize = 2;
    const FIXED_WORK: usize = 1;
    const AUXILIARY_BYTES: usize = DECLARED_BLAKE3_AUXILIARY_BYTES;
    #[tracing::instrument(
        name = "def:identity:common-document-replacements",
        fields(
            execution_owner = "DOMAIN",
            claim_owner = "PEERNETWORK",
            claim_label = "def:identity:common-document-replacements",
            source_item = "WitnessRecipe::start"
        ),
        ret
    )]
    fn start() -> Self::State {
        DeclaredBlake3State::new()
    }
}

/// A name of a witnessed-act document.
pub type WitnessedActName = Name<WitnessRole>;

#[cfg(all(debug_assertions, not(doc)))]
const SCHEMAS: &[pn_envelope::CaseEvidence<CommonCase>] = &[pn_envelope::CaseEvidence {
    case: CommonCase::Initial,
    schema: crate::__schema::witness_schema,
}];
#[cfg(all(debug_assertions, not(doc)))]
const EVIDENCE: pn_document::internal::limits::ReadLimits = FIXED_READ_LIMITS;

#[envelope(owner = "DOMAIN", namespace = WitnessNamespace, major = 1, stamp_relation = crate::DECLARED_STAMP_RELATION, cases = CASES, schemas = SCHEMAS,
    case_type = CommonCase, operation = CommonOperation, assignment = crate::held_assignment,
    evidence = EVIDENCE, name_role = WitnessRole)]
pub struct WitnessedActDocV1 {
    #[field(body = 0, reference)]
    act: [u8; 32],
    #[field(body = 1)]
    key: [u8; 32],
    #[field(body = 2)]
    signature_first: [u8; 32],
    #[field(body = 3)]
    signature_second: [u8; 32],
}

/// The exhaustive currently admitted witnessed-act majors.
#[derive(Debug, PartialEq, Eq)]
pub enum WitnessedActDoc {
    /// Nominal major one at its initial experimental stamp.
    V1(WitnessedActDocV1),
}

impl WitnessedActDoc {
    /// Construct the initial witness from its recorded act name and signature words.
    ///
    /// # Errors
    /// Returns the declaration's first field or resource refusal.
    pub fn try_new(
        act: ActName,
        key: [u8; 32],
        signature_first: [u8; 32],
        signature_second: [u8; 32],
        limits: InstanceLimits,
    ) -> Result<Self, DeclaredConstructError> {
        WitnessedActDocV1::try_new(
            CommonCase::Initial,
            act.into_bytes(),
            key,
            signature_first,
            signature_second,
            limits,
        )
        .map(Self::V1)
    }

    /// Read one complete canonical witness under caller-supplied limits.
    ///
    /// # Errors
    /// Returns the declaration's first resource, canonical, header, pair, body or patch refusal.
    pub fn read(bytes: &[u8], limits: InstanceLimits) -> Result<Self, DeclaredReadError> {
        WitnessedActDocV1::read(bytes, limits).map(Self::V1)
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
    pub fn name(&self) -> &WitnessedActName {
        match self {
            Self::V1(doc) => doc.name(),
        }
    }

    /// Copy the recorded act name under its role.
    #[must_use]
    pub fn act(&self) -> ActName {
        match self {
            Self::V1(doc) => Name::from_bytes(*doc.act()),
        }
    }
    /// Borrow the recorded verification key.
    #[must_use]
    pub fn key(&self) -> &[u8; 32] {
        match self {
            Self::V1(doc) => doc.key(),
        }
    }
    /// Borrow the first signature half.
    #[must_use]
    pub fn signature_first(&self) -> &[u8; 32] {
        match self {
            Self::V1(doc) => doc.signature_first(),
        }
    }
    /// Borrow the second signature half.
    #[must_use]
    pub fn signature_second(&self) -> &[u8; 32] {
        match self {
            Self::V1(doc) => doc.signature_second(),
        }
    }

    /// Open the recorded act reference against one supplied live act.
    ///
    /// # Errors
    /// Returns `WitnessActName` if the recorded word differs from that act's name.
    #[tracing::instrument(
        name = "inv:identity:document-reference",
        fields(
            execution_owner = "DOMAIN",
            claim_owner = "PEERNETWORK",
            claim_label = "inv:identity:document-reference",
            operation = "witness-open",
            source_item = "WitnessedActDoc::open"
        ),
        ret
    )]
    pub fn open<'a, 'act>(&'a self, act: &'act ActDoc) -> Result<WitnessedAct<'a, 'act>, WitnessOpenError> {
        if self.act() != *act.name() {
            crate::observe::association_refusal("WitnessedActDoc::open", "witness-open");
            return Err(WitnessOpenError::WitnessActName);
        }
        Ok(WitnessedAct { doc: self, act })
    }
}

/// Refusal of the witness-to-act association.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WitnessOpenError {
    /// The witness's recorded act word differs from the supplied act's name.
    WitnessActName,
}

/// A witness Doc borrowed with the `ActDoc` it names.
#[derive(Debug)]
pub struct WitnessedAct<'a, 'act> {
    doc: &'a WitnessedActDoc,
    act: &'act ActDoc,
}
impl<'a, 'act> WitnessedAct<'a, 'act> {
    /// Borrow the witness Doc for its original lifetime.
    #[must_use]
    pub const fn doc(&self) -> &'a WitnessedActDoc {
        self.doc
    }
    /// Borrow the named `ActDoc` for its independent lifetime.
    #[must_use]
    pub const fn act(&self) -> &'act ActDoc {
        self.act
    }
}

assert_initial_offer!(WitnessedActDocV1);
