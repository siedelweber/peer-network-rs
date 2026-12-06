//! Checked flat-sequence emission and frozen-byte name correspondence.

use super::{
    Cancellation, DriverResourcePlan, PrivateStage, ResourceFailure, SealCause, SealError, SealPhase, SealStore, SealTransaction,
    SealedStorage, SequenceSource, SourceClaim, StageError, StorageRequest, StorageReservation, StoredLease, StreamAccount,
    StreamLimits,
};
use crate::name::{DeclaredNameRole, Name, NameRecipe};
use core::cell::RefCell;
use core::fmt;
use core::marker::PhantomData;
use pn_cbor_serde::{ByteSink, Profile, StreamEncoder, StreamError, StreamFrame, begin_profiled_stream};
use pn_hash::Hasher;
use std::alloc::Layout;
use std::sync::Arc;

const PROFILE_WALK_WORK: usize = 8;
const ROOT_KEY_WORK: usize = 6;

type NameState<R> = <<R as DeclaredNameRole>::Recipe as NameRecipe>::State;
type SnapshotOf<S> = <<S as SealStore>::Transaction as SealTransaction>::Snapshot;
type SealOutcome<B, S, E> = Result<StoredDoc<B, SnapshotOf<S>>, SealError<E, <S as SealStore>::Error>>;

/// A generated, finite declared binding for a checked flat sequence seal.
#[doc(hidden)]
pub trait StoredBinding {
    /// The binding's declared case.
    type Case: Copy + fmt::Debug;
    /// The complete declared stamp.
    type Stamp: Copy + fmt::Debug;
    /// The binding's ordinary complete-byte name role.
    type Role: DeclaredNameRole;
    /// The declared namespace label.
    const NAMESPACE: &'static str;
    /// The complete selected version components.
    const VERSION: [u64; 3];
    /// The generated root codec profile.
    const PROFILE: Profile;
    /// Whether the declared sequence forbids zero words.
    const NONEMPTY: bool;
    /// Whether each word uses the reference event.
    const REFERENCE: bool;
    /// The selected case.
    const CASE: Self::Case;
    /// The complete selected stamp.
    const STAMP: Self::Stamp;
}

/// A declared name and metadata bound to the exact frozen object read back at seal time.
pub struct StoredDoc<B: StoredBinding, S: SealedStorage> {
    lease: StoredLease<S>,
    name: Name<B::Role>,
    case: B::Case,
    stamp: B::Stamp,
    binding: PhantomData<B>,
}

impl<B: StoredBinding, S: SealedStorage + fmt::Debug> fmt::Debug for StoredDoc<B, S> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("StoredDoc")
            .field("lease", &self.lease)
            .field("name", &self.name)
            .field("case", &self.case)
            .field("stamp", &self.stamp)
            .finish()
    }
}

impl<B: StoredBinding, S: SealedStorage + fmt::Debug> StoredDoc<B, S> {
    /// The recomputed complete-byte name.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "StoredDoc::name"
        ),
        ret
    )]
    pub fn name(&self) -> &Name<B::Role> {
        &self.name
    }

    /// The verified frozen extent.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "StoredDoc::len"
        ),
        ret
    )]
    pub fn len(&self) -> u64 {
        self.lease.len()
    }

    /// Whether the verified frozen extent is zero.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "StoredDoc::is_empty"
        ),
        ret
    )]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The binding's selected case.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "StoredDoc::case"
        ),
        ret
    )]
    pub fn case(&self) -> B::Case {
        self.case
    }

    /// The complete selected stamp.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "StoredDoc::stamp"
        ),
        ret
    )]
    pub fn stamp(&self) -> B::Stamp {
        self.stamp
    }

    /// A shared capability retaining the exact verified object without I/O.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "StoredDoc::bytes"
        ),
        ret
    )]
    pub fn bytes(&self) -> StoredLease<S> {
        self.lease.clone()
    }
}

fn refusal<E, F>(phase: SealPhase, cause: SealCause<E, F>) -> SealError<E, F> {
    SealError {
        phase,
        cause,
        secondary_source: None,
        cleanup: None,
    }
}

