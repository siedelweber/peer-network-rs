//! Storage quotes, cumulative admission and private staging for a streamed seal.

use core::fmt;
use std::sync::Arc;

use crate::{FieldError, InstanceLimits, ResourceFailure};
#[cfg(any(feature = "naming", test))]
use crate::{RowCause, ShapeCause, ShapeKind};

/// A bounded, allocation-free observation of requested cancellation.
pub trait Cancellation: fmt::Debug {
    /// Return whether the current operation should stop before its next call.
    fn is_cancelled(&self) -> bool;
}

/// All ceilings for one streamed operation, with no implicit defaults.
#[derive(Clone, Copy, Debug)]
pub struct StreamLimits {
    /// Existing structural, codec, typed and scratch ceilings.
    pub instance: InstanceLimits,
    /// Maximum producer work for the whole operation.
    pub producer_work: usize,
    /// Maximum emission and read-back recipe work together.
    pub hash_work: usize,
    /// Maximum quoted and actual storage work together.
    pub storage_work: usize,
    /// Maximum total bytes sent to and read from storage.
    pub io_bytes: usize,
    /// Maximum retained storage capacity, including overlapping staging and snapshot space.
    pub retained_storage_bytes: usize,
}

/// A producer's retained state, ordinary call work and initial temporary workspace quote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceClaim {
    /// Producer and backing-state retention, including allocated capacity.
    pub retained_bytes: usize,
    /// Work admitted before each ordinary source call, including an end probe.
    pub call_work: usize,
    /// Initial peak of concurrently live temporary source workspace.
    pub peak_workspace_bytes: usize,
}

impl SourceClaim {
    const ZERO: Self = Self {
        retained_bytes: 0,
        call_work: 0,
        peak_workspace_bytes: 0,
    };
}

/// A copied, latched resource cause from one source pull.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PermitRefused {
    /// The first refused producer-work or temporary-workspace charge.
    pub cause: ResourceFailure,
}

/// One synchronous pull's allowance against the operation's cumulative account.
/// Only the driver can lend a permit; callers cannot construct or copy one.
/// ```compile_fail,E0451
/// use pn_document::SourcePermit;
/// let _ = SourcePermit {
///     account: unimplemented!(),
///     source_workspace_bytes: unimplemented!(),
///     first_refusal: unimplemented!(),
/// };
/// ```
/// ```compile_fail,E0599
/// use pn_document::SourcePermit;
/// fn duplicate(permit: SourcePermit<'_>) { let _ = permit.clone(); }
/// ```
pub struct SourcePermit<'a> {
    account: &'a mut StreamAccount,
    source_workspace_bytes: &'a mut usize,
    first_refusal: &'a mut Option<ResourceFailure>,
}

impl fmt::Debug for SourcePermit<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("SourcePermit")
            .field("account", &self.account)
            .field("source_workspace_bytes", &self.source_workspace_bytes)
            .field("first_refusal", &self.first_refusal)
            .finish()
    }
}

impl SourcePermit<'_> {
    fn latch(&mut self, cause: ResourceFailure) -> PermitRefused {
        let first = *self.first_refusal.get_or_insert(cause);
        PermitRefused { cause: first }
    }

    /// Charge additional producer work before performing an exceptional branch.
    ///
    /// # Errors
    /// Returns the first resource refusal, including after a later zero charge.
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "SourcePermit::charge_work"
        ),
        ret
    )]
    pub fn charge_work(&mut self, additional: usize) -> Result<(), PermitRefused> {
        if let Some(cause) = *self.first_refusal {
            return Err(PermitRefused { cause });
        }
        StreamAccount::charge(&mut self.account.producer_work, additional, self.account.limits.producer_work)
            .map_err(|cause| self.latch(cause))
    }

    /// Raise the absolute temporary source-workspace high-water before using it.
    ///
    /// # Errors
    /// Returns the first resource refusal without changing the admitted high-water.
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "SourcePermit::require_workspace"
        ),
        ret
    )]
    pub fn require_workspace(&mut self, total_source_bytes: usize) -> Result<(), PermitRefused> {
        if let Some(cause) = *self.first_refusal {
            return Err(PermitRefused { cause });
        }
        if total_source_bytes <= *self.source_workspace_bytes {
            return Ok(());
        }
        // The preceding return leaves total_source_bytes above the charged workspace, so subtraction cannot underflow.
        let delta = total_source_bytes - *self.source_workspace_bytes;
        StreamAccount::charge(
            &mut self.account.scratch_bytes,
            delta,
            self.account.limits.instance.scratch_bytes,
        )
        .map_err(|cause| self.latch(cause))?;
        *self.source_workspace_bytes = total_source_bytes;
        Ok(())
    }
}

/// A Debug-visible typed source whose returned word is checked by its generated driver.
pub trait SequenceSource<const N: usize>: fmt::Debug {
    /// A concrete source refusal; no conversion from `PermitRefused` is required.
    type Error: fmt::Debug;

    /// Return the next word, or None only after the declared count is complete.
    ///
    /// # Errors
    /// Returns the source's own refusal; a permit refusal is independently latched.
    fn next(&mut self, permit: &mut SourcePermit<'_>) -> Result<Option<[u8; N]>, Self::Error>;
}

/// The maximum logical output extent and the caller's nonzero transfer buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StorageRequest {
    /// Maximum complete encoded or native byte extent.
    pub max_extent: usize,
    /// Bytes available to each bounded storage transfer.
    pub transfer_buffer_bytes: usize,
}

/// Work ceiling for one class of storage calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IoCost {
    /// Work reserved once for this class of calls.
    pub fixed_work: usize,
    /// Work charged before each call, including an empty or final probe.
    pub per_call_work: usize,
    /// Work charged before each supplied or received byte.
    pub per_byte_work: usize,
}

/// A store's allocation-free upper quote for one request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StorageQuote {
    /// Retained snapshot handle bytes charged to typed storage.
    pub retained_handle_bytes: usize,
    /// Peak concurrently live adapter workspace bytes.
    pub peak_workspace_bytes: usize,
    /// Retained capacity including staging and snapshot overlap.
    pub retained_capacity_bytes: usize,
    /// Append-call work schedule.
    pub append: IoCost,
    /// Positional read-call work schedule.
    pub read: IoCost,
    /// Work charged before beginning a transaction.
    pub begin_work: usize,
    /// Work charged before consuming freeze.
    pub freeze_work: usize,
    /// Cleanup work reserved independently of any failure.
    pub abort_work: usize,
}

/// A private transaction factory with a bounded, pure quote.
pub trait SealStore {
    /// Maximum work of one allocation-free quote call, charged before that call.
    const QUOTE_WORK: usize;
    /// The store's concrete refusal.
    type Error: fmt::Debug;
    /// Private staging transaction for this store.
    type Transaction: SealTransaction<Error = Self::Error>;

    /// Quote an upper bound without allocation, I/O or stateful reservation.
    fn quote(&self, request: StorageRequest) -> StorageQuote;

    /// Begin private staging with the transport's opaque admission token.
    ///
    /// # Errors
    /// Returns the store's error if private staging cannot begin.
    fn begin(&mut self, admission: StorageAdmission) -> Result<Self::Transaction, Self::Error>;
}

/// A private append transaction whose failure cannot return a sealed product.
pub trait SealTransaction {
    /// The store's concrete refusal.
    type Error: fmt::Debug;
    /// Immutable snapshot returned by a successful consuming freeze.
    type Snapshot: SealedStorage<Error = Self::Error> + Send + Sync + 'static;

    /// Append all supplied bytes in order on success.
    ///
    /// # Errors
    /// Returns the store's error if delivery fails.
    fn append_all(&mut self, bytes: &[u8]) -> Result<(), Self::Error>;

    /// Consume the transaction and return the same immutable staged object.
    ///
    /// # Errors
    /// Returns the store's error if staging cannot be frozen.
    fn freeze(self) -> Result<Self::Snapshot, Self::Error>;

    /// Consume and clean up private staging, preserving any earlier primary failure.
    ///
    /// # Errors
    /// Returns the store's error if cleanup fails.
    fn abort(self) -> Result<(), Self::Error>;
}

/// One immutable object retained by independently readable positions.
/// Zero extent is represented by `len() == 0`; the adapter has no second extent operation.
// Justified: The storage interface fixes one extent method, and an empty check derives from that method.
#[allow(clippy::len_without_is_empty)]
pub trait SealedStorage: Send + Sync + 'static {
    /// The store's concrete refusal.
    type Error: fmt::Debug;

    /// Return the immutable logical extent without I/O.
    fn len(&self) -> u64;

    /// Read at most the supplied buffer length from an absolute offset.
    ///
    /// # Errors
    /// Returns the store's error if verified delivery fails.
    fn read_at(&self, offset: u64, out: &mut [u8]) -> Result<usize, Self::Error>;
}

