//! Immutable ceilings and operation accounting for structural reading.

/// Finite evaluator storage and work allowances.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EvalLimits {
    pub scratch_bytes: usize,
    pub work: usize,
}

/// Counters retained on both membership and inability.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EvalUsage {
    pub allocation_calls: usize,
    pub allocation_bytes: usize,
    pub work: usize,
}

/// Read ceilings are separate by phase so one failure does not mask another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadLimits {
    pub input_bytes: usize,
    pub canonical_allocation_bytes: usize,
    pub evaluation: EvalLimits,
    pub typed_allocation_bytes: usize,
    pub output_bytes: usize,
    pub schema: SchemaLimits,
}

/// A bounded schema setup has its own source, output and evaluation limits.
// Justified: the structural reader tests hold these limits until the first document family's schema setup consumes them.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SchemaLimits {
    pub source_bytes: usize,
    pub output_bytes: usize,
    pub allocation_bytes: usize,
    pub evaluation: EvalLimits,
}

/// Construction ceilings are independent of the read operation's limits.
// Justified: construction waits for the first document family while the structural reader tests use read limits.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ConstructLimits {
    pub output_bytes: usize,
    pub allocation_bytes: usize,
    pub evaluation: EvalLimits,
}
