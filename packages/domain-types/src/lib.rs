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

pub use act::{ActDoc, ActDocV1, ActName, ActNamespace, ActRole};
pub use acts::{Acts, ActsDoc, ActsDocV1, ActsName, ActsNamespace, ActsOpenError, ActsRole};
pub use epoch::{Epoch, EpochDoc, EpochDocV1, EpochNamespace, EpochOpenError};
pub use frame::{Frame, FrameDoc, FrameDocV1, FrameName, FrameNamespace, FrameRole, GrossAmount};
pub use key::{Key, KeyDoc, KeyDocV1, KeyDocumentName, KeyNamespace, KeyRole};
pub use pn_envelope::DeclaredReadError;
pub use witness::{
    WitnessNamespace, WitnessOpenError, WitnessRole, WitnessedAct, WitnessedActDoc, WitnessedActDocV1, WitnessedActName,
};

use pn_envelope::{CaseSpec, Operation, Version};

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
