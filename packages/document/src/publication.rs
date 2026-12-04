//! Precharged storage and one retained byte publication.

mod storage;
pub use storage::{
    Cancellation, IoCost, PermitRefused, PrivateStage, SealCause, SealError, SealPhase, SealStore, SealTransaction,
    SealedStorage, SequenceSource, SourceClaim, SourcePermit, StageError, StorageAdmission, StorageQuote, StorageRequest,
    StorageReservation, StoredLease, StreamLimits,
};
#[cfg(feature = "naming")]
pub use storage::{StoredBinding, StoredDoc, seal_flat_sequence};

use crate::ResourceFailure;
use crate::binding::InstanceLimits;
use crate::internal::budget::AllocationLedger;
#[cfg(feature = "hash-protocol")]
use crate::name::{Name, NameRecipe, NativeNameRole, native_word};
use pn_cbor_serde::Frame;
use std::alloc::Layout;
use std::convert::Infallible;
use std::fmt;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex, Once, OnceLock, PoisonError};

/// A complete immutable byte lease that may outlive its document.
#[derive(Clone)]
pub struct ByteLease(Arc<Vec<u8>>);

#[cfg(all(test, feature = "naming"))]
impl ByteLease {
    pub(crate) fn for_test(bytes: Vec<u8>) -> Self {
        Self(Arc::new(bytes))
    }
}

impl AsRef<[u8]> for ByteLease {
    fn as_ref(&self) -> &[u8] {
        self.0.as_slice()
    }
}

impl fmt::Debug for ByteLease {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("ByteLease")
            .field("len", &self.0.len())
            .field("bytes", &self.0.as_slice())
            .field("is_empty", &self.0.is_empty())
            .finish()
    }
}

/// Immutable retained native preimage and its eagerly computed role-bound name.
#[cfg(feature = "hash-protocol")]
pub struct NativeBytes<R: NativeNameRole> {
    bytes: ByteLease,
    name: Name<R>,
}

#[cfg(feature = "hash-protocol")]
impl<R: NativeNameRole> NativeBytes<R> {
    const TYPED_BYTES: usize = std::mem::size_of::<Self>() + SHARED_OWNER_SIZE;
    const SCRATCH_BYTES: usize = std::mem::size_of::<<R::Recipe as NameRecipe>::State>() + R::Recipe::AUXILIARY_BYTES;

    /// Retain the already selected complete native preimage and compute its name.
    /// Native retention uses input, output, typed, scratch and validation-work ceilings; canonical allocation, depth and codec are unused (´[PEERNETWORK-rule:xchg:native-retention]´).
    ///
    /// # Errors
    /// Returns Representation on arithmetic overflow, Limit on a supplied ceiling,
    /// or Allocation when the byte reservation fails.
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "NativeBytes::retain"
        ),
        ret,
        err(Debug)
    )]
    pub fn retain(preimage: &[u8], limits: &InstanceLimits) -> Result<Self, ResourceFailure> {
        let length = preimage.len();
        let work = length
            .checked_mul(R::Recipe::WORK_PER_BYTE)
            .and_then(|hash| hash.checked_add(length))
            .and_then(|copy_hash| copy_hash.checked_add(R::Recipe::FIXED_WORK))
            .ok_or(ResourceFailure::Representation)?;
        let typed = Self::TYPED_BYTES;
        let scratch = Self::SCRATCH_BYTES;
        if length > limits.input_bytes
            || length > limits.output_bytes
            || typed > limits.typed_bytes
            || scratch > limits.scratch_bytes
            || work > limits.validation_work
        {
            return Err(ResourceFailure::Limit);
        }
        let mut ledger = AllocationLedger::new(usize::MAX);
        let bytes = ByteLease(Arc::new(reserve_retained_bytes(preimage, &mut ledger)?));
        let name = native_word::<R>(&bytes);
        Ok(Self { bytes, name })
    }

    /// Clone a lease of the immutable complete preimage.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "NativeBytes::bytes"
        ),
        ret
    )]
    pub fn bytes(&self) -> ByteLease {
        self.bytes.clone()
    }

    /// Length of the retained preimage.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "NativeBytes::len"
        ),
        ret
    )]
    pub fn len(&self) -> usize {
        self.bytes.as_ref().len()
    }

    /// Whether the retained preimage is empty.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "NativeBytes::is_empty"
        ),
        ret
    )]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The eagerly computed production name.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "NativeBytes::name"
        ),
        ret
    )]
    pub fn name(&self) -> &Name<R> {
        &self.name
    }
}

#[cfg(feature = "hash-protocol")]
impl<R: NativeNameRole> fmt::Debug for NativeBytes<R> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("NativeBytes")
            .field("bytes", &self.bytes)
            .field("name", &self.name)
            .finish()
    }
}

#[cfg(feature = "hash-protocol")]
impl<R: NativeNameRole> pn_hash::Hash for NativeBytes<R> {
    fn hash<H: pn_hash::Hasher>(&self, state: &mut H) {
        state.write(self.bytes.as_ref());
    }
}

/// A caller-supplied support writer failed; a generated document's writer has a stronger contract.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PublicationWriteError {
    /// The one-shot demand found no pre-seal reservation.
    Reservation { present: bool },
    /// The supplied writer refused.
    Writer { succeeded: bool },
    /// The supplied writer reported another extent or lost its admitted storage.
    Extent {
        written: usize,
        expected: usize,
        length: usize,
        frames: usize,
        expected_frames: usize,
    },
}

impl fmt::Display for PublicationWriteError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "document publication refused: {self:?}")
    }
}
impl std::error::Error for PublicationWriteError {}

/// A typed contribution to a finite map's canonical output.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub enum ScalarContribution {
    /// Unsigned integer whose width follows its value.
    Unsigned(u64),
    /// One boolean simple value.
    Boolean,
    /// Byte string of this byte length.
    Bytes(usize),
    /// UTF-8 string of this byte length.
    Text(usize),
    /// Known 32-byte reference word.
    Reference,
}

/// One declared map key and its typed contribution.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct MapContribution {
    /// Canonically ordered unsigned key.
    pub key: u64,
    /// Typed value contribution.
    pub value: ScalarContribution,
}

/// Exact requirements derived before a document escapes.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct PublicationPlan {
    output: usize,
    items: usize,
    frames: usize,
    work: usize,
    depth: usize,
}