/// Checked capacity and fixed-work claim issued before private store begin.
///
/// Admission consumes a reservation and issues one move-only token for one begin.
/// ```compile_fail,E0382
/// use pn_document::{Cancellation, SealStore, StorageReservation};
/// fn twice<S: SealStore>(store: &mut S, cancel: &dyn Cancellation, reservation: StorageReservation) {
///     let _ = reservation.admit(store, cancel);
///     let _ = reservation.admit(store, cancel);
/// }
/// ```
#[derive(Debug)]
pub struct StorageReservation {
    request: StorageRequest,
    quote: StorageQuote,
    limits: StreamLimits,
    fixed_storage_work: usize,
    reserved_io_bytes: usize,
}

/// Generated driver's concurrently live memory and declared source count.
#[derive(Clone, Copy, Debug)]
struct DriverResourcePlan {
    count: Option<usize>,
    retained_bytes: usize,
    scratch_bytes: usize,
}

impl DriverResourcePlan {
    const STAGING_ONLY: Self = Self {
        count: None,
        retained_bytes: 0,
        scratch_bytes: 0,
    };
}

/// Move-only proof that a checked account admitted one private store begin.
/// A prepared quote cannot become a token through a public conversion.
/// ```compile_fail,E0277
/// use pn_document::{StorageAdmission, StorageReservation};
/// fn unadmitted(reservation: StorageReservation) {
///     let _ = <StorageAdmission as From<StorageReservation>>::from(reservation);
/// }
/// ```
/// The token's fields are private and it cannot be copied for another begin.
/// ```compile_fail,E0599
/// use pn_document::StorageAdmission;
/// fn twice(admission: StorageAdmission) {
///     let _ = admission.clone();
/// }
/// ```
/// Safe callers cannot construct a token or recover a prepared claim from one.
/// ```compile_fail,E0451
/// use pn_document::StorageAdmission;
/// let _ = StorageAdmission {
///     request: unimplemented!(), quote: unimplemented!(), limits: unimplemented!(),
///     fixed_storage_work: 0, reserved_io_bytes: 0,
/// };
/// ```
/// ```compile_fail,E0599
/// use pn_document::StorageAdmission;
/// let _ = StorageAdmission::default();
/// ```
/// ```compile_fail,E0277
/// use pn_document::{StorageAdmission, StorageReservation};
/// fn recover(admission: StorageAdmission) -> StorageReservation {
///     <StorageReservation as From<StorageAdmission>>::from(admission)
/// }
/// ```
#[derive(Debug)]
pub struct StorageAdmission {
    request: StorageRequest,
    quote: StorageQuote,
    limits: StreamLimits,
    fixed_storage_work: usize,
    reserved_io_bytes: usize,
}

impl StorageAdmission {
    /// The exact request quoted before admission.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "StorageAdmission::request"
        ),
        ret
    )]
    pub fn request(&self) -> StorageRequest {
        self.request
    }

    /// The store's admitted quote.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "StorageAdmission::quote"
        ),
        ret
    )]
    pub fn quote(&self) -> StorageQuote {
        self.quote
    }

    /// The operation's public ceilings.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "StorageAdmission::limits"
        ),
        ret
    )]
    pub fn limits(&self) -> StreamLimits {
        self.limits
    }

    /// Fixed quote, begin, freeze, cleanup, append and read work reserved once.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "StorageAdmission::fixed_storage_work"
        ),
        ret
    )]
    pub fn fixed_storage_work(&self) -> usize {
        self.fixed_storage_work
    }

    /// Emission and read-back byte ceiling reserved once.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "StorageAdmission::reserved_io_bytes"
        ),
        ret
    )]
    pub fn reserved_io_bytes(&self) -> usize {
        self.reserved_io_bytes
    }
}

impl StorageReservation {
    /// Obtain the store's quote only after checking its declared quote cost and each individual ceiling.
    ///
    /// # Errors
    /// Returns Representation for invalid or overflowing requests and quote arithmetic,
    /// or Limit when a supplied ceiling refuses before begin.
    #[tracing::instrument(
        name = "rule:observe:spans",
        skip(store),
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "StorageReservation::prepare",
            store_role = "quote_adapter"
        ),
        ret,
        err(Debug)
    )]
    pub fn prepare<S: SealStore>(store: &S, request: StorageRequest, limits: &StreamLimits) -> Result<Self, ResourceFailure> {
        if request.transfer_buffer_bytes == 0 {
            return Err(ResourceFailure::Representation);
        }
        let _extent = u64::try_from(request.max_extent).map_err(|_| ResourceFailure::Representation)?;
        let reserved_io_bytes = request.max_extent.checked_mul(2).ok_or(ResourceFailure::Representation)?;
        if request.max_extent > limits.instance.output_bytes
            || request.max_extent > limits.instance.codec.bytes
            || reserved_io_bytes > limits.io_bytes
            || S::QUOTE_WORK > limits.storage_work
        {
            return Err(ResourceFailure::Limit);
        }
        let quote = store.quote(request);
        let fixed_storage_work = [
            S::QUOTE_WORK,
            quote.begin_work,
            quote.freeze_work,
            quote.abort_work,
            quote.append.fixed_work,
            quote.read.fixed_work,
        ]
        .into_iter()
        .try_fold(0_usize, |sum, cost| {
            sum.checked_add(cost).ok_or(ResourceFailure::Representation)
        })?;
        let scratch = quote
            .peak_workspace_bytes
            .checked_add(request.transfer_buffer_bytes)
            .ok_or(ResourceFailure::Representation)?;
        if fixed_storage_work > limits.storage_work
            || quote.retained_handle_bytes > limits.instance.typed_bytes
            || scratch > limits.instance.scratch_bytes
            || quote.retained_capacity_bytes > limits.retained_storage_bytes
        {
            return Err(ResourceFailure::Limit);
        }
        Ok(Self {
            request,
            quote,
            limits: *limits,
            fixed_storage_work,
            reserved_io_bytes,
        })
    }

    /// Consume this claim into one cumulatively charged private transaction.
    ///
    /// # Errors
    /// Returns a resource, cancellation or store refusal before a transaction escapes.
    #[tracing::instrument(
        name = "rule:observe:spans",
        skip(store),
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "StorageReservation::admit",
            store_role = "transaction_adapter"
        ),
        ret,
        err(Debug)
    )]
    pub fn admit<'a, S: SealStore>(
        self,
        store: &mut S,
        cancel: &'a dyn Cancellation,
    ) -> Result<PrivateStage<'a, S::Transaction>, StageError<S::Error>> {
        self.admit_with_source(store, cancel, SourceClaim::ZERO, DriverResourcePlan::STAGING_ONLY)
    }

    // The store is a caller-owned adapter; public admit does not require its Debug representation.
    #[tracing::instrument(
        name = "rule:observe:spans",
        skip(store),
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "StorageReservation::admit_with_source",
            store_role = "transaction_adapter"
        ),
        ret,
        err(Debug)
    )]
    fn admit_with_source<'a, S: SealStore>(
        self,
        store: &mut S,
        cancel: &'a dyn Cancellation,
        claim: SourceClaim,
        driver: DriverResourcePlan,
    ) -> Result<PrivateStage<'a, S::Transaction>, StageError<S::Error>> {
        if cancel.is_cancelled() {
            return Err(StageError::Cancelled(None));
        }
        let pulls = driver
            .count
            .map_or(Ok(0), |count| count.checked_add(1).ok_or(ResourceFailure::Representation))
            .map_err(|error| StageError::Resource(error, None))?;
        let minimum_producer_work = pulls
            .checked_mul(claim.call_work)
            .ok_or(StageError::Resource(ResourceFailure::Representation, None))?;
        if minimum_producer_work > self.limits.producer_work {
            return Err(StageError::Resource(ResourceFailure::Limit, None));
        }
        let mut account = StreamAccount::new(self.limits);
        account.reserve(&self).map_err(|error| StageError::Resource(error, None))?;
        account
            .reserve_source(claim, driver)
            .map_err(|error| StageError::Resource(error, None))?;
        let admission = StorageAdmission {
            request: self.request,
            quote: self.quote,
            limits: self.limits,
            fixed_storage_work: self.fixed_storage_work,
            reserved_io_bytes: self.reserved_io_bytes,
        };
        let request = admission.request;
        let quote = admission.quote;
        let transaction = store.begin(admission).map_err(|error| StageError::Store(error, None))?;
        Ok(PrivateStage {
            transaction: Some(transaction),
            request,
            quote,
            account,
            cancel,
            source_workspace_bytes: claim.peak_workspace_bytes,
            source_workspace_floor: claim.peak_workspace_bytes,
            source_call_work: claim.call_work,
            source_count: driver.count,
        })
    }

    /// The exact request quoted before admission.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "StorageReservation::request"
        ),
        ret
    )]
    pub fn request(&self) -> StorageRequest {
        self.request
    }

    /// The admitted adapter quote for later per-call accounting.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "StorageReservation::quote"
        ),
        ret
    )]
    pub fn quote(&self) -> StorageQuote {
        self.quote
    }

    /// Fixed quote, begin, freeze, cleanup, append and read work already reserved.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "StorageReservation::fixed_storage_work"
        ),
        ret
    )]
    pub fn fixed_storage_work(&self) -> usize {
        self.fixed_storage_work
    }

    /// Emission and mandatory read-back byte ceiling already reserved.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "StorageReservation::reserved_io_bytes"
        ),
        ret
    )]
    pub fn reserved_io_bytes(&self) -> usize {
        self.reserved_io_bytes
    }
}

