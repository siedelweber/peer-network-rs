//! Public key-document derivation and association with one witnessed act.

use crate::verification::backend::{self, TweakError};
use pn_domain_types::{KeyDoc, KeyDocumentName, WitnessedAct};
use pn_hash::{Blake3Hasher, Hasher};

const PREFIX: &[u8] = b"org.peer-network.key-document-tweak/v1";

/// Closed causes of public derivation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum KeyDerivationError {
    #[error("invalid base point")]
    InvalidBase,
    #[error("public tweak is out of range")]
    TweakRange,
    #[error("verification context unavailable")]
    VerificationContext,
    #[error("derived point is infinite")]
    Infinity,
    #[error("native result unavailable")]
    NativeResult,
}

/// Closed causes of association with the exact witnessed act.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum WitnessKeyBindingError {
    #[error("key derivation refused: {0}")]
    Derivation(KeyDerivationError),
    #[error("derived key differs from recorded witness key")]
    WitnessKeyMismatch,
}

/// Publicly derived key associated with exactly one key-document name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WitnessKeyBinding {
    name: KeyDocumentName,
    key: [u8; 32],
}

impl WitnessKeyBinding {
    #[must_use]
    pub fn name(&self) -> KeyDocumentName {
        self.name
    }
    #[must_use]
    pub fn key(&self) -> &[u8; 32] {
        &self.key
    }
    #[must_use]
    pub fn names(&self) -> [KeyDocumentName; 1] {
        [self.name]
    }
}

fn map_tweak(error: TweakError) -> KeyDerivationError {
    match error {
        TweakError::Range => KeyDerivationError::TweakRange,
        TweakError::Context => KeyDerivationError::VerificationContext,
        TweakError::Infinity => KeyDerivationError::Infinity,
        TweakError::NativeResult => KeyDerivationError::NativeResult,
    }
}

/// Derive the public x-only key from the complete canonical document.
/// # Errors
/// Refuses an invalid base, out-of-range scalar, unavailable context, infinite sum or invalid native result.
#[tracing::instrument(
    name = "rule:identity:key-document-tweak",
    fields(
        execution_owner = "ACTAUTH",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:identity:key-document-tweak",
        operation = "derive-key-document-key",
        source_item = "key_document::derive_key"
    ),
    ret
)]
pub fn derive_key(doc: &KeyDoc) -> Result<[u8; 32], KeyDerivationError> {
    let base = backend::parse(doc.base_key()).map_err(|_| KeyDerivationError::InvalidBase)?;
    let mut hasher = Blake3Hasher::new();
    hasher.write(PREFIX);
    hasher.write(&[0]);
    hasher.write(doc.bytes().as_ref());
    let tweak = backend::admit_tweak(hasher.finish()).map_err(map_tweak)?;
    backend::add_tweak(&base, &tweak).map_err(map_tweak)
}

/// Bind a derived public key to the associated witness's recorded key.
/// # Errors
/// Returns the derivation refusal or a mismatch with that witness.
#[tracing::instrument(
    name = "rule:identity:witness-key-binding",
    fields(
        execution_owner = "ACTAUTH",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:identity:witness-key-binding",
        operation = "bind-witness-key",
        source_item = "key_document::bind_witness_key"
    ),
    ret
)]
pub fn bind_witness_key(doc: &KeyDoc, witness: &WitnessedAct<'_, '_>) -> Result<WitnessKeyBinding, WitnessKeyBindingError> {
    let key = derive_key(doc).map_err(WitnessKeyBindingError::Derivation)?;
    if key != *witness.doc().key() {
        return Err(WitnessKeyBindingError::WitnessKeyMismatch);
    }
    Ok(WitnessKeyBinding { name: *doc.name(), key })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str) -> [u8; 32] {
        let mut bytes = [0; 32];
        for (index, pair) in text.as_bytes().as_chunks::<2>().0.iter().enumerate() {
            bytes[index] = u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap();
        }
        bytes
    }

    /// Boundary scalars and points are refused or admitted without reduction.
    /// ´claim:authentication:key-document-boundaries´
    /// ´test:unit:scalar-and-point-edges´
    #[test]
    fn scalar_and_point_edges() {
        let base = backend::parse(&word("79be667ef9dcbbac55a06295ce870b07029bfcdb2dce28d959f2815b16f81798")).unwrap();
        let zero = backend::admit_tweak([0; 32]).unwrap();
        assert_eq!(
            backend::add_tweak(&base, &zero).unwrap(),
            word("79be667ef9dcbbac55a06295ce870b07029bfcdb2dce28d959f2815b16f81798")
        );
        let max_valid = backend::admit_tweak(word("fffffffffffffffffffffffffffffffebaaedce6af48a03bbfd25e8cd0364140")).unwrap();
        assert_eq!(backend::add_tweak(&base, &max_valid), Err(TweakError::Infinity));
        assert!(matches!(
            backend::admit_tweak(word("fffffffffffffffffffffffffffffffebaaedce6af48a03bbfd25e8cd0364141")),
            Err(TweakError::Range)
        ));
        assert!(matches!(backend::admit_tweak([255; 32]), Err(TweakError::Range)));
        assert!(backend::parse(&[0; 32]).is_err());
        crate::verification::tests::set_context_unavailable(true);
        assert_eq!(backend::add_tweak(&base, &zero), Err(TweakError::Context));
        crate::verification::tests::set_context_unavailable(false);
        assert_eq!(map_tweak(TweakError::NativeResult), KeyDerivationError::NativeResult);
    }
}
