//! The sole binding boundary; only public parsing, verification, public scalar admission and point addition are reachable.

#[tracing::instrument(
    name = "def:authentication:verification-admission",
    fields(
        execution_owner = "ACTAUTH",
        claim_owner = "ACTAUTH",
        claim_label = "def:authentication:verification-admission",
        operation = "parse-native-key",
        source_item = "verification::backend::parse"
    ),
    ret
)]
pub(crate) fn parse(bytes: &[u8; 32]) -> Result<Key, super::FixedKeyError> {
    #[cfg(test)]
    super::tests::visit(super::tests::Stage::Parse);
    secp256k1_zkp::XOnlyPublicKey::from_byte_array(*bytes)
        .map(Key)
        .map_err(|_| super::FixedKeyError::InvalidKey)
}

#[tracing::instrument(
    name = "def:authentication:verification-admission",
    fields(
        execution_owner = "ACTAUTH",
        claim_owner = "ACTAUTH",
        claim_label = "def:authentication:verification-admission",
        operation = "verify-native-signature",
        source_item = "verification::backend::verify"
    ),
    ret
)]
pub(super) fn verify(key: &Key, signature: &[u8; 64], message: [u8; 32]) -> Result<(), super::FixedSignatureError> {
    #[cfg(test)]
    super::tests::visit(super::tests::Stage::Verify);
    let signature = secp256k1_zkp::schnorr::Signature::from_byte_array(*signature);
    secp256k1_zkp::schnorr::verify(&signature, &message, &key.0).map_err(|_| super::FixedSignatureError::InvalidSignature)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Key(secp256k1_zkp::XOnlyPublicKey);

/// A checked public scalar, inaccessible to production callers outside this binding.
pub(crate) struct PublicTweak(secp256k1_zkp::Scalar);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TweakError {
    Range,
    Infinity,
    NativeResult,
}

pub(crate) fn admit_tweak(bytes: [u8; 32]) -> Result<PublicTweak, TweakError> {
    secp256k1_zkp::Scalar::from_be_bytes(bytes)
        .map(PublicTweak)
        .map_err(|_| TweakError::Range)
}

pub(crate) fn add_tweak(key: &Key, tweak: &PublicTweak) -> Result<[u8; 32], TweakError> {
    let (point, _) = key.0.add_tweak(&tweak.0).map_err(|error| match error {
        secp256k1::Error::InvalidTweak => TweakError::Infinity,
        secp256k1::Error::IncorrectSignature
        | secp256k1::Error::InvalidMessage
        | secp256k1::Error::InvalidPublicKey
        | secp256k1::Error::InvalidSignature
        | secp256k1::Error::InvalidSecretKey
        | secp256k1::Error::InvalidSharedSecret
        | secp256k1::Error::InvalidRecoveryId
        | secp256k1::Error::NotEnoughMemory
        | secp256k1::Error::InvalidPublicKeySum
        | secp256k1::Error::InvalidParityValue(_)
        | secp256k1::Error::InvalidEllSwift => TweakError::NativeResult,
    })?;
    Ok(point.to_byte_array())
}
