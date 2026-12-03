//! Bounded association outcomes emitted by the domain boundary.

/// Record one rejected association with its own operation fields.
pub(crate) fn association_refusal(source_item: &'static str, operation: &'static str) {
    // (´[PEERNETWORK-inv:identity:document-reference]´) An open checks the supplied subject's recorded name.
    tracing::event!(
        name: "inv:identity:document-reference",
        tracing::Level::INFO,
        execution_owner = "DOMAIN",
        claim_owner = "PEERNETWORK",
        claim_label = "inv:identity:document-reference",
        source_item,
        operation,
        event_kind = "completion",
        outcome = "refusal"
    );
}
