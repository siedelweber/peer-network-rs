//! A validated root borrows bytes only after the existing canonical walk finishes.

use super::{CanonicalUsage, Value};
use crate::error::DecodeError;

/// Proof that one complete root has passed the canonical decoder.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ValidatedView<'a> {
    bytes: &'a [u8],
}

impl<'a> ValidatedView<'a> {
    pub(crate) const fn bytes(self) -> &'a [u8] {
        self.bytes
    }
}

/// Complete validation precedes construction of the view; callbacks grant no token.
// Justified: only the private bridge tests call this entry until document construction or reading supplies a library caller.
#[allow(dead_code)]
pub(crate) fn validate_view<'a>(
    bytes: &'a [u8],
    allocation_limit: usize,
    usage: &mut CanonicalUsage,
) -> Result<ValidatedView<'a>, DecodeError> {
    Value::validate_canonical_bytes(bytes, allocation_limit, usage, |_| Ok(()), |_| {})?;
    Ok(ValidatedView { bytes })
}