fn resource<E, F>(phase: SealPhase, error: ResourceFailure) -> SealError<E, F> {
    refusal(phase, SealCause::Resource(error))
}

fn stage_refusal<E, F>(phase: SealPhase, error: StageError<F>) -> SealError<E, F> {
    let (cause, cleanup) = match error {
        StageError::Resource(error, cleanup) => (SealCause::Resource(error), cleanup),
        StageError::Cancelled(cleanup) => (SealCause::Cancelled, cleanup),
        StageError::Store(error, cleanup) => (SealCause::Store(error), cleanup),
        StageError::Poisoned => (SealCause::Internal, None),
    };
    SealError {
        phase,
        cause,
        secondary_source: None,
        cleanup,
    }
}

fn codec_refusal<E, F>(phase: SealPhase, error: StreamError<SealError<E, F>>) -> SealError<E, F> {
    match error {
        StreamError::Codec(error) => refusal(phase, SealCause::Codec(error)),
        StreamError::Sink(error) => error,
        StreamError::Latched => refusal(phase, SealCause::Internal),
    }
}

fn checked_add(left: usize, right: usize) -> Result<usize, ResourceFailure> {
    left.checked_add(right).ok_or(ResourceFailure::Representation)
}

fn checked_mul(left: usize, right: usize) -> Result<usize, ResourceFailure> {
    left.checked_mul(right).ok_or(ResourceFailure::Representation)
}

fn transfers(length: usize, buffer: usize) -> Result<usize, ResourceFailure> {
    checked_add(length / buffer, usize::from(!length.is_multiple_of(buffer)))
}

fn owner_bytes<S: SealedStorage, B: StoredBinding>() -> Result<usize, ResourceFailure> {
    let counts = Layout::new::<usize>()
        .extend(Layout::new::<usize>())
        .map_err(|_| ResourceFailure::Representation)?
        .0;
    let owner = counts
        .extend(Layout::new::<S>())
        .map_err(|_| ResourceFailure::Representation)?
        .0
        .pad_to_align()
        .size();
    checked_add(owner, core::mem::size_of::<StoredDoc<B, S>>())
}

struct Plan {
    extent: usize,
    append_calls: usize,
}

fn plan<const N: usize, B: StoredBinding>(count: usize, buffer: usize, limits: &StreamLimits) -> Result<Plan, ResourceFailure> {
    if buffer == 0 {
        return Err(ResourceFailure::Representation);
    }
    let count_word = u64::try_from(count).map_err(|_| ResourceFailure::Representation)?;
    let namespace_len = B::NAMESPACE.len();
    let namespace_word = u64::try_from(namespace_len).map_err(|_| ResourceFailure::Representation)?;
    let width_word = u64::try_from(N).map_err(|_| ResourceFailure::Representation)?;
    let namespace_head = super::super::head_width(namespace_word);
    let body_head = super::super::head_width(count_word);
    let word_head = super::super::head_width(width_word);
    let version_heads = B::VERSION
        .iter()
        .try_fold(0usize, |total, value| checked_add(total, super::super::head_width(*value)))?;
    let per_word = checked_add(word_head, N)?;
    let fixed = checked_add(checked_add(checked_add(5, namespace_head)?, namespace_len)?, version_heads)?;
    let fixed = checked_add(fixed, body_head)?;
    let extent = checked_add(fixed, checked_mul(count, per_word)?)?;
    let items = checked_add(10, count)?;
    let validation = checked_add(
        checked_mul(count, checked_add(N, 1)?)?,
        checked_mul(count.saturating_sub(1), checked_add(N, 1)?)?,
    )?;
    let codec_work = checked_add(checked_add(extent, items)?, checked_add(PROFILE_WALK_WORK, ROOT_KEY_WORK)?)?;
    let hash_one = checked_add(
        checked_mul(extent, <B::Role as DeclaredNameRole>::Recipe::WORK_PER_BYTE)?,
        <B::Role as DeclaredNameRole>::Recipe::FIXED_WORK,
    )?;
    let hash_both = checked_mul(2, hash_one)?;
    if extent > limits.instance.output_bytes
        || extent > limits.instance.codec.bytes
        || items > limits.instance.codec.items
        || codec_work > limits.instance.codec.work
        || validation > limits.instance.validation_work
        || hash_both > limits.hash_work
        || limits.instance.depth < 3
        || limits.instance.codec.depth < 3
        || limits.instance.codec.scratch < 3
    {
        return Err(ResourceFailure::Limit);
    }
    let mut calls = checked_add(5, transfers(namespace_head, buffer)?)?;
    calls = checked_add(calls, transfers(namespace_len, buffer)?)?;
    calls = checked_add(calls, transfers(body_head, buffer)?)?;
    for value in B::VERSION {
        calls = checked_add(calls, transfers(super::super::head_width(value), buffer)?)?;
    }
    let word_calls = checked_add(transfers(word_head, buffer)?, transfers(N, buffer)?)?;
    calls = checked_add(calls, checked_mul(count, word_calls)?)?;
    Ok(Plan {
        extent,
        append_calls: calls,
    })
}

