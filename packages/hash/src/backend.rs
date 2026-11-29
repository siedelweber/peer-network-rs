use crate::Hasher;
use core::fmt;

/// Ordinary-mode BLAKE3 implementation of the byte-hashing protocol.
pub struct Blake3Hasher {
    state: blake3::Hasher,
}

impl Blake3Hasher {
    /// Creates an empty ordinary-mode hasher.
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: blake3::Hasher::new(),
        }
    }
}

impl Default for Blake3Hasher {
    fn default() -> Self {
        Self::new()
    }
}

impl Hasher for Blake3Hasher {
    fn write(&mut self, bytes: &[u8]) {
        self.state.update(bytes);
    }

    fn finish(&self) -> [u8; 32] {
        *self.state.finalize().as_bytes()
    }
}

impl fmt::Debug for Blake3Hasher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Blake3Hasher")
    }
}

/// The optional ordinary-mode implementation.
pub type DefaultHasher = Blake3Hasher;
