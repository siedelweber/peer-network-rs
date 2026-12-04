//! Storage quotes and bounded admission for a future private streamed seal.

use crate::{InstanceLimits, ResourceFailure};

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
    type Error;
    /// Private staging transaction for this store.
    type Transaction: SealTransaction<Error = Self::Error>;

    /// Quote an upper bound without allocation, I/O or stateful reservation.
    fn quote(&self, request: StorageRequest) -> StorageQuote;

    /// Begin private staging with the transport's checked reservation.
    ///
    /// # Errors
    /// Returns the store's error if private staging cannot begin.
    fn begin(&mut self, reservation: StorageReservation) -> Result<Self::Transaction, Self::Error>;
}

/// A private append transaction whose failure cannot return a sealed product.
pub trait SealTransaction {
    /// The store's concrete refusal.
    type Error;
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
    type Error;

    /// Return the immutable logical extent without I/O.
    fn len(&self) -> u64;

    /// Read at most the supplied buffer length from an absolute offset.
    ///
    /// # Errors
    /// Returns the store's error if verified delivery fails.
    fn read_at(&self, offset: u64, out: &mut [u8]) -> Result<usize, Self::Error>;
}

/// Checked capacity and fixed-work claim issued before private store begin.
#[derive(Debug)]
pub struct StorageReservation {
    request: StorageRequest,
    quote: StorageQuote,
    fixed_storage_work: usize,
    reserved_io_bytes: usize,
}

impl StorageReservation {
    /// Obtain the store's quote only after admitting its declared quote cost.
    ///
    /// # Errors
    /// Returns Representation for invalid or overflowing requests and quote arithmetic,
    /// or Limit when a supplied ceiling refuses before begin.
    pub fn admit<S: SealStore>(store: &S, request: StorageRequest, limits: &StreamLimits) -> Result<Self, ResourceFailure> {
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
            fixed_storage_work,
            reserved_io_bytes,
        })
    }

    /// The exact request quoted before admission.
    #[must_use]
    pub const fn request(&self) -> StorageRequest {
        self.request
    }

    /// The admitted adapter quote for later per-call accounting.
    #[must_use]
    pub const fn quote(&self) -> StorageQuote {
        self.quote
    }

    /// Fixed quote, begin, freeze, cleanup, append and read work already reserved.
    #[must_use]
    pub const fn fixed_storage_work(&self) -> usize {
        self.fixed_storage_work
    }

    /// Emission and mandatory read-back byte ceiling already reserved.
    #[must_use]
    pub const fn reserved_io_bytes(&self) -> usize {
        self.reserved_io_bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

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

    struct MockTransaction;

    impl SealTransaction for MockTransaction {
        type Error = ();
        type Snapshot = MockSnapshot;

        fn append_all(&mut self, _bytes: &[u8]) -> Result<(), Self::Error> {
            Err(())
        }

        fn freeze(self) -> Result<Self::Snapshot, Self::Error> {
            Err(())
        }

        fn abort(self) -> Result<(), Self::Error> {
            Err(())
        }
    }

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

        fn begin(&mut self, _reservation: StorageReservation) -> Result<Self::Transaction, Self::Error> {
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
        let exact = StorageReservation::admit(&store, request, &limits()).expect("exact quote admission");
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
                StorageReservation::admit(&store, request, &below),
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
            StorageReservation::admit(&store, request, &short),
            Err(ResourceFailure::Limit)
        ));
        assert_eq!(store.quote_calls.get(), 0, "quote work is admitted before quote");
        assert!(matches!(
            StorageReservation::admit(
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
            StorageReservation::admit(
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
            StorageReservation::admit(&store, request, &limits()),
            Err(ResourceFailure::Representation)
        ));
        store.quote.peak_workspace_bytes = 3;
        store.quote.begin_work = usize::MAX;
        assert!(matches!(
            StorageReservation::admit(&store, request, &limits()),
            Err(ResourceFailure::Representation)
        ));
        assert_eq!(store.begin_calls.get(), 0, "overflow precedes begin");
    }
}
