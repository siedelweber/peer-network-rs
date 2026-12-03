//! Finite field descriptions and checked work for declared documents.

use crate::ResourceFailure;
use crate::internal::budget::AllocationLedger;
use std::fmt;

/// A fixed schema provider could not supply its checked value.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SchemaEvidenceError {
    /// The provider refused its checked schema.
    Provider,
}

impl fmt::Display for SchemaEvidenceError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("fixed schema provider refused")
    }
}
impl std::error::Error for SchemaEvidenceError {}

/// A caller-supplied bound for one structural operation.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct InstanceLimits {
    /// Maximum received input bytes.
    pub input_bytes: usize,
    /// Maximum canonical decoder allocation.
    pub canonical_allocation_bytes: usize,
    /// Maximum retained typed storage, including a shared lease owner.
    pub typed_bytes: usize,
    /// Maximum retained output bytes.
    pub output_bytes: usize,
    /// Maximum writer-frame scratch bytes; for native retention, recipe state and auxiliary workspace.
    pub scratch_bytes: usize,
    /// Maximum field and predicate work; for native retention, copy and recipe work.
    pub validation_work: usize,
    /// Maximum predicate nesting and item depth.
    pub depth: usize,
    /// Bounds for the canonical profile writer used by constructed documents.
    pub codec: pn_cbor_serde::Limits,
}

impl InstanceLimits {
    /// Supply every independent ceiling for one structural operation.
    #[must_use]
    // Justified: callers must name every independent resource ceiling without an implicit default.
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        input_bytes: usize,
        canonical_allocation_bytes: usize,
        typed_bytes: usize,
        output_bytes: usize,
        scratch_bytes: usize,
        validation_work: usize,
        depth: usize,
        codec: pn_cbor_serde::Limits,
    ) -> Self {
        Self {
            input_bytes,
            canonical_allocation_bytes,
            typed_bytes,
            output_bytes,
            scratch_bytes,
            validation_work,
            depth,
            codec,
        }
    }
}

/// The place of a required field in the one-case body.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldPlace {
    /// Unsigned map key.
    Key(u64),
    /// Contiguous position in a declared envelope body array.
    Body(usize),
    /// The entire value at the envelope's body key.
    WholeBody,
}

/// A checked row collection kind admitted by a declaration.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowCollection {
    /// A definite array of rows.
    Arrays,
    /// A canonical definite map of fixed-width byte-string cells.
    Maps,
}

/// One finite row descriptor emitted by a declaration.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowSpec {
    /// The wire collection kind.
    pub collection: RowCollection,
    /// Cell kinds in each row's declared order.
    pub cells: &'static [FieldKind],
}

/// A finite flat sequence descriptor emitted by a declaration.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SequenceSpec {
    /// The fixed-width byte or reference word kind.
    pub cell: FieldKind,
    /// Word kind read from the generated typed wire adapter's kind constant.
    pub wire_cell: FieldKind,
    /// Whether strict ascending payload order is required.
    pub ascending: bool,
    /// Whether duplicate payloads are refused.
    pub distinct: bool,
    /// Whether an empty array is refused.
    pub nonempty: bool,
    /// Label of the authored instance rule.
    pub rule: &'static str,
}

/// The finite scalar vocabulary of one-case declarations.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    /// Inclusive unsigned range.
    Unsigned { min: u64, max: u64 },
    /// Boolean.
    Boolean,
    /// Byte string of exactly this width.
    Bytes { width: usize },
    /// UTF-8 text no longer than this byte count.
    Text { max_bytes: usize },
    /// A known 32-byte reference word.
    Reference,
    /// A finite row collection.
    Rows(&'static RowSpec),
    /// A flat sequence of fixed-width words.
    Sequence(&'static SequenceSpec),
}

/// One required declared field.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldSpec {
    /// Its wire position.
    pub place: FieldPlace,
    /// Its validated value kind.
    pub kind: FieldKind,
}

/// The constant description emitted alongside a private wire and profile.
#[doc(hidden)]
#[derive(Debug)]
pub struct BindingSpec {
    /// Required fields in declaration order.
    pub fields: &'static [FieldSpec],
    /// Predicates in declaration order.
    pub rules: &'static [BodyRule],
    /// Unsigned-key map representation.
    pub repr: pn_cbor_serde::Repr,
}

