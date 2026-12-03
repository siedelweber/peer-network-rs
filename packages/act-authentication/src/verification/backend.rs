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
    secp256k1_zkp::XOnlyPublicKey::from_slice(bytes)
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
    // At this binding, Signature::from_slice refuses only a length other than 64,
    // so this arm cannot occur for the array. A later binding's refusal of a
    // correctly sized signature is a refusal of its content.
    let signature =
        secp256k1_zkp::schnorr::Signature::from_slice(signature).map_err(|_| super::FixedSignatureError::InvalidSignature)?;
    let message = secp256k1_zkp::Message::from_digest(message);
    let mut storage = [secp256k1_zkp::ffi::types::AlignedType::zeroed(); 64];
    #[cfg(test)]
    if super::tests::context_unavailable() {
        return Err(super::FixedSignatureError::ContextCapacity);
    }
    let context = secp256k1_zkp::Secp256k1::preallocated_verification_only(&mut storage)
        .map_err(|_| super::FixedSignatureError::ContextCapacity)?;
    context
        .verify_schnorr(&signature, &message, &key.0)
        .map_err(|_| super::FixedSignatureError::InvalidSignature)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Key(secp256k1_zkp::XOnlyPublicKey);

/// A checked public scalar, inaccessible to production callers outside this binding.
pub(crate) struct PublicTweak(secp256k1_zkp::Scalar);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TweakError {
    Range,
    Context,
    Infinity,
    NativeResult,
}

pub(crate) fn admit_tweak(bytes: [u8; 32]) -> Result<PublicTweak, TweakError> {
    secp256k1_zkp::Scalar::from_be_bytes(bytes)
        .map(PublicTweak)
        .map_err(|_| TweakError::Range)
}

pub(crate) fn add_tweak(key: &Key, tweak: &PublicTweak) -> Result<[u8; 32], TweakError> {
    let mut storage = [secp256k1_zkp::ffi::types::AlignedType::zeroed(); 64];
    #[cfg(test)]
    if super::tests::context_unavailable() {
        return Err(TweakError::Context);
    }
    let context = secp256k1_zkp::Secp256k1::preallocated_verification_only(&mut storage).map_err(|_| TweakError::Context)?;
    let (point, _) = key.0.add_tweak(&context, &tweak.0).map_err(|error| match error {
        secp256k1_zkp::UpstreamError::InvalidTweak => TweakError::Infinity,
        secp256k1_zkp::UpstreamError::IncorrectSignature
        | secp256k1_zkp::UpstreamError::InvalidMessage
        | secp256k1_zkp::UpstreamError::InvalidPublicKey
        | secp256k1_zkp::UpstreamError::InvalidSignature
        | secp256k1_zkp::UpstreamError::InvalidSecretKey
        | secp256k1_zkp::UpstreamError::InvalidSharedSecret
        | secp256k1_zkp::UpstreamError::InvalidRecoveryId
        | secp256k1_zkp::UpstreamError::NotEnoughMemory
        | secp256k1_zkp::UpstreamError::InvalidPublicKeySum
        | secp256k1_zkp::UpstreamError::InvalidParityValue(_)
        | secp256k1_zkp::UpstreamError::InvalidEllSwift => TweakError::NativeResult,
    })?;
    Ok(point.serialize())
}
