//! Explicit policies and refusals for the bounded slice bridge.

use crate::DecodeError;

/// The spelling admitted for CBOR heads and containers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Preferred heads, definite containers, and canonical map order.
    Canonical,
    /// Legal wider heads and indefinite containers, preserving map order.
    General,
}

/// How a raw struct is carried on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repr {
    /// Fields appear in declaration order.
    Array,
    /// Fields use their serde names as text keys.
    Map,
}

/// How an absent optional value is represented.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NonePolicy {
    /// An explicit one-element array carries absence.
    Explicit,
}

/// An immutable raw bridge policy, applied recursively.
#[derive(Clone, Copy, Debug)]
pub struct Profile {
    mode: Mode,
    repr: Repr,
    none: NonePolicy,
}

impl Profile {
    /// Select a raw policy without declaring a type-specific layout.
    #[must_use]
    pub const fn new(mode: Mode, repr: Repr, none: NonePolicy) -> Self {
        Self { mode, repr, none }
    }

    /// The selected wire spelling.
    #[must_use]
    pub const fn mode(&self) -> Mode {
        self.mode
    }

    /// The selected raw struct representation.
    #[must_use]
    pub const fn repr(&self) -> Repr {
        self.repr
    }

    /// The selected optional-value representation.
    #[must_use]
    pub const fn none_policy(&self) -> NonePolicy {
        self.none
    }
}

/// Caller-owned ceilings for one bridge call. Each field is a bound, never a default.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Maximum input or output bytes.
    pub bytes: usize,
    /// Maximum value heads, including the root.
    pub items: usize,
    /// Maximum item depth, with the root at one.
    pub depth: usize,
    /// Maximum caller-provided frame slots used at once.
    pub scratch: usize,
    /// Maximum deterministic inspection and emission work units.
    pub work: usize,
}

/// The reason a slice bridge call refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// An event or well-formed CBOR item is outside the admitted vocabulary.
    Unsupported,
    /// The selected shape or callback completion is inconsistent.
    Shape,
    /// A CBOR spelling is malformed or noncanonical for the selected profile.
    Canonical,
    /// A map repeats a key.
    DuplicateKey,
    /// A caller-declared ceiling was reached.
    Limit,
    /// Checked arithmetic could not represent a count or offset.
    Overflow,
    /// Output storage was too short or could not be acquired.
    Output,
    /// Caller-provided frame storage was insufficient.
    Scratch,
}

/// A bridge refusal, with the original lower decode cause when one exists.
#[derive(Debug)]
pub struct Error {
    pub(crate) kind: ErrorKind,
    pub(crate) offset: Option<usize>,
    pub(crate) cause: Option<DecodeError>,
}

impl Error {
    pub(crate) const fn new(kind: ErrorKind, offset: Option<usize>) -> Self {
        Self {
            kind,
            offset,
            cause: None,
        }
    }

    pub(crate) fn lower(cause: DecodeError) -> Self {
        use DecodeError as D;
        let (kind, offset) = match &cause {
            D::CanonicalAllocation { offset } | D::TransportAllocation { offset } => (ErrorKind::Output, *offset),
            D::CanonicalReservation { offset } | D::CanonicalLimit { offset, .. } | D::TransportLimit { offset, .. } => {
                (ErrorKind::Limit, *offset)
            }
            D::TransportValue { offset } => (ErrorKind::Unsupported, *offset),
            D::DuplicateMapKey { offset } => (ErrorKind::DuplicateKey, *offset),
            D::Truncated { offset }
            | D::TrailingBytes { offset, .. }
            | D::NonPreferredHead { offset }
            | D::IndefiniteLength { offset }
            | D::UnsortedMapKeys { offset }
            | D::NonShortestFloat { offset }
            | D::IllFormed { offset }
            | D::InvalidUtf8 { offset } => (ErrorKind::Canonical, *offset),
        };
        Self {
            kind,
            offset: Some(offset),
            cause: Some(cause),
        }
    }

    /// The refusal category.
    #[must_use]
    pub const fn kind(&self) -> ErrorKind {
        self.kind
    }

    /// The failed head or consumed input position, when reading.
    #[must_use]
    pub const fn offset(&self) -> Option<usize> {
        self.offset
    }

    /// The original lower decoder refusal, if this error mapped one.
    #[must_use]
    pub const fn decode_cause(&self) -> Option<&DecodeError> {
        self.cause.as_ref()
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.offset {
            Some(offset) => write!(f, "{:?} at byte {offset}", self.kind),
            None => write!(f, "{:?}", self.kind),
        }
    }
}

impl std::error::Error for Error {}

impl serde_core::ser::Error for Error {
    fn custom<T: std::fmt::Display>(_: T) -> Self {
        Self::new(ErrorKind::Shape, None)
    }
}

impl serde_core::de::Error for Error {
    fn custom<T: std::fmt::Display>(_: T) -> Self {
        Self::new(ErrorKind::Shape, None)
    }
}
