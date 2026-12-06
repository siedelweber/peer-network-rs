//! A routed answer vocabulary; establishment remains with the real adapter.
//! (´[PEERNETWORK-rule:api:oracle-prefix-retrieval]´)

use crate::{FailedRequirement, Unable};

/// Distinguishes established no movement from an empty reading or inability.
/// (´[PEERNETWORK-rule:api:oracle-prefix-retrieval]´)
#[derive(Debug, PartialEq, Eq)]
pub struct NoMovement<S, B> {
    pub subject: S,
    pub basis: B,
}

/// A local consumer answer without a source-establishment claim.
/// (´[PEERNETWORK-rule:api:oracle-prefix-retrieval]´)
#[derive(Debug, PartialEq, Eq)]
pub enum RoutedAnswer<T, S, B> {
    Reading(T),
    Empty,
    Error {
        failed: Vec<FailedRequirement>,
        preceding: Option<T>,
    },
    NoMovement(NoMovement<S, B>),
    Unable(Unable),
}