/// A private transaction refusal, retaining any cleanup refusal after the primary cause.
#[doc(hidden)]
#[derive(Debug)]
pub enum StageError<E> {
    /// A ceiling or checked representation refused; the optional store error came from abort.
    Resource(ResourceFailure, Option<E>),
    /// Cancellation was observed; the optional store error came from abort.
    Cancelled(Option<E>),
    /// The store refused begin or append; the optional store error came from abort.
    Store(E, Option<E>),
    /// The transaction already failed and cannot be used again.
    Poisoned,
}

/// Boundary at which a declared seal refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SealPhase {
    /// Before private storage began.
    Admission,
    /// During the zero-based source call, including the final end probe.
    Pull {
        /// Zero-based source call index; count denotes the end probe.
        index: usize,
    },
    /// During encoded delivery.
    Emission,
    /// While consuming private staging.
    Freeze,
    /// While checking the frozen snapshot.
    ReadBack,
}

/// The first cause of a declared seal's refusal.
#[derive(Debug)]
pub enum SealCause<SourceError, StoreError> {
    /// A checked counter or representation refused.
    Resource(ResourceFailure),
    /// The source refused without a latched resource cause.
    Source(SourceError),
    /// Cancellation was observed at a boundary.
    Cancelled,
    /// A store operation refused.
    Store(StoreError),
    /// A declared shape refused.
    Shape(FieldError),
    /// The codec refused a generated event or its profile.
    Codec(pn_cbor_serde::Error),
    /// The frozen or delivered extent disagreed.
    Extent {
        /// Emitted complete extent.
        expected: u64,
        /// Frozen or delivered extent.
        observed: u64,
    },
    /// The frozen-byte recipe disagreed with the emission candidate.
    NameMismatch {
        /// Candidate computed during emission.
        emitted: [u8; 32],
        /// Independent frozen-byte result.
        read_back: [u8; 32],
    },
    /// A reachable adapter violated its positional read contract.
    Protocol,
    /// A driver-owned state was unexpectedly unavailable.
    Internal,
}

/// One terminal seal refusal, retaining a simultaneous source and cleanup error.
#[derive(Debug)]
pub struct SealError<SourceError, StoreError> {
    /// The phase in which the first cause was selected.
    pub phase: SealPhase,
    /// The selected primary cause.
    pub cause: SealCause<SourceError, StoreError>,
    /// A source error returned alongside a latched resource refusal.
    pub secondary_source: Option<SourceError>,
    /// An abort refusal retained without replacing the primary cause.
    pub cleanup: Option<StoreError>,
}

/// A checked source word or end probe under one declared seal.
#[cfg(any(feature = "naming", test))]
pub(crate) type SequencePullResult<const N: usize, SourceError, StoreError> =
    Result<Option<[u8; N]>, SealError<SourceError, StoreError>>;

#[cfg(any(feature = "naming", test))]
#[tracing::instrument(
    name = "rule:observe:spans",
    fields(
        execution_owner = "DOCMODEL",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "sequence_source_next"
    ),
    ret
)]
fn sequence_source_next<const N: usize, P: SequenceSource<N>>(
    source: &mut P,
    permit: &mut SourcePermit<'_>,
    index: usize,
) -> Result<Option<[u8; N]>, P::Error> {
    let _ = index;
    source.next(permit)
}

#[derive(Debug)]
struct StreamAccount {
    limits: StreamLimits,
    output_bytes: usize,
    typed_bytes: usize,
    scratch_bytes: usize,
    storage_work: usize,
    io_bytes: usize,
    reserved_io_bytes: usize,
    retained_storage_bytes: usize,
    producer_work: usize,
    #[cfg(any(feature = "naming", test))]
    validation_work: usize,
    hash_work: usize,
}

impl StreamAccount {
    const fn new(limits: StreamLimits) -> Self {
        Self {
            limits,
            output_bytes: 0,
            typed_bytes: 0,
            scratch_bytes: 0,
            storage_work: 0,
            io_bytes: 0,
            reserved_io_bytes: 0,
            retained_storage_bytes: 0,
            producer_work: 0,
            #[cfg(any(feature = "naming", test))]
            validation_work: 0,
            hash_work: 0,
        }
    }

    fn charge(current: &mut usize, amount: usize, maximum: usize) -> Result<(), ResourceFailure> {
        let next = current.checked_add(amount).ok_or(ResourceFailure::Representation)?;
        if next > maximum {
            return Err(ResourceFailure::Limit);
        }
        *current = next;
        Ok(())
    }

    fn reserve(&mut self, reservation: &StorageReservation) -> Result<(), ResourceFailure> {
        let scratch = reservation
            .quote
            .peak_workspace_bytes
            .checked_add(reservation.request.transfer_buffer_bytes)
            .ok_or(ResourceFailure::Representation)?;
        Self::charge(
            &mut self.storage_work,
            reservation.fixed_storage_work,
            self.limits.storage_work,
        )?;
        Self::charge(
            &mut self.typed_bytes,
            reservation.quote.retained_handle_bytes,
            self.limits.instance.typed_bytes,
        )?;
        Self::charge(&mut self.scratch_bytes, scratch, self.limits.instance.scratch_bytes)?;
        Self::charge(
            &mut self.retained_storage_bytes,
            reservation.quote.retained_capacity_bytes,
            self.limits.retained_storage_bytes,
        )?;
        Self::charge(
            &mut self.reserved_io_bytes,
            reservation.reserved_io_bytes,
            self.limits.io_bytes,
        )
    }

    fn reserve_source(&mut self, claim: SourceClaim, driver: DriverResourcePlan) -> Result<(), ResourceFailure> {
        let retained = claim
            .retained_bytes
            .checked_add(driver.retained_bytes)
            .ok_or(ResourceFailure::Representation)?;
        let scratch = claim
            .peak_workspace_bytes
            .checked_add(driver.scratch_bytes)
            .ok_or(ResourceFailure::Representation)?;
        Self::charge(&mut self.typed_bytes, retained, self.limits.instance.typed_bytes)?;
        Self::charge(&mut self.scratch_bytes, scratch, self.limits.instance.scratch_bytes)
    }

    fn append(&mut self, bytes: usize, quote: IoCost, buffer_size: usize, max_extent: usize) -> Result<(), ResourceFailure> {
        if bytes > buffer_size {
            return Err(ResourceFailure::Limit);
        }
        let per_byte = bytes
            .checked_mul(quote.per_byte_work)
            .ok_or(ResourceFailure::Representation)?;
        let work = quote
            .per_call_work
            .checked_add(per_byte)
            .ok_or(ResourceFailure::Representation)?;
        Self::charge(
            &mut self.output_bytes,
            bytes,
            self.limits.instance.output_bytes.min(max_extent),
        )?;
        Self::charge(&mut self.io_bytes, bytes, self.reserved_io_bytes)?;
        Self::charge(&mut self.storage_work, work, self.limits.storage_work)
    }
}

/// One private, unassociated staging transaction under a single cumulative account.
#[doc(hidden)]
pub struct PrivateStage<'a, T: SealTransaction> {
    transaction: Option<T>,
    request: StorageRequest,
    quote: StorageQuote,
    account: StreamAccount,
    cancel: &'a dyn Cancellation,
    source_workspace_bytes: usize,
    source_workspace_floor: usize,
    source_call_work: usize,
    source_count: Option<usize>,
}

