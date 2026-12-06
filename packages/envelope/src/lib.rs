//! Assigned theories, registry, acceptance, and envelope conventions.
//!
//! The one-case body declaration fixes its namespace and stamp while broader case selection awaits admission.

#![warn(missing_docs, missing_debug_implementations)]

#[cfg(not(feature = "pre-v1"))]
compile_error!("pn-envelope requires pre-v1 before the first stable release");

mod accept;
mod case;
mod declaration;
#[cfg(debug_assertions)]
mod declaration_evidence;
mod decode {
    pub use pn_cbor_serde::decode::*;
}
mod envelope;
mod error;
mod internal;
mod label;
mod namespace_literal;
mod observe;
mod registry;
mod theory;
mod value {
    pub use pn_cbor_serde::value::*;
}
mod version;

pub use accept::{Instrument, Rejection, RejectionCause, Under, Verdict, accept, dispatch, dispatch_prefix};
#[cfg(debug_assertions)]
pub use case::{AssignmentEvidenceError, CaseEvidence};
pub use case::{CaseSpec, Operation};
pub use declaration::{DeclaredConstructError, DeclaredReadError, HeaderFault, PairFault, StampRelation};
pub use envelope::{Content, ContentKey, Document, Envelope, MAX_ENVELOPE_PREFIX};
pub use error::{AcquireError, EnvelopeError, LabelError, TheoryError};
pub use label::LabelScanError;
pub use label::NamespaceLabel;
pub use namespace_literal::{DeclaredDocument, Namespace, NamespaceLiteral};
#[doc(hidden)]
pub use pn_cbor_serde::value::{Map, Text, Value};
#[cfg(feature = "naming")]
pub use pn_document::{
    Cancellation, DeclaredNameRole, SealError, SealStore, SealTransaction, SequenceSource, SourceClaim, StoredDoc, StreamLimits,
};
pub use pn_document::{Name, NameRole};
#[cfg(feature = "derive")]
pub use pn_document_derive::envelope;
pub use registry::Registry;
pub use theory::{
    BaseTheory, ImplicitReach, Inclusion, InclusionBreach, KeySlot, Mismatch, MismatchKind, OpenTheory, Provision, Restrained,
    RestraintReport, Satisfaction, Theory, check_inclusion, global, satisfies, satisfies_global, satisfies_open,
};
pub use version::{Coordinate, Version};

/// Expansion support for the declaration in a family crate.
#[doc(hidden)]
pub mod __private {
    pub use crate::declaration::{
        DeclaredHeader, advance_declared, declared_header, declared_header_with_work, declared_pair_accepts, exact_stamp,
    };
    #[cfg(debug_assertions)]
    pub use crate::declaration::{assert_declared_pair, assert_exact_stamp};
    #[cfg(debug_assertions)]
    pub use crate::declaration_evidence::{
        EnvelopeEvidenceCell, EnvelopeEvidenceSpec, assert_envelope_evidence, assert_envelope_membership,
    };
    pub use crate::internal::read::{Stage, stage_allows};
    pub use pn_cbor_serde;
    #[cfg(feature = "derive")]
    pub use pn_document::__private::serde;
    #[cfg(feature = "derive")]
    pub use pn_document::__private::{__WireCellKind, BytesWire};
    pub use pn_document::__private::{
        BindingSpec, BodyRule, FieldKind, FieldPlace, FieldSpec, Publication, PublicationPlan, PublicationWriteError,
        ROW_TRAVERSAL_WORK, RowCheckError, ScalarContribution, SequenceSpec, borrow_boolean, borrow_bytes, borrow_reference,
        borrow_text, borrow_unsigned, borrowed_byte_map, borrowed_reference_pairs, borrowed_sequence, checked_byte_map,
        checked_reference_pairs, checked_sequence, complete_extent, materialize_byte_map, materialize_reference_pairs,
        materialize_sequence, reservation_present, shared_owner_size, validate_field, writer_succeeded,
    };
    #[cfg(feature = "naming")]
    pub use pn_document::NameCell;
    pub use pn_document::internal::limits::ReadLimits;
    pub use pn_document::{
        ByteLease, FieldError, FieldValue, InstanceLimits, PredicateFailure, PredicateWork, ResourceFailure, RuleCause,
        ShapeCause, ShapeKind,
    };
    #[cfg(feature = "naming")]
    pub use pn_document::{StoredBinding, seal_flat_sequence};
    pub use tracing;
}
