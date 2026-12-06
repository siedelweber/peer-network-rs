//! A private owning mapping; no byte export or signing operation is admitted.
//! (´[PEERNETWORK-amend:crypto:secret-home]´)
//!
//! The operations route has one typed protection and credential pair:
//!
//! ```
//! use pn_secret_home::{CredentialError, OperationsCredential, OperationsProtection, PasswordReceiver, VerifierReceiver};
//! fn construct() -> Result<OperationsCredential, CredentialError> {
//!     OperationsProtection::for_credential().map_err(CredentialError::Home)?.credential()
//! }
//! fn deliver(credential: &mut OperationsCredential, password: PasswordReceiver, verifier: VerifierReceiver) {
//!     let _ = credential.deliver_password(password);
//!     let _ = credential.deliver_verifier(verifier);
//! }
//! fn finish(credential: OperationsCredential) { let _ = credential.complete(); }
//! ```
//!
//! The generic mechanism and its former entry points are private:
//!
//! ```compile_fail,E0603
//! use pn_secret_home::Protection;
//! ```
//!
//! ```compile_fail,E0603
//! use pn_secret_home::Home;
//! ```
//!
//! ```compile_fail,E0432
//! use pn_secret_home::Staging;
//! ```
//!
//! ```compile_fail,E0603
//! use pn_secret_home::CompletionError;
//! ```
//!
//! ```compile_fail,E0599
//! use pn_secret_home::OperationsProtection;
//! fn arbitrary() { let _ = OperationsProtection::establish(4096); }
//! ```
//!
//! ```compile_fail,E0599
//! use pn_secret_home::OperationsProtection;
//! fn arbitrary(protection: &OperationsProtection) { let _ = protection.generate(32); }
//! ```
//!
//! ```compile_fail,E0599
//! use pn_secret_home::OperationsProtection;
//! fn arbitrary(protection: &OperationsProtection) { let _ = protection.import(&mut [0_u8; 32]); }
//! ```
//!
//! ```compile_fail,E0423
//! use pn_secret_home::OperationsProtection;
//! fn forge(protection: OperationsProtection) -> OperationsProtection { OperationsProtection(protection.0) }
//! ```
//!
//! Receiver types cannot be exchanged or converted to each other:
//!
//! ```compile_fail,E0308
//! use pn_secret_home::{OperationsCredential, VerifierReceiver};
//! fn wrong(credential: &mut OperationsCredential, verifier: VerifierReceiver) { let _ = credential.deliver_password(verifier); }
//! ```
//!
//! ```compile_fail,E0308
//! use pn_secret_home::{OperationsCredential, PasswordReceiver};
//! fn wrong(credential: &mut OperationsCredential, password: PasswordReceiver) { let _ = credential.deliver_verifier(password); }
//! ```
//!
//! ```compile_fail,E0277
//! use pn_secret_home::{OperationsCredential, VerifierReceiver};
//! fn wrong(credential: &mut OperationsCredential, verifier: VerifierReceiver) { let _ = credential.deliver_password(verifier.into()); }
//! ```
//!
//! ```compile_fail,E0277
//! use pn_secret_home::{OperationsCredential, PasswordReceiver};
//! fn wrong(credential: &mut OperationsCredential, password: PasswordReceiver) { let _ = credential.deliver_verifier(password.into()); }
//! ```
#![deny(unsafe_op_in_unsafe_fn)]

use rustix::mm::{Advice, MapFlags, ProtFlags};
use rustix::process::{DumpableBehavior, Resource, Rlimit};
use std::ffi::c_void;
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use zeroize::Zeroize;

static BUDGET: OnceLock<usize> = OnceLock::new();
static PAGE_SIZE: OnceLock<Result<usize, Error>> = OnceLock::new();
static RESERVED: AtomicUsize = AtomicUsize::new(0);

mod delivery;
pub use delivery::{AcquisitionError, DeliveryError, DeliveryFailure, PasswordReceiver, VerifierReceiver, acquire_receivers};

/// Content-free failure classes; operating-system details never contain a key.
/// (´[PEERNETWORK-amend:crypto:secret-home]´)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Platform,
    Protection,
    Budget,
    Mapping,
    Advice,
    Lock,
    Entropy,
    Size,
    Process,
}

