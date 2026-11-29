use pn_hash::{Hash, Hasher};

struct Bytes(Vec<u8>);

impl Hash for Bytes {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write(&self.0);
    }
}

impl std::hash::Hash for Bytes {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        state.write(&[9]);
    }
}

#[derive(Default)]
struct Recording(Vec<u8>);

impl Hasher for Recording {
    fn write(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }

    fn finish(&self) -> [u8; 32] {
        [0; 32]
    }
}

impl std::hash::Hasher for Recording {
    fn write(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }

    fn finish(&self) -> u64 {
        0
    }
}

/// ´test:integration:dual-hash-traits´
#[test]
fn dual_hash_traits() {
    let value = Bytes(vec![1, 2, 3]);
    let mut mirror = Recording::default();
    Hash::hash(&value, &mut mirror);
    assert_eq!(mirror.0, [1, 2, 3]);
    let mut standard = Recording::default();
    std::hash::Hash::hash(&value, &mut standard);
    assert_eq!(standard.0, [9]);
}

#[cfg(feature = "blake3")]
/// # Panics
///
/// Panics only if a remainder below 251 cannot fit in `u8`, which arithmetic cannot arrange.
/// ´test:integration:chunks-and-finish´
#[test]
fn chunks_and_finish() {
    use pn_hash::Blake3Hasher;

    let input: Vec<u8> = (0..2049)
        .map(|i| u8::try_from(i % 251).expect("a remainder below 251 fits in u8"))
        .collect();
    let mut whole = Blake3Hasher::new();
    whole.write(&input[..2048]);
    // The authors' ordinary-mode rows 2048 and 2049, pinned in tests/ordinary_vectors.rs.
    let first = [
        231, 118, 182, 2, 140, 124, 210, 42, 77, 11, 161, 130, 168, 191, 98, 32, 93, 46, 245, 118, 70, 126, 131, 142, 214, 242,
        82, 155, 133, 251, 162, 74,
    ];
    assert_eq!(whole.finish(), first);
    assert_eq!(whole.finish(), first);
    whole.write(&input[2048..]);
    let appended = [
        95, 77, 114, 244, 13, 122, 95, 130, 177, 92, 162, 178, 228, 75, 29, 227, 194, 239, 134, 196, 38, 201, 92, 26, 240, 182,
        135, 149, 34, 86, 48, 48,
    ];
    assert_eq!(whole.finish(), appended);
    let mut split = Blake3Hasher::new();
    for chunk in input.chunks(137) {
        split.write(chunk);
    }
    assert_eq!(split.finish(), appended);
}
