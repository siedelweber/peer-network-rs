//! Caller-owned scratch slots and completion accounting for the slice bridge.

use crate::profile::{Error, ErrorKind, Limits, Profile};

/// Opaque scratch for one compound or key span.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub(crate) expected: Option<usize>,
    pub(crate) seen: usize,
    pub(crate) direct: usize,
    pub(crate) pending: bool,
    pub(crate) prior: Option<(usize, usize)>,
    pub(crate) key: Option<(usize, usize)>,
    pub(crate) stream_profile: Option<Profile>,
    pub(crate) stream_map: bool,
}

impl Frame {
    /// An unused scratch slot.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            expected: None,
            seen: 0,
            direct: 0,
            pending: false,
            prior: None,
            key: None,
            stream_profile: None,
            stream_map: false,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Completion {
    pub(crate) roots: usize,
    pub(crate) open: usize,
    pub(crate) valid: bool,
}

pub(crate) const fn traversal_complete(c: Completion) -> bool {
    c.roots == 1 && c.open == 0 && c.valid
}

fn assert_completion(completion: Completion) {
    // inv:xchg:bridge-publication: every published traversal has closed its compounds.
    let failed = if completion.roots != 1 {
        "roots"
    } else if completion.open != 0 {
        "open-compounds"
    } else {
        "counts"
    };
    debug_assert!(traversal_complete(completion), "inv:xchg:bridge-publication {failed}");
}

pub(crate) struct Account {
    pub(crate) limits: Limits,
    pub(crate) items: usize,
    pub(crate) work: usize,
    pub(crate) roots: usize,
    pub(crate) open: usize,
    pub(crate) used: usize,
    pub(crate) failure: Option<ErrorKind>,
    pub(crate) counts_agree: bool,
}

impl Account {
    pub(crate) const fn new(limits: Limits) -> Self {
        Self {
            limits,
            items: 0,
            work: 0,
            roots: 0,
            open: 0,
            used: 0,
            failure: None,
            counts_agree: true,
        }
    }

    pub(crate) fn fail(&mut self, kind: ErrorKind, offset: Option<usize>) -> Error {
        if self.failure.is_none() {
            self.failure = Some(kind);
        }
        Error::new(kind, offset)
    }

    pub(crate) fn count(&mut self, amount: usize, offset: Option<usize>) -> Result<(), Error> {
        let Some(next) = self.work.checked_add(amount) else {
            return Err(self.fail(ErrorKind::Overflow, offset));
        };
        if next > self.limits.work {
            return Err(self.fail(ErrorKind::Limit, offset));
        }
        self.work = next;
        Ok(())
    }

    pub(crate) fn item(&mut self, offset: Option<usize>) -> Result<(), Error> {
        let Some(depth) = self.open.checked_add(1) else {
            return Err(self.fail(ErrorKind::Overflow, offset));
        };
        if depth > self.limits.depth {
            return Err(self.fail(ErrorKind::Limit, offset));
        }
        let Some(next) = self.items.checked_add(1) else {
            return Err(self.fail(ErrorKind::Overflow, offset));
        };
        if next > self.limits.items {
            return Err(self.fail(ErrorKind::Limit, offset));
        }
        self.count(1, offset)?;
        self.items = next;
        if self.open == 0 {
            self.roots = self
                .roots
                .checked_add(1)
                .ok_or_else(|| self.fail(ErrorKind::Overflow, offset))?;
        }
        Ok(())
    }

    pub(crate) fn enter(&mut self) -> Result<(), Error> {
        let Some(next) = self.open.checked_add(1) else {
            return Err(self.fail(ErrorKind::Overflow, None));
        };
        self.open = next;
        Ok(())
    }

    pub(crate) fn leave(&mut self) -> Result<(), Error> {
        self.open = self.open.checked_sub(1).ok_or_else(|| self.fail(ErrorKind::Overflow, None))?;
        Ok(())
    }

    pub(crate) fn reserve(&mut self, slots: usize, available: usize) -> Result<usize, Error> {
        let Some(next) = self.used.checked_add(slots) else {
            return Err(self.fail(ErrorKind::Overflow, None));
        };
        if next > self.limits.scratch || next > available {
            return Err(self.fail(ErrorKind::Scratch, None));
        }
        let first = self.used;
        self.used = next;
        Ok(first)
    }

    pub(crate) fn complete(&self) -> Completion {
        Completion {
            roots: self.roots,
            open: self.open,
            valid: self.counts_agree && self.failure.is_none(),
        }
    }

    pub(crate) fn finish(&mut self) -> Result<(), Error> {
        if let Some(kind) = self.failure {
            return Err(Error::new(kind, None));
        }
        if self.roots != 1 || self.open != 0 || !self.counts_agree {
            return Err(self.fail(ErrorKind::Shape, None));
        }
        assert_completion(self.complete());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[cfg(debug_assertions)]
    use super::*;

    /// A private mock disturbs only the open-compound count after release checks.
    /// ´test:unit:unfinished-root-panics´
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "inv:xchg:bridge-publication open-compounds")]
    fn unfinished_root_panics() {
        let limits = Limits {
            bytes: 1,
            items: 1,
            depth: 1,
            scratch: 0,
            work: 1,
        };
        let mut account = Account::new(limits);
        account.item(None).expect("root admitted");
        account.finish().expect("release checks passed");
        account.work = usize::MAX;
        assert_eq!(account.count(1, None).expect_err("work overflow").kind(), ErrorKind::Overflow);
        account.work = 1;
        account.failure = None;
        let mut completion = account.complete();
        completion.open = 1;
        assert_completion(completion);
    }
}