// A held namespace descriptor prevents namespace inode reuse while an owner exists.
struct ProcessIdentity {
    pid: u32,
    namespace: Arc<std::fs::File>,
    task: Arc<std::fs::File>,
}

impl ProcessIdentity {
    fn acquire() -> Result<Self, Error> {
        Ok(Self {
            pid: std::process::id(),
            namespace: Arc::new(std::fs::File::open("/proc/self/ns/pid").map_err(|_| Error::Process)?),
            task: Arc::new(std::fs::File::open("/proc/self").map_err(|_| Error::Process)?),
        })
    }

    fn share(&self) -> Self {
        Self {
            pid: self.pid,
            namespace: Arc::clone(&self.namespace),
            task: Arc::clone(&self.task),
        }
    }

    fn is_current(&self) -> bool {
        #[cfg(test)]
        tests::IDENTITY_CHECKS.fetch_add(1, Ordering::SeqCst);
        if self.pid != std::process::id() {
            return false;
        }
        let Ok(held) = self.namespace.metadata() else {
            return false;
        };
        let Ok(current) = std::fs::metadata("/proc/self/ns/pid") else {
            return false;
        };
        if (held.dev(), held.ino()) != (current.dev(), current.ino()) {
            return false;
        }
        // Resolve through the retained proc directory, not a reusable PID path.
        // A fresh lookup cannot reuse a buffered proc read after the task exits.
        std::fs::metadata(format!("/proc/self/fd/{}/stat", self.task.as_raw_fd())).is_ok()
    }
}

/// Process-start protection and the declared total mapping budget.
/// (´[PEERNETWORK-amend:crypto:secret-home]´)
struct Protection {
    page: usize,
    budget: usize,
    process: ProcessIdentity,
}

impl std::fmt::Debug for Protection {
    /// Justified: This bootstrap carrier emits only a constant without process or budget details.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Protection")
    }
}

/// The closed operations credential protection surface.
/// (´[PEERNETWORK-amend:decomposition:secret-home-roles]´)
pub struct OperationsProtection(Protection);

impl std::fmt::Debug for OperationsProtection {
    /// Justified: The operations carrier reports only its type.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OperationsProtection")
    }
}

impl OperationsProtection {
    /// Establish the credential process's exact two-page budget.
    /// # Errors
    /// Refuses any failed process-protection or budget check.
    #[tracing::instrument(
        name = "amend:crypto:secret-home",
        fields(
            execution_owner = "SECRETHOME",
            claim_owner = "PEERNETWORK",
            claim_label = "amend:crypto:secret-home",
            source_item = "OperationsProtection::for_credential"
        ),
        ret
    )]
    pub fn for_credential() -> Result<Self, Error> {
        Protection::for_credential().map(Self)
    }

    /// Construct the existing independently generated password/verifier pair.
    /// # Errors
    /// Refuses failed acquisition, derivation or pairing.
    #[tracing::instrument(
        name = "amend:crypto:secret-home",
        fields(
            execution_owner = "SECRETHOME",
            claim_owner = "PEERNETWORK",
            claim_label = "amend:crypto:secret-home",
            source_item = "OperationsProtection::credential"
        ),
        ret
    )]
    pub fn credential(&self) -> Result<OperationsCredential, CredentialError> {
        self.0.credential()
    }
}

#[cfg(test)]
/// A borrowed import buffer with constant diagnostics and erasure on drop.
/// The caller's earlier copies remain its responsibility.
/// (´[PEERNETWORK-amend:crypto:secret-home]´)
struct Staging<'a>(&'a mut [u8]);