fn checked_add(a: usize, b: usize) -> Result<usize, ResourceFailure> {
    a.checked_add(b).ok_or(ResourceFailure::Representation)
}

fn reserve_retained_bytes(bytes: &[u8], ledger: &mut AllocationLedger) -> Result<Vec<u8>, ResourceFailure> {
    ledger.admit_shared(SHARED_OWNER_SIZE)?;
    let mut retained = Vec::new();
    ledger.reserve(&mut retained, bytes.len())?;
    retained.extend_from_slice(bytes);
    Ok(retained)
}

fn head_width(argument: u64) -> usize {
    let mut width = 0;
    let result: Result<(), Infallible> = pn_cbor_serde::encode::write_head_with(0, argument, |head| {
        width = head.len();
        Ok(())
    });
    match result {
        Ok(()) => width,
        Err(never) => match never {},
    }
}

fn value_width(value: ScalarContribution) -> Result<usize, ResourceFailure> {
    match value {
        ScalarContribution::Unsigned(value) => Ok(head_width(value)),
        ScalarContribution::Boolean => Ok(1),
        ScalarContribution::Bytes(length) | ScalarContribution::Text(length) => {
            let argument =
                u64::try_from(length).unwrap_or_else(|_| unreachable!("supported pointer widths fit a CBOR byte length in u64"));
            checked_add(head_width(argument), length)
        }
        ScalarContribution::Reference => Ok(reference_contribution_width()),
    }
}

pub(crate) const fn reference_contribution_width() -> usize {
    // The Reference contribution is a 32-byte bstr, whose canonical head is two bytes.
    2 + 32
}

const SHARED_OWNER_SIZE: usize = {
    let first = Layout::new::<AtomicUsize>();
    let Ok((counts, _)) = first.extend(Layout::new::<AtomicUsize>()) else {
        panic!("shared owner counters fit target layout")
    };
    let Ok((owner, _)) = counts.extend(Layout::new::<Vec<u8>>()) else {
        panic!("shared owner value fits target layout")
    };
    owner.pad_to_align().size()
};

/// Shared lease owner storage admitted with the generated typed accounting layout.
#[doc(hidden)]
#[must_use]
#[tracing::instrument(
    name = "rule:observe:spans",
    fields(
        execution_owner = "DOCMODEL",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "shared_owner_size"
    ),
    ret
)]
pub fn shared_owner_size() -> usize {
    SHARED_OWNER_SIZE
}

