//! Recorded-key approval of an already associated witnessed act.
//! (´[PEERNETWORK-rule:identity:common-act-approval]´)

use crate::verification::{FixedKeyError, FixedSignatureError, VerificationKey};
use pn_domain_types::{ActName, WitnessedAct};

/// A refusal after the witness has been associated with its supplied act.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ApprovalError {
    /// The witness's recorded verification key is invalid.
    #[error("recorded verification key is invalid")]
    Key,
    /// The native verification context could not be acquired.
    #[error("verification context unavailable")]
    VerificationContext,
    /// The recorded signature did not verify for this act name and key.
    #[error("recorded signature is invalid")]
    Signature,
}

/// Verified signature under the associated act name and the witness's recorded key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordedKeyApproval {
    act_name: ActName,
    key: [u8; 32],
}

impl RecordedKeyApproval {
    /// Copy the complete act name used as the fixed verification message.
    #[must_use]
    #[tracing::instrument(
        name = "amend:crypto:common-approval-fixtures",
        fields(
            execution_owner = "ACTAUTH",
            claim_owner = "PEERNETWORK",
            claim_label = "amend:crypto:common-approval-fixtures",
            source_item = "common::RecordedKeyApproval::act_name"
        ),
        ret
    )]
    pub fn act_name(&self) -> ActName {
        self.act_name
    }

    /// Borrow the recorded key that verified the message.
    #[must_use]
    #[tracing::instrument(
        name = "amend:crypto:common-approval-fixtures",
        fields(
            execution_owner = "ACTAUTH",
            claim_owner = "PEERNETWORK",
            claim_label = "amend:crypto:common-approval-fixtures",
            source_item = "common::RecordedKeyApproval::key"
        ),
        ret
    )]
    pub fn key(&self) -> &[u8; 32] {
        &self.key
    }
}

/// Verify the recorded key and signature of an already associated witness.
///
/// This says nothing about the key's authority to act for an Actor, list
/// membership, or the validity of any referenced body.
///
/// # Errors
/// Returns `Key`, then `VerificationContext` or `Signature`, in the primitive's order.
#[tracing::instrument(
    name = "amend:crypto:common-approval-fixtures",
    fields(
        execution_owner = "ACTAUTH",
        claim_owner = "PEERNETWORK",
        claim_label = "amend:crypto:common-approval-fixtures",
        source_item = "common::verify_act_approval"
    ),
    ret
)]
pub fn verify_act_approval(witness: &WitnessedAct<'_, '_>) -> Result<RecordedKeyApproval, ApprovalError> {
    let act_name = *witness.act().name();
    let doc = witness.doc();
    let key = VerificationKey::from_fixed(doc.key()).map_err(|FixedKeyError::InvalidKey| ApprovalError::Key)?;
    let mut signature = [0; 64];
    for (target, source) in signature
        .iter_mut()
        .zip(doc.signature_first().iter().chain(doc.signature_second()))
    {
        *target = *source;
    }
    key.verify_fixed(&signature, act_name.as_bytes())
        .map_err(|error| match error {
            FixedSignatureError::ContextCapacity => ApprovalError::VerificationContext,
            FixedSignatureError::InvalidSignature => ApprovalError::Signature,
        })?;
    Ok(RecordedKeyApproval {
        act_name,
        key: *doc.key(),
    })
}