impl<T: SealTransaction> fmt::Debug for PrivateStage<'_, T> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("PrivateStage")
            .field("request", &self.request)
            .field("quote", &self.quote)
            .field("account", &self.account)
            .field("active", &self.transaction.is_some())
            .field("source_workspace_bytes", &self.source_workspace_bytes)
            .field("source_workspace_floor", &self.source_workspace_floor)
            .field("source_call_work", &self.source_call_work)
            .field("source_count", &self.source_count)
            .finish()
    }
}

impl<T: SealTransaction> PrivateStage<'_, T> {
    fn cleanup(&mut self) -> Option<T::Error> {
        self.transaction.take().and_then(|transaction| transaction.abort().err())
    }

    #[cfg(any(feature = "naming", test))]
    fn pull_failure<SourceError>(
        &mut self,
        index: usize,
        cause: SealCause<SourceError, T::Error>,
        secondary_source: Option<SourceError>,
    ) -> SealError<SourceError, T::Error> {
        SealError {
            phase: SealPhase::Pull { index },
            cause,
            secondary_source,
            cleanup: self.cleanup(),
        }
    }

    /// Pull one typed word or the final end probe under the admitted source account.
    ///
    /// # Errors
    /// Returns the first cancellation, resource, source or declared-shape refusal, with cleanup retained.
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "PrivateStage::pull_sequence"
        ),
        ret
    )]
    #[cfg(any(feature = "naming", test))]
    pub(crate) fn pull_sequence<const N: usize, P: SequenceSource<N>>(
        &mut self,
        source: &mut P,
        index: usize,
        field: usize,
        previous: &mut Option<[u8; N]>,
    ) -> SequencePullResult<N, P::Error, T::Error> {
        // A count exists only after source admission; callbacks receive neither the stage nor its account.
        let Some(count) = self.source_count else {
            return Err(self.pull_failure(index, SealCause::Internal, None));
        };
        if self.transaction.is_none() || index > count || self.source_workspace_bytes < self.source_workspace_floor {
            return Err(self.pull_failure(index, SealCause::Internal, None));
        }
        if self.cancel.is_cancelled() {
            return Err(self.pull_failure(index, SealCause::Cancelled, None));
        }
        if let Err(cause) = StreamAccount::charge(
            &mut self.account.producer_work,
            self.source_call_work,
            self.account.limits.producer_work,
        ) {
            return Err(self.pull_failure(index, SealCause::Resource(cause), None));
        }
        let mut first_refusal = None;
        let result = {
            let mut permit = SourcePermit {
                account: &mut self.account,
                source_workspace_bytes: &mut self.source_workspace_bytes,
                first_refusal: &mut first_refusal,
            };
            sequence_source_next(source, &mut permit, index)
        };
        if let Some(cause) = first_refusal {
            return Err(self.pull_failure(index, SealCause::Resource(cause), result.err()));
        }
        let word = match result {
            Ok(word) => word,
            Err(error) => return Err(self.pull_failure(index, SealCause::Source(error), None)),
        };
        if self.cancel.is_cancelled() {
            return Err(self.pull_failure(index, SealCause::Cancelled, None));
        }
        if index == count {
            return match word {
                None => Ok(None),
                Some(_) => Err(self.pull_failure(
                    index,
                    SealCause::Shape(FieldError::Shape(ShapeCause {
                        field: Some(field),
                        offset: None,
                        kind: ShapeKind::Count,
                    })),
                    None,
                )),
            };
        }
        let Some(word) = word else {
            return Err(self.pull_failure(
                index,
                SealCause::Shape(FieldError::Shape(ShapeCause {
                    field: Some(field),
                    offset: None,
                    kind: ShapeKind::Count,
                })),
                None,
            ));
        };
        let comparison = if previous.is_some() {
            match N.checked_add(1) {
                Some(amount) => amount,
                None => return Err(self.pull_failure(index, SealCause::Resource(ResourceFailure::Representation), None)),
            }
        } else {
            0
        };
        let Some(validation) = N.checked_add(1).and_then(|amount| amount.checked_add(comparison)) else {
            return Err(self.pull_failure(index, SealCause::Resource(ResourceFailure::Representation), None));
        };
        if let Err(cause) = StreamAccount::charge(
            &mut self.account.validation_work,
            validation,
            self.account.limits.instance.validation_work,
        ) {
            return Err(self.pull_failure(index, SealCause::Resource(cause), None));
        }
        if previous.as_ref().is_some_and(|prior| prior >= &word) {
            return Err(self.pull_failure(
                index,
                SealCause::Shape(FieldError::Rows(RowCause {
                    field,
                    row: index,
                    cell: Some(0),
                    offset: None,
                    kind: ShapeKind::Order,
                })),
                None,
            ));
        }
        *previous = Some(word);
        Ok(Some(word))
    }

    /// Append one bounded chunk; any refusal aborts this private transaction.
    ///
    /// # Errors
    /// Returns resource, cancellation or store failure with any cleanup failure attached.
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "PrivateStage::append_all"
        ),
        ret,
        err(Debug)
    )]
    pub fn append_all(&mut self, bytes: &[u8]) -> Result<(), StageError<T::Error>> {
        self.append_with_hash(bytes, 0)
    }

    fn append_with_hash(&mut self, bytes: &[u8], hash_work: usize) -> Result<(), StageError<T::Error>> {
        if self.transaction.is_none() {
            return Err(StageError::Poisoned);
        }
        if self.cancel.is_cancelled() {
            return Err(StageError::Cancelled(self.cleanup()));
        }
        let admitted = self.account.append(
            bytes.len(),
            self.quote.append,
            self.request.transfer_buffer_bytes,
            self.request.max_extent,
        );
        if let Err(error) = admitted {
            return Err(StageError::Resource(error, self.cleanup()));
        }
        if let Err(error) = StreamAccount::charge(&mut self.account.hash_work, hash_work, self.account.limits.hash_work) {
            return Err(StageError::Resource(error, self.cleanup()));
        }
        let Some(transaction) = self.transaction.as_mut() else {
            return Err(StageError::Poisoned);
        };
        if let Err(error) = transaction.append_all(bytes) {
            return Err(StageError::Store(error, self.cleanup()));
        }
        if hash_work != 0 && self.cancel.is_cancelled() {
            return Err(StageError::Cancelled(self.cleanup()));
        }
        Ok(())
    }

    /// Abort a still private transaction after a producer or codec failure.
    ///
    /// # Errors
    /// Returns the store's cleanup refusal.
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "PrivateStage::abort"
        ),
        ret,
        err(Debug)
    )]
    pub fn abort(mut self) -> Result<(), T::Error> {
        if let Some(transaction) = self.transaction.take() {
            transaction.abort()
        } else {
            Ok(())
        }
    }
}

/// A shared capability retaining the exact immutable object verified at seal time.
pub struct StoredLease<S: SealedStorage> {
    snapshot: Arc<S>,
    extent: u64,
}

impl<S: SealedStorage> Clone for StoredLease<S> {
    fn clone(&self) -> Self {
        Self {
            snapshot: Arc::clone(&self.snapshot),
            extent: self.extent,
        }
    }
}

impl<S: SealedStorage + fmt::Debug> fmt::Debug for StoredLease<S> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("StoredLease")
            .field("snapshot", &self.snapshot)
            .field("extent", &self.extent)
            .finish()
    }
}

impl<S: SealedStorage + fmt::Debug> StoredLease<S> {
    /// Return the verified extent without storage I/O.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "StoredLease::len"
        ),
        ret
    )]
    pub fn len(&self) -> u64 {
        self.extent
    }

    /// Whether the verified extent is zero.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "StoredLease::is_empty"
        ),
        ret
    )]
    pub fn is_empty(&self) -> bool {
        self.extent == 0
    }
}

