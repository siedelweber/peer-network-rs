//! The ordered acts-list document and its borrowed association.
//!
//! The generated major cannot be assembled around the declared constructor:
//! ```compile_fail
//! use pn_domain_types::ActsDocV1;
//! let _ = ActsDocV1 { pairs: Vec::new() };
//! ```

use crate::{CASES, CommonCase, DECLARED_BLAKE3_AUXILIARY_BYTES, DeclaredBlake3State, WitnessedAct};
#[cfg(all(debug_assertions, not(doc)))]
use crate::{CommonOperation, FIXED_READ_LIMITS};
use pn_document::{
    ByteLease, DeclaredNameRole, InstanceLimits, Name, NameRecipe, NameRole, PredicateFailure, PredicateWork, Rows,
};
use pn_envelope::{DeclaredConstructError, DeclaredReadError, LabelScanError, Namespace, NamespaceLiteral, envelope};

/// The acts-list document's fixed namespace.
#[derive(Debug)]
pub struct ActsNamespace;
impl Namespace for ActsNamespace {
    const LABEL: Result<NamespaceLiteral, LabelScanError> = NamespaceLiteral::checked("org.peer-network.test.epoch.acts");
}

/// The acts-list document's complete-byte name role.
#[derive(Debug)]
pub struct ActsRole;
impl NameRole for ActsRole {}
impl DeclaredNameRole for ActsRole {
    type Recipe = ActsRecipe;
}

/// Ordinary complete-byte recipe of an acts-list document.
#[derive(Debug)]
pub struct ActsRecipe;
impl NameRecipe for ActsRecipe {
    type State = DeclaredBlake3State;
    const ID: &'static str = "pn-epoch/acts-document/v0";
    const WORK_PER_BYTE: usize = 2;
    const FIXED_WORK: usize = 1;
    const AUXILIARY_BYTES: usize = DECLARED_BLAKE3_AUXILIARY_BYTES;
    #[tracing::instrument(
        name = "def:identity:common-document-replacements",
        fields(
            execution_owner = "DOMAIN",
            claim_owner = "PEERNETWORK",
            claim_label = "def:identity:common-document-replacements",
            source_item = "ActsRecipe::start"
        ),
        ret
    )]
    fn start() -> Self::State {
        DeclaredBlake3State::new()
    }
}
/// A name of a complete acts-list document.
/// Distinct name roles cannot be exchanged by a caller.
/// ```compile_fail
/// use pn_domain_types::{ActsName, FrameName};
/// fn wrong(name: ActsName) -> FrameName { name }
/// ```
pub type ActsName = Name<ActsRole>;

#[cfg(all(debug_assertions, not(doc)))]
const SCHEMAS: &[pn_envelope::CaseEvidence<CommonCase>] = &[pn_envelope::CaseEvidence {
    case: CommonCase::Initial,
    schema: crate::__schema::acts_schema,
}];
#[cfg(all(debug_assertions, not(doc)))]
const EVIDENCE: pn_document::internal::limits::ReadLimits = FIXED_READ_LIMITS;

fn distinct_first(rows: Rows<'_>, work: &mut PredicateWork) -> Result<bool, PredicateFailure> {
    work.charge(1)?;
    rows.unique_first_references(work)
}

#[envelope(owner = "DOMAIN", namespace = ActsNamespace, major = 1, stamp_relation = crate::DECLARED_STAMP_RELATION, cases = CASES, schemas = SCHEMAS,
    case_type = CommonCase, operation = CommonOperation, assignment = crate::held_assignment,
    evidence = EVIDENCE, name_role = ActsRole)]
#[body_rule(label = "rule:identity:common-document-reading", fields(pairs), check = distinct_first)]
pub struct ActsDocV1 {
    #[field(body, rows(arrays, cells(reference, reference)))]
    pairs: Vec<([u8; 32], [u8; 32])>,
}

/// The exhaustive currently admitted acts-list majors.
#[derive(Debug, PartialEq, Eq)]
pub enum ActsDoc {
    /// Nominal major one at its initial experimental stamp.
    V1(ActsDocV1),
}