/// A borrowed, already validated field supplied to a predicate.
#[derive(Clone, Copy, Debug)]
pub enum FieldValue<'a> {
    /// Unsigned scalar.
    Unsigned(u64),
    /// Boolean scalar.
    Boolean(bool),
    /// Borrowed bytes.
    Bytes(&'a [u8]),
    /// Borrowed text.
    Text(&'a str),
    /// Known reference word.
    Reference(&'a [u8; 32]),
}

/// A checked body predicate over named validated fields.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct BodyRule {
    /// Label of the authored predicate.
    pub label: &'static str,
    /// Indices of its fields in declaration order.
    pub fields: &'static [usize],
}

impl fmt::Debug for BodyRule {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("BodyRule")
            .field("label", &self.label)
            .field("fields", &self.fields)
            .finish_non_exhaustive()
    }
}

/// A refusal of bounded predicate execution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PredicateFailure {
    /// Work allowance exhausted or overflowed.
    Work,
    /// Nesting allowance exhausted or overflowed.
    Depth,
    /// Scratch arithmetic, bound or reservation refused.
    Resource(ResourceFailure),
}

/// Work and scratch admission shared by every predicate of one operation.
#[derive(Debug)]
pub struct PredicateWork {
    work: usize,
    limit: usize,
    depth: usize,
    depth_limit: usize,
    scratch_limit: usize,
    scratch_requested: usize,
    ledger: AllocationLedger,
}

impl PredicateWork {
    /// Start one operation's bounded predicate work.
    #[must_use]
    pub const fn new(limit: usize, depth_limit: usize) -> Self {
        Self::with_scratch(limit, depth_limit, 0)
    }

    /// Start one operation with an explicit cumulative scratch allowance.
    #[must_use]
    pub const fn with_scratch(limit: usize, depth_limit: usize, scratch_bytes: usize) -> Self {
        Self {
            work: 0,
            limit,
            depth: 0,
            depth_limit,
            scratch_limit: scratch_bytes,
            scratch_requested: 0,
            ledger: AllocationLedger::new(usize::MAX),
        }
    }

    /// Check the live candidate's required item depth before walking it.
    ///
    /// # Errors
    /// Returns `Limit` when the required depth exceeds the supplied bound.
    #[doc(hidden)]
    pub fn admit_item_depth(&self, required: usize) -> Result<(), ResourceFailure> {
        if required > self.depth_limit {
            Err(ResourceFailure::Limit)
        } else {
            Ok(())
        }
    }

    /// Share the already charged operation's reservation account with publication.
    #[doc(hidden)]
    pub fn ledger(&mut self) -> &mut AllocationLedger {
        &mut self.ledger
    }

    /// Admit a later writer-frame request to the same scratch allowance.
    ///
    /// # Errors
    /// Returns Representation on overflow or Limit when scratch is exhausted.
    #[doc(hidden)]
    pub fn admit_scratch_bytes(&mut self, bytes: usize) -> Result<(), ResourceFailure> {
        let next = self
            .scratch_requested
            .checked_add(bytes)
            .ok_or(ResourceFailure::Representation)?;
        if next > self.scratch_limit {
            return Err(ResourceFailure::Limit);
        }
        self.scratch_requested = next;
        Ok(())
    }

    pub(crate) fn reserve_scratch<T>(&mut self, target: &mut Vec<T>, count: usize) -> Result<(), ResourceFailure> {
        let bytes = count
            .checked_mul(std::mem::size_of::<T>())
            .ok_or(ResourceFailure::Representation)?;
        self.admit_scratch_bytes(bytes)?;
        self.ledger.reserve(target, count)?;
        Ok(())
    }

    /// Debit deterministic inspection work.
    ///
    /// # Errors
    ///
    /// Returns `Work` if the addition overflows or exceeds the allowance.
    pub fn charge(&mut self, work: usize) -> Result<(), PredicateFailure> {
        self.charge_field(work).map_err(|_| PredicateFailure::Work)
    }

    /// Debit field validation before the predicate stage under the same work allowance.
    ///
    /// # Errors
    ///
    /// Returns `Representation` on overflow and `Limit` when the allowance is exhausted.
    #[doc(hidden)]
    pub fn charge_field(&mut self, work: usize) -> Result<(), ResourceFailure> {
        let next = self.work.checked_add(work).ok_or(ResourceFailure::Representation)?;
        if next > self.limit {
            return Err(ResourceFailure::Limit);
        }
        self.work = next;
        Ok(())
    }

