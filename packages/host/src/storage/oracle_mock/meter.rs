//! Cumulative operation-owned logical reservations.
//! (´[PEERNETWORK-rule:storage:mock-meter]´)

use pn_oracle_consumer::{Allowance, Unable, Usage};

pub(super) struct Meter {
    allowance: Allowance,
    usage: Usage,
}

impl Meter {
    pub(super) const fn new(allowance: Allowance) -> Self {
        Self {
            allowance,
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
        Self::charge(&mut self.usage.rows, self.allowance.rows, amount)
    }

    pub(super) fn work(&mut self, amount: u64) -> Result<(), Unable> {
        Self::charge(&mut self.usage.work, self.allowance.work, amount)
    }

    pub(super) fn allocation(&mut self, amount: u64) -> Result<(), Unable> {
        Self::charge(&mut self.usage.allocation, self.allowance.allocation, amount)
    }

    pub(super) fn delivery(&mut self, amount: u64) -> Result<(), Unable> {
        Self::charge(&mut self.usage.delivery, self.allowance.delivery, amount)
    }

    fn charge(used: &mut u64, limit: u64, amount: u64) -> Result<(), Unable> {
        let next = used.checked_add(amount).ok_or(Unable::AllowanceSpent)?;
        if next > limit {
            return Err(Unable::AllowanceSpent);
        }
        *used = next;
        Ok(())
    }

    pub(super) fn vector<T>(&mut self, count: usize) -> Result<Vec<T>, Unable> {
        let item = u64::try_from(std::mem::size_of::<T>()).map_err(|_| Unable::AllowanceSpent)?;
        let requested = u64::try_from(count)
            .map_err(|_| Unable::AllowanceSpent)?
            .checked_mul(item)
            .ok_or(Unable::AllowanceSpent)?;
        self.allocation(requested)?;
        let mut output = Vec::new();
        output.try_reserve_exact(count).map_err(|_| Unable::Allocation)?;
        let actual = u64::try_from(output.capacity())
            .map_err(|_| Unable::AllowanceSpent)?
            .checked_mul(item)
            .ok_or(Unable::AllowanceSpent)?;
        self.allocation(actual.saturating_sub(requested))?;
        Ok(output)
    }
}
