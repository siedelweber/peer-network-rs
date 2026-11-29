//! Development-only reservation controls for canonical encoding tests.

use std::cell::{Cell, RefCell};

/// Requested bytes, charged call count, and charged cumulative bytes.
pub type Requests = Vec<(usize, usize, usize)>;
thread_local! {
    static REQUESTS: RefCell<Requests> = const { RefCell::new(Vec::new()) };
    static FAIL_NEXT: Cell<bool> = const { Cell::new(false) };
    static ARMED: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn requested(amount: usize, usage: &crate::EncodingUsage) -> Result<(), ()> {
    if ARMED.with(Cell::get) {
        REQUESTS.with_borrow_mut(|calls| calls.push((amount, usage.allocation_calls, usage.allocation_bytes)));
    }
    if FAIL_NEXT.with(|flag| flag.replace(false)) {
        return Err(());
    }
    Ok(())
}

/// Clear the current thread's reservation record and failure request.
pub fn clear() {
    REQUESTS.with_borrow_mut(Vec::clear);
    FAIL_NEXT.with(|flag| flag.set(false));
    ARMED.with(|armed| armed.set(true));
}

/// Refuse the next executed reservation on this thread.
pub fn fail_next() {
    FAIL_NEXT.with(|flag| flag.set(true));
}

/// Recorded reservation requests on the current thread.
pub fn calls() -> Requests {
    ARMED.with(|armed| armed.set(false));
    REQUESTS.with_borrow(Clone::clone)
}

/// Assert that all executed reservations were charged before the site ran.
///
/// # Panics
/// Panics when the captured requests and usage disagree, which a correct reservation path cannot arrange.
pub fn accounted(usage: &crate::EncodingUsage) {
    let mut total = 0;
    for (index, (amount, count, bytes)) in calls().into_iter().enumerate() {
        total += amount;
        assert_eq!(count, index + 1, "charge precedes reservation-site execution");
        assert_eq!(bytes, total, "bytes charged before site execution");
    }
    assert_eq!(usage.allocation_bytes, total, "usage retains exact requests on every outcome");
    assert_eq!(usage.allocation_calls, calls().len());
}
