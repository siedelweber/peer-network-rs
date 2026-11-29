use crate::Hasher;

/// Projects a mirror hasher's first eight result bytes to a standard hasher result.
pub struct StdHasher<H> {
    inner: H,
}

impl<H> StdHasher<H> {
    /// Wraps a mirror hasher.
    pub const fn new(inner: H) -> Self {
        Self { inner }
    }

    /// Returns the wrapped mirror hasher.
    pub fn into_inner(self) -> H {
        self.inner
    }
}

impl<H: Hasher> std::hash::Hasher for StdHasher<H> {
    fn write(&mut self, bytes: &[u8]) {
        Hasher::write(&mut self.inner, bytes);
    }

    fn finish(&self) -> u64 {
        let bytes = Hasher::finish(&self.inner);
        let mut short = [0; 8];
        short.copy_from_slice(&bytes[..8]);
        u64::from_le_bytes(short)
    }
}