#[cfg(test)]
impl<'a> Staging<'a> {
    /// Justified: Bootstrap borrows caller staging without copying or observing its bytes, before the labelled import operation.
    fn acquire(bytes: &'a mut [u8]) -> Self {
        Self(bytes)
    }
}
#[cfg(test)]
impl std::fmt::Debug for Staging<'_> {
    /// Justified: Import staging diagnostics emit one constant without reading its bytes.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Staging([REDACTED])")
    }
}
#[cfg(test)]
impl Drop for Staging<'_> {
    /// Justified: Borrowed staging destruction erases the caller buffer without observation.
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl Protection {
    /// Establish exactly the two locked pages of the credential process.
    /// (´def:home:named-delivery´)
    /// # Errors
    /// Refuses an unavailable page size or any process-protection refusal.
    fn for_credential() -> Result<Self, Error> {
        let page = (*PAGE_SIZE.get_or_init(page_size))?;
        Self::establish(page.checked_mul(2).ok_or(Error::Budget)?)
    }

    /// Clear dumpability and the core limit, verify both, then admit one budget.
    /// Call at process start before accepting secret material or spawning workers.
    /// (´[PEERNETWORK-amend:crypto:secret-home]´)
    /// # Errors
    /// Refuses unsupported platforms, inaccessible kernel state or a budget
    /// outside the current memlock limit. Process protections are not rolled back.
    #[tracing::instrument(
        name = "amend:crypto:secret-home",
        fields(
            execution_owner = "SECRETHOME",
            claim_owner = "PEERNETWORK",
            claim_label = "amend:crypto:secret-home",
            source_item = "Protection::establish"
        ),
        ret
    )]
    fn establish(budget: usize) -> Result<Self, Error> {
        if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            return Err(Error::Platform);
        }
        let page = (*PAGE_SIZE.get_or_init(page_size))?;
        if budget == 0 || !budget.is_multiple_of(page) || budget > isize::MAX as usize {
            return Err(Error::Budget);
        }
        let limit = rustix::process::getrlimit(Resource::Memlock);
        if limit.current.is_some_and(|v| u64::try_from(budget).map_or(true, |b| b > v)) {
            return Err(Error::Budget);
        }
        rustix::process::set_dumpable_behavior(DumpableBehavior::NotDumpable).map_err(|_| Error::Protection)?;
        rustix::process::setrlimit(
            Resource::Core,
            Rlimit {
                current: Some(0),
                maximum: Some(0),
            },
        )
        .map_err(|_| Error::Protection)?;
        verify_process()?;
        if *BUDGET.get_or_init(|| budget) != budget {
            return Err(Error::Budget);
        }
        Ok(Self {
            page,
            budget,
            process: ProcessIdentity::acquire()?,
        })
    }

    /// Fill the new home directly from the OS; partial entropy failures erase it.
    /// (´[PEERNETWORK-amend:crypto:secret-home]´)
    /// # Errors
    /// Refuses failed protection, size, allocation, advice, locking or entropy.
    #[tracing::instrument(
        name = "amend:crypto:secret-home",
        fields(
            execution_owner = "SECRETHOME",
            claim_owner = "PEERNETWORK",
            claim_label = "amend:crypto:secret-home",
            source_item = "Protection::generate"
        ),
        ret
    )]
    #[cfg(test)]
    fn generate(&self, size: usize) -> Result<Home, Error> {
        self.generate_with(size, |bytes| getrandom::fill(bytes).map_err(|_| Error::Entropy))
    }

    /// Copy from caller staging, erasing that staging on success and refusal.
    /// Copies retained by the caller before this borrow are outside this contract.
    /// (´[PEERNETWORK-amend:crypto:secret-home]´)
    /// # Errors
    /// Refuses failed protection, size, allocation, advice or locking.
    #[tracing::instrument(
        name = "amend:crypto:secret-home",
        fields(
            execution_owner = "SECRETHOME",
            claim_owner = "PEERNETWORK",
            claim_label = "amend:crypto:secret-home",
            source_item = "Protection::import"
        ),
        ret
    )]
    #[cfg(test)]
    fn import(&self, staging: &mut Staging<'_>) -> Result<Home, Error> {
        let result = self.generate_with(staging.0.len(), |bytes| {
            bytes.copy_from_slice(staging.0);
            Ok(())
        });
        staging.0.zeroize();
        result
    }

    /// Justified: Acquisition inherits the public constructor boundary and never observes raw secret bytes.
    fn generate_with(&self, size: usize, fill: impl FnOnce(&mut [u8]) -> Result<(), Error>) -> Result<Home, Error> {
        if !self.process.is_current() {
            return Err(Error::Process);
        }
        verify_process()?;
        if size == 0 {
            return Err(Error::Size);
        }
        let len = size.checked_add(self.page - 1).ok_or(Error::Size)? / self.page * self.page;
        if len > self.budget || len > isize::MAX as usize {
            return Err(Error::Budget);
        }
        RESERVED
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
                n.checked_add(len).filter(|v| *v <= self.budget)
            })
            .map_err(|_| Error::Budget)?;
        let mut home = match Home::map(len, self.process.share()) {
            Ok(home) => home,
            Err(error) => {
                RESERVED.fetch_sub(len, Ordering::SeqCst);
                return Err(error);
            }
        };
        if home.pointer.is_null() {
            return Err(Error::Mapping);
        }
        home.protect()?;
        home.lock()?;
        fill(&mut home.checked_bytes()?[..size])?;
        Ok(home)
    }
}

