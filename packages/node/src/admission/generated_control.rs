// @generated from packages/node/schema/control-register.toml by control_register.
// Check with: cargo run -p pn-interchange --example control_register --offline --locked --profile gate -- . check
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Admitted {
    pub(crate) schema_source: usize,
    pub(crate) register_source: usize,
    pub(crate) graphql_source: usize,
    pub(crate) transport: usize,
    pub(crate) decoded_bytes: usize,
    pub(crate) decoded_items: usize,
    pub(crate) cbor_nesting: usize,
    pub(crate) input_nesting: usize,
    pub(crate) decoding_work: usize,
    pub(crate) lexical_tokens: usize,
    pub(crate) source_nesting: usize,
    pub(crate) selection_depth: usize,
    pub(crate) root_selections: usize,
    pub(crate) fields: usize,
    pub(crate) aliases: usize,
    pub(crate) fragment_work: usize,
    pub(crate) resolver_work: usize,
    pub(crate) response: usize,
    pub(crate) concurrency: usize,
    pub(crate) execution: u64,
    pub(crate) cancellation_drain: u64,
    pub(crate) shell_start: u64,
    pub(crate) shell_stop: u64,
    pub(crate) start_weight: usize,
}

pub(super) const ADMITTED: Admitted = Admitted {
    schema_source: 246,
    register_source: 3_107,
    graphql_source: 512,
    transport: 4_096,
    decoded_bytes: 65_536,
    decoded_items: 128,
    cbor_nesting: 8,
    input_nesting: 8,
    decoding_work: 65_536,
    lexical_tokens: 128,
    source_nesting: 8,
    selection_depth: 2,
    root_selections: 1,
    fields: 16,
    aliases: 8,
    fragment_work: 8,
    resolver_work: 1,
    response: 4_096,
    concurrency: 1,
    execution: 1_000_000_000,
    cancellation_drain: 1_000_000_000,
    shell_start: 5_000_000_000,
    shell_stop: 5_000_000_000,
    start_weight: 1,
};

#[cfg(debug_assertions)]
pub(super) const SCHEMA_COORDINATE: &str = "org.peer-network.test.api-control-schema@1.0.0";
#[cfg(debug_assertions)]
pub(super) const REGISTER_COORDINATE: &str = "org.peer-network.test.api-control-register@1.0.0";
pub(super) const EDITION: &str =
    "schema=org.peer-network.test.api-control-schema@1.0.0;register=org.peer-network.test.api-control-register@1.0.0";
pub(super) const EXECUTION: std::time::Duration = std::time::Duration::from_nanos(ADMITTED.execution);
pub(super) const CANCELLATION_DRAIN: std::time::Duration = std::time::Duration::from_nanos(ADMITTED.cancellation_drain);
pub(super) const SHELL_START: std::time::Duration = std::time::Duration::from_nanos(ADMITTED.shell_start);
pub(super) const SHELL_STOP: std::time::Duration = std::time::Duration::from_nanos(ADMITTED.shell_stop);
