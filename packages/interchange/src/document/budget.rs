//! Reserved output storage backed by the encoder's checked reservation site.

use super::bridge::BridgeError;
use crate::encode::{EncodingError, EncodingUsage};

/// The resource category retained by an internal structural operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResourceFailure {
    Representation,
    Limit,
    Allocation,
}

/// One operation's cumulative reservation accounting.
#[derive(Debug)]
pub(crate) struct AllocationLedger {
    limit: usize,
    usage: EncodingUsage,
}

impl AllocationLedger {
    // Justified: only the private bridge tests call this constructor until document construction or reading supplies a library caller.
    #[allow(dead_code)]
    pub(crate) const fn new(limit: usize) -> Self {
        Self {
            limit,
            usage: EncodingUsage {
                allocation_calls: 0,
                allocation_bytes: 0,
            },
        }
    }

    pub(crate) fn reserve<T>(&mut self, out: &mut Vec<T>, additional: usize) -> Result<(), ResourceFailure> {
        self.usage
            .reserve_exact_buffer(out, additional, self.limit)
            .map_err(|error| match error {
                EncodingError::Length => ResourceFailure::Representation,
                EncodingError::Limit => ResourceFailure::Limit,
                EncodingError::Allocation | EncodingError::Reservation => ResourceFailure::Allocation,
            })
    }

    #[cfg(test)]
    pub(crate) const fn usage(&self) -> &EncodingUsage {
        &self.usage
    }
}

/// Storage whose logical bound never expands because an allocator gave spare capacity.
#[derive(Debug)]
pub(crate) struct ReservedBytes {
    bytes: Vec<u8>,
    maximum: usize,
    failure: Option<BridgeError>,
}

/// An append refused by resource accounting or a broken reservation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WriteError {
    Resource(ResourceFailure),
    Unreserved,
}

/// One append must fit both the declared logical maximum and physical capacity.
pub(crate) const fn write_fits(len: usize, added: usize, logical_limit: usize, capacity: usize) -> bool {
    match len.checked_add(added) {
        Some(next) => next <= logical_limit && next <= capacity,
        None => false,
    }
}

impl ReservedBytes {
    // Justified: only the private bridge tests call this constructor until document construction or reading supplies a library caller.
    #[allow(dead_code)]
    pub(crate) fn new(length: usize, ledger: &mut AllocationLedger) -> Result<Self, ResourceFailure> {
        let mut bytes = Vec::new();
        ledger.reserve(&mut bytes, length)?;
        Ok(Self {
            bytes,
            maximum: length,
            failure: None,
        })
    }

    pub(crate) fn as_slice(&self) -> &[u8] {
        &self.bytes
    }

    pub(crate) fn begin(&mut self) {
        self.bytes.clear();
        self.failure = None;
    }

    pub(crate) fn remember(&mut self, failure: BridgeError) {
        self.failure.get_or_insert(failure);
    }

    pub(crate) fn take_failure(&mut self) -> Option<BridgeError> {
        self.failure.take()
    }

    pub(crate) fn clear(&mut self) {
        self.bytes.clear();
    }

    fn refuse_write(&mut self, failure: WriteError) -> Result<(), WriteError> {
        self.remember(BridgeError::from(failure));
        Err(failure)
    }

    pub(crate) fn write(&mut self, bytes: &[u8]) -> Result<(), WriteError> {
        let Some(next) = self.bytes.len().checked_add(bytes.len()) else {
            return self.refuse_write(WriteError::Resource(ResourceFailure::Representation));
        };
        if next > self.maximum {
            return self.refuse_write(WriteError::Resource(ResourceFailure::Limit));
        }
        // (´[ROOT-inv:xchg:document-budget]´) The reserved-write predicate is checked at the actual append.
        debug_assert!(
            write_fits(self.bytes.len(), bytes.len(), self.maximum, self.bytes.capacity()),
            "inv:xchg:document-budget: reserved write fits"
        );
        if next > self.bytes.capacity() {
            return self.refuse_write(WriteError::Unreserved);
        }
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn discard_reservation_for_test(&mut self) {
        self.bytes = Vec::new();
    }
}