impl ActsDoc {
    /// Construct the complete ordered list under caller limits.
    /// # Errors
    /// Returns the declaration's first body, predicate or resource refusal.
    pub fn try_new(pairs: Vec<([u8; 32], [u8; 32])>, limits: InstanceLimits) -> Result<Self, DeclaredConstructError> {
        ActsDocV1::try_new(CommonCase::Initial, pairs, limits).map(Self::V1)
    }

    /// Read one complete canonical acts-list.
    /// # Errors
    /// Returns the declaration's first resource, canonical, header, pair, body, predicate or patch refusal.
    pub fn read(bytes: &[u8], limits: InstanceLimits) -> Result<Self, DeclaredReadError> {
        ActsDocV1::read(bytes, limits).map(Self::V1)
    }

    /// Borrow the authored pair order.
    #[must_use]
    pub fn pairs(&self) -> &[([u8; 32], [u8; 32])] {
        match self {
            Self::V1(doc) => doc.pairs().as_slice(),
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
    pub fn name(&self) -> &ActsName {
        match self {
            Self::V1(doc) => doc.name(),
        }
    }

    /// Compare each authored pair with the supplied opened witnesses in order.
    /// # Errors
    /// Returns Count first, then the first act-name or witness-name mismatch in each pair.
    #[tracing::instrument(
        name = "inv:identity:document-reference",
        fields(
            execution_owner = "DOMAIN",
            claim_owner = "PEERNETWORK",
            claim_label = "inv:identity:document-reference",
            operation = "acts-open",
            source_item = "ActsDoc::open"
        ),
        ret
    )]
    pub fn open<'a, 'witnesses>(
        &'a self,
        witnesses: &'witnesses [WitnessedAct<'witnesses, 'witnesses>],
    ) -> Result<Acts<'a, 'witnesses>, ActsOpenError> {
        if self.pairs().len() != witnesses.len() {
            crate::observe::association_refusal("ActsDoc::open", "acts-open");
            return Err(ActsOpenError::Count {
                expected: self.pairs().len(),
                actual: witnesses.len(),
            });
        }
        for (index, ((act_name, witness_name), witness)) in self.pairs().iter().zip(witnesses).enumerate() {
            if act_name != witness.act().name().as_bytes() {
                crate::observe::association_refusal("ActsDoc::open", "acts-open");
                return Err(ActsOpenError::PairActName { index });
            }
            if witness_name != witness.doc().name().as_bytes() {
                crate::observe::association_refusal("ActsDoc::open", "acts-open");
                return Err(ActsOpenError::PairWitnessName { index });
            }
        }
        Ok(Acts { doc: self, witnesses })
    }
}

/// Refusal of the authored list-to-witness association.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActsOpenError {
    /// The number of supplied witnesses differs from the list.
    Count {
        /// Number of pairs in the document.
        expected: usize,
        /// Number of supplied witnesses.
        actual: usize,
    },
    /// The first word of the indexed pair differs from the act's name.
    PairActName {
        /// Index of the first mismatching pair.
        index: usize,
    },
    /// The second word of the indexed pair differs from the witnessed act's name.
    PairWitnessName {
        /// Index of the first mismatching pair.
        index: usize,
    },
}

/// The list Doc borrowed with the opened witnesses in its authored order.
#[derive(Debug)]
pub struct Acts<'a, 'witnesses> {
    doc: &'a ActsDoc,
    witnesses: &'witnesses [WitnessedAct<'witnesses, 'witnesses>],
}
impl<'a, 'witnesses> Acts<'a, 'witnesses> {
    /// Borrow the complete list Doc for its original lifetime.
    #[must_use]
    pub const fn doc(&self) -> &'a ActsDoc {
        self.doc
    }
    /// Borrow the associated witnesses for their original lifetime.
    #[must_use]
    pub const fn witnesses(&self) -> &'witnesses [WitnessedAct<'witnesses, 'witnesses>] {
        self.witnesses
    }
}

assert_initial_offer!(ActsDocV1);
