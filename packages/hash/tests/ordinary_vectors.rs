#![cfg(feature = "blake3")]

use pn_hash::{Blake3Hasher, Hasher};

// BLAKE3 authors' ordinary-mode vectors at public source revision
// 282d06646f0f47d90091e3413d0be2ba5bee3b1e, test_vectors/test_vectors.json.
// Each input byte at position i is i modulo 251; rows use the first 32 output bytes.
const ROWS: &[(usize, [u8; 32])] = &[
    (
        0,
        [
            175, 19, 73, 185, 245, 249, 161, 166, 160, 64, 77, 234, 54, 220, 201, 73, 155, 203, 37, 201, 173, 193, 18, 183, 204,
            154, 147, 202, 228, 31, 50, 98,
        ],
    ),
    (
        1,
        [
            45, 58, 222, 223, 241, 27, 97, 241, 76, 136, 110, 53, 175, 160, 54, 115, 109, 205, 135, 167, 77, 39, 181, 193, 81, 2,
            37, 208, 245, 146, 226, 19,
        ],
    ),
    (
        2048,
        [
            231, 118, 182, 2, 140, 124, 210, 42, 77, 11, 161, 130, 168, 191, 98, 32, 93, 46, 245, 118, 70, 126, 131, 142, 214,
            242, 82, 155, 133, 251, 162, 74,
        ],
    ),
    (
        2049,
        [
            95, 77, 114, 244, 13, 122, 95, 130, 177, 92, 162, 178, 228, 75, 29, 227, 194, 239, 134, 196, 38, 201, 92, 26, 240,
            182, 135, 149, 34, 86, 48, 48,
        ],
    ),
];

/// # Panics
///
/// Panics only if a remainder below 251 cannot fit in `u8`, which arithmetic cannot arrange.
/// ´test:integration:ordinary-authors-vectors´
#[test]
fn ordinary_authors_vectors() {
    for &(length, expected) in ROWS {
        let input: Vec<u8> = (0..length)
            .map(|i| u8::try_from(i % 251).expect("a remainder below 251 fits in u8"))
            .collect();
        let mut hasher = Blake3Hasher::new();
        hasher.write(&input);
        assert_eq!(hasher.finish(), expected, "input length {length}");
    }
}
