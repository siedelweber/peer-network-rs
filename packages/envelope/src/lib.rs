//! Assigned theories, registry, acceptance, and envelope conventions.
//!
//! Structural declaration and stamped selection await their separate admission.

#![warn(missing_docs, missing_debug_implementations)]

mod accept;
mod decode {
    pub use pn_cbor_serde::decode::*;
}
mod envelope;
mod error;
mod internal;
mod label;
mod observe;
mod registry;
mod theory;
mod value {
    pub use pn_cbor_serde::value::*;
}
mod version;

pub use accept::{Instrument, Rejection, RejectionCause, Under, Verdict, accept, dispatch, dispatch_prefix};
pub use envelope::{Content, ContentKey, Document, Envelope, MAX_ENVELOPE_PREFIX};
pub use error::{AcquireError, EnvelopeError, LabelError, TheoryError};
pub use label::NamespaceLabel;
#[doc(hidden)]
pub use pn_cbor_serde::value::{Map, Text, Value};
pub use registry::Registry;
pub use theory::{
    BaseTheory, ImplicitReach, Inclusion, InclusionBreach, KeySlot, Mismatch, MismatchKind, OpenTheory, Provision, Restrained,
    RestraintReport, Satisfaction, Theory, check_inclusion, global, satisfies, satisfies_global, satisfies_open,
};
pub use version::{Coordinate, Version};