    /// Run one nested predicate scope and leave it on either returned result.
    ///
    /// # Errors
    ///
    /// Returns `Depth` when the scope exceeds its allowance, or the visitor's refusal.
    pub fn scoped<T>(&mut self, visit: impl FnOnce(&mut Self) -> Result<T, PredicateFailure>) -> Result<T, PredicateFailure> {
        let next = self.depth.checked_add(1).ok_or(PredicateFailure::Depth)?;
        if next > self.depth_limit {
            return Err(PredicateFailure::Depth);
        }
        self.depth = next;
        let result = visit(self);
        self.depth -= 1;
        result
    }
}

/// Which finite shape test refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ShapeKind {
    /// CBOR kind disagrees with the declaration.
    Type,
    /// Compound has the wrong number of members.
    Count,
    /// A required key is absent.
    MissingKey,
    /// An undeclared key is present.
    UnknownKey,
    /// Unsigned value exceeds its inclusive bounds.
    Range,
    /// Byte string has the wrong width.
    ByteWidth,
    /// Map keys or sequence words are equal or descend in canonical order.
    Order,
    /// A declaration requires at least one sequence word.
    Empty,
    /// UTF-8 text exceeds its bound.
    TextLength,
}

/// A field and optional received-byte offset for a shape refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShapeCause {
    /// Declaration-order field index, absent for a root or undeclared key.
    pub field: Option<usize>,
    /// Received head offset; absent for construction.
    pub offset: Option<usize>,
    /// Refused shape.
    pub kind: ShapeKind,
}

/// A refused row cell or row shape at its received position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowCause {
    /// Declaration-order field index.
    pub field: usize,
    /// Row index in authored order.
    pub row: usize,
    /// Cell index, when the refusal is within a row.
    pub cell: Option<usize>,
    /// Received head offset, absent for a typed candidate.
    pub offset: Option<usize>,
    /// The refused shape.
    pub kind: ShapeKind,
}

/// A row shape or the work needed to establish it refused.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowCheckError {
    /// A row or cell did not match its descriptor.
    Fields(FieldError),
    /// Validation could not finish within admitted resources.
    Resource(ResourceFailure),
}

/// A labelled predicate's refusal location.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuleCause {
    /// Declaration-order rule index.
    pub rule: usize,
    /// Received-byte offset, when available.
    pub offset: Option<usize>,
}

/// Closed causes of the field stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FieldError {
    /// A field's shape or bound refused.
    Shape(ShapeCause),
    /// A row or its cell disagreed with the declared shape.
    Rows(RowCause),
    /// A predicate returned false.
    Rule(RuleCause),
    /// A predicate could not finish within its allowance.
    Predicate {
        /// Declaration-order rule index.
        rule: usize,
        /// Resource exhausted by the callback.
        cause: PredicateFailure,
    },
}

/// Construction refusal before a document escapes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConstructError {
    /// The caller selected a case this one-case declaration does not offer.
    CaseMismatch {
        /// The sole offered case's index.
        selected: usize,
    },
    /// Field or predicate refusal.
    Fields(FieldError),
    /// Resource admission or reservation refusal.
    Resource(ResourceFailure),
}

/// Structural read refusal before a document escapes.
#[derive(Debug)]
#[non_exhaustive]
pub enum StructuralReadError {
    /// The complete input failed canonical validation.
    Canonical(pn_cbor_serde::DecodeError),
    /// Field or predicate refusal.
    Fields(FieldError),
    /// Resource admission or reservation refusal.
    Resource(ResourceFailure),
}

impl From<ResourceFailure> for ConstructError {
    fn from(value: ResourceFailure) -> Self {
        Self::Resource(value)
    }
}

impl From<ResourceFailure> for StructuralReadError {
    fn from(value: ResourceFailure) -> Self {
        Self::Resource(value)
    }
}

impl From<FieldError> for ConstructError {
    fn from(value: FieldError) -> Self {
        Self::Fields(value)
    }
}

impl From<FieldError> for StructuralReadError {
    fn from(value: FieldError) -> Self {
        Self::Fields(value)
    }
}

impl fmt::Display for FieldError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "declared field refusal: {self:?}")
    }
}
impl std::error::Error for FieldError {}

impl fmt::Display for ConstructError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "document construction refusal: {self:?}")
    }
}
impl std::error::Error for ConstructError {}

impl fmt::Display for StructuralReadError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "structural read refusal: {self:?}")
    }
}
impl std::error::Error for StructuralReadError {}