impl PublicationPlan {
    /// Derive the map head, keys and typed scalar lengths with checked arithmetic before allocation.
    ///
    /// # Errors
    /// Returns `Representation` on arithmetic overflow or `Limit` when a supplied allowance is too small.
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "PublicationPlan::derive"
        ),
        ret,
        err(Debug)
    )]
    pub fn derive(fields: &[MapContribution], typed: usize, limits: &InstanceLimits) -> Result<Self, ResourceFailure> {
        let count = u64::try_from(fields.len())
            .unwrap_or_else(|_| unreachable!("a held field slice fits its count in u64 on supported pointer widths"));
        let mut output = head_width(count);
        for field in fields {
            output = checked_add(output, head_width(field.key))?;
            output = checked_add(output, value_width(field.value)?)?;
        }
        let members = fields
            .len()
            .checked_mul(2)
            .unwrap_or_else(|| unreachable!("each held map contribution occupies more than two bytes"));
        let items = members
            .checked_add(1)
            .unwrap_or_else(|| unreachable!("the held contribution slice bounds its map head and child count"));
        let frames = 1;
        let depth = 2;
        let work = checked_add(output, items)?;
        let typed_with_owner = checked_add(typed, SHARED_OWNER_SIZE)?;
        if output > limits.output_bytes
            || output > limits.codec.bytes
            || items > limits.codec.items
            || frames > limits.codec.scratch
            || depth > limits.codec.depth
            || depth > limits.depth
            || work > limits.codec.work
            || std::mem::size_of::<Frame>() > limits.scratch_bytes
            || typed_with_owner > limits.typed_bytes
        {
            return Err(ResourceFailure::Limit);
        }
        Ok(Self {
            output,
            items,
            frames,
            work,
            depth,
        })
    }

    /// Derive the fixed key-zero/key-one/key-two envelope and its body array.
    ///
    /// # Errors
    /// Returns `Representation` on arithmetic overflow or `Limit` when an allowance is too small.
    #[doc(hidden)]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "PublicationPlan::derive_envelope"
        ),
        ret,
        err(Debug)
    )]
    pub fn derive_envelope(
        namespace_bytes: usize,
        stamp: [u64; 3],
        body: &[ScalarContribution],
        typed: usize,
        limits: &InstanceLimits,
    ) -> Result<Self, ResourceFailure> {
        let namespace = value_width(ScalarContribution::Text(namespace_bytes))?;
        let body_count = u64::try_from(body.len()).map_err(|_| ResourceFailure::Representation)?;
        let mut output = checked_add(head_width(3), 3)?;
        output = checked_add(output, namespace)?;
        output = checked_add(output, head_width(3))?;
        for component in stamp {
            output = checked_add(output, head_width(component))?;
        }
        output = checked_add(output, head_width(body_count))?;
        for value in body {
            output = checked_add(output, value_width(*value)?)?;
        }
        let items = checked_add(10, body.len())?;
        let frames = 2;
        let depth = 3;
        let work = checked_add(output, items)?;
        let typed_with_owner = checked_add(typed, SHARED_OWNER_SIZE)?;
        if output > limits.output_bytes
            || output > limits.codec.bytes
            || items > limits.codec.items
            || frames > limits.codec.scratch
            || depth > limits.codec.depth
            || depth > limits.depth
            || work > limits.codec.work
            || std::mem::size_of::<Frame>()
                .checked_mul(frames)
                .ok_or(ResourceFailure::Representation)?
                > limits.scratch_bytes
            || typed_with_owner > limits.typed_bytes
        {
            return Err(ResourceFailure::Limit);
        }
        Ok(Self {
            output,
            items,
            frames,
            work,
            depth,
        })
    }

    /// Derive the complete three-key envelope whose body is an array of reference pairs.
    ///
    /// # Errors
    /// Returns a representation or class-limit refusal before any reservation.
    #[doc(hidden)]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "PublicationPlan::derive_envelope_rows"
        ),
        ret,
        err(Debug)
    )]
    pub fn derive_envelope_rows(
        namespace_bytes: usize,
        stamp: [u64; 3],
        rows: usize,
        typed: usize,
        limits: &InstanceLimits,
    ) -> Result<Self, ResourceFailure> {
        let row_count = u64::try_from(rows).map_err(|_| ResourceFailure::Representation)?;
        let row_bytes = rows
            .checked_mul(crate::rows::ROW_WIRE_WIDTH)
            .ok_or(ResourceFailure::Representation)?;
        let mut output = checked_add(head_width(3), 3)?;
        output = checked_add(output, value_width(ScalarContribution::Text(namespace_bytes))?)?;
        output = checked_add(output, head_width(3))?;
        for component in stamp {
            output = checked_add(output, head_width(component))?;
        }
        output = checked_add(output, head_width(row_count))?;
        output = checked_add(output, row_bytes)?;
        let items = checked_add(10, rows.checked_mul(3).ok_or(ResourceFailure::Representation)?)?;
        let frames = 3;
        let depth = if rows == 0 { 3 } else { 4 };
        let work = checked_add(output, items)?;
        let typed_with_owner = checked_add(typed, SHARED_OWNER_SIZE)?;
        if output > limits.output_bytes
            || output > limits.codec.bytes
            || items > limits.codec.items
            || frames > limits.codec.scratch
            || depth > limits.codec.depth
            || depth > limits.depth
            || work > limits.codec.work
            || std::mem::size_of::<Frame>()
                .checked_mul(frames)
                .ok_or(ResourceFailure::Representation)?
                > limits.scratch_bytes
            || typed_with_owner > limits.typed_bytes
        {
            return Err(ResourceFailure::Limit);
        }
        Ok(Self {
            output,
            items,
            frames,
            work,
            depth,
        })
    }

    /// Derive a complete envelope with a direct fixed-width byte map body.
    ///
    /// # Errors
    /// Returns a representation or class-limit refusal before any reservation.
    #[doc(hidden)]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "PublicationPlan::derive_envelope_byte_map"
        ),
        ret,
        err(Debug)
    )]
    pub fn derive_envelope_byte_map<const K: usize, const V: usize>(
        namespace_bytes: usize,
        stamp: [u64; 3],
        entries: usize,
        typed: usize,
        limits: &InstanceLimits,
    ) -> Result<Self, ResourceFailure> {
        let count = u64::try_from(entries).map_err(|_| ResourceFailure::Representation)?;
        let key = value_width(ScalarContribution::Bytes(K))?;
        let value = value_width(ScalarContribution::Bytes(V))?;
        let pair = checked_add(key, value)?;
        let body = entries.checked_mul(pair).ok_or(ResourceFailure::Representation)?;
        let mut output = checked_add(head_width(3), 3)?;
        output = checked_add(output, value_width(ScalarContribution::Text(namespace_bytes))?)?;
        output = checked_add(output, head_width(3))?;
        for component in stamp {
            output = checked_add(output, head_width(component))?;
        }
        output = checked_add(output, head_width(count))?;
        output = checked_add(output, body)?;
        let cells = entries.checked_mul(2).ok_or(ResourceFailure::Representation)?;
        let items = checked_add(10, cells)?;
        let frames = 2;
        let depth = 3;
        let work = checked_add(output, items)?;
        let typed_with_owner = checked_add(typed, SHARED_OWNER_SIZE)?;
        let frame_bytes = std::mem::size_of::<Frame>()
            .checked_mul(frames)
            .ok_or(ResourceFailure::Representation)?;
        if output > limits.output_bytes
            || output > limits.codec.bytes
            || items > limits.codec.items
            || frames > limits.codec.scratch
            || depth > limits.codec.depth
            || depth > limits.depth
            || work > limits.codec.work
            || frame_bytes > limits.scratch_bytes
            || typed_with_owner > limits.typed_bytes
        {
            return Err(ResourceFailure::Limit);
        }
        Ok(Self {
            output,
            items,
            frames,
            work,
            depth,
        })
    }

    /// Derive the complete envelope with a direct fixed-width byte sequence body.
    ///
    /// # Errors
    /// Returns a representation or class-limit refusal before reservation.
    #[doc(hidden)]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "PublicationPlan::derive_envelope_sequence"
        ),
        ret,
        err(Debug)
    )]
    pub fn derive_envelope_sequence<const N: usize>(
        namespace_bytes: usize,
        stamp: [u64; 3],
        count: usize,
        typed: usize,
        limits: &InstanceLimits,
    ) -> Result<Self, ResourceFailure> {
        let count_word = u64::try_from(count).map_err(|_| ResourceFailure::Representation)?;
        let cell = value_width(ScalarContribution::Bytes(N))?;
        let body = count.checked_mul(cell).ok_or(ResourceFailure::Representation)?;
        let mut output = checked_add(head_width(3), 3)?;
        output = checked_add(output, value_width(ScalarContribution::Text(namespace_bytes))?)?;
        output = checked_add(output, head_width(3))?;
        for component in stamp {
            output = checked_add(output, head_width(component))?;
        }
        output = checked_add(output, head_width(count_word))?;
        output = checked_add(output, body)?;
        let items = checked_add(10, count)?;
        let frames = 2;
        let depth = 3;
        let work = checked_add(output, items)?;
        let frame_bytes = std::mem::size_of::<Frame>()
            .checked_mul(frames)
            .ok_or(ResourceFailure::Representation)?;
        let typed_with_owner = checked_add(typed, SHARED_OWNER_SIZE)?;
        if output > limits.output_bytes
            || output > limits.codec.bytes
            || items > limits.codec.items
            || frames > limits.codec.scratch
            || depth > limits.codec.depth
            || depth > limits.depth
            || work > limits.codec.work
            || frame_bytes > limits.scratch_bytes
            || typed_with_owner > limits.typed_bytes
        {
            return Err(ResourceFailure::Limit);
        }
        Ok(Self {
            output,
            items,
            frames,
            work,
            depth,
        })
    }

    const fn codec_limits(self) -> pn_cbor_serde::Limits {
        pn_cbor_serde::Limits {
            bytes: self.output,
            items: self.items,
            depth: self.depth,
            scratch: self.frames,
            work: self.work,
        }
    }

    /// Exact output bytes admitted for publication.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "PublicationPlan::output"
        ),
        ret
    )]
    pub fn output(self) -> usize {
        self.output
    }

    /// Writer-frame bytes requested by this plan.
    ///
    /// # Errors
    /// Returns Representation if the count cannot fit the target address space.
    #[doc(hidden)]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "PublicationPlan::frame_bytes"
        ),
        ret,
        err(Debug)
    )]
    pub fn frame_bytes(self) -> Result<usize, ResourceFailure> {
        self.frames
            .checked_mul(std::mem::size_of::<Frame>())
            .ok_or(ResourceFailure::Representation)
    }
}

