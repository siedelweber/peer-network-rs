//! Bounded document membership over validated CBOR and resolved CDDL.
//!
//! One-case structural declarations can build sealed documents; family bindings await upper layers.

#![warn(missing_docs, missing_debug_implementations)]

#[cfg(all(test, feature = "derive"))]
extern crate self as pn_document;

mod binding;
mod declaration;
#[doc(hidden)]
pub mod evaluation;
#[cfg(debug_assertions)]
mod evidence;
#[doc(hidden)]
pub mod internal;
mod name;
mod publication;
mod rows;
#[cfg(feature = "derive")]
mod wire;

pub use binding::{
    BodyRule, ConstructError, FieldError, FieldValue, InstanceLimits, PredicateFailure, PredicateWork, RowCause, RowCollection,
    RowSpec, RuleCause, SequenceSpec, ShapeCause, ShapeKind, StructuralReadError,
};
pub use evaluation::{MismatchKind, PrepareError, PreparedTheory, RegexpError};
pub use internal::budget::ResourceFailure;
#[cfg(feature = "naming")]
pub use name::DeclaredNameRole;
#[cfg(feature = "naming")]
#[doc(hidden)]
pub use name::NameCell;
pub use name::{Name, NameRole};
#[cfg(feature = "hash-protocol")]
pub use name::{NameRecipe, NativeNameRole};
#[cfg(feature = "derive")]
/// A generated wire is private to the declaration's module.
///
/// ```compile_fail
/// use pn_document::document;
/// mod declared {
///     use super::document;
///     #[derive(Clone, Copy, Debug, PartialEq, Eq)]
///     pub enum Case { Base }
///     fn schema() -> Result<&'static pn_cddl_serde::Schema, pn_document::__private::SchemaEvidenceError> {
///         Err(pn_document::__private::SchemaEvidenceError::Provider)
///     }
///     const EVIDENCE: pn_document::internal::limits::ReadLimits = pn_document::internal::limits::ReadLimits {
///         input_bytes: 0, canonical_allocation_bytes: 0,
///         evaluation: pn_document::internal::limits::EvalLimits { scratch_bytes: 0, work: 0 },
///         typed_allocation_bytes: 0, output_bytes: 0,
///         schema: pn_document::internal::limits::SchemaLimits {
///             source_bytes: 0, output_bytes: 0, allocation_bytes: 0,
///             evaluation: pn_document::internal::limits::EvalLimits { scratch_bytes: 0, work: 0 },
///         },
///     };
///     #[document(owner = "DOCMODEL", schema = schema, case_type = Case, case = Case::Base, evidence = EVIDENCE, repr = map)]
///     pub struct Doc { #[field(key = 2)] flag: bool }
/// }
/// fn main() { let _ = declared::__doc_wire::LAYOUT; }
/// ```
///
/// The same declaration is accepted through its public accessor.
/// ```
/// use pn_document::document;
/// mod declared {
///     use super::document;
///     #[derive(Clone, Copy, Debug, PartialEq, Eq)]
///     pub enum Case { Base }
///     fn schema() -> Result<&'static pn_cddl_serde::Schema, pn_document::__private::SchemaEvidenceError> {
///         Err(pn_document::__private::SchemaEvidenceError::Provider)
///     }
///     const EVIDENCE: pn_document::internal::limits::ReadLimits = pn_document::internal::limits::ReadLimits {
///         input_bytes: 0, canonical_allocation_bytes: 0,
///         evaluation: pn_document::internal::limits::EvalLimits { scratch_bytes: 0, work: 0 },
///         typed_allocation_bytes: 0, output_bytes: 0,
///         schema: pn_document::internal::limits::SchemaLimits {
///             source_bytes: 0, output_bytes: 0, allocation_bytes: 0,
///             evaluation: pn_document::internal::limits::EvalLimits { scratch_bytes: 0, work: 0 },
///         },
///     };
///     #[document(owner = "DOCMODEL", schema = schema, case_type = Case, case = Case::Base, evidence = EVIDENCE, repr = map)]
///     pub struct Doc { #[field(key = 2)] flag: bool }
///     pub fn descriptor() -> &'static pn_document::__private::pn_cbor_serde::Layout {
///         &__doc_wire::LAYOUT
///     }
/// }
/// fn main() { let _ = declared::descriptor(); }
/// ```
///
/// A declared field has no mutable access from outside its module.
///
/// ```compile_fail
/// use pn_document::document;
/// mod declared {
///     use super::document;
///     #[derive(Clone, Copy, Debug, PartialEq, Eq)]
///     pub enum Case { Base }
///     fn schema() -> Result<&'static pn_cddl_serde::Schema, pn_document::__private::SchemaEvidenceError> {
///         Err(pn_document::__private::SchemaEvidenceError::Provider)
///     }
///     const EVIDENCE: pn_document::internal::limits::ReadLimits = pn_document::internal::limits::ReadLimits {
///         input_bytes: 0, canonical_allocation_bytes: 0,
///         evaluation: pn_document::internal::limits::EvalLimits { scratch_bytes: 0, work: 0 },
///         typed_allocation_bytes: 0, output_bytes: 0,
///         schema: pn_document::internal::limits::SchemaLimits {
///             source_bytes: 0, output_bytes: 0, allocation_bytes: 0,
///             evaluation: pn_document::internal::limits::EvalLimits { scratch_bytes: 0, work: 0 },
///         },
///     };
///     #[document(owner = "DOCMODEL", schema = schema, case_type = Case, case = Case::Base, evidence = EVIDENCE, repr = map)]
///     pub struct Doc { #[field(key = 2)] flag: bool }
/// }
/// fn change(doc: &mut declared::Doc) { doc.flag = true; }
/// # fn main() {}
/// ```
///
/// The same field can be read through its immutable accessor.
/// ```
/// use pn_document::document;
/// mod declared {
///     use super::document;
///     #[derive(Clone, Copy, Debug, PartialEq, Eq)]
///     pub enum Case { Base }
///     fn schema() -> Result<&'static pn_cddl_serde::Schema, pn_document::__private::SchemaEvidenceError> {
///         Err(pn_document::__private::SchemaEvidenceError::Provider)
///     }
///     const EVIDENCE: pn_document::internal::limits::ReadLimits = pn_document::internal::limits::ReadLimits {
///         input_bytes: 0, canonical_allocation_bytes: 0,
///         evaluation: pn_document::internal::limits::EvalLimits { scratch_bytes: 0, work: 0 },
///         typed_allocation_bytes: 0, output_bytes: 0,
///         schema: pn_document::internal::limits::SchemaLimits {
///             source_bytes: 0, output_bytes: 0, allocation_bytes: 0,
///             evaluation: pn_document::internal::limits::EvalLimits { scratch_bytes: 0, work: 0 },
///         },
///     };
///     #[document(owner = "DOCMODEL", schema = schema, case_type = Case, case = Case::Base, evidence = EVIDENCE, repr = map)]
///     pub struct Doc { #[field(key = 2)] flag: bool }
/// }
/// fn observe(doc: &declared::Doc) -> bool { doc.flag() }
/// # fn main() {}
/// ```
///
/// Unsupported field adapters are refused by the attribute itself.
///
/// ```compile_fail
/// use pn_document::document;
/// mod declared {
///     use super::document;
///     #[derive(Clone, Copy, Debug, PartialEq, Eq)]
///     pub enum Case { Base }
///     fn schema() -> Result<&'static pn_cddl_serde::Schema, pn_document::__private::SchemaEvidenceError> {
///         Err(pn_document::__private::SchemaEvidenceError::Provider)
///     }
///     const EVIDENCE: pn_document::internal::limits::ReadLimits = pn_document::internal::limits::ReadLimits {
///         input_bytes: 0, canonical_allocation_bytes: 0,
///         evaluation: pn_document::internal::limits::EvalLimits { scratch_bytes: 0, work: 0 },
///         typed_allocation_bytes: 0, output_bytes: 0,
///         schema: pn_document::internal::limits::SchemaLimits {
///             source_bytes: 0, output_bytes: 0, allocation_bytes: 0,
///             evaluation: pn_document::internal::limits::EvalLimits { scratch_bytes: 0, work: 0 },
///         },
///     };
///     #[document(owner = "DOCMODEL", schema = schema, case_type = Case, case = Case::Base, evidence = EVIDENCE, repr = map)]
///     pub struct Bad { #[field(key = 2)] data: Vec<u8> }
/// }
/// fn main() {}
/// ```
pub use pn_document_derive::document;
pub use publication::ByteLease;
#[cfg(feature = "hash-protocol")]
pub use publication::NativeBytes;
pub use publication::{
    Cancellation, IoCost, PermitRefused, PrivateStage, SealCause, SealError, SealPhase, SealStore, SealTransaction,
    SealedStorage, SequenceSource, SourceClaim, SourcePermit, StageError, StorageAdmission, StorageQuote, StorageRequest,
    StorageReservation, StoredLease, StreamLimits,
};
#[cfg(feature = "naming")]
pub use publication::{StoredBinding, StoredDoc, seal_flat_sequence};
pub use rows::Rows;
pub use rows::{Sequence, SequenceWords};

