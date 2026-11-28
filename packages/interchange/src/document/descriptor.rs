//! Immutable structural metadata for a held document family.
//!
//! The first family and its schema instances are installed in a later cut.

use crate::{NamespaceLabel, Version};

/// One atom of the finite profile: 0 = uint, 1 = bool, 2 = fixed bytes,
/// 3 = bounded UTF-8 text. The bound belongs to the two latter forms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AtomSpec {
    pub(crate) kind: u8,
    pub(crate) bound: usize,
}

/// A body position or an unsigned content key, never both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FieldPlace {
    pub(crate) body_position: Option<usize>,
    pub(crate) content_key: Option<u64>,
}

/// One field's shape and first admitted minor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FieldSpec {
    pub(crate) name: &'static str,
    pub(crate) place: FieldPlace,
    pub(crate) atom: AtomSpec,
    pub(crate) introduced_minor: u64,
}

/// One minor's fields and group requirements.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MinorSpec {
    pub(crate) minor: u64,
    pub(crate) fields: &'static [FieldSpec],
}

/// One exact version the family can offer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CaseSpec {
    pub(crate) name: &'static str,
    pub(crate) version: Version,
}

/// Held family metadata; source generation and schema setup arrive later.
pub(crate) struct Descriptor {
    pub(crate) namespace: &'static NamespaceLabel,
    pub(crate) major: u64,
    pub(crate) minors: &'static [MinorSpec],
    pub(crate) cases: &'static [CaseSpec],
}

/// Cases enabled by one declaration-owned operation.
pub(crate) struct OperationSpec {
    pub(crate) name: &'static str,
    pub(crate) owner: &'static Descriptor,
    pub(crate) write_cases: &'static [Version],
    pub(crate) read_cases: &'static [Version],
}
