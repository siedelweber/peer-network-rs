//! Role-typed names of complete retained document bytes.

use core::fmt;
use core::marker::PhantomData;
#[cfg(feature = "naming")]
use std::sync::OnceLock;

#[cfg(feature = "hash-protocol")]
use crate::ByteLease;
#[cfg(all(feature = "hash-protocol", not(feature = "naming")))]
use pn_hash::Hasher as _;
#[cfg(feature = "naming")]
use pn_hash::Hasher;

/// A family's distinct complete-byte name role.
///
/// A role bound under `NativeNameRole` is never a declared Doc's name role.
/// The compiler does not enforce this, so review checks it whenever a declared Doc selects its name role, including a role defined in another crate (´[PEERNETWORK-sig:xchg:native-naming]´).
pub trait NameRole {}

/// A fixed complete-byte naming recipe selected by a role.
///
/// Its state must be an infallible, allocation-free, fixed-workspace 32-byte adapter.
/// Writes append independently of chunking; finish is stable, does not reset,
/// and allows later writes. The declared costs include initialization and finish.
/// A recipe's identity includes its route, complete preimage construction and output-byte convention.
#[cfg(feature = "hash-protocol")]
pub trait NameRecipe {
    /// State of a fresh invocation of this recipe.
    type State: pn_hash::Hasher;
    /// Identifier of the complete domain recipe.
    const ID: &'static str;
    /// Upper work units per input byte.
    const WORK_PER_BYTE: usize;
    /// Upper work units for initialization and one finish.
    const FIXED_WORK: usize;
    /// Peak workspace beyond the state, including finish snapshots.
    const AUXILIARY_BYTES: usize;
    /// Create a newly initialized state.
    fn start() -> Self::State;
}

/// A declared document role with one compiled recipe over its complete canonical bytes.
/// (´[PEERNETWORK-sig:xchg:declared-naming]´)
/// A name demand without the binding is refused by the type checker:
/// ```compile_fail,E0599
/// use pn_document::{NameCell, NameRole};
/// struct Plain;
/// impl NameRole for Plain {}
/// let cell = NameCell::<Plain>::new();
/// let _ = cell.get_or_init(|| panic!("no lease needed"));
/// ```
#[cfg(feature = "naming")]
pub trait DeclaredNameRole: NameRole {
    /// The role's sole declared naming recipe in this build.
    type Recipe: NameRecipe;
}

/// A native role with one compiled recipe; the declared-route exclusion on `NameRole` is a review duty.
/// A dual-bound role compiles, so both binding sites must be checked.
/// A name under another role cannot be used for association:
/// ```compile_fail,E0308
/// use pn_document::{Name, NameRole};
/// struct Native;
/// struct Other;
/// impl NameRole for Native {}
/// impl NameRole for Other {}
/// let native = Name::<Native>::from_bytes([1; 32]);
/// let other = Name::<Other>::from_bytes([1; 32]);
/// assert_eq!(native, other);
/// ```
/// A role without a recipe cannot select a native carrier:
/// ```compile_fail,E0277
/// use pn_document::{NameRole, NativeBytes};
/// struct Plain;
/// impl NameRole for Plain {}
/// fn needs_recipe(_: NativeBytes<Plain>) {}
/// ```
#[cfg(feature = "hash-protocol")]
pub trait NativeNameRole: NameRole {
    /// The role's sole native naming recipe in this build.
    type Recipe: NameRecipe;
}

/// Compute the production word from the complete retained lease.
#[cfg(feature = "hash-protocol")]
pub(crate) fn native_word<R: NativeNameRole>(bytes: &ByteLease) -> Name<R> {
    let mut state = R::Recipe::start();
    state.write(bytes.as_ref());
    Name::from_bytes(state.finish())
}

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
}

#[cfg(feature = "naming")]
impl<R: DeclaredNameRole> NameCell<R> {
    /// Demand the declaring Doc's complete byte lease and retain the role's name.
    ///
    /// The callback is invoked only by the empty cell's initializer.
    #[tracing::instrument(
        name = "rule:observe:spans",
        skip(bytes),
        fields(
            execution_owner = "DOCMODEL",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "NameCell::get_or_init",
            callback_role = "declaring-doc-bytes"
        ),
        ret
    )]
    pub fn get_or_init(&self, bytes: impl FnOnce() -> ByteLease) -> &Name<R> {
        self.value.get_or_init(|| {
            let lease = bytes();
            let mut state = R::Recipe::start();
            state.write(lease.as_ref());
            Name::from_bytes(state.finish())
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
    use super::{DeclaredNameRole, NameCell, NameRecipe, NameRole};
    use crate::ByteLease;
    use pn_hash::Hasher;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Role;
    impl NameRole for Role {}
    impl DeclaredNameRole for Role {
        type Recipe = TestRecipe;
    }

    static STARTS: AtomicUsize = AtomicUsize::new(0);
    static WRITES: AtomicUsize = AtomicUsize::new(0);
    static FINISHES: AtomicUsize = AtomicUsize::new(0);

    struct TestRecipe;
    struct TestState {
        seen: [u8; 3],
        len: usize,
    }
    impl Hasher for TestState {
        fn write(&mut self, bytes: &[u8]) {
            WRITES.fetch_add(1, Ordering::SeqCst);
            self.seen[self.len..self.len + bytes.len()].copy_from_slice(bytes);
            self.len += bytes.len();
        }
        fn finish(&self) -> [u8; 32] {
            FINISHES.fetch_add(1, Ordering::SeqCst);
            let mut word = [7; 32];
            word[..self.len].copy_from_slice(&self.seen[..self.len]);
            word
        }
    }
    impl NameRecipe for TestRecipe {
        type State = TestState;
        const ID: &'static str = "test:declared:name-cell";
        const WORK_PER_BYTE: usize = 1;
        const FIXED_WORK: usize = 1;
        const AUXILIARY_BYTES: usize = 32;
        fn start() -> Self::State {
            STARTS.fetch_add(1, Ordering::SeqCst);
            TestState { seen: [0; 3], len: 0 }
        }
    }

    /// Concurrent demands enter the byte writer and hash operation once each.
    /// ´test:unit:name-cell-single-computation´
    #[test]
    fn name_cell_single_computation() {
        let cell = NameCell::<Role>::new();
        let writers = AtomicUsize::new(0);
        STARTS.store(0, Ordering::SeqCst);
        WRITES.store(0, Ordering::SeqCst);
        FINISHES.store(0, Ordering::SeqCst);
        let barrier = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            let mut threads: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        cell.get_or_init(|| {
                            writers.fetch_add(1, Ordering::SeqCst);
                            ByteLease::for_test(vec![1, 2, 3])
                        })
                    })
                })
                .collect();
            let first = threads.pop().unwrap().join().unwrap();
            for thread in threads {
                assert!(std::ptr::eq(thread.join().unwrap(), first));
            }
        });
        assert_eq!(writers.load(Ordering::SeqCst), 1);
        assert_eq!(STARTS.load(Ordering::SeqCst), 1);
        assert_eq!(WRITES.load(Ordering::SeqCst), 1);
        assert_eq!(FINISHES.load(Ordering::SeqCst), 1);
        let name = cell.get_or_init(|| panic!("cached name demanded bytes"));
        assert_eq!(&name.as_bytes()[..3], &[1, 2, 3]);
        assert!(name.as_bytes()[3..].iter().all(|byte| *byte == 7));
        assert_eq!(STARTS.load(Ordering::SeqCst), 1);
        assert_eq!(WRITES.load(Ordering::SeqCst), 1);
        assert_eq!(FINISHES.load(Ordering::SeqCst), 1);
    }
}
