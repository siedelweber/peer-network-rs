//! CBOR value and decoding errors.

/// A `Value` invariant refused at construction.
///
/// ```
/// use pn_cbor_serde::{Simple, ValueError};
///
/// let err = Simple::new(21).expect_err("21 is `true`, which has its own variant");
/// assert!(matches!(err, ValueError::ReservedSimpleValue { value: 21 }));
/// ```
#[cfg(feature = "value")]
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ValueError {
    /// Two entries of a map carry the same key.
    ///
    /// `index` is the position, in canonical key order, of the second of
    /// the two equal keys.
    #[error("duplicate map key at entry {index}")]
    DuplicateMapKey {
        /// Position in canonical key order of the second equal key.
        index: usize,
    },
    /// A byte sequence offered as text is not valid UTF-8.
    #[error("byte string is not valid UTF-8 at byte {offset}")]
    InvalidUtf8 {
        /// The first byte not part of a valid UTF-8 sequence.
        offset: usize,
    },
    /// An integer outside `[-2^64, 2^64)`, which no CBOR integer denotes.
    #[error("integer {value} lies outside the CBOR integer range")]
    IntegerOutOfRange {
        /// The integer offered.
        value: i128,
    },
    /// A simple value that has its own variant, or that no well-formed
    /// encoding produces.
    #[error("simple value {value} is not constructible here")]
    ReservedSimpleValue {
        /// The simple value offered.
        value: u8,
    },
    /// A floating-point value outside the admitted canonical forms — a NaN
    /// other than the one the data language names.
    #[error("floating-point value is not in the admitted canonical form")]
    NonCanonicalFloat,
}

/// Bytes refused as a name of the data language.
///
/// Every variant carries the byte offset at which the failure was
/// detected, so that a consumer can locate it in the input.
///
/// ```
/// use pn_cbor_serde::{DecodeError, Value};
///
/// // 0x18 0x00 spells 0 with a uint8 argument; 0 belongs in the head.
/// let err = Value::from_canonical_bytes(&[0x18, 0x00])
///     .expect_err("non-preferred head");
/// assert!(matches!(err, DecodeError::NonPreferredHead { offset: 0 }));
/// ```
#[derive(Debug)]
#[non_exhaustive]
pub enum DecodeError {
    /// The caller's shared meter refused a strict validation reservation.
    CanonicalReservation {
        /// Head that required the reservation.
        offset: usize,
    },
    /// A strict validation reservation would exceed the caller's ceiling.
    CanonicalLimit {
        /// Caller-declared cumulative requested bytes.
        limit: usize,
        /// Head that required the frame reservation.
        offset: usize,
    },
    /// The allocator refused a budgeted strict validation reservation.
    CanonicalAllocation {
        /// Head that required the reservation.
        offset: usize,
    },
    /// A declared transport resource ceiling would be exceeded.
    TransportLimit {
        /// The resource charged before the operation.
        resource: &'static str,
        /// The caller's declared ceiling.
        limit: usize,
        /// Where the refused operation begins.
        offset: usize,
    },
    /// A well-formed CBOR value outside the API transport vocabulary.
    TransportValue {
        /// Where the unsupported value begins.
        offset: usize,
    },
    /// The allocator refused a previously budgeted reservation.
    TransportAllocation {
        /// Where the reservation was needed.
        offset: usize,
    },
    /// The input ended before the item did.
    Truncated {
        /// Where the input ended.
        offset: usize,
    },
    /// One item was decoded and bytes remain.
    TrailingBytes {
        /// Where the item ended.
        offset: usize,
        /// How many bytes follow it.
        count: usize,
    },
    /// A head spells its argument in a wider form than the argument needs.
    NonPreferredHead {
        /// Where the head begins.
        offset: usize,
    },
    /// An indefinite-length string, array, or map.
    IndefiniteLength {
        /// Where the head begins.
        offset: usize,
    },
    /// A map key sorts before its predecessor.
    UnsortedMapKeys {
        /// Where the offending key begins.
        offset: usize,
    },
    /// A map key repeats its predecessor.
    DuplicateMapKey {
        /// Where the offending key begins.
        offset: usize,
    },
    /// A floating-point value spelled other than in the shortest form that
    /// preserves it — a NaN other than the canonical one included.
    NonShortestFloat {
        /// Where the head begins.
        offset: usize,
    },
    /// A head no well-formed encoding produces.
    IllFormed {
        /// Where the head begins.
        offset: usize,
    },
    /// A text string whose payload is not valid UTF-8.
    InvalidUtf8 {
        /// The first byte not part of a valid UTF-8 sequence.
        offset: usize,
    },
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CanonicalReservation { offset, .. } => write!(f, "canonical reservation refused at byte {offset}"),
            Self::CanonicalLimit { limit, offset, .. } => {
                write!(f, "canonical allocation limit {limit} exceeded at byte {offset}")
            }
            Self::CanonicalAllocation { offset, .. } => write!(f, "canonical allocation refused at byte {offset}"),
            Self::TransportLimit {
                resource, limit, offset, ..
            } => write!(f, "transport {resource} limit {limit} exceeded at byte {offset}"),
            Self::TransportValue { offset, .. } => write!(f, "unsupported transport value at byte {offset}"),
            Self::TransportAllocation { offset, .. } => write!(f, "transport allocation refused at byte {offset}"),
            Self::Truncated { offset, .. } => write!(f, "input ends inside an item at byte {offset}"),
            Self::TrailingBytes { count, offset, .. } => write!(f, "{count} bytes remain after the item at byte {offset}"),
            Self::NonPreferredHead { offset, .. } => write!(f, "head at byte {offset} is not the shortest form for its argument"),
            Self::IndefiniteLength { offset, .. } => write!(f, "indefinite-length item at byte {offset}"),
            Self::UnsortedMapKeys { offset, .. } => write!(f, "map keys out of canonical order at byte {offset}"),
            Self::DuplicateMapKey { offset, .. } => write!(f, "duplicate map key at byte {offset}"),
            Self::NonShortestFloat { offset, .. } => write!(f, "floating-point value at byte {offset} is not in shortest form"),
            Self::IllFormed { offset, .. } => write!(f, "ill-formed head at byte {offset}"),
            Self::InvalidUtf8 { offset, .. } => write!(f, "text string at byte {offset} is not valid UTF-8"),
        }
    }
}

impl std::error::Error for DecodeError {}
