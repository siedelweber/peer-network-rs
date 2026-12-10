//! Sealed domain documents and borrowed associations.
//!
//! The initial family contains act, witnessed-act, acts-list, frame and unnamed epoch Docs at its experimental stamp.
//!
//! Role names cannot be exchanged by assignment:
//! ```compile_fail
//! let act = pn_domain_types::ActName::from_bytes([0; 32]);
//! let _: pn_domain_types::WitnessedActName = act;
//! ```

#![warn(missing_docs, missing_debug_implementations)]

#[cfg(not(feature = "pre-v1"))]
compile_error!("pn-domain-types requires pre-v1 before the first stable release");

macro_rules! assert_initial_offer {
    ($doc:ty) => {
        const _: () = {
            let stamp = <$doc>::OFFERED_CASE.stamp;
            assert!(
                stamp.major() == 0 && stamp.minor() == 0 && stamp.patch() == 0,
                "rule:xchg:pre-v1-selection: each domain declaration offers exactly 0.0.0",
            );
        };
    };
}

#[cfg(all(debug_assertions, not(doc)))]
#[doc(hidden)]
pub mod __schema;
mod act;
mod acts;
mod epoch;
mod frame;
mod key;
mod observe;
mod witness;

pub use act::{ActDoc, ActDocV1, ActName, ActNamespace, ActRecipe, ActRole};
pub use acts::{Acts, ActsDoc, ActsDocV1, ActsName, ActsNamespace, ActsOpenError, ActsRecipe, ActsRole};
pub use epoch::{Epoch, EpochDoc, EpochDocV1, EpochNamespace, EpochOpenError};
pub use frame::{Frame, FrameDoc, FrameDocV1, FrameName, FrameNamespace, FrameRecipe, FrameRole, GrossAmount};
pub use key::{Key, KeyDoc, KeyDocV1, KeyDocumentName, KeyNamespace, KeyRecipe, KeyRole};
pub use pn_envelope::DeclaredReadError;
pub use witness::{
    WitnessNamespace, WitnessOpenError, WitnessRecipe, WitnessRole, WitnessedAct, WitnessedActDoc, WitnessedActDocV1,
    WitnessedActName,
};

/// Bounded-slice ordinary BLAKE3 state for declared document recipes.
#[derive(Debug)]
pub struct DeclaredBlake3State(pn_hash::Blake3Hasher);

const DECLARED_BLAKE3_SLICE_BYTES: usize = 1024;
// A call of at most one 1024-byte chunk never enters update_with_join's > CHUNK_LEN subtree loop, even after filling a partial chunk. The reached ChunkState::update and Output::root_hash use compress_in_place; x86-64 SSE2, SSE4.1, AVX2 through SSE4.1, and AVX-512 compression entries have no stack frame, while portable compression uses two 64-byte word arrays. The retained state owns the CV stack; iterative merge and finish hold only fixed Output values and a 64-byte parent block. Four KiB exceeds their explicit workspace and bounded slice bookkeeping. This allowance bounds source-explicit storage; compiler spills and enabled-observation formatting and subscriber allocations are outside it.
pub(crate) const DECLARED_BLAKE3_AUXILIARY_BYTES: usize = 4096;

impl DeclaredBlake3State {
    /// Begin an empty ordinary BLAKE3 input.
    #[must_use]
    #[tracing::instrument(
        name = "rule:identity:recipe-permanence",
        fields(
            execution_owner = "DOMAIN",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:identity:recipe-permanence",
            source_item = "DeclaredBlake3State::new"
        ),
        ret
    )]
    pub fn new() -> Self {
        Self(pn_hash::Blake3Hasher::new())
    }
}

impl Default for DeclaredBlake3State {
    fn default() -> Self {
        Self::new()
    }
}

impl pn_hash::Hasher for DeclaredBlake3State {
    #[tracing::instrument(
        name = "rule:identity:recipe-permanence",
        fields(
            execution_owner = "DOMAIN",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:identity:recipe-permanence",
            source_item = "DeclaredBlake3State::write"
        )
    )]
    fn write(&mut self, bytes: &[u8]) {
        for slice in bytes.chunks(DECLARED_BLAKE3_SLICE_BYTES) {
            pn_hash::Hasher::write(&mut self.0, slice);
        }
    }

    #[tracing::instrument(
        name = "rule:identity:recipe-permanence",
        fields(
            execution_owner = "DOMAIN",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:identity:recipe-permanence",
            source_item = "DeclaredBlake3State::finish"
        ),
        ret
    )]
    fn finish(&self) -> [u8; 32] {
        pn_hash::Hasher::finish(&self.0)
    }
}

use pn_envelope::{CaseSpec, Operation, StampRelation, Version};

/// The first family's explicit stamp relation: nominal major one with exact alias 0.0.0.
pub(crate) const DECLARED_STAMP_RELATION: StampRelation = StampRelation::SameMajorOrAlias(Version::new(0, 0, 0));

/// The one offered semantic case of the first family.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommonCase {
    /// The experimental initial projection.
    Initial,
}

/// The current one-case operation policy.
#[derive(Debug)]
pub struct CommonOperation;

impl Operation<CommonCase> for CommonOperation {
    fn read_cases(&self) -> &[CommonCase] {
        &[CommonCase::Initial]
    }
    fn write_cases(&self) -> &[CommonCase] {
        &[CommonCase::Initial]
    }
}

const CASES: &[CaseSpec<CommonCase>] = &[CaseSpec {
    case: CommonCase::Initial,
    stamp: Version::new(0, 0, 0),
}];

#[cfg(all(debug_assertions, not(doc)))]
const FIXED_READ_LIMITS: pn_document::internal::limits::ReadLimits = pn_document::internal::limits::ReadLimits {
    input_bytes: 4096,
    canonical_allocation_bytes: 67_108_864,
    evaluation: pn_document::internal::limits::EvalLimits {
        scratch_bytes: 67_108_864,
        work: 1_048_576,
    },
    typed_allocation_bytes: 67_108_864,
    output_bytes: 4096,
    schema: pn_document::internal::limits::SchemaLimits {
        source_bytes: 4096,
        output_bytes: 4096,
        allocation_bytes: 67_108_864,
        evaluation: pn_document::internal::limits::EvalLimits {
            scratch_bytes: 67_108_864,
            work: 1_048_576,
        },
    },
};

#[cfg(all(debug_assertions, not(doc)))]
fn held_assignment() -> Result<&'static pn_envelope::Registry, pn_envelope::AssignmentEvidenceError> {
    __schema::held_assignment()
}
