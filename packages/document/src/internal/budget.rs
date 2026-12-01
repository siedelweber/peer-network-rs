//! Reserved output storage backed by the encoder's checked reservation site.

use pn_cbor_serde::encode::{EncodingError, EncodingUsage};

/// The resource category retained by an internal structural operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceFailure {
    Representation,
    Limit,
    /// Produced only through a reservation callback; the ledger's exact reservation passes none.
    Reservation,
    Allocation,
}
/// One operation's cumulative reservation accounting.
#[derive(Debug)]
pub struct AllocationLedger {
    limit: usize,
    usage: EncodingUsage,
}

impl AllocationLedger {
    #[must_use]
    pub const fn new(limit: usize) -> Self {
        Self {
            limit,
            usage: EncodingUsage {
                allocation_calls: 0,
                allocation_bytes: 0,
            },
        }
    }

    pub fn reserve<T>(&mut self, out: &mut Vec<T>, additional: usize) -> Result<(), ResourceFailure> {
        self.usage
            .reserve_exact_buffer(out, additional, self.limit)
            .map_err(|error| match error {
                EncodingError::Length => ResourceFailure::Representation,
                EncodingError::Limit => ResourceFailure::Limit,
                EncodingError::Reservation => ResourceFailure::Reservation,
                EncodingError::Allocation => ResourceFailure::Allocation,
            })
    }

    /// Reserve additional string bytes under the same cumulative request account.
    ///
    /// # Errors
    /// Returns the checked representation, ceiling or allocator refusal.
    pub fn reserve_string(&mut self, out: &mut String, additional: usize) -> Result<(), ResourceFailure> {
        let requested = out.len().checked_add(additional).ok_or(ResourceFailure::Representation)?;
        if requested <= out.capacity() {
            return Ok(());
        }
        let next = self
            .usage
            .allocation_bytes
            .checked_add(requested)
            .ok_or(ResourceFailure::Representation)?;
        let calls = self
            .usage
            .allocation_calls
            .checked_add(1)
            .ok_or(ResourceFailure::Representation)?;
        if next > self.limit {
            return Err(ResourceFailure::Limit);
        }
        self.usage.allocation_bytes = next;
        self.usage.allocation_calls = calls;
        out.try_reserve_exact(requested - out.len())
            .map_err(|_| ResourceFailure::Allocation)
    }

    /// Admit a shared owner allocated by an infallible standard-library constructor.
    /// The request is charged before that constructor runs.
    pub(crate) fn admit_shared(&mut self, requested: usize) -> Result<(), ResourceFailure> {
        let next_calls = self
            .usage
            .allocation_calls
            .checked_add(1)
            .ok_or(ResourceFailure::Representation)?;
        let next_bytes = self
            .usage
            .allocation_bytes
            .checked_add(requested)
            .ok_or(ResourceFailure::Representation)?;
        if next_bytes > self.limit {
            return Err(ResourceFailure::Limit);
        }
        self.usage.allocation_calls = next_calls;
        self.usage.allocation_bytes = next_bytes;
        Ok(())
    }

    #[must_use]
    pub const fn usage(&self) -> &EncodingUsage {
        &self.usage
    }
}
