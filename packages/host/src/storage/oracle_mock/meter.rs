//! Cumulative operation-owned usage observations.
//! (´[PEERNETWORK-rule:storage:mock-meter]´)

use pn_oracle_consumer::{Unable, Usage};

pub(super) struct Meter {
    usage: Usage,
}

impl Meter {
    pub(super) const fn new() -> Self {
        Self {
            usage: Usage {
                rows: 0,
                work: 0,
                allocation: 0,
                delivery: 0,
            },
        }
    }

    pub(super) const fn usage(&self) -> Usage {
        self.usage
    }

    pub(super) fn fixed_outcome(&mut self) -> Result<(), Unable> {
        self.delivery(512)
    }

    pub(super) fn rows(&mut self, amount: u64) -> Result<(), Unable> {
        Self::observe(&mut self.usage.rows, amount)
    }

    pub(super) fn work(&mut self, amount: u64) -> Result<(), Unable> {
        Self::observe(&mut self.usage.work, amount)
    }

    pub(super) fn allocation(&mut self, amount: u64) -> Result<(), Unable> {
        Self::observe(&mut self.usage.allocation, amount)
    }

    pub(super) fn delivery(&mut self, amount: u64) -> Result<(), Unable> {
        Self::observe(&mut self.usage.delivery, amount)
    }

    fn observe(used: &mut u64, amount: u64) -> Result<(), Unable> {
        *used = used.checked_add(amount).ok_or(Unable::UsageNotRepresentable)?;
        Ok(())
    }

    pub(super) fn vector<T>(&mut self, count: usize) -> Result<Vec<T>, Unable> {
        let item = u64::try_from(std::mem::size_of::<T>()).map_err(|_| Unable::UsageNotRepresentable)?;
        let requested = u64::try_from(count)
            .map_err(|_| Unable::UsageNotRepresentable)?
            .checked_mul(item)
            .ok_or(Unable::UsageNotRepresentable)?;
        self.allocation(requested)?;
        let mut output = Vec::new();
        output.reserve_exact(count);
        let actual = u64::try_from(output.capacity())
            .map_err(|_| Unable::UsageNotRepresentable)?
            .checked_mul(item)
            .ok_or(Unable::UsageNotRepresentable)?;
        self.allocation(actual.saturating_sub(requested))?;
        Ok(output)
    }
}