// The driver alone owns this cell, installs stage and hasher before emission, ends each borrow before another event or pull, and gives no callback the cell.
struct EmissionCell<'a, T: SealTransaction, R: DeclaredNameRole> {
    stage: Option<PrivateStage<'a, T>>,
    hash: Option<NameState<R>>,
}

struct StageSink<'c, 'a, T: SealTransaction, R: DeclaredNameRole, E> {
    cell: &'c RefCell<EmissionCell<'a, T, R>>,
    buffer: usize,
    source: PhantomData<E>,
}

impl<T: SealTransaction, R: DeclaredNameRole, E> fmt::Debug for StageSink<'_, '_, T, R, E> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("StageSink").field("buffer", &self.buffer).finish()
    }
}

impl<T: SealTransaction, R: DeclaredNameRole, E: fmt::Debug> ByteSink for StageSink<'_, '_, T, R, E> {
    type Error = SealError<E, T::Error>;

    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "StageSink::append_all"
        ),
        ret,
        err(Debug)
    )]
    fn append_all(&mut self, bytes: &[u8]) -> Result<(), Self::Error> {
        for chunk in bytes.chunks(self.buffer) {
            let hash_work = checked_mul(chunk.len(), R::Recipe::WORK_PER_BYTE)
                .map_err(|error| abort_cell(self.cell, resource(SealPhase::Emission, error)))?;
            let mut cell = self
                .cell
                .try_borrow_mut()
                .map_err(|_| refusal(SealPhase::Emission, SealCause::Internal))?;
            let EmissionCell { stage, hash } = &mut *cell;
            let stage = stage
                .as_mut()
                .ok_or_else(|| refusal(SealPhase::Emission, SealCause::Internal))?;
            let hash = hash
                .as_mut()
                .ok_or_else(|| refusal(SealPhase::Emission, SealCause::Internal))?;
            stage
                .append_with_hash(chunk, hash_work)
                .map_err(|error| stage_refusal(SealPhase::Emission, error))?;
            if hash_work == 0 && stage.cancel.is_cancelled() {
                return Err(stage_refusal(SealPhase::Emission, StageError::Cancelled(stage.cleanup())));
            }
            hash.write(chunk);
        }
        Ok(())
    }
}

fn storage_work(plan: &Plan, quote: super::StorageQuote, buffer: usize, fixed: usize) -> Result<usize, ResourceFailure> {
    let read_calls = transfers(plan.extent, buffer)?;
    let append = checked_add(
        checked_mul(plan.append_calls, quote.append.per_call_work)?,
        checked_mul(plan.extent, quote.append.per_byte_work)?,
    )?;
    let read = checked_add(
        checked_mul(read_calls, quote.read.per_call_work)?,
        checked_mul(plan.extent, quote.read.per_byte_work)?,
    )?;
    checked_add(checked_add(fixed, append)?, read)
}

