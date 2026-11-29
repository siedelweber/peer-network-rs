#![cfg(feature = "std-adapter")]

use pn_hash::{Hasher, StdHasher};

#[derive(Default)]
struct Mock {
    writes: Vec<Vec<u8>>,
}

impl Hasher for Mock {
    fn write(&mut self, bytes: &[u8]) {
        self.writes.push(bytes.to_vec());
    }

    fn finish(&self) -> [u8; 32] {
        core::array::from_fn(|i| u8::try_from(i).expect("the 32 array indices fit in u8"))
    }
}

/// ´test:integration:std-projection-little-endian´
#[test]
fn std_projection_little_endian() {
    let adapter = StdHasher::new(Mock::default());
    assert_eq!(std::hash::Hasher::finish(&adapter), 506_097_522_914_230_528);
}

/// ´test:integration:adapter-write-delegates´
#[test]
fn adapter_write_delegates() {
    let mut adapter = StdHasher::new(Mock::default());
    std::hash::Hasher::write(&mut adapter, &[3, 5]);
    std::hash::Hasher::write(&mut adapter, &[8]);
    assert_eq!(adapter.into_inner().writes, [vec![3, 5], vec![8]]);
}