/// Justified: Bootstrap checks only public kernel protection state and discards operating-system errors.
fn verify_process() -> Result<(), Error> {
    if rustix::process::dumpable_behavior().map_err(|_| Error::Protection)? != DumpableBehavior::NotDumpable
        || rustix::process::getrlimit(Resource::Core)
            != (Rlimit {
                current: Some(0),
                maximum: Some(0),
            })
    {
        return Err(Error::Protection);
    }
    Ok(())
}

/// Justified: Bootstrap decodes only the public platform page size and refuses unknown layouts.
fn page_size() -> Result<usize, Error> {
    // Linux x86_64 auxv consists of native-endian pairs of 64-bit words.
    let data = std::fs::read("/proc/self/auxv").map_err(|_| Error::Platform)?;
    for pair in data.as_chunks::<16>().0 {
        let key = u64::from_ne_bytes(pair[..8].try_into().map_err(|_| Error::Platform)?);
        if key == 6 {
            let size = usize::try_from(u64::from_ne_bytes(pair[8..].try_into().map_err(|_| Error::Platform)?))
                .map_err(|_| Error::Platform)?;
            if size.is_power_of_two() && isize::try_from(size).is_ok() {
                return Ok(size);
            }
        }
    }
    Err(Error::Platform)
}

/// A non-copying owner, with no public byte view or implicit cloning/formatting.
/// Only moves of this pointer-bearing handle are allowed; mapping bytes stay put.
/// (´[PEERNETWORK-amend:crypto:secret-home]´)
struct Home {
    pointer: *mut c_void,
    len: usize,
    process: ProcessIdentity,
    locked: bool,
    released: bool,
    completion: Option<Result<(), CompletionError>>,
}

impl std::fmt::Debug for Home {
    /// Justified: Secret-home diagnostics are constant regardless of secret contents or allocation address.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Home([REDACTED])")
    }
}

impl Home {
    // Justified: Only this owner creates anonymous mappings under the inventoried exception.
    #[expect(unsafe_code, reason = "owned anonymous mapping")]
    fn map(len: usize, process: ProcessIdentity) -> Result<Self, Error> {
        // SAFETY: The nonzero bounded length requests a fresh private readable/writable anonymous mapping, with no fixed address or overlapping allocation. This owner alone releases it.
        // (´[PEERNETWORK-cav:crypto:home-map]´)
        let pointer = unsafe {
            rustix::mm::mmap_anonymous(
                std::ptr::null_mut(),
                len,
                ProtFlags::READ | ProtFlags::WRITE,
                MapFlags::PRIVATE,
            )
        }
        .map_err(|_| Error::Mapping)?;
        Ok(Self {
            pointer,
            len,
            process,
            locked: false,
            released: false,
            completion: None,
        })
    }

    // Justified: Only the owned complete mapping receives fork and dump exclusion advice.
    #[expect(unsafe_code, reason = "owned mapping advice")]
    fn protect(&mut self) -> Result<(), Error> {
        #[cfg(test)]
        if tests::refuse_advice() {
            return Err(Error::Advice);
        }
        for advice in [Advice::LinuxDontDump, Advice::LinuxDontFork] {
            // SAFETY: This single owner holds the live page-aligned mapping with its original full length; no slice exists and neither advice changes the parent's readable/writable mapping.
            // (´[PEERNETWORK-cav:crypto:home-advice]´)
            unsafe { rustix::mm::madvise(self.pointer, self.len, advice) }.map_err(|_| Error::Advice)?;
        }
        Ok(())
    }

    // Justified: Lock only this allocation and refuse locking failure before writing secret material.
    #[expect(unsafe_code, reason = "owned mapping lock")]
    fn lock(&mut self) -> Result<(), Error> {
        // SAFETY: This single owner holds the live page-aligned mapping with its original full length; it has not been unmapped and no slice is active.
        // (´[PEERNETWORK-cav:crypto:home-lock]´)
        unsafe { rustix::mm::mlock(self.pointer, self.len) }.map_err(|_| Error::Lock)?;
        self.locked = true;
        Ok(())
    }

