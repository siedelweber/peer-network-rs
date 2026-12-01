//! Fixed case and operation contracts for declared envelopes.

use crate::Version;

/// A family's one offered semantic case and its exact wire stamp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaseSpec<C> {
    /// The family's case value.
    pub case: C,
    /// The complete version permitted on the wire.
    pub stamp: Version,
}

/// Immutable selection policy supplied by a declaring family.
pub trait Operation<C: Copy + Eq> {
    /// Cases permitted for a received document.
    fn read_cases(&self) -> &[C];
    /// Cases permitted for construction.
    fn write_cases(&self) -> &[C];
}

/// A fixed schema paired with an offered case for debug correspondence.
#[cfg(debug_assertions)]
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct CaseEvidence<C> {
    /// The case checked against this schema.
    pub case: C,
    /// A fixed checked-schema provider.
    pub schema: fn() -> Result<&'static pn_cddl_serde::Schema, pn_document::__private::SchemaEvidenceError>,
}

/// A fixed assignment provider could not supply the held registry.
#[cfg(debug_assertions)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AssignmentEvidenceError {
    /// The fixed provider was unavailable.
    Unavailable,
}
