//! Immutable ceilings and operation accounting for structural reading.

/// Finite evaluator storage and work allowances.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EvalLimits {
    pub(crate) scratch_bytes: usize,
    pub(crate) work: usize,
}

/// Counters retained on both membership and inability.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct EvalUsage {
    pub(crate) allocation_calls: usize,
    pub(crate) allocation_bytes: usize,
    pub(crate) work: usize,
}

/// Read ceilings are separate by phase so one failure does not mask another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ReadLimits {
    pub(crate) input_bytes: usize,
    pub(crate) canonical_allocation_bytes: usize,
    pub(crate) evaluation: EvalLimits,
    pub(crate) typed_allocation_bytes: usize,
    pub(crate) output_bytes: usize,
    pub(crate) schema: SchemaLimits,
}

/// A bounded schema setup has its own source, output and evaluation limits.
// Justified: the structural reader tests hold these limits until the first document family's schema setup consumes them.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SchemaLimits {
    pub(crate) source_bytes: usize,
    pub(crate) output_bytes: usize,
    pub(crate) allocation_bytes: usize,
    pub(crate) evaluation: EvalLimits,
}

/// Construction ceilings are independent of the read operation's limits.
// Justified: construction waits for the first document family while the structural reader tests use read limits.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ConstructLimits {
    pub(crate) output_bytes: usize,
    pub(crate) allocation_bytes: usize,
    pub(crate) evaluation: EvalLimits,
}
