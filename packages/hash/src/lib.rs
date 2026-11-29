//! Independent byte hashing protocol.
//!
//! Document feeding and naming belong to their upper libraries.

#[cfg(feature = "blake3")]
mod backend;
#[cfg(feature = "std-adapter")]
mod std_adapter;

#[cfg(feature = "blake3")]
pub use backend::{Blake3Hasher, DefaultHasher};
#[cfg(feature = "std-adapter")]
pub use std_adapter::StdHasher;

/// Feeds a value into a selected byte hasher.
pub trait Hash {
    /// Writes the value's bytes to `state`.
    fn hash<H: Hasher>(&self, state: &mut H);
}

/// Appends bytes and returns a non-resetting, 32-byte result.
pub trait Hasher {
    /// Appends `bytes` to the current input.
    fn write(&mut self, bytes: &[u8]);

    /// Returns the current result without resetting the input.
    fn finish(&self) -> [u8; 32];
}