    // Justified: Operations require a live allocation and establish process identity before borrowing private mapping bytes.
    fn checked_bytes(&mut self) -> Result<&mut [u8], Error> {
        if self.released {
            return Err(Error::Mapping);
        }
        let current = self.process.is_current();
        #[cfg(test)]
        let current = current && !tests::refuse_ownership();
        if !current {
            return Err(Error::Process);
        }
        if self.pointer.is_null() {
            return Err(Error::Mapping);
        }
        Ok(self.bytes())
    }

    // Justified: The sole private byte view lends the owned initialized mapping after the caller's identity check.
    #[expect(unsafe_code, reason = "exclusive owned mapping bytes")]
    fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: checked_bytes or Drop established this process as the owner and checked that the pointer is non-null before this private call, with no intervening fork or mapping invalidation. This owner's non-null live readable/writable anonymous mapping is zero-initialized. Its original length is within one allocation and isize::MAX. The exclusive self borrow bounds the slice lifetime and excludes other accesses; release requires that borrow to end.
        // (´[PEERNETWORK-cav:crypto:home-bytes]´)
        unsafe { std::slice::from_raw_parts_mut(self.pointer.cast(), self.len) }
    }

    /// Justified: Destruction erases the whole private mapping without exporting or observing its contents.
    fn erase(&mut self) {
        self.bytes().zeroize();
    }

    // Justified: Unlock follows full-allocation erasure and the end of every byte borrow.
    #[expect(unsafe_code, reason = "owned mapping unlock")]
    fn unlock(&mut self) -> Result<(), rustix::io::Errno> {
        #[cfg(test)]
        if let Some(result) = tests::before_unlock() {
            return result;
        }
        // SAFETY: This single owner still holds the live page-aligned mapping and its original full length; all byte borrows have ended and the mapping has not been released.
        // (´[PEERNETWORK-cav:crypto:home-unlock]´)
        unsafe { rustix::mm::munlock(self.pointer, self.len) }
    }

    // Justified: Release only the original owned mapping after erasure, with no surviving byte references.
    #[expect(unsafe_code, reason = "owned mapping release")]
    fn unmap(&mut self) -> Result<(), rustix::io::Errno> {
        #[cfg(test)]
        if let Some(result) = tests::before_unmap() {
            return result;
        }
        // SAFETY: This single owner releases its original page-aligned mapping and full length exactly once; no Rust reference survives and no later operation uses the pointer.
        // (´[PEERNETWORK-cav:crypto:home-unmap]´)
        unsafe { rustix::mm::munmap(self.pointer, self.len) }
    }
}

impl Drop for Home {
    /// Justified: Destruction erases in place before unlock and release without observing secret data.
    fn drop(&mut self) {
        if self.completion.is_some() {
            #[cfg(test)]
            if !self.released && self.process.is_current() && !self.pointer.is_null() {
                tests::observe_retained(self.bytes());
            }
            return;
        }
        // DONTFORK removes the mapping in a child. An inherited handle must not touch it.
        if self.released || !self.process.is_current() {
            return;
        }
        if !self.pointer.is_null() {
            self.erase();
            #[cfg(test)]
            tests::observe_erased(self.bytes());
        }
        let _ = self.release();
    }
}

#[cfg(test)]
mod tests;

/// Content-free completion failure; both cleanup results remain distinguishable.
/// (´[PEERNETWORK-amend:crypto:secret-home]´)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CompletionError {
    Ownership,
    Cleanup { unlock: bool, unmap: bool },
}

impl std::fmt::Display for CompletionError {
    /// Justified: Completion diagnostics format only a fixed public failure class.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Ownership => "home ownership unconfirmed",
            Self::Cleanup { .. } => "home cleanup unconfirmed",
        })
    }
}

impl std::error::Error for CompletionError {}

