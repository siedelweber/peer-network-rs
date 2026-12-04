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
    /// An absent declared member is omitted from its enclosing compound.
    Omit,
}

/// Return the immutable metadata for a structured child.
#[doc(hidden)]
pub type ChildProfile = fn() -> Profile;

/// A declared CBOR map key.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// An unsigned integer key.
    Unsigned(u64),
    /// A static UTF-8 text key.
    Text(&'static str),
}

impl serde_core::Serialize for Key {
    fn serialize<S: serde_core::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Unsigned(value) => serializer.serialize_u64(*value),
            Self::Text(value) => serializer.serialize_str(value),
        }
    }
}

/// One declared struct member.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct Member {
    serde_name: &'static str,
    key: Key,
    child: ChildProfile,
}

impl Member {
    /// Bind one serde field name to a wire key and child profile.
    pub const fn new(serde_name: &'static str, key: Key, child: ChildProfile) -> Self {
        Self { serde_name, key, child }
    }

    /// The field name emitted by serde's struct traversal.
    #[must_use]
    pub const fn serde_name(&self) -> &'static str {
        self.serde_name
    }

    /// The wire key selected for this member.
    #[must_use]
    pub const fn key(&self) -> Key {
        self.key
    }

    /// The child's metadata accessor.
    #[must_use]
    pub const fn child(&self) -> ChildProfile {
        self.child
    }
}

/// One declared enum variant.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct Variant {
    serde_name: &'static str,
    index: u32,
    payload: &'static Layout,
}

impl Variant {
    /// Bind the serde variant name to its index and payload layout.
    #[must_use]
    pub const fn new(serde_name: &'static str, index: u32, payload: &'static Layout) -> Self {
        Self {
            serde_name,
            index,
            payload,
        }
    }

    /// The variant name emitted by serde.
    #[must_use]
    pub const fn serde_name(&self) -> &'static str {
        self.serde_name
    }

    /// The wire index for this variant.
    #[must_use]
    pub const fn index(&self) -> u32 {
        self.index
    }

    /// The payload layout.
    #[must_use]
    pub const fn payload(&self) -> &'static Layout {
        self.payload
    }
}