struct Reservations {
    output: Arc<Vec<u8>>,
    frames: Vec<Frame>,
}

#[doc(hidden)]
#[must_use]
#[tracing::instrument(
    name = "rule:observe:spans",
    fields(
        execution_owner = "DOCMODEL",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "reservation_present"
    ),
    ret
)]
pub fn reservation_present(present: bool) -> bool {
    present
}
#[doc(hidden)]
#[must_use]
#[tracing::instrument(
    name = "rule:observe:spans",
    fields(
        execution_owner = "DOCMODEL",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "writer_succeeded"
    ),
    ret
)]
pub fn writer_succeeded(succeeded: bool) -> bool {
    succeeded
}
#[doc(hidden)]
#[must_use]
#[tracing::instrument(
    name = "rule:observe:spans",
    fields(
        execution_owner = "DOCMODEL",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "complete_extent"
    ),
    ret
)]
pub fn complete_extent(written: usize, expected: usize, length: usize, frames: usize, expected_frames: usize) -> bool {
    written == expected && length == expected && frames >= expected_frames
}

#[tracing::instrument(
    name = "rule:observe:spans",
    // The destination buffer and frame scratch hold no input value at entry, so their lengths are their observation.
    skip(writer, output, frames),
    fields(
        execution_owner = "DOCMODEL",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "Publication::write_once",
        writer_role = "callback",
        output_len = output.len(),
        frames_len = frames.len()
    ),
    ret,
    err(Debug)
)]
fn write_once(
    writer: impl FnOnce(&mut [u8], &mut [Frame], pn_cbor_serde::Limits) -> Result<usize, pn_cbor_serde::Error>,
    output: &mut [u8],
    frames: &mut [Frame],
    limits: pn_cbor_serde::Limits,
) -> Result<usize, pn_cbor_serde::Error> {
    writer(output, frames, limits)
}

/// One document's reserved storage and retained first publication result.
#[doc(hidden)]
pub struct Publication {
    plan: PublicationPlan,
    result: OnceLock<ByteLease>,
    failure: OnceLock<PublicationWriteError>,
    execution: Once,
    reserved: Mutex<Option<Reservations>>,
}

impl fmt::Debug for Publication {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Publication")
            .field("plan", &self.plan)
            .finish_non_exhaustive()
    }
}

impl Publication {
    /// Reserve output, writer frames and shared ownership before the document escapes.
    ///
    /// # Errors
    /// Returns a resource refusal when a supplied class cannot be admitted or its allocation fails.
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "Publication::reserve"
        ),
        ret
    )]
    pub fn reserve(plan: PublicationPlan) -> Result<Self, ResourceFailure> {
        let mut ledger = AllocationLedger::new(usize::MAX);
        Self::reserve_in(plan, &mut ledger)
    }

    /// Reserve through the current validation operation's cumulative account.
    ///
    /// # Errors
    /// Returns an allocation refusal when the admitted storage cannot be reserved.
    #[doc(hidden)]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "Publication::reserve_in"
        ),
        ret,
        err(Debug)
    )]
    pub fn reserve_in(plan: PublicationPlan, ledger: &mut AllocationLedger) -> Result<Self, ResourceFailure> {
        let mut bytes = Vec::new();
        ledger.reserve(&mut bytes, plan.output)?;
        bytes.resize(plan.output, 0);
        let mut frames = Vec::new();
        ledger.reserve(&mut frames, plan.frames)?;
        frames.resize(plan.frames, Frame::empty());
        ledger.admit_shared(SHARED_OWNER_SIZE)?;
        Ok(Self {
            plan,
            result: OnceLock::new(),
            failure: OnceLock::new(),
            execution: Once::new(),
            reserved: Mutex::new(Some(Reservations {
                output: Arc::new(bytes),
                frames,
            })),
        })
    }

    /// Retain accepted input and materialize its fields before a document escapes.
    ///
    /// # Errors
    /// Returns supplied resource and field refusals; reading never invokes a serializer.
    #[tracing::instrument(
        name = "rule:observe:spans",
        skip(materialize),
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "Publication::retained_with",
            materialize_role = "callback"
        )
    )]
    pub fn retained_with<T, E: From<ResourceFailure>>(
        bytes: &[u8],
        typed: usize,
        limits: &InstanceLimits,
        materialize: impl FnOnce(&mut AllocationLedger) -> Result<T, E>,
    ) -> Result<(Self, T), E> {
        let mut ledger = AllocationLedger::new(usize::MAX);
        Self::retained_with_in(bytes, typed, limits, &mut ledger, materialize)
    }

    /// Retain accepted input through the current validation operation's account.
    ///
    /// # Errors
    /// Returns a typed-storage, output or allocation refusal before publication.
    #[doc(hidden)]
    #[tracing::instrument(
        name = "rule:observe:spans",
        skip(materialize),
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "Publication::retained_with_in",
            materialize_role = "callback"
        )
    )]
    pub fn retained_with_in<T, E: From<ResourceFailure>>(
        bytes: &[u8],
        typed: usize,
        limits: &InstanceLimits,
        ledger: &mut AllocationLedger,
        materialize: impl FnOnce(&mut AllocationLedger) -> Result<T, E>,
    ) -> Result<(Self, T), E> {
        if bytes.len() > limits.output_bytes {
            return Err(ResourceFailure::Limit.into());
        }
        let typed_with_owner = checked_add(typed, SHARED_OWNER_SIZE)?;
        if typed_with_owner > limits.typed_bytes {
            return Err(ResourceFailure::Limit.into());
        }
        let retained = reserve_retained_bytes(bytes, ledger)?;
        let fields = materialize(ledger)?;
        let lease = ByteLease(Arc::new(retained));
        Ok((
            Self {
                plan: PublicationPlan {
                    output: bytes.len(),
                    items: 0,
                    frames: 0,
                    work: 0,
                    depth: 0,
                },
                result: OnceLock::from(lease),
                failure: OnceLock::new(),
                execution: Once::new(),
                reserved: Mutex::new(None),
            },
            fields,
        ))
    }

    /// Demand one complete result through an expansion-support writer.
    ///
    /// An error completes the one-shot latch with an empty byte cell and a retained closed cause.
    /// Later demands return that cause without retrying the writer. A generated Doc supplies only its fixed writer.
    ///
    /// # Errors
    /// Returns the reservation, writer, or extent cause of a refused first demand.
    ///
    /// # Panics
    /// A caller's panicking writer propagates and poisons the latch; later demands also panic.
    #[tracing::instrument(
        name = "rule:observe:spans",
        skip(writer),
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "Publication::bytes",
            writer_role = "callback"
        ),
        ret,
        err(Debug)
    )]
    pub fn bytes(
        &self,
        writer: impl FnOnce(&mut [u8], &mut [Frame], pn_cbor_serde::Limits) -> Result<usize, pn_cbor_serde::Error>,
    ) -> Result<ByteLease, PublicationWriteError> {
        if let Some(lease) = self.result.get() {
            return Ok(lease.clone());
        }
        if let Some(error) = self.failure.get() {
            return Err(*error);
        }
        self.execution.call_once(|| {
            let record_failure = |error| {
                if self.failure.set(error).is_err() {
                    unreachable!("one publication latch records at most one closed failure");
                }
            };
            let mut slot = self.reserved.lock().unwrap_or_else(PoisonError::into_inner);
            let present = slot.is_some();
            let Some(mut reservation) = slot.take() else {
                record_failure(PublicationWriteError::Reservation { present });
                return;
            };
            drop(slot);
            // Private ownership has not escaped; make_mut cannot need a clone allocation.
            let output = Arc::make_mut(&mut reservation.output);
            let result = write_once(
                writer,
                output.as_mut_slice(),
                reservation.frames.as_mut_slice(),
                self.plan.codec_limits(),
            );
            let succeeded = result.is_ok();
            let Ok(written) = result else {
                record_failure(PublicationWriteError::Writer { succeeded });
                return;
            };
            let complete = complete_extent(
                written,
                self.plan.output,
                output.len(),
                reservation.frames.len(),
                self.plan.frames,
            );
            if !complete {
                record_failure(PublicationWriteError::Extent {
                    written,
                    expected: self.plan.output,
                    length: output.len(),
                    frames: reservation.frames.len(),
                    expected_frames: self.plan.frames,
                });
                return;
            }
            // Only this one-shot closure initializes the empty result cell.
            if self.result.set(ByteLease(reservation.output)).is_err() {
                unreachable!("publication result has one initializer under its one-shot latch");
            }
        });
        if let Some(lease) = self.result.get() {
            return Ok(lease.clone());
        }
        match self.failure.get() {
            Some(error) => Err(*error),
            None => unreachable!("a completed publication latch records bytes or a closed failure"),
        }
    }
}