fn abort_cell<R: DeclaredNameRole, E, T: SealTransaction>(
    cell: &RefCell<EmissionCell<'_, T, R>>,
    mut error: SealError<E, T::Error>,
) -> SealError<E, T::Error> {
    match cell.try_borrow_mut() {
        Ok(mut cell) => {
            if let Some(stage) = cell.stage.take()
                && let Err(cleanup) = stage.abort()
                && error.cleanup.is_none()
            {
                error.cleanup = Some(cleanup);
            }
        }
        Err(_) => {
            error.cause = SealCause::Internal;
        }
    }
    error
}

fn event<R: DeclaredNameRole, E: fmt::Debug, T: SealTransaction, F>(
    encoder: &mut StreamEncoder<'_, StageSink<'_, '_, T, R, E>>,
    cell: &RefCell<EmissionCell<'_, T, R>>,
    action: F,
) -> Result<(), SealError<E, T::Error>>
where
    F: FnOnce(&mut StreamEncoder<'_, StageSink<'_, '_, T, R, E>>) -> Result<(), StreamError<SealError<E, T::Error>>>,
{
    action(encoder).map_err(|error| abort_cell(cell, codec_refusal(SealPhase::Emission, error)))
}

fn end_event<R: DeclaredNameRole, E: fmt::Debug, T: SealTransaction>(
    encoder: &mut StreamEncoder<'_, StageSink<'_, '_, T, R, E>>,
    cell: &RefCell<EmissionCell<'_, T, R>>,
) -> Result<(), SealError<E, T::Error>> {
    encoder
        .end()
        .map_err(|error| abort_cell(cell, codec_refusal(SealPhase::Emission, error)))
}

struct Prepared {
    plan: Plan,
    reservation: StorageReservation,
    transfer: Vec<u8>,
    driver: DriverResourcePlan,
}

fn prepare<const N: usize, B, P, S>(
    count: usize,
    buffer: usize,
    store: &S,
    limits: &StreamLimits,
) -> Result<Prepared, SealError<P::Error, S::Error>>
where
    B: StoredBinding,
    P: SequenceSource<N>,
    S: SealStore,
{
    let phase = SealPhase::Admission;
    let plan = plan::<N, B>(count, buffer, limits).map_err(|error| resource(phase, error))?;
    let request = StorageRequest {
        max_extent: plan.extent,
        transfer_buffer_bytes: buffer,
    };
    let reservation = StorageReservation::prepare(store, request, limits).map_err(|error| resource(phase, error))?;
    let minimum_storage = storage_work(&plan, reservation.quote(), buffer, reservation.fixed_storage_work())
        .map_err(|error| resource(phase, error))?;
    if minimum_storage > limits.storage_work {
        return Err(resource(phase, ResourceFailure::Limit));
    }
    let mut transfer = Vec::new();
    transfer
        .try_reserve_exact(buffer)
        .map_err(|_| resource(phase, ResourceFailure::Allocation))?;
    let transfer_spare = transfer
        .capacity()
        .checked_sub(buffer)
        .ok_or_else(|| resource(phase, ResourceFailure::Representation))?;
    transfer.resize(buffer, 0);
    let retained = owner_bytes::<<S::Transaction as SealTransaction>::Snapshot, B>().map_err(|error| resource(phase, error))?;
    let words = checked_mul(N, 2).map_err(|error| resource(phase, error))?;
    let resident_scratch = [
        checked_mul(core::mem::size_of::<NameState<B::Role>>(), 2).map_err(|error| resource(phase, error))?,
        core::mem::size_of::<RefCell<EmissionCell<'_, S::Transaction, B::Role>>>(),
        core::mem::size_of::<StageSink<'_, '_, S::Transaction, B::Role, P::Error>>(),
        core::mem::size_of::<Vec<u8>>(),
        <B::Role as DeclaredNameRole>::Recipe::AUXILIARY_BYTES,
    ]
    .into_iter()
    .try_fold(0usize, checked_add)
    .map_err(|error| resource(phase, error))?;
    let scratch = checked_add(core::mem::size_of::<[StreamFrame; 3]>(), core::mem::size_of::<[u8; 6]>())
        .and_then(|amount| checked_add(amount, words))
        .and_then(|amount| checked_add(amount, resident_scratch))
        .and_then(|amount| checked_add(amount, transfer_spare))
        .map_err(|error| resource(phase, error))?;
    Ok(Prepared {
        plan,
        reservation,
        transfer,
        driver: DriverResourcePlan {
            count: Some(count),
            retained_bytes: retained,
            scratch_bytes: scratch,
        },
    })
}

fn emit<const N: usize, B, P, T>(
    encoder: &mut StreamEncoder<'_, StageSink<'_, '_, T, B::Role, P::Error>>,
    cell: &RefCell<EmissionCell<'_, T, B::Role>>,
    source: &mut P,
    count: usize,
) -> Result<(), SealError<P::Error, T::Error>>
where
    B: StoredBinding,
    P: SequenceSource<N>,
    T: SealTransaction,
{
    event(encoder, cell, |writer| writer.begin_map(3))?;
    event(encoder, cell, |writer| writer.unsigned(0))?;
    event(encoder, cell, |writer| writer.text(B::NAMESPACE))?;
    event(encoder, cell, |writer| writer.unsigned(1))?;
    event(encoder, cell, |writer| writer.begin_array(3))?;
    for value in B::VERSION {
        event(encoder, cell, |writer| writer.unsigned(value))?;
    }
    end_event(encoder, cell)?;
    event(encoder, cell, |writer| writer.unsigned(2))?;
    event(encoder, cell, |writer| writer.begin_array(count))?;
    let mut previous = None;
    for index in 0..=count {
        let word = {
            let mut context = cell
                .try_borrow_mut()
                .map_err(|_| abort_cell(cell, refusal(SealPhase::Pull { index }, SealCause::Internal)))?;
            let stage = context
                .stage
                .as_mut()
                .ok_or_else(|| refusal(SealPhase::Pull { index }, SealCause::Internal))?;
            stage.pull_sequence(source, index, 0, &mut previous)
        }?;
        if let Some(word) = word {
            if B::REFERENCE {
                if N != 32 {
                    return Err(abort_cell(cell, refusal(SealPhase::Pull { index }, SealCause::Internal)));
                }
                let mut reference = [0; 32];
                reference.copy_from_slice(&word);
                event(encoder, cell, |writer| writer.reference_word(&reference))?;
            } else {
                event(encoder, cell, |writer| writer.bytes(&word))?;
            }
        }
    }
    end_event(encoder, cell)?;
    end_event(encoder, cell)
}

#[tracing::instrument(
    name = "rule:observe:spans",
    fields(
        execution_owner = "DOCMODEL",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "read_back_frozen"
    ),
    ret,
    err(Debug)
)]
fn read_back_frozen<R: DeclaredNameRole, E, T>(
    snapshot: &T::Snapshot,
    stage: &mut PrivateStage<'_, T>,
    transfer: &mut [u8],
    extent: usize,
    limits: StreamLimits,
    cancel: &dyn Cancellation,
) -> Result<[u8; 32], SealError<E, T::Error>>
where
    E: fmt::Debug,
    T: SealTransaction + fmt::Debug,
    T::Snapshot: fmt::Debug,
{
    let phase = SealPhase::ReadBack;
    let expected = u64::try_from(extent).map_err(|_| resource(phase, ResourceFailure::Representation))?;
    let observed = snapshot.len();
    if observed != expected {
        return Err(refusal(phase, SealCause::Extent { expected, observed }));
    }
    StreamAccount::charge(&mut stage.account.hash_work, R::Recipe::FIXED_WORK, limits.hash_work)
        .map_err(|error| resource(phase, error))?;
    let mut fresh = R::Recipe::start();
    let mut offset = 0usize;
    while offset < extent {
        if cancel.is_cancelled() {
            return Err(refusal(phase, SealCause::Cancelled));
        }
        // The loop guard has offset < extent, so this subtraction stays within the admitted extent.
        let requested = (extent - offset).min(transfer.len());
        let work = checked_add(
            stage.quote.read.per_call_work,
            checked_mul(requested, stage.quote.read.per_byte_work).map_err(|error| resource(phase, error))?,
        )
        .map_err(|error| resource(phase, error))?;
        StreamAccount::charge(&mut stage.account.storage_work, work, limits.storage_work)
            .map_err(|error| resource(phase, error))?;
        let requested_hash = checked_mul(requested, R::Recipe::WORK_PER_BYTE).map_err(|error| resource(phase, error))?;
        let hash_upper = checked_add(stage.account.hash_work, requested_hash).map_err(|error| resource(phase, error))?;
        if hash_upper > limits.hash_work {
            return Err(resource(phase, ResourceFailure::Limit));
        }
        let received = snapshot
            .read_at(
                u64::try_from(offset).map_err(|_| resource(phase, ResourceFailure::Representation))?,
                &mut transfer[..requested],
            )
            .map_err(|error| refusal(phase, SealCause::Store(error)))?;
        if received > requested {
            return Err(refusal(phase, SealCause::Protocol));
        }
        if received == 0 {
            return Err(refusal(
                phase,
                SealCause::Extent {
                    expected,
                    observed: u64::try_from(offset).unwrap_or(expected),
                },
            ));
        }
        if cancel.is_cancelled() {
            return Err(refusal(phase, SealCause::Cancelled));
        }
        StreamAccount::charge(&mut stage.account.io_bytes, received, stage.account.reserved_io_bytes)
            .map_err(|error| resource(phase, error))?;
        StreamAccount::charge(
            &mut stage.account.hash_work,
            checked_mul(received, R::Recipe::WORK_PER_BYTE).map_err(|error| resource(phase, error))?,
            limits.hash_work,
        )
        .map_err(|error| resource(phase, error))?;
        fresh.write(&transfer[..received]);
        // The refusal above has received <= requested, and requested <= extent - offset, so the new offset is at most extent.
        offset += received;
    }
    if cancel.is_cancelled() {
        return Err(refusal(phase, SealCause::Cancelled));
    }
    Ok(fresh.finish())
}