/// Immutable structural metadata; serde remains the value traversal.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub enum Layout {
    /// The raw explicit-profile route has no declared member mapping.
    Dynamic,
    /// A primitive or byte value.
    Scalar,
    /// A unit value.
    Unit,
    /// An explicit or omittable optional child.
    Option(ChildProfile),
    /// A sequence with one child profile.
    Sequence(ChildProfile),
    /// A map with key and value child profiles.
    Map { key: ChildProfile, value: ChildProfile },
    /// A fixed heterogeneous sequence.
    Tuple(&'static [ChildProfile]),
    /// Declared fields in serde's order.
    Struct(&'static [Member]),
    /// One inline child.
    Newtype(ChildProfile),
    /// Declared variants in serde's order.
    Enum(&'static [Variant]),
}

/// The serde event at one declared layout, before any of its children are visited.
#[derive(Clone, Copy)]
pub(crate) enum EventKind {
    Scalar,
    Reference,
    Unit,
    Option,
    Sequence,
    Tuple,
    TupleStruct,
    Map,
    Struct,
    Newtype,
    Enum,
    UnitVariant,
    NewtypeVariant,
    TupleVariant,
    StructVariant,
}

impl Layout {
    pub(crate) const fn admits(&self, kind: EventKind) -> bool {
        match self {
            Self::Dynamic => true,
            Self::Scalar => matches!(kind, EventKind::Scalar | EventKind::Reference),
            Self::Unit => matches!(kind, EventKind::Unit),
            Self::Option(_) => matches!(kind, EventKind::Option),
            Self::Sequence(_) => matches!(kind, EventKind::Sequence | EventKind::Tuple),
            Self::Map { .. } => matches!(kind, EventKind::Map),
            Self::Tuple(_) => matches!(kind, EventKind::Tuple | EventKind::TupleStruct),
            Self::Struct(_) => matches!(kind, EventKind::Struct),
            Self::Newtype(_) => matches!(kind, EventKind::Newtype),
            Self::Enum(_) => matches!(
                kind,
                EventKind::Enum
                    | EventKind::UnitVariant
                    | EventKind::NewtypeVariant
                    | EventKind::TupleVariant
                    | EventKind::StructVariant
            ),
        }
    }
}

/// Immutable metadata for a type admitted by the typed bridge. A hand-written profile must
/// describe the events its value sends and its reader requests; a mismatched kind refuses.
pub trait CodecProfile {
    /// The type's declared or inherited wire profile.
    const PROFILE: Profile;
}

const DYNAMIC: Layout = Layout::Dynamic;

const fn head_width(value: u64) -> usize {
    if value < 24 {
        1
    } else if value <= 0xff {
        2
    } else if value <= 0xffff {
        3
    } else if value <= 0xffff_ffff {
        5
    } else {
        9
    }
}

const fn text_equal(a: &str, b: &str) -> bool {
    let aa = a.as_bytes();
    let bb = b.as_bytes();
    if aa.len() != bb.len() {
        return false;
    }
    let mut i = 0;
    while i < aa.len() {
        if aa[i] != bb[i] {
            return false;
        }
        i += 1;
    }
    true
}

const fn key_equal(left: Key, right: Key) -> bool {
    match (left, right) {
        (Key::Unsigned(a), Key::Unsigned(b)) => a == b,
        (Key::Text(a), Key::Text(b)) => text_equal(a, b),
        _ => false,
    }
}

const fn key_order(left: Key, right: Key) -> bool {
    match (left, right) {
        (Key::Unsigned(a), Key::Unsigned(b)) => head_width(a) < head_width(b) || (head_width(a) == head_width(b) && a < b),
        (Key::Unsigned(_), Key::Text(_)) => true,
        (Key::Text(_), Key::Unsigned(_)) => false,
        (Key::Text(a), Key::Text(b)) => {
            let aa = a.as_bytes();
            let bb = b.as_bytes();
            if aa.len() != bb.len() {
                return aa.len() < bb.len();
            }
            let mut i = 0;
            while i < aa.len() {
                if aa[i] != bb[i] {
                    return aa[i] < bb[i];
                }
                i += 1;
            }
            false
        }
    }
}

const fn valid_members(members: &[Member], repr: Repr, mode: Mode) -> bool {
    let mut i = 0;
    while i < members.len() {
        let mut j = 0;
        while j < i {
            if text_equal(members[i].serde_name, members[j].serde_name) {
                return false;
            }
            if matches!(repr, Repr::Map) && key_equal(members[i].key, members[j].key) {
                return false;
            }
            j += 1;
        }
        if i > 0 && matches!(repr, Repr::Map) && matches!(mode, Mode::Canonical) && !key_order(members[i - 1].key, members[i].key)
        {
            return false;
        }
        i += 1;
    }
    true
}

const fn valid_variants(variants: &[Variant]) -> bool {
    let mut i = 0;
    while i < variants.len() {
        if let Layout::Struct(members) = variants[i].payload
            && !valid_members(members, Repr::Array, Mode::Canonical)
        {
            return false;
        }
        let mut j = 0;
        while j < i {
            if variants[i].index == variants[j].index || text_equal(variants[i].serde_name, variants[j].serde_name) {
                return false;
            }
            j += 1;
        }
        i += 1;
    }
    true
}

/// An immutable raw bridge policy, applied recursively.
#[derive(Clone, Copy, Debug)]
pub struct Profile {
    mode: Mode,
    repr: Repr,
    none: NonePolicy,
    layout: &'static Layout,
    explicit_mode: bool,
}

impl Profile {
    /// Select a raw policy without declaring a type-specific layout.
    #[must_use]
    pub const fn new(mode: Mode, repr: Repr, none: NonePolicy) -> Self {
        Self {
            mode,
            repr,
            none,
            layout: &DYNAMIC,
            explicit_mode: true,
        }
    }

    /// Bind a declared layout, returning `None` for inconsistent local metadata.
    #[doc(hidden)]
    #[must_use]
    pub const fn declared(mode: Mode, repr: Repr, none: NonePolicy, layout: &'static Layout) -> Option<Self> {
        if let Layout::Struct(members) = layout
            && !valid_members(members, repr, mode)
        {
            return None;
        }
        if let Layout::Enum(variants) = layout
            && !valid_variants(variants)
        {
            return None;
        }
        Some(Self {
            mode,
            repr,
            none,
            layout,
            explicit_mode: true,
        })
    }

    /// Add immutable metadata to an explicit profile.
    #[doc(hidden)]
    #[must_use]
    pub const fn with_layout(self, layout: &'static Layout) -> Option<Self> {
        Self::declared(self.mode, self.repr, self.none, layout)
    }

    /// The structural metadata selected by this profile.
    #[doc(hidden)]
    #[must_use]
    pub const fn layout(&self) -> &'static Layout {
        self.layout
    }

    pub(crate) const fn inherited(layout: &'static Layout) -> Self {
        Self {
            mode: Mode::Canonical,
            repr: Repr::Array,
            none: NonePolicy::Explicit,
            layout,
            explicit_mode: false,
        }
    }

    pub(crate) const fn with_effective_layout(mut self, layout: &'static Layout) -> Self {
        self.layout = layout;
        self.repr = Repr::Array;
        self
    }

    pub(crate) const fn descend(self, mut child: Self) -> Result<Self, ErrorKind> {
        if matches!(self.mode, Mode::Canonical) && child.explicit_mode && matches!(child.mode, Mode::General) {
            return Err(ErrorKind::ProfileConflict);
        }
        if !child.explicit_mode {
            child.mode = self.mode;
            child.repr = self.repr;
            child.none = self.none;
        } else if matches!(self.mode, Mode::Canonical) {
            child.mode = Mode::Canonical;
        }
        Ok(child)
    }

    pub(crate) fn validate_local(&self, account: &mut crate::frame::Account, offset: Option<usize>) -> Result<(), Error> {
        if self.none == NonePolicy::Omit
            && self.repr == Repr::Array
            && let Layout::Struct(members) = self.layout
        {
            let mut omitted_tail = false;
            for member in *members {
                account.count(1, offset)?;
                let optional = matches!(member.child()().layout(), Layout::Option(_));
                if omitted_tail && !optional {
                    return Err(account.fail(ErrorKind::Shape, offset));
                }
                omitted_tail |= optional;
            }
        }
        Ok(())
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
    /// Maximum deterministic inspection and emission work units, including
    /// declaration validation, member and variant searches in each pass;
    /// in the sink, the entry walk charges one per visited layout and each
    /// map key also charges its encoded length plus one for canonical comparison.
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
    /// An explicitly general child cannot weaken a canonical parent.
    ProfileConflict,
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

macro_rules! scalar_profile {
    ($($ty:ty),+ $(,)?) => {
        $(impl CodecProfile for $ty {
            const PROFILE: Profile = Profile::inherited(&Layout::Scalar);
        })+
    };
}

scalar_profile!(
    bool, u8, u16, u32, u64, u128, usize, i8, i16, i32, i64, i128, isize, f32, f64, str
);

impl CodecProfile for () {
    const PROFILE: Profile = Profile::inherited(&Layout::Unit);
}

fn child<T: CodecProfile + ?Sized>() -> Profile {
    T::PROFILE
}

impl<T: CodecProfile> CodecProfile for Option<T> {
    const PROFILE: Profile = Profile::inherited(&Layout::Option(child::<T>));
}

impl<T: CodecProfile, const N: usize> CodecProfile for [T; N] {
    const PROFILE: Profile = Profile::inherited(&Layout::Sequence(child::<T>));
}

impl<T: CodecProfile> CodecProfile for [T] {
    const PROFILE: Profile = Profile::inherited(&Layout::Sequence(child::<T>));
}

impl<T: CodecProfile> CodecProfile for Vec<T> {
    const PROFILE: Profile = Profile::inherited(&Layout::Sequence(child::<T>));
}

impl<T: CodecProfile + ?Sized> CodecProfile for Box<T> {
    const PROFILE: Profile = T::PROFILE;
}

impl<T: CodecProfile + ?Sized> CodecProfile for &T {
    const PROFILE: Profile = T::PROFILE;
}

impl CodecProfile for String {
    const PROFILE: Profile = Profile::inherited(&Layout::Scalar);
}

/// Canonical encoding requires iteration already to follow encoded-key order;
/// `Ord` alone does not ensure this for text keys of different lengths.
impl<K: CodecProfile + Ord, V: CodecProfile> CodecProfile for std::collections::BTreeMap<K, V> {
    const PROFILE: Profile = Profile::inherited(&Layout::Map {
        key: child::<K>,
        value: child::<V>,
    });
}

macro_rules! tuple_profile {
    ($($ty:ident),+) => {
        impl<$($ty: CodecProfile),+> CodecProfile for ($($ty,)+) {
            const PROFILE: Profile = Profile::inherited(&Layout::Tuple(&[$(child::<$ty>),+]));
        }
    };
}

tuple_profile!(A, B);
tuple_profile!(A, B, C);
tuple_profile!(A, B, C, D);
tuple_profile!(A, B, C, D, E);
tuple_profile!(A, B, C, D, E, F);
tuple_profile!(A, B, C, D, E, F, G);
tuple_profile!(A, B, C, D, E, F, G, H);

impl<R: crate::RefValue> CodecProfile for crate::Ref<R> {
    const PROFILE: Profile = Profile::inherited(&Layout::Scalar);
}