#[cfg(all(test, feature = "hash-protocol"))]
mod native_tests {
    use super::*;
    use pn_hash::Hasher;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static STARTS: AtomicUsize = AtomicUsize::new(0);
    static WRITES: AtomicUsize = AtomicUsize::new(0);
    static FINISHES: AtomicUsize = AtomicUsize::new(0);

    struct State;
    impl Hasher for State {
        fn write(&mut self, _: &[u8]) {
            WRITES.fetch_add(1, Ordering::SeqCst);
        }
        fn finish(&self) -> [u8; 32] {
            FINISHES.fetch_add(1, Ordering::SeqCst);
            [6; 32]
        }
    }
    struct Recipe;
    impl NameRecipe for Recipe {
        type State = State;
        const ID: &'static str = "test:publication:staging";
        const WORK_PER_BYTE: usize = 1;
        const FIXED_WORK: usize = 1;
        const AUXILIARY_BYTES: usize = 2;
        fn start() -> Self::State {
            STARTS.fetch_add(1, Ordering::SeqCst);
            State
        }
    }
    /// Native `Recipe` role for publication admission and allocation-fault ordering.
    struct Role;
    impl crate::NameRole for Role {}
    impl NativeNameRole for Role {
        type Recipe = Recipe;
    }

    /// ´test:unit:limits-precede-reservation-and-recipe´
    #[test]
    fn limits_precede_reservation_and_recipe() {
        let limits = InstanceLimits::new(
            1,
            0,
            std::mem::size_of::<NativeBytes<Role>>() + SHARED_OWNER_SIZE,
            1,
            std::mem::size_of::<State>() + Recipe::AUXILIARY_BYTES,
            3,
            0,
            pn_cbor_serde::Limits {
                bytes: 0,
                items: 0,
                depth: 0,
                scratch: 0,
                work: 0,
            },
        );
        let mut input = limits;
        input.input_bytes = 0;
        let mut output = limits;
        output.output_bytes = 0;
        let mut typed = limits;
        typed.typed_bytes -= 1;
        let mut scratch = limits;
        scratch.scratch_bytes -= 1;
        let mut work = limits;
        work.validation_work -= 1;
        for short in [input, output, typed, scratch, work] {
            pn_cbor_serde::test_support::clear();
            assert!(matches!(
                NativeBytes::<Role>::retain(&[6], &short),
                Err(ResourceFailure::Limit)
            ));
            assert_eq!(pn_cbor_serde::test_support::calls(), Vec::new());
        }
        assert_eq!(STARTS.load(Ordering::SeqCst), 0);
        pn_cbor_serde::test_support::clear();
        pn_cbor_serde::test_support::fail_next();
        assert!(matches!(
            NativeBytes::<Role>::retain(&[6], &limits),
            Err(ResourceFailure::Allocation)
        ));
        assert_eq!(pn_cbor_serde::test_support::calls().len(), 1);
        assert_eq!(STARTS.load(Ordering::SeqCst), 0);
        pn_cbor_serde::test_support::clear();
        let carrier = NativeBytes::<Role>::retain(&[6], &limits).expect("admitted and reserved");
        assert_eq!(pn_cbor_serde::test_support::calls().len(), 1);
        assert_eq!(STARTS.load(Ordering::SeqCst), 1);
        assert_eq!(WRITES.load(Ordering::SeqCst), 1);
        assert_eq!(FINISHES.load(Ordering::SeqCst), 1);
        assert_eq!(carrier.name().as_bytes(), &[6; 32]);
        pn_cbor_serde::test_support::clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map_test_limits() -> InstanceLimits {
        InstanceLimits::new(
            4096,
            4096,
            4096,
            4096,
            4096,
            4096,
            8,
            pn_cbor_serde::Limits {
                bytes: 4096,
                items: 4096,
                depth: 8,
                scratch: 8,
                work: 4096,
            },
        )
    }

    /// ´test:unit:byte-map-retained-output-allocation-refusal´
    #[test]
    fn byte_map_retained_output_allocation_refusal() {
        let mut ledger = AllocationLedger::new(4096);
        pn_cbor_serde::test_support::clear();
        pn_cbor_serde::test_support::fail_next();
        let result =
            Publication::retained_with_in::<(), ResourceFailure>(&[0xa0], 0, &map_test_limits(), &mut ledger, |_| Ok(()));
        assert!(
            matches!(result, Err(ResourceFailure::Allocation)),
            "no retained publication escapes"
        );
        assert_eq!(
            pn_cbor_serde::test_support::calls().len(),
            1,
            "retained output reached the fault seam"
        );
    }

    /// ´test:unit:byte-map-publication-output-allocation-refusal´
    #[test]
    fn byte_map_publication_output_allocation_refusal() {
        let plan =
            PublicationPlan::derive_envelope_byte_map::<1, 1>(20, [0, 0, 0], 1, 0, &map_test_limits()).expect("finite map plan");
        let mut ledger = AllocationLedger::new(4096);
        pn_cbor_serde::test_support::clear();
        pn_cbor_serde::test_support::fail_next();
        let result = Publication::reserve_in(plan, &mut ledger);
        assert!(matches!(result, Err(ResourceFailure::Allocation)), "no publication escapes");
        assert_eq!(
            pn_cbor_serde::test_support::calls().len(),
            1,
            "output reservation reached the fault seam"
        );
    }

    /// ´test:unit:byte-map-array-projection-extent-refusal´
    #[test]
    fn byte_map_array_projection_extent_refusal() {
        let plan =
            PublicationPlan::derive_envelope_byte_map::<1, 1>(20, [0, 0, 0], 1, 0, &map_test_limits()).expect("finite map plan");
        let publication = Publication::reserve(plan).expect("map publication reservation");
        let mut projected = vec![0xa3, 0x00, 0x74];
        projected.extend_from_slice(&[b'x'; 20]);
        projected.extend_from_slice(&[0x01, 0x83, 0x00, 0x00, 0x00, 0x02, 0xa1, 0x41, 0x01, 0x80]);
        assert_eq!(
            projected.len() + 1,
            plan.output(),
            "empty array replaces one-byte value string"
        );
        let result = publication.bytes(|output, _, _| {
            output[..projected.len()].copy_from_slice(&projected);
            Ok(projected.len())
        });
        assert!(
            matches!(result, Err(PublicationWriteError::Extent { .. })),
            "array projection cannot seal"
        );
        assert!(matches!(
            publication.bytes(|_, _, _| unreachable!("closed latch")),
            Err(PublicationWriteError::Extent { .. })
        ));
    }

    /// ´test:unit:byte-map-writer-plan´
    #[test]
    fn byte_map_writer_plan() {
        let limits = InstanceLimits::new(
            1_048_576,
            8_388_608,
            8_388_608,
            1_048_576,
            8_388_608,
            2_000_000,
            32,
            pn_cbor_serde::Limits {
                bytes: 1_048_576,
                items: 16_384,
                depth: 32,
                scratch: 128,
                work: 2_000_000,
            },
        );
        for (entries, output) in [(0, 30), (1, 98), (23, 1594), (24, 1663), (255, 17371), (256, 17440)] {
            let plan =
                PublicationPlan::derive_envelope_byte_map::<32, 32>(20, [0, 0, 0], entries, 0, &limits).expect("finite map plan");
            assert_eq!(plan.output(), output);
            assert_eq!(plan.items, 10 + 2 * entries);
            assert_eq!(plan.frames, 2);
            assert_eq!(plan.depth, 3);
            assert_eq!(plan.work, output + 10 + 2 * entries);
        }
        for result in [
            PublicationPlan::derive_envelope_byte_map::<32, 32>(usize::MAX, [0, 0, 0], 1, 0, &limits),
            PublicationPlan::derive_envelope_byte_map::<{ usize::MAX }, 32>(20, [0, 0, 0], 1, 0, &limits),
            PublicationPlan::derive_envelope_byte_map::<32, 32>(20, [0, 0, 0], usize::MAX, 0, &limits),
            PublicationPlan::derive_envelope_byte_map::<32, 32>(20, [0, 0, 0], 1, usize::MAX, &limits),
        ] {
            assert!(matches!(result, Err(ResourceFailure::Representation)));
        }
    }

    /// ´test:unit:flat-sequence-writer-plan´
    #[test]
    fn flat_sequence_writer_plan() {
        let limits = InstanceLimits::new(
            1_048_576,
            8_388_608,
            8_388_608,
            1_048_576,
            8_388_608,
            2_000_000,
            32,
            pn_cbor_serde::Limits {
                bytes: 1_048_576,
                items: 16_384,
                depth: 32,
                scratch: 128,
                work: 2_000_000,
            },
        );
        for (count, output) in [
            (0, 30),
            (1, 64),
            (23, 812),
            (24, 847),
            (255, 8701),
            (256, 8736),
            (1024, 34848),
        ] {
            let plan =
                PublicationPlan::derive_envelope_sequence::<32>(20, [0, 0, 0], count, 0, &limits).expect("finite sequence plan");
            assert_eq!(plan.output(), output);
            assert_eq!(
                (plan.items, plan.frames, plan.depth, plan.work),
                (10 + count, 2, 3, output + 10 + count)
            );
            let mut short = limits;
            short.output_bytes = output - 1;
            assert!(matches!(
                PublicationPlan::derive_envelope_sequence::<32>(20, [0, 0, 0], count, 0, &short),
                Err(ResourceFailure::Limit)
            ));
        }
        for result in [
            PublicationPlan::derive_envelope_sequence::<32>(usize::MAX, [0, 0, 0], 1, 0, &limits),
            PublicationPlan::derive_envelope_sequence::<{ usize::MAX }>(20, [0, 0, 0], 1, 0, &limits),
            PublicationPlan::derive_envelope_sequence::<32>(20, [0, 0, 0], usize::MAX, 0, &limits),
            PublicationPlan::derive_envelope_sequence::<32>(20, [0, 0, 0], 1, usize::MAX, &limits),
        ] {
            assert!(matches!(result, Err(ResourceFailure::Representation)));
        }
    }

    /// ´test:unit:rows-writer-plan´
    #[test]
    fn rows_writer_plan() {
        let limits = InstanceLimits::new(
            20_000,
            20_000,
            20_000,
            20_000,
            20_000,
            1_000_000,
            16,
            pn_cbor_serde::Limits {
                bytes: 20_000,
                items: 1_000,
                depth: 16,
                scratch: 16,
                work: 30_000,
            },
        );
        for (rows, bytes) in [(0, 43), (1, 112), (23, 1_630), (24, 1_700), (255, 17_639), (256, 17_709)] {
            let plan = PublicationPlan::derive_envelope_rows(32, [0, 0, 0], rows, 0, &limits).expect("row plan");
            assert_eq!(plan.output(), bytes, "rows={rows}");
            assert_eq!(plan.items, 10 + 3 * rows);
            assert_eq!(plan.frames, 3);
            assert_eq!(plan.depth, if rows == 0 { 3 } else { 4 });
            let mut short = limits;
            short.codec.items = plan.items - 1;
            assert!(matches!(
                PublicationPlan::derive_envelope_rows(32, [0, 0, 0], rows, 0, &short),
                Err(ResourceFailure::Limit)
            ));
        }
    }

    fn plan() -> PublicationPlan {
        PublicationPlan::derive(
            &[MapContribution {
                key: 2,
                value: ScalarContribution::Unsigned(42),
            }],
            0,
            &limits(),
        )
        .expect("plan")
    }

    fn limits() -> InstanceLimits {
        InstanceLimits {
            input_bytes: 8,
            canonical_allocation_bytes: 8,
            typed_bytes: 1024,
            output_bytes: 8,
            scratch_bytes: 1024,
            validation_work: 8,
            depth: 2,
            codec: pn_cbor_serde::Limits {
                bytes: 8,
                items: 3,
                depth: 2,
                scratch: 1,
                work: 11,
            },
        }
    }

    /// ´test:unit:exact-publication-class-allowances´
    #[test]
    fn exact_publication_class_allowances() {
        let fields = [MapContribution {
            key: 2,
            value: ScalarContribution::Unsigned(42),
        }];
        let mut allowed = limits();
        allowed.output_bytes = 4;
        allowed.codec.bytes = 4;
        allowed.codec.work = 7;
        allowed.scratch_bytes = std::mem::size_of::<Frame>();
        allowed.typed_bytes = SHARED_OWNER_SIZE + 8;
        let plan = PublicationPlan::derive(&fields, 8, &allowed).expect("exact plan");
        assert_eq!(plan.output(), 4);
        assert!(Publication::reserve(plan).is_ok());
        let mut short = allowed;
        short.output_bytes -= 1;
        assert!(matches!(
            PublicationPlan::derive(&fields, 8, &short),
            Err(ResourceFailure::Limit)
        ));
        let mut short = allowed;
        short.scratch_bytes -= 1;
        assert!(matches!(
            PublicationPlan::derive(&fields, 8, &short),
            Err(ResourceFailure::Limit)
        ));
        let mut short = allowed;
        short.typed_bytes -= 1;
        assert!(matches!(
            PublicationPlan::derive(&fields, 8, &short),
            Err(ResourceFailure::Limit)
        ));
    }

    /// ´test:unit:publication-writer-stops-early´
    #[test]
    fn publication_writer_stops_early() {
        let publication = Publication::reserve(plan()).expect("reserve");
        let first = publication.bytes(|_, _, _| {
            pn_cbor_serde::to_slice(
                &42u64,
                &pn_cbor_serde::Profile::new(
                    pn_cbor_serde::Mode::Canonical,
                    pn_cbor_serde::Repr::Map,
                    pn_cbor_serde::NonePolicy::Explicit,
                ),
                &mut [],
                &mut [],
                pn_cbor_serde::Limits {
                    bytes: 0,
                    items: 1,
                    depth: 1,
                    scratch: 0,
                    work: 1,
                },
            )
        });
        assert!(matches!(first, Err(PublicationWriteError::Writer { succeeded: false })));
        assert!(matches!(
            publication.bytes(|_, _, _| panic!("writer must not retry")),
            Err(PublicationWriteError::Writer { succeeded: false })
        ));
    }

    /// ´test:unit:publication-missing-reservation´
    #[test]
    fn publication_missing_reservation() {
        let publication = Publication::reserve(plan()).expect("reserve");
        *publication.reserved.lock().expect("test-owned slot") = None;
        assert!(matches!(
            publication.bytes(|_, _, _| panic!("writer must not start")),
            Err(PublicationWriteError::Reservation { present: false })
        ));
        assert!(matches!(
            publication.bytes(|_, _, _| panic!("writer must not retry")),
            Err(PublicationWriteError::Reservation { present: false })
        ));
    }

    /// ´test:unit:publication-length-differs´
    #[test]
    fn publication_length_differs() {
        let publication = Publication::reserve(plan()).expect("reserve");
        assert!(matches!(
            publication.bytes(|_, _, _| Ok(0)),
            Err(PublicationWriteError::Extent {
                written: 0,
                expected: 4,
                ..
            })
        ));
        assert!(matches!(
            publication.bytes(|_, _, _| panic!("writer must not retry")),
            Err(PublicationWriteError::Extent {
                written: 0,
                expected: 4,
                ..
            })
        ));
    }

    /// ´test:unit:reservation-short-at-seal´
    #[test]
    fn reservation_short_at_seal() {
        let publication = Publication::reserve(plan()).expect("reserve");
        publication
            .reserved
            .lock()
            .expect("test-owned slot")
            .as_mut()
            .expect("reservation")
            .output = Arc::new(vec![0]);
        assert!(matches!(
            publication.bytes(|_, _, _| Ok(plan().output())),
            Err(PublicationWriteError::Extent {
                length: 1,
                expected: 4,
                ..
            })
        ));
    }

    /// ´test:unit:publication-unwinding-writer-poisons-latch´
    #[test]
    fn publication_unwinding_writer_poisons_latch() {
        let publication = Publication::reserve(plan()).expect("reserve");
        let first = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            drop(publication.bytes(|_, _, _| panic!("writer unwound")));
        }));
        assert!(first.is_err());
        let later = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            drop(publication.bytes(|_, _, _| panic!("writer must not retry")));
        }));
        assert!(later.is_err());
    }

    /// ´test:unit:publication-once-and-lease-survives-doc´
    #[test]
    fn publication_once_and_lease_survives_doc() {
        let publication = Arc::new(Publication::reserve(plan()).expect("reserve"));
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let threads: Vec<_> = (0..4)
            .map(|_| {
                let publication = Arc::clone(&publication);
                let calls = Arc::clone(&calls);
                std::thread::spawn(move || {
                    publication.bytes(|out, _, _| {
                        calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        out.copy_from_slice(&[0xa1, 0x02, 0x18, 0x2a]);
                        Ok(out.len())
                    })
                })
            })
            .collect();
        let leases: Vec<_> = threads
            .into_iter()
            .map(|thread| thread.join().expect("worker").expect("complete lease"))
            .collect();
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        drop(publication);
        assert!(leases.iter().all(|lease| lease.as_ref() == [0xa1, 0x02, 0x18, 0x2a]));
    }

    /// ´test:unit:retained-input-never-writes´
    #[test]
    fn retained_input_never_writes() {
        let (publication, ()): (_, ()) =
            Publication::retained_with(&[0xa0], 0, &limits(), |_| Ok::<(), ResourceFailure>(())).expect("retained");
        let lease = publication
            .bytes(|_, _, _| panic!("retained input must not write"))
            .expect("lease");
        assert_eq!(lease.as_ref(), [0xa0]);
    }

    /// ´test:unit:retained-owner-admitted-before-materialization´
    #[test]
    fn retained_owner_admitted_before_materialization() {
        let (publication, ()): (_, ()) = Publication::retained_with(&[], 0, &limits(), |ledger| {
            let mut scratch = String::new();
            assert!(matches!(
                ledger.reserve_string(&mut scratch, usize::MAX - SHARED_OWNER_SIZE),
                Err(ResourceFailure::Allocation)
            ));
            Ok::<(), ResourceFailure>(())
        })
        .expect("owner already charged before a caller's materialization attempt");
        assert!(publication.bytes(|_, _, _| panic!("retained input cannot write")).is_ok());
    }

    /// ´test:unit:retained-supplied-ledger-refuses´
    #[test]
    fn retained_supplied_ledger_refuses() {
        let mut ledger = AllocationLedger::new(0);
        let result: Result<_, ResourceFailure> = Publication::retained_with_in(&[0xa0], 0, &limits(), &mut ledger, |_| Ok(()));
        assert!(matches!(result, Err(ResourceFailure::Limit)));
    }
}

