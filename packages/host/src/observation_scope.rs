//! Consumer-owned observation boundary for host and oracle-mock operations.

use std::fmt;

/// A synchronous operation span, closed after its public result is recorded.
#[derive(Debug)]
pub struct Scope(tracing::span::EnteredSpan);

/// Enter the declared operation span with its public arguments.
#[must_use]
pub fn scope(owner: &'static str, label: &'static str, item: &'static str, arguments: &dyn fmt::Debug) -> Scope {
    Scope(
        tracing::info_span!(
            "rule:observe:spans",
            execution_owner = owner,
            claim_owner = "PEERNETWORK",
            claim_label = label,
            source_item = item,
            arguments = ?arguments
        )
        .entered(),
    )
}

impl Scope {
    /// Record the full public result and leave the span.
    pub fn finish(self, result: &dyn fmt::Debug) {
        tracing::info!("return" = ?result);
        drop(self.0);
    }

    /// Record a bounded terminal class with the full public result.
    pub fn finish_with(self, outcome: cli_common::observation::Outcome, result: &dyn fmt::Debug) {
        let name = match outcome {
            cli_common::observation::Outcome::Success => "success",
            cli_common::observation::Outcome::Refusal => "refusal",
            cli_common::observation::Outcome::Error => "error",
            cli_common::observation::Outcome::Cancelled => "cancelled",
        };
        tracing::info!(outcome = name, "return" = ?result);
        drop(self.0);
    }
}