/// Expansion support shared by the declared document attribute.
#[doc(hidden)]
pub mod __private {
    pub use crate::binding::{
        BindingSpec, BodyRule, FieldKind, FieldPlace, FieldSpec, RowCheckError, RowCollection, RowSpec, SchemaEvidenceError,
        SequenceSpec,
    };
    pub use crate::declaration::{borrow_boolean, borrow_bytes, borrow_reference, borrow_text, borrow_unsigned, validate_field};
    #[cfg(debug_assertions)]
    pub use crate::evidence::{
        BindingEvidence, EvidenceCell, EvidenceFailure, EvidenceSpec, FixedMembership, assert_fixed_binding,
        assert_fixed_evidence, assert_fixed_membership, fixed_membership, fixed_membership_with_usage, inspect_envelope_binding,
    };
    pub use crate::publication::{
        MapContribution, Publication, PublicationPlan, PublicationWriteError, ScalarContribution, complete_extent,
        reservation_present, shared_owner_size, writer_succeeded,
    };
    pub use crate::rows::{
        CheckedByteMap, ROW_TRAVERSAL_WORK, borrowed_byte_map, borrowed_reference_pairs, borrowed_sequence, checked_byte_map,
        checked_reference_pairs, checked_sequence, materialize_byte_map, materialize_reference_pairs, materialize_sequence,
    };
    #[cfg(feature = "derive")]
    pub use crate::wire::{__WireCellKind, BytesWire};
    pub use pn_cbor_serde;
    pub use pn_cddl_serde;
    #[cfg(feature = "derive")]
    pub use serde;
    pub use tracing;
}