#[cfg(all(test, feature = "derive", debug_assertions))]
mod generated_mutants {
    use super::*;
    use pn_cddl_serde::{Schema, SchemaLimits, parse_schema};

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Case {
        Only,
    }

    fn schema() -> Result<&'static Schema, crate::binding::SchemaEvidenceError> {
        static SCHEMA: OnceLock<Schema> = OnceLock::new();
        let limits = SchemaLimits {
            source_bytes: 4096,
            output_bytes: 4096,
            allocation_bytes: 4 * 1024 * 1024,
            work: 4096,
            depth: 16,
        };
        let _ = SCHEMA.get_or_init(|| {
            parse_schema("doc = {2 => bool}", limits)
                .expect("fixed schema syntax")
                .into_builder(limits)
                .expect("fixed schema builder")
                .finish()
                .expect("fixed schema resolution")
        });
        SCHEMA.get().ok_or(crate::binding::SchemaEvidenceError::Provider)
    }

    const EVIDENCE: crate::internal::limits::ReadLimits = crate::internal::limits::ReadLimits {
        input_bytes: 4096,
        canonical_allocation_bytes: 4096,
        evaluation: crate::internal::limits::EvalLimits {
            scratch_bytes: 4096,
            work: 4096,
        },
        typed_allocation_bytes: 4096,
        output_bytes: 4096,
        schema: crate::internal::limits::SchemaLimits {
            source_bytes: 4096,
            output_bytes: 4096,
            allocation_bytes: 4 * 1024 * 1024,
            evaluation: crate::internal::limits::EvalLimits {
                scratch_bytes: 4096,
                work: 4096,
            },
        },
    };

    #[pn_document_derive::document(owner = "DOCMODEL", schema = schema, case_type = Case, case = Case::Only, evidence = EVIDENCE, repr = map)]
    struct MutantDoc {
        #[field(key = 2)]
        flag: bool,
    }

    fn limits() -> InstanceLimits {
        InstanceLimits::new(
            64,
            64,
            1024,
            64,
            1024,
            80,
            4,
            pn_cbor_serde::Limits {
                bytes: 64,
                items: 8,
                depth: 4,
                scratch: 1,
                work: 80,
            },
        )
    }

    fn document_with(fields: &[MapContribution]) -> MutantDoc {
        let mut doc = MutantDoc::try_new(Case::Only, true, limits()).expect("fixed declaration");
        let plan = PublicationPlan::derive(fields, 0, &limits()).expect("mutant plan within ceilings");
        doc.__publication = Publication::reserve(plan).expect("mutant reservation");
        doc
    }

    /// ´test:unit:generated-reservation-assertion-mutant´
    #[test]
    #[should_panic(expected = "inv:xchg:document-budget: reservation present")]
    fn generated_reservation_assertion_mutant() {
        let doc = document_with(&[MapContribution {
            key: 2,
            value: ScalarContribution::Boolean,
        }]);
        *doc.__publication.reserved.lock().expect("test-owned slot") = None;
        drop(doc.bytes());
    }

    /// ´test:unit:generated-writer-assertion-mutant´
    #[test]
    #[should_panic(expected = "inv:xchg:document-budget: writer succeeded")]
    fn generated_writer_assertion_mutant() {
        let doc = document_with(&[]);
        drop(doc.bytes());
    }

    /// ´test:unit:generated-extent-assertion-mutant´
    #[test]
    #[should_panic(expected = "inv:xchg:document-budget: complete extent")]
    fn generated_extent_assertion_mutant() {
        let doc = document_with(&[MapContribution {
            key: 2,
            value: ScalarContribution::Bytes(10),
        }]);
        drop(doc.bytes());
    }
}
