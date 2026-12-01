//! Bounded document membership over validated CBOR and resolved CDDL.
//!
//! One-case structural declarations can build sealed documents; family bindings await upper layers.

#![warn(missing_docs, missing_debug_implementations)]

mod binding;
mod declaration;
#[doc(hidden)]
pub mod evaluation;
#[cfg(debug_assertions)]
mod evidence;
#[doc(hidden)]
pub mod internal;
mod publication;

pub use binding::{
    BodyRule, ConstructError, FieldError, FieldValue, InstanceLimits, PredicateFailure, PredicateWork, RuleCause, ShapeCause,
    ShapeKind, StructuralReadError,
};
pub use evaluation::{MismatchKind, PrepareError, PreparedTheory, RegexpError};
pub use internal::budget::ResourceFailure;
pub use publication::ByteLease;

/// Expansion support shared by the declared document attribute.
#[doc(hidden)]
pub mod __private {
    pub use crate::binding::{BindingSpec, FieldKind, FieldPlace, FieldSpec};
    pub use crate::declaration::{borrow_boolean, borrow_bytes, borrow_reference, borrow_text, borrow_unsigned, validate_field};
    #[cfg(debug_assertions)]
    pub use crate::evidence::{EvidenceCell, EvidenceSpec, SchemaEvidenceError, assert_fixed_binding, assert_fixed_membership};
    pub use crate::publication::{MapContribution, Publication, PublicationPlan, ScalarContribution};
    pub use pn_cbor_serde;
    pub use tracing;
}
