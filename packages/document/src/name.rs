//! Role-typed names of complete retained document bytes.

use core::fmt;
use core::marker::PhantomData;
#[cfg(feature = "naming")]
use std::sync::OnceLock;

#[cfg(feature = "naming")]
use crate::ByteLease;
#[cfg(feature = "naming")]
use pn_hash::{Blake3Hasher, Hasher};

/// A family's distinct complete-byte name role.
pub trait NameRole {}

/// A complete-byte, role-typed document name.
pub struct Name<R> {
    bytes: [u8; 32],
    role: PhantomData<fn() -> R>,
}

impl<R> Name<R> {
    /// Retain an expected or already computed word under a role.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self {
            bytes,
            role: PhantomData,
        }
    }

    /// Borrow the 32-byte word.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.bytes
    }

    /// Take the 32-byte word.
    #[must_use]
    pub const fn into_bytes(self) -> [u8; 32] {
        self.bytes
    }
}

impl<R> Copy for Name<R> {}
impl<R> Clone for Name<R> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<R> PartialEq for Name<R> {
    fn eq(&self, other: &Self) -> bool {
        self.bytes == other.bytes
    }
}
impl<R> Eq for Name<R> {}
impl<R> fmt::Debug for Name<R> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_tuple("Name").field(&self.bytes).finish()
    }
}

/// One completed name for the same sealed instance's retained bytes.
#[cfg(feature = "naming")]
#[doc(hidden)]
pub struct NameCell<R> {
    value: OnceLock<Name<R>>,
}

#[cfg(feature = "naming")]
impl<R: NameRole> NameCell<R> {
    /// Create an empty, inline name cell.
    #[must_use]
    pub const fn new() -> Self {
        Self { value: OnceLock::new() }
    }

    /// Demand the instance's complete byte lease and retain its ordinary-mode name.
    ///
    /// The callback is the declaring Doc's own infallible `bytes()` method.
    pub fn get_or_init(&self, bytes: impl FnOnce() -> ByteLease) -> &Name<R> {
        self.get_or_init_with(bytes, |lease| {
            let mut state = Blake3Hasher::new();
            state.write(lease);
            state.finish()
        })
    }

    fn get_or_init_with(&self, bytes: impl FnOnce() -> ByteLease, hash: impl FnOnce(&[u8]) -> [u8; 32]) -> &Name<R> {
        self.value.get_or_init(|| {
            let lease = bytes();
            Name::from_bytes(hash(lease.as_ref()))
        })
    }
}

#[cfg(feature = "naming")]
impl<R: NameRole> Default for NameCell<R> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "naming")]
impl<R> fmt::Debug for NameCell<R> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("NameCell")
    }
}

#[cfg(all(test, feature = "naming"))]
mod tests {
    use super::{NameCell, NameRole};
    use crate::ByteLease;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Role;
    impl NameRole for Role {}

    /// Concurrent demands enter the byte writer and hash operation once each.
    /// ´test:unit:name-cell-single-computation´
    #[test]
    fn name_cell_single_computation() {
        let cell = NameCell::<Role>::new();
        let writers = AtomicUsize::new(0);
        let hashes = AtomicUsize::new(0);
        let barrier = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            let mut threads: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        cell.get_or_init_with(
                            || {
                                writers.fetch_add(1, Ordering::SeqCst);
                                ByteLease::for_test(vec![1, 2, 3])
                            },
                            |_| {
                                hashes.fetch_add(1, Ordering::SeqCst);
                                [7; 32]
                            },
                        )
                    })
                })
                .collect();
            let first = threads.pop().unwrap().join().unwrap();
            for thread in threads {
                assert!(std::ptr::eq(thread.join().unwrap(), first));
            }
        });
        assert_eq!(writers.load(Ordering::SeqCst), 1);
        assert_eq!(hashes.load(Ordering::SeqCst), 1);
    }
}