fn accept_frozen<B, E, T>(
    mut context: EmissionCell<'_, T, B::Role>,
    mut transfer: Vec<u8>,
    extent: usize,
    limits: StreamLimits,
    cancel: &dyn Cancellation,
) -> Result<StoredDoc<B, T::Snapshot>, SealError<E, T::Error>>
where
    B: StoredBinding,
    E: fmt::Debug,
    T: SealTransaction + fmt::Debug,
    T::Snapshot: fmt::Debug,
{
    let mut stage = context
        .stage
        .take()
        .ok_or_else(|| refusal(SealPhase::Freeze, SealCause::Internal))?;
    let Some(hash) = context.hash.take() else {
        return Err(SealError {
            phase: SealPhase::Freeze,
            cause: SealCause::Internal,
            secondary_source: None,
            cleanup: stage.cleanup(),
        });
    };
    let emitted = hash.finish();
    if cancel.is_cancelled() {
        return Err(stage_refusal(SealPhase::Freeze, StageError::Cancelled(stage.cleanup())));
    }
    let transaction = stage
        .transaction
        .take()
        .ok_or_else(|| refusal(SealPhase::Freeze, SealCause::Internal))?;
    let snapshot = transaction
        .freeze()
        .map_err(|error| refusal(SealPhase::Freeze, SealCause::Store(error)))?;
    if cancel.is_cancelled() {
        return Err(refusal(SealPhase::ReadBack, SealCause::Cancelled));
    }
    let emitted_extent = u64::try_from(extent).map_err(|_| resource(SealPhase::ReadBack, ResourceFailure::Representation))?;
    let read_back = read_back_frozen::<B::Role, E, T>(&snapshot, &mut stage, &mut transfer, extent, limits, cancel)?;
    if read_back != emitted {
        return Err(refusal(SealPhase::ReadBack, SealCause::NameMismatch { emitted, read_back }));
    }
    Ok(StoredDoc {
        lease: StoredLease {
            snapshot: Arc::new(snapshot),
            extent: emitted_extent,
        },
        name: Name::from_bytes(read_back),
        case: B::CASE,
        stamp: B::STAMP,
        binding: PhantomData,
    })
}