impl Home {
    /// Consume the home and confirm erasure, unlock and release, without exporting bytes.
    /// A refused attempt is not retried by Drop; its unreleased mapping remains reserved.
    /// (´[PEERNETWORK-amend:crypto:secret-home]´)
    /// # Errors
    /// Returns ownership refusal before byte access, or both unconfirmed cleanup flags.
    #[tracing::instrument(
        name = "amend:crypto:secret-home",
        fields(
            execution_owner = "SECRETHOME",
            claim_owner = "PEERNETWORK",
            claim_label = "amend:crypto:secret-home",
            source_item = "Home::complete"
        ),
        ret
    )]
    fn complete(mut self) -> Result<(), CompletionError> {
        #[cfg(test)]
        tests::CHECKED_COMPLETIONS.with(|count| count.set(count.get() + 1));
        self.finish()
    }

    // Justified: Cache the content-free result so consuming completion and fallback destruction never repeat an attempt.
    fn finish(&mut self) -> Result<(), CompletionError> {
        if let Some(result) = self.completion {
            return result;
        }
        let result = self.finish_once();
        self.completion = Some(result);
        result
    }

    // Justified: The checked slice establishes ownership once and erases the entire allocation without exporting it.
    fn finish_once(&mut self) -> Result<(), CompletionError> {
        let bytes = self.checked_bytes().map_err(|_| CompletionError::Ownership)?;
        bytes.zeroize();
        #[cfg(test)]
        tests::observe_erased(bytes);
        self.release()
    }

    // Justified: Cleanup follows erasure; only successful unmapping releases the allocation reservation.
    fn release(&mut self) -> Result<(), CompletionError> {
        if self.released {
            return Ok(());
        }
        let unlock = self.locked && self.unlock().is_err();
        if !unlock {
            self.locked = false;
        }
        let unmap = self.unmap().is_err();
        if !unmap {
            self.released = true;
            self.locked = false;
            RESERVED.fetch_sub(self.len, Ordering::SeqCst);
            #[cfg(test)]
            tests::released();
        }
        if unlock || unmap {
            Err(CompletionError::Cleanup { unlock, unmap })
        } else {
            Ok(())
        }
    }
}

const PASSWORD_LENGTH: usize = 64;
const WORKSPACE_LENGTH: usize = 414;

/// Content-free refusal of protected credential construction or completion.
/// (´def:home:protected-verifier´)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialError {
    Home(Error),
    Derivation,
    Pairing,
    Completion,
}

impl std::fmt::Display for CredentialError {
    /// Justified: `CredentialError` diagnostics contain only constant failure classes.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Home(_) => "credential home refused",
            Self::Derivation => "credential derivation refused",
            Self::Pairing => "credential pairing refused",
            Self::Completion => "credential completion unconfirmed",
        })
    }
}

impl std::error::Error for CredentialError {}

/// One role's password and matching verifier, retained only in two protected homes.
/// No byte accessor, output capability or implicit copy is admitted.
/// (´def:home:protected-verifier´)
pub struct OperationsCredential {
    password: Home,
    verifier: Home,
}

impl std::fmt::Debug for OperationsCredential {
    /// Justified: The credential reports its role without reading either mapping.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OperationsCredential([REDACTED])")
    }
}

impl Protection {
    /// Construct one independent role password and its verifier in two locked pages.
    /// The protected consumer remains held for its temporary-inventory review.
    /// (´def:home:protected-verifier´)
    /// # Errors
    /// Refuses insufficient budget, protection or entropy failure, derivation or pairing failure.
    fn credential(&self) -> Result<OperationsCredential, CredentialError> {
        self.credential_with(|bytes| getrandom::fill(bytes).map_err(|_| Error::Entropy))
    }

    // Justified: The private entropy seam fills only protected destinations; production selects the OS and tests supply public fixtures.
    fn credential_with(
        &self,
        mut entropy: impl FnMut(&mut [u8]) -> Result<(), Error>,
    ) -> Result<OperationsCredential, CredentialError> {
        if WORKSPACE_LENGTH > self.page || PASSWORD_LENGTH > self.page || self.budget / self.page < 2 {
            return Err(CredentialError::Home(Error::Budget));
        }
        let password = self
            .generate_with(PASSWORD_LENGTH, |bytes| {
                entropy(&mut bytes[..32])?;
                for i in (0..32).rev() {
                    let mut value = bytes[i];
                    bytes[2 * i] = b"0123456789abcdef"[usize::from(value >> 4)];
                    bytes[2 * i + 1] = b"0123456789abcdef"[usize::from(value & 15)];
                    value.zeroize();
                }
                Ok(())
            })
            .map_err(CredentialError::Home)?;
        let verifier = self
            .generate_with(WORKSPACE_LENGTH, |bytes| entropy(&mut bytes[135..151]))
            .map_err(CredentialError::Home)?;
        let mut credential = OperationsCredential { password, verifier };
        credential.populate()?;
        #[cfg(test)]
        tests::corrupt_credential(&mut credential);
        credential.check_pair()?;
        Ok(credential)
    }
}