#[cfg(feature = "naming")]
mod stream_seal;
#[cfg(feature = "naming")]
pub use stream_seal::{StoredBinding, StoredDoc, seal_flat_sequence};

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[derive(Debug)]
    struct MockSnapshot;

    impl SealedStorage for MockSnapshot {
        type Error = ();

        fn len(&self) -> u64 {
            0
        }

        fn read_at(&self, _offset: u64, _out: &mut [u8]) -> Result<usize, Self::Error> {
            Err(())
        }
    }

    #[derive(Debug, Default)]
    struct StageCounters {
        appends: Cell<usize>,
        aborts: Cell<usize>,
    }

    #[derive(Debug)]
    struct MockTransaction {
        counters: Rc<StageCounters>,
        fail_append: bool,
        fail_abort: bool,
    }

    impl SealTransaction for MockTransaction {
        type Error = ();
        type Snapshot = MockSnapshot;

        fn append_all(&mut self, _bytes: &[u8]) -> Result<(), Self::Error> {
            self.counters.appends.set(self.counters.appends.get() + 1);
            if self.fail_append { Err(()) } else { Ok(()) }
        }

        fn freeze(self) -> Result<Self::Snapshot, Self::Error> {
            Err(())
        }

        fn abort(self) -> Result<(), Self::Error> {
            self.counters.aborts.set(self.counters.aborts.get() + 1);
            if self.fail_abort { Err(()) } else { Ok(()) }
        }
    }

    #[derive(Debug)]
    struct StageStore {
        quote: StorageQuote,
        counters: Rc<StageCounters>,
        quotes: Cell<usize>,
        begins: Cell<usize>,
        fail_append: bool,
        fail_begin: bool,
        fail_abort: bool,
    }

    impl StageStore {
        fn new(fail_append: bool) -> Self {
            Self {
                quote: MockStore::new().quote,
                counters: Rc::new(StageCounters::default()),
                quotes: Cell::new(0),
                begins: Cell::new(0),
                fail_append,
                fail_begin: false,
                fail_abort: false,
            }
        }
    }

    impl SealStore for StageStore {
        const QUOTE_WORK: usize = 2;
        type Error = ();
        type Transaction = MockTransaction;

        fn quote(&self, _request: StorageRequest) -> StorageQuote {
            self.quotes.set(self.quotes.get() + 1);
            self.quote
        }

        fn begin(&mut self, _admission: StorageAdmission) -> Result<Self::Transaction, Self::Error> {
            self.begins.set(self.begins.get() + 1);
            if self.fail_begin {
                return Err(());
            }
            Ok(MockTransaction {
                counters: Rc::clone(&self.counters),
                fail_append: self.fail_append,
                fail_abort: self.fail_abort,
            })
        }
    }

    #[derive(Debug)]
    struct CancelFlag(Cell<bool>);

    impl Cancellation for CancelFlag {
        fn is_cancelled(&self) -> bool {
            self.0.get()
        }
    }

    #[derive(Debug)]
    struct MockStore {
        quote: StorageQuote,
        quote_calls: Cell<usize>,
        begin_calls: Cell<usize>,
    }

    impl MockStore {
        fn new() -> Self {
            Self {
                quote: StorageQuote {
                    retained_handle_bytes: 4,
                    peak_workspace_bytes: 3,
                    retained_capacity_bytes: 12,
                    append: IoCost {
                        fixed_work: 2,
                        per_call_work: 7,
                        per_byte_work: 1,
                    },
                    read: IoCost {
                        fixed_work: 3,
                        per_call_work: 8,
                        per_byte_work: 1,
                    },
                    begin_work: 1,
                    freeze_work: 1,
                    abort_work: 1,
                },
                quote_calls: Cell::new(0),
                begin_calls: Cell::new(0),
            }
        }
    }

    impl SealStore for MockStore {
        const QUOTE_WORK: usize = 2;
        type Error = ();
        type Transaction = MockTransaction;

        fn quote(&self, _request: StorageRequest) -> StorageQuote {
            self.quote_calls.set(self.quote_calls.get() + 1);
            self.quote
        }

        fn begin(&mut self, _admission: StorageAdmission) -> Result<Self::Transaction, Self::Error> {
            self.begin_calls.set(self.begin_calls.get() + 1);
            Err(())
        }
    }

    fn limits() -> StreamLimits {
        StreamLimits {
            instance: InstanceLimits::new(
                0,
                0,
                4,
                10,
                5,
                0,
                1,
                pn_cbor_serde::Limits {
                    bytes: 10,
                    items: 0,
                    depth: 1,
                    scratch: 0,
                    work: 0,
                },
            ),
            producer_work: 0,
            hash_work: 0,
            storage_work: 10,
            io_bytes: 20,
            retained_storage_bytes: 12,
        }
    }

    /// ´test:unit:stream-storage-quote-exact-and-one-below´
    #[test]
    fn stream_storage_quote_exact_and_one_below() {
        let store = MockStore::new();
        let request = StorageRequest {
            max_extent: 10,
            transfer_buffer_bytes: 2,
        };
        let exact = StorageReservation::prepare(&store, request, &limits()).expect("exact quote admission");
        assert_eq!(exact.request(), request);
        assert_eq!(exact.quote(), store.quote);
        assert_eq!(exact.fixed_storage_work(), 10);
        assert_eq!(exact.reserved_io_bytes(), 20);
        assert_eq!(store.quote_calls.get(), 1);
        assert_eq!(store.begin_calls.get(), 0, "admission does not begin staging");

        for short in 0..7 {
            let mut below = limits();
            match short {
                0 => below.instance.output_bytes -= 1,
                1 => below.instance.codec.bytes -= 1,
                2 => below.instance.typed_bytes -= 1,
                3 => below.instance.scratch_bytes -= 1,
                4 => below.storage_work -= 1,
                5 => below.io_bytes -= 1,
                6 => below.retained_storage_bytes -= 1,
                _ => unreachable!("seven resource ceilings"),
            }
            store.quote_calls.set(0);
            assert!(matches!(
                StorageReservation::prepare(&store, request, &below),
                Err(ResourceFailure::Limit)
            ));
            assert_eq!(store.begin_calls.get(), 0, "refusal precedes store begin");
            assert_eq!(
                store.quote_calls.get(),
                usize::from(short >= 2 && short != 5),
                "early ceilings precede quote"
            );
        }
    }

    /// ´test:unit:stream-storage-quote-precheck-and-overflow´
    #[test]
    fn stream_storage_quote_precheck_and_overflow() {
        let mut store = MockStore::new();
        let request = StorageRequest {
            max_extent: 10,
            transfer_buffer_bytes: 2,
        };
        let mut short = limits();
        short.storage_work = 1;
        assert!(matches!(
            StorageReservation::prepare(&store, request, &short),
            Err(ResourceFailure::Limit)
        ));
        assert_eq!(store.quote_calls.get(), 0, "quote work is admitted before quote");
        assert!(matches!(
            StorageReservation::prepare(
                &store,
                StorageRequest {
                    transfer_buffer_bytes: 0,
                    ..request
                },
                &limits()
            ),
            Err(ResourceFailure::Representation)
        ));
        assert!(matches!(
            StorageReservation::prepare(
                &store,
                StorageRequest {
                    max_extent: usize::MAX,
                    ..request
                },
                &limits()
            ),
            Err(ResourceFailure::Representation)
        ));
        assert_eq!(store.quote_calls.get(), 0, "invalid requests precede quote");
        assert_eq!(store.begin_calls.get(), 0, "invalid requests precede begin");

        store.quote.peak_workspace_bytes = usize::MAX;
        assert!(matches!(
            StorageReservation::prepare(&store, request, &limits()),
            Err(ResourceFailure::Representation)
        ));
        store.quote.peak_workspace_bytes = 3;
        store.quote.begin_work = usize::MAX;
        assert!(matches!(
            StorageReservation::prepare(&store, request, &limits()),
            Err(ResourceFailure::Representation)
        ));
        assert_eq!(store.begin_calls.get(), 0, "overflow precedes begin");
    }

    /// ´test:unit:private-stage-delivery-failure-aborts´
    #[test]
    fn private_stage_delivery_failure_aborts() {
        let mut store = StageStore::new(true);
        let mut limits = limits();
        limits.storage_work = 19;
        let request = StorageRequest {
            max_extent: 10,
            transfer_buffer_bytes: 2,
        };
        let reservation = StorageReservation::prepare(&store, request, &limits).expect("quoted claim");
        let cancel = CancelFlag(Cell::new(false));
        let mut stage = reservation.admit(&mut store, &cancel).expect("private begin");
        assert!(matches!(stage.append_all(&[1, 2]), Err(StageError::Store((), None))));
        assert!(matches!(stage.append_all(&[3]), Err(StageError::Poisoned)));
        assert_eq!(store.counters.appends.get(), 1);
        assert_eq!(store.counters.aborts.get(), 1, "failed delivery aborts private staging");
    }

    /// ´test:unit:private-stage-cancellation-before-and-after-begin´
    #[test]
    fn private_stage_cancellation_before_and_after_begin() {
        let mut store = StageStore::new(false);
        let request = StorageRequest {
            max_extent: 10,
            transfer_buffer_bytes: 2,
        };
        let cancel = CancelFlag(Cell::new(true));
        let reservation = StorageReservation::prepare(&store, request, &limits()).expect("quoted claim");
        assert!(matches!(
            reservation.admit(&mut store, &cancel),
            Err(StageError::Cancelled(None))
        ));
        assert_eq!(store.begins.get(), 0, "cancellation precedes begin");
        cancel.0.set(false);
        let reservation = StorageReservation::prepare(&store, request, &limits()).expect("quoted claim");
        let mut stage = reservation.admit(&mut store, &cancel).expect("private begin");
        cancel.0.set(true);
        assert!(matches!(stage.append_all(&[1]), Err(StageError::Cancelled(None))));
        assert_eq!(store.counters.appends.get(), 0, "cancellation precedes append");
        assert_eq!(store.counters.aborts.get(), 1, "cancelled staging is aborted");
    }

    /// ´test:unit:private-stage-cumulative-work-before-append´
    #[test]
    fn private_stage_cumulative_work_before_append() {
        let mut store = StageStore::new(false);
        let mut limits = limits();
        limits.storage_work = 19;
        let request = StorageRequest {
            max_extent: 10,
            transfer_buffer_bytes: 2,
        };
        let cancel = CancelFlag(Cell::new(false));
        let reservation = StorageReservation::prepare(&store, request, &limits).expect("quoted claim");
        let mut stage = reservation.admit(&mut store, &cancel).expect("fixed work admission");
        stage.append_all(&[1, 2]).expect("exact fixed plus one append work");
        assert_eq!(stage.account.storage_work, 19);
        assert_eq!(stage.account.io_bytes, 2);
        assert!(matches!(
            stage.append_all(&[3]),
            Err(StageError::Resource(ResourceFailure::Limit, None))
        ));
        assert_eq!(store.counters.appends.get(), 1, "over-limit append was not delivered");
        assert_eq!(store.counters.aborts.get(), 1, "resource refusal aborts private staging");
    }

    /// ´test:unit:private-stage-begin-and-cleanup-refusals´
    #[test]
    fn private_stage_begin_and_cleanup_refusals() {
        let request = StorageRequest {
            max_extent: 10,
            transfer_buffer_bytes: 2,
        };
        let cancel = CancelFlag(Cell::new(false));
        let mut store = StageStore::new(false);
        store.fail_begin = true;
        let reservation = StorageReservation::prepare(&store, request, &limits()).expect("quoted claim");
        assert!(matches!(
            reservation.admit(&mut store, &cancel),
            Err(StageError::Store((), None))
        ));
        assert_eq!(store.begins.get(), 1);
        assert_eq!(store.counters.aborts.get(), 0, "no transaction exists to abort");

        let mut store = StageStore::new(true);
        store.fail_abort = true;
        let mut bounded = limits();
        bounded.storage_work = 19;
        let reservation = StorageReservation::prepare(&store, request, &bounded).expect("quoted claim");
        let mut stage = reservation.admit(&mut store, &cancel).expect("private begin");
        assert!(matches!(stage.append_all(&[1]), Err(StageError::Store((), Some(())))));
        assert_eq!(
            store.counters.aborts.get(),
            1,
            "cleanup failure is retained beside delivery failure"
        );
    }

    /// ´test:unit:private-stage-transfer-boundary-and-explicit-abort´
    #[test]
    fn private_stage_transfer_boundary_and_explicit_abort() {
        let request = StorageRequest {
            max_extent: 10,
            transfer_buffer_bytes: 2,
        };
        let cancel = CancelFlag(Cell::new(false));
        let mut bounded = limits();
        bounded.storage_work = 19;
        let mut store = StageStore::new(false);
        let reservation = StorageReservation::prepare(&store, request, &bounded).expect("quoted claim");
        let mut stage = reservation.admit(&mut store, &cancel).expect("private begin");
        stage.append_all(&[1, 2]).expect("exact transfer capacity");
        assert_eq!(store.counters.appends.get(), 1);
        stage.abort().expect("explicit abort");
        assert_eq!(store.counters.aborts.get(), 1, "explicit abort consumes the transaction once");

        bounded.storage_work = 20;
        let mut store = StageStore::new(false);
        let reservation = StorageReservation::prepare(&store, request, &bounded).expect("quoted claim");
        let mut stage = reservation.admit(&mut store, &cancel).expect("private begin");
        assert!(matches!(
            stage.append_all(&[1, 2, 3]),
            Err(StageError::Resource(ResourceFailure::Limit, None))
        ));
        assert_eq!(store.counters.appends.get(), 0, "oversize transfer precedes delivery");
        assert_eq!(store.counters.aborts.get(), 1, "oversize transfer aborts once");
        stage.abort().expect("already poisoned abort is idempotent");
        assert_eq!(store.counters.aborts.get(), 1, "no second abort after poisoning");
    }

    fn source_claim() -> SourceClaim {
        SourceClaim {
            retained_bytes: 5,
            call_work: 2,
            peak_workspace_bytes: 3,
        }
    }

    fn driver_plan() -> DriverResourcePlan {
        DriverResourcePlan {
            count: Some(2),
            retained_bytes: 9,
            scratch_bytes: 4,
        }
    }

    fn source_limits() -> StreamLimits {
        let mut bounded = limits();
        bounded.instance.typed_bytes = 18;
        bounded.instance.scratch_bytes = 12;
        bounded.producer_work = 6;
        bounded
    }

    /// ´test:unit:source-claim-admission-exact-and-one-below´
    #[test]
    fn source_claim_admission_exact_and_one_below() {
        let request = StorageRequest {
            max_extent: 10,
            transfer_buffer_bytes: 2,
        };
        let cancel = CancelFlag(Cell::new(false));
        let mut store = StageStore::new(false);
        let reservation = StorageReservation::prepare(&store, request, &source_limits()).expect("quoted claim");
        let mut stage = reservation
            .admit_with_source(&mut store, &cancel, source_claim(), driver_plan())
            .expect("exact source and storage admission");
        assert_eq!(stage.account.typed_bytes, 18);
        assert_eq!(stage.account.scratch_bytes, 12);
        assert_eq!(stage.account.storage_work, 10, "fixed work reserved only once");
        assert_eq!(stage.source_workspace_bytes, 3);
        assert_eq!(store.quotes.get(), 1, "one quote before begin");
        assert_eq!(store.begins.get(), 1);
        let mut first_refusal = None;
        let mut permit = SourcePermit {
            account: &mut stage.account,
            source_workspace_bytes: &mut stage.source_workspace_bytes,
            first_refusal: &mut first_refusal,
        };
        permit
            .require_workspace(3)
            .expect("initial source workspace remains reserved");
        permit
            .charge_work(2)
            .expect("one additional source charge shares the account");
        assert_eq!(stage.account.producer_work, 2);
        assert_eq!(stage.account.scratch_bytes, 12);
        stage.abort().expect("private cleanup");

        for short in 0..3 {
            let mut below = source_limits();
            match short {
                0 => below.instance.typed_bytes -= 1,
                1 => below.instance.scratch_bytes -= 1,
                2 => below.producer_work -= 1,
                _ => unreachable!("three source ceilings"),
            }
            let mut store = StageStore::new(false);
            let reservation = StorageReservation::prepare(&store, request, &below).expect("storage quote fits");
            assert!(matches!(
                reservation.admit_with_source(&mut store, &cancel, source_claim(), driver_plan()),
                Err(StageError::Resource(ResourceFailure::Limit, None))
            ));
            assert_eq!(store.quotes.get(), 1, "source admission does not quote again");
            assert_eq!(store.begins.get(), 0, "source ceiling refuses before begin");
        }
    }

    /// ´test:unit:source-claim-overflow-and-cancellation´
    #[test]
    fn source_claim_overflow_and_cancellation() {
        let request = StorageRequest {
            max_extent: 10,
            transfer_buffer_bytes: 2,
        };
        let cancel = CancelFlag(Cell::new(false));
        let mut store = StageStore::new(false);
        let overflow = DriverResourcePlan {
            count: Some(usize::MAX),
            ..driver_plan()
        };
        let reservation = StorageReservation::prepare(&store, request, &source_limits()).expect("quoted claim");
        assert!(matches!(
            reservation.admit_with_source(&mut store, &cancel, source_claim(), overflow),
            Err(StageError::Resource(ResourceFailure::Representation, None))
        ));
        let overflow = DriverResourcePlan {
            count: Some(usize::MAX / 2),
            ..driver_plan()
        };
        let mut heavy = source_claim();
        heavy.call_work = 3;
        let reservation = StorageReservation::prepare(&store, request, &source_limits()).expect("quoted claim");
        assert!(matches!(
            reservation.admit_with_source(&mut store, &cancel, heavy, overflow),
            Err(StageError::Resource(ResourceFailure::Representation, None))
        ));
        let overflow = DriverResourcePlan {
            retained_bytes: usize::MAX,
            ..driver_plan()
        };
        let reservation = StorageReservation::prepare(&store, request, &source_limits()).expect("quoted claim");
        assert!(matches!(
            reservation.admit_with_source(&mut store, &cancel, source_claim(), overflow),
            Err(StageError::Resource(ResourceFailure::Representation, None))
        ));
        let overflow = DriverResourcePlan {
            scratch_bytes: usize::MAX,
            ..driver_plan()
        };
        let reservation = StorageReservation::prepare(&store, request, &source_limits()).expect("quoted claim");
        assert!(matches!(
            reservation.admit_with_source(&mut store, &cancel, source_claim(), overflow),
            Err(StageError::Resource(ResourceFailure::Representation, None))
        ));
        assert_eq!(store.begins.get(), 0, "overflow precedes begin");
        cancel.0.set(true);
        let reservation = StorageReservation::prepare(&store, request, &source_limits()).expect("quoted claim");
        assert!(matches!(
            reservation.admit_with_source(&mut store, &cancel, source_claim(), driver_plan()),
            Err(StageError::Cancelled(None))
        ));
        assert_eq!(store.begins.get(), 0, "cancellation precedes source admission");
    }

    /// ´test:unit:source-permit-latches-work-and-workspace´
    #[test]
    fn source_permit_latches_work_and_workspace() {
        let mut account = StreamAccount::new(source_limits());
        account.scratch_bytes = 8;
        let mut workspace = 3;
        for _ in 0..3 {
            let mut first_refusal = None;
            let mut permit = SourcePermit {
                account: &mut account,
                source_workspace_bytes: &mut workspace,
                first_refusal: &mut first_refusal,
            };
            permit.charge_work(2).expect("additional work accumulates across pulls");
        }
        assert_eq!(account.producer_work, 6);
        let mut account = StreamAccount::new(source_limits());
        account.scratch_bytes = 8;
        let mut workspace = 3;
        let mut first_refusal = None;
        {
            let mut permit = SourcePermit {
                account: &mut account,
                source_workspace_bytes: &mut workspace,
                first_refusal: &mut first_refusal,
            };
            permit.charge_work(2).expect("first pull work");
            permit.charge_work(4).expect("exact producer work");
            assert_eq!(
                permit.charge_work(1),
                Err(PermitRefused {
                    cause: ResourceFailure::Limit
                })
            );
            assert_eq!(
                permit.charge_work(0),
                Err(PermitRefused {
                    cause: ResourceFailure::Limit
                })
            );
            assert_eq!(
                permit.require_workspace(3),
                Err(PermitRefused {
                    cause: ResourceFailure::Limit
                })
            );
        }
        assert_eq!(account.producer_work, 6, "refused work does not debit");
        assert_eq!(workspace, 3, "latched refusal does not raise workspace");

        let mut first_refusal = None;
        {
            let mut permit = SourcePermit {
                account: &mut account,
                source_workspace_bytes: &mut workspace,
                first_refusal: &mut first_refusal,
            };
            permit.require_workspace(7).expect("exact scratch high-water");
            permit.require_workspace(5).expect("smaller requirement is free");
            assert_eq!(
                permit.require_workspace(8),
                Err(PermitRefused {
                    cause: ResourceFailure::Limit
                })
            );
            assert_eq!(
                permit.charge_work(0),
                Err(PermitRefused {
                    cause: ResourceFailure::Limit
                })
            );
        }
        assert_eq!(account.scratch_bytes, 12, "only the high-water delta was charged");
        assert_eq!(workspace, 7, "refused raise leaves high-water intact");

        let mut overflow = StreamAccount::new(source_limits());
        overflow.scratch_bytes = usize::MAX;
        overflow.limits.instance.scratch_bytes = usize::MAX;
        let mut workspace = 0;
        let mut first_refusal = None;
        let mut permit = SourcePermit {
            account: &mut overflow,
            source_workspace_bytes: &mut workspace,
            first_refusal: &mut first_refusal,
        };
        assert_eq!(
            permit.require_workspace(1),
            Err(PermitRefused {
                cause: ResourceFailure::Representation
            })
        );
        assert_eq!(
            permit.require_workspace(0),
            Err(PermitRefused {
                cause: ResourceFailure::Representation
            })
        );
        assert_eq!(workspace, 0);
    }

    #[derive(Debug)]
    struct IgnoringSource;

    impl SequenceSource<1> for IgnoringSource {
        type Error = ();

        fn next(&mut self, permit: &mut SourcePermit<'_>) -> Result<Option<[u8; 1]>, Self::Error> {
            let _ = permit.charge_work(usize::MAX);
            Ok(Some([7]))
        }
    }

    /// ´test:unit:source-permit-refusal-survives-ignored-result´
    #[test]
    fn source_permit_refusal_survives_ignored_result() {
        let mut account = StreamAccount::new(source_limits());
        let mut workspace = 0;
        let mut first_refusal = None;
        let mut permit = SourcePermit {
            account: &mut account,
            source_workspace_bytes: &mut workspace,
            first_refusal: &mut first_refusal,
        };
        assert_eq!(IgnoringSource.next(&mut permit), Ok(Some([7])));
        assert_eq!(*permit.first_refusal, Some(ResourceFailure::Limit));
        assert_eq!(
            permit.charge_work(0),
            Err(PermitRefused {
                cause: ResourceFailure::Limit
            })
        );
        assert_eq!(account.producer_work, 0, "ignored refusal cannot debit or clear the latch");
    }

    #[derive(Debug)]
    struct PullSource<'a> {
        result: Result<Option<[u8; 1]>, &'static str>,
        extra_work: Option<usize>,
        cancel_on_return: Option<&'a Cell<bool>>,
        calls: Cell<usize>,
    }

    impl SequenceSource<1> for PullSource<'_> {
        type Error = &'static str;

        fn next(&mut self, permit: &mut SourcePermit<'_>) -> Result<Option<[u8; 1]>, Self::Error> {
            self.calls.set(self.calls.get() + 1);
            if let Some(extra) = self.extra_work {
                let _ = permit.charge_work(extra);
            }
            if let Some(cancel) = self.cancel_on_return {
                cancel.set(true);
            }
            self.result
        }
    }

    fn pull_source<'a>(result: Result<Option<[u8; 1]>, &'static str>) -> PullSource<'a> {
        PullSource {
            result,
            extra_work: None,
            cancel_on_return: None,
            calls: Cell::new(0),
        }
    }

    fn pull_limits() -> StreamLimits {
        let mut bounded = limits();
        bounded.instance.typed_bytes = 128;
        bounded.instance.validation_work = 12;
        bounded.producer_work = 12;
        bounded
    }

    fn pull_stage<'a>(
        store: &mut StageStore,
        cancel: &'a CancelFlag,
        bounded: &StreamLimits,
        count: usize,
    ) -> PrivateStage<'a, MockTransaction> {
        let request = StorageRequest {
            max_extent: 10,
            transfer_buffer_bytes: 2,
        };
        let claim = SourceClaim {
            retained_bytes: std::mem::size_of::<PullSource<'_>>(),
            call_work: 2,
            peak_workspace_bytes: 0,
        };
        let driver = DriverResourcePlan {
            count: Some(count),
            retained_bytes: 2,
            scratch_bytes: 0,
        };
        StorageReservation::prepare(store, request, bounded)
            .expect("quoted claim")
            .admit_with_source(store, cancel, claim, driver)
            .expect("source admission")
    }

    /// ´test:unit:sequence-pull-checked-work-and-order´
    #[test]
    fn sequence_pull_checked_work_and_order() {
        let cancel = CancelFlag(Cell::new(false));
        let mut store = StageStore::new(false);
        let mut stage = pull_stage(&mut store, &cancel, &pull_limits(), 2);
        let mut previous = None;
        assert!(matches!(
            stage.pull_sequence(&mut pull_source(Ok(Some([1]))), 0, 0, &mut previous),
            Ok(Some([1]))
        ));
        assert!(matches!(
            stage.pull_sequence(&mut pull_source(Ok(Some([2]))), 1, 0, &mut previous),
            Ok(Some([2]))
        ));
        assert!(matches!(
            stage.pull_sequence(&mut pull_source(Ok(None)), 2, 0, &mut previous),
            Ok(None)
        ));
        assert_eq!(
            stage.account.producer_work, 6,
            "two values and the end probe each pay ordinary work"
        );
        assert_eq!(
            stage.account.validation_work, 6,
            "field, comparison and owned prior-word copy are charged"
        );
        assert_eq!(previous, Some([2]));
        stage.abort().expect("private cleanup");

        for bad in [[1], [0]] {
            let mut store = StageStore::new(false);
            let mut stage = pull_stage(&mut store, &cancel, &pull_limits(), 2);
            let mut previous = Some([1]);
            let error = stage
                .pull_sequence(&mut pull_source(Ok(Some(bad))), 1, 3, &mut previous)
                .expect_err("equal or descending word");
            assert!(matches!(
                error,
                SealError {
                    phase: SealPhase::Pull { index: 1 },
                    cause: SealCause::Shape(FieldError::Rows(RowCause {
                        field: 3,
                        row: 1,
                        cell: Some(0),
                        kind: ShapeKind::Order,
                        ..
                    })),
                    ..
                }
            ));
            assert_eq!(store.counters.aborts.get(), 1, "shape refusal aborts private staging once");
            assert_eq!(previous, Some([1]), "refused word cannot replace the prior word");
        }
        let mut store = StageStore::new(false);
        let mut stage = pull_stage(&mut store, &cancel, &pull_limits(), 3);
        let mut previous = Some([3]);
        let error = stage
            .pull_sequence(&mut pull_source(Ok(Some([2]))), 2, 3, &mut previous)
            .expect_err("third word descends");
        assert!(matches!(
            error.cause,
            SealCause::Shape(FieldError::Rows(RowCause {
                field: 3,
                row: 2,
                cell: Some(0),
                kind: ShapeKind::Order,
                ..
            }))
        ));
    }

    /// ´test:unit:sequence-pull-first-refusal-and-cancellation´
    #[test]
    fn sequence_pull_first_refusal_and_cancellation() {
        let cancel = CancelFlag(Cell::new(false));
        let mut store = StageStore::new(false);
        let mut stage = pull_stage(&mut store, &cancel, &pull_limits(), 1);
        let mut source = pull_source(Err("source failed"));
        source.extra_work = Some(11);
        source.cancel_on_return = Some(&cancel.0);
        let mut previous = None;
        let error = stage
            .pull_sequence(&mut source, 0, 0, &mut previous)
            .expect_err("latched refusal wins");
        assert!(matches!(error.cause, SealCause::Resource(ResourceFailure::Limit)));
        assert_eq!(error.secondary_source, Some("source failed"));
        assert_eq!(source.calls.get(), 1);
        assert_eq!(store.counters.aborts.get(), 1);

        cancel.0.set(false);
        for result in [Ok(Some([7])), Ok(None)] {
            let mut store = StageStore::new(false);
            let mut stage = pull_stage(&mut store, &cancel, &pull_limits(), 1);
            let mut source = pull_source(result);
            source.extra_work = Some(11);
            let error = stage
                .pull_sequence(&mut source, 0, 0, &mut previous)
                .expect_err("ignored refusal discards the returned value or end marker");
            assert!(matches!(error.cause, SealCause::Resource(ResourceFailure::Limit)));
            assert_eq!(previous, None);
            assert_eq!(store.counters.aborts.get(), 1);
        }

        let mut store = StageStore::new(false);
        let mut stage = pull_stage(&mut store, &cancel, &pull_limits(), 1);
        let mut source = pull_source(Err("source failed"));
        source.cancel_on_return = Some(&cancel.0);
        let error = stage
            .pull_sequence(&mut source, 0, 0, &mut previous)
            .expect_err("source error precedes simultaneous cancellation");
        assert!(matches!(error.cause, SealCause::Source("source failed")));
        assert_eq!(error.cleanup, None);
        cancel.0.set(false);

        let mut store = StageStore::new(false);
        store.fail_abort = true;
        let mut stage = pull_stage(&mut store, &cancel, &pull_limits(), 1);
        let error = stage
            .pull_sequence(&mut pull_source(Err("source failed")), 0, 0, &mut previous)
            .expect_err("failed abort is retained beside source refusal");
        assert!(matches!(error.cause, SealCause::Source("source failed")));
        assert_eq!(error.cleanup, Some(()));
        assert_eq!(store.counters.aborts.get(), 1);

        let mut store = StageStore::new(false);
        let mut stage = pull_stage(&mut store, &cancel, &pull_limits(), 1);
        let mut source = pull_source(Ok(Some([1])));
        source.cancel_on_return = Some(&cancel.0);
        let error = stage
            .pull_sequence(&mut source, 0, 0, &mut previous)
            .expect_err("observed cancellation");
        assert!(matches!(error.cause, SealCause::Cancelled));
        assert_eq!(previous, None);

        cancel.0.set(false);
        let mut store = StageStore::new(false);
        let mut stage = pull_stage(&mut store, &cancel, &pull_limits(), 1);
        cancel.0.set(true);
        let mut source = pull_source(Ok(Some([1])));
        let error = stage
            .pull_sequence(&mut source, 0, 0, &mut previous)
            .expect_err("pre-pull cancellation");
        assert!(matches!(error.cause, SealCause::Cancelled));
        assert_eq!(source.calls.get(), 0, "cancellation precedes the source call");
    }

    /// ´test:unit:sequence-pull-work-and-count-boundaries´
    #[test]
    fn sequence_pull_work_and_count_boundaries() {
        let cancel = CancelFlag(Cell::new(false));
        let mut store = StageStore::new(false);
        let request = StorageRequest {
            max_extent: 10,
            transfer_buffer_bytes: 2,
        };
        let mut stage = StorageReservation::prepare(&store, request, &pull_limits())
            .expect("staging quote")
            .admit(&mut store, &cancel)
            .expect("staging-only admission");
        let mut source = pull_source(Ok(Some([1])));
        let error = stage
            .pull_sequence(&mut source, 0, 0, &mut None)
            .expect_err("staging-only admission cannot fund a source pull");
        assert!(matches!(error.cause, SealCause::Internal));
        assert_eq!(source.calls.get(), 0);
        assert_eq!(store.counters.aborts.get(), 1);

        let mut exact = pull_limits();
        exact.producer_work = 4;
        let mut store = StageStore::new(false);
        let mut stage = pull_stage(&mut store, &cancel, &exact, 1);
        let mut source = pull_source(Ok(Some([1])));
        source.extra_work = Some(2);
        let mut previous = None;
        assert!(stage.pull_sequence(&mut source, 0, 0, &mut previous).is_ok());
        let mut end = pull_source(Ok(None));
        let error = stage
            .pull_sequence(&mut end, 1, 0, &mut previous)
            .expect_err("EOF precharge is refused");
        assert!(matches!(error.cause, SealCause::Resource(ResourceFailure::Limit)));
        assert_eq!(end.calls.get(), 0, "precharge precedes the source call");

        let mut below = pull_limits();
        below.instance.validation_work = 1;
        let mut store = StageStore::new(false);
        let mut stage = pull_stage(&mut store, &cancel, &below, 1);
        let error = stage
            .pull_sequence(&mut pull_source(Ok(Some([1]))), 0, 0, &mut None)
            .expect_err("one below field and copy work");
        assert!(matches!(error.cause, SealCause::Resource(ResourceFailure::Limit)));
        assert_eq!(stage.account.validation_work, 0, "refused validation does not debit");
        let mut exact = pull_limits();
        exact.instance.validation_work = 2;
        let mut store = StageStore::new(false);
        let mut stage = pull_stage(&mut store, &cancel, &exact, 1);
        assert!(stage.pull_sequence(&mut pull_source(Ok(Some([1]))), 0, 0, &mut None).is_ok());

        for (index, count, value) in [(0, 1, None), (1, 1, Some([2]))] {
            let mut store = StageStore::new(false);
            let mut stage = pull_stage(&mut store, &cancel, &pull_limits(), count);
            let error = stage
                .pull_sequence(&mut pull_source(Ok(value)), index, 3, &mut None)
                .expect_err("declared count disagrees");
            assert!(matches!(
                error.cause,
                SealCause::Shape(FieldError::Shape(ShapeCause {
                    field: Some(3),
                    kind: ShapeKind::Count,
                    ..
                }))
            ));
        }
    }
}