/// Seal one generated flat sequence through a single encoder and independent frozen-byte recomputation.
///
/// # Errors
/// Returns the first admission, pull, codec, delivery, freeze or read-back refusal.
#[doc(hidden)]
#[tracing::instrument(
    name = "rule:observe:spans",
    fields(
        execution_owner = "DOCMODEL",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "seal_flat_sequence"
    ),
    ret,
    err(Debug)
)]
pub fn seal_flat_sequence<const N: usize, B, P, S>(
    source: &mut P,
    count: usize,
    claim: SourceClaim,
    transfer_buffer_bytes: usize,
    store: &mut S,
    limits: StreamLimits,
    cancel: &dyn Cancellation,
) -> SealOutcome<B, S, P::Error>
where
    B: StoredBinding,
    P: SequenceSource<N>,
    S: SealStore + fmt::Debug,
    S::Transaction: fmt::Debug,
    <S::Transaction as SealTransaction>::Snapshot: fmt::Debug,
{
    let admission = SealPhase::Admission;
    if cancel.is_cancelled() {
        return Err(refusal(admission, SealCause::Cancelled));
    }
    if B::NONEMPTY && count == 0 {
        return Err(refusal(
            admission,
            SealCause::Shape(crate::FieldError::Rows(crate::RowCause {
                field: 0,
                row: 0,
                cell: None,
                offset: None,
                kind: crate::ShapeKind::Empty,
            })),
        ));
    }
    let Prepared {
        plan,
        reservation,
        transfer,
        driver,
    } = prepare::<N, B, P, S>(count, transfer_buffer_bytes, store, &limits)?;
    let mut frames = [StreamFrame::empty(); 3];
    let mut keys = [0u8; 6];
    let cell = RefCell::new(EmissionCell::<S::Transaction, B::Role> { stage: None, hash: None });
    let emitted_bytes = {
        let mut sink = StageSink::<_, B::Role, P::Error> {
            cell: &cell,
            buffer: transfer_buffer_bytes,
            source: PhantomData,
        };
        let mut encoder = begin_profiled_stream(&mut sink, &B::PROFILE, &mut frames, &mut keys, limits.instance.codec)
            .map_err(|error| codec_refusal(admission, error))?;
        let mut stage = reservation
            .admit_with_source(store, cancel, claim, driver)
            .map_err(|error| stage_refusal(admission, error))?;
        if let Err(error) = StreamAccount::charge(
            &mut stage.account.hash_work,
            <B::Role as DeclaredNameRole>::Recipe::FIXED_WORK,
            limits.hash_work,
        ) {
            return Err(SealError {
                phase: admission,
                cause: SealCause::Resource(error),
                secondary_source: None,
                cleanup: stage.cleanup(),
            });
        }
        {
            let mut context = cell.try_borrow_mut().map_err(|_| SealError {
                phase: admission,
                cause: SealCause::Internal,
                secondary_source: None,
                cleanup: stage.cleanup(),
            })?;
            context.stage = Some(stage);
            context.hash = Some(<B::Role as DeclaredNameRole>::Recipe::start());
        }
        emit::<N, B, P, S::Transaction>(&mut encoder, &cell, source, count)?;
        encoder
            .finish()
            .map_err(|error| abort_cell(&cell, codec_refusal(SealPhase::Emission, error)))?
            .bytes()
    };
    if emitted_bytes != plan.extent {
        return Err(abort_cell(&cell, refusal(SealPhase::Emission, SealCause::Internal)));
    }
    accept_frozen::<B, P::Error, S::Transaction>(cell.into_inner(), transfer, plan.extent, limits, cancel)
}