impl OperationsCredential {
    /// Erase and complete both homes, attempting both even when one refuses.
    /// (´def:home:protected-verifier´)
    /// # Errors
    /// Reports unconfirmed completion if either home's checked completion refuses.
    #[tracing::instrument(
        name = "amend:crypto:secret-home",
        fields(
            execution_owner = "SECRETHOME",
            claim_owner = "PEERNETWORK",
            claim_label = "amend:crypto:secret-home",
            source_item = "OperationsCredential::complete"
        ),
        ret
    )]
    pub fn complete(self) -> Result<(), CredentialError> {
        let password = self.password.complete();
        let verifier = self.verifier.complete();
        if password.is_err() || verifier.is_err() {
            Err(CredentialError::Completion)
        } else {
            Ok(())
        }
    }

    // Justified: Protected derivation copies only between disjoint regions of the owned locked workspace and clears all working regions before returning.
    fn populate(&mut self) -> Result<(), CredentialError> {
        let password = self.password.checked_bytes().map_err(CredentialError::Home)?;
        let workspace = self.verifier.checked_bytes().map_err(CredentialError::Home)?;
        let (actual, rest) = workspace[..WORKSPACE_LENGTH].split_at_mut(135);
        let (salt, work) = rest.split_at_mut(16);
        let (keys, expected) = work.split_at_mut(128);
        let result = derive_credential(&password[..PASSWORD_LENGTH], salt, keys, expected);
        if result.is_ok() {
            actual.copy_from_slice(expected);
        }
        work.zeroize();
        result
    }

    // Justified: Pairing returns only a verdict after recomputation inside the same locked workspace; no compared byte leaves either home.
    fn check_pair(&mut self) -> Result<(), CredentialError> {
        let password = self.password.checked_bytes().map_err(CredentialError::Home)?;
        let workspace = self.verifier.checked_bytes().map_err(CredentialError::Home)?;
        let (actual, rest) = workspace[..WORKSPACE_LENGTH].split_at_mut(135);
        let (salt, work) = rest.split_at_mut(16);
        let (keys, expected) = work.split_at_mut(128);
        let result = derive_credential(&password[..PASSWORD_LENGTH], salt, keys, expected).and_then(|()| {
            let difference = actual
                .iter()
                .zip(expected.iter())
                .fold(0_u8, |difference, (a, b)| difference | (a ^ b));
            if difference == 0 {
                Ok(())
            } else {
                Err(CredentialError::Pairing)
            }
        });
        work.zeroize();
        result
    }
}

// Justified: Each primitive borrow ends with its call and every destination is a disjoint region of the caller's locked workspace.
fn derive_credential(password: &[u8], salt: &[u8], keys: &mut [u8], verifier: &mut [u8]) -> Result<(), CredentialError> {
    use pn_credential_derivation::{Input, Output};
    let (salted, rest) = keys.split_at_mut(32);
    let (client, rest) = rest.split_at_mut(32);
    let (stored, server) = rest.split_at_mut(32);
    // (´cav:home:primitive-password´)
    pn_credential_derivation::salted_password(
        Input(password),
        Input(salt),
        pn_credential_derivation::MAX_ITERATIONS,
        Output(salted),
    )
    .map_err(|_| CredentialError::Derivation)?;
    // (´cav:home:primitive-client´)
    pn_credential_derivation::mac(Input(salted), Input(b"Client Key"), Output(client))
        .map_err(|_| CredentialError::Derivation)?;
    // (´cav:home:primitive-server´)
    pn_credential_derivation::mac(Input(salted), Input(b"Server Key"), Output(server))
        .map_err(|_| CredentialError::Derivation)?;
    // (´cav:home:primitive-stored´)
    pn_credential_derivation::stored_key(Input(client), Output(stored)).map_err(|_| CredentialError::Derivation)?;
    // (´cav:home:primitive-verifier´)
    pn_credential_derivation::verifier(Input(salt), Input(stored), Input(server), Output(verifier))
        .map_err(|_| CredentialError::Derivation)
}
