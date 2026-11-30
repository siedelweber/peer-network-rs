#![cfg(feature = "serde")]

use std::cell::Cell;
use std::rc::Rc;

use pn_cbor_serde::serde::{Serialize, Serializer};
use pn_cbor_serde::{
    ErrorKind, Frame, Limits, Mode, NonePolicy, Profile, Ref, RefValue, Repr, encoded_profiled_len, from_profiled_slice,
    from_slice, to_profiled_slice,
};

fn limits() -> Limits {
    Limits {
        bytes: 256,
        items: 32,
        depth: 8,
        scratch: 32,
        work: 512,
    }
}

#[derive(Debug)]
struct Provider {
    calls: Rc<Cell<usize>>,
    word: [u8; 32],
}

impl RefValue for Provider {
    fn reference_word(&self) -> [u8; 32] {
        self.calls.set(self.calls.get() + 1);
        self.word
    }
}

/// Planning and Debug do not demand an opaque word; each emission does once.
/// ´test:integration:ref-is-deferred´
#[test]
fn ref_is_deferred() {
    let calls = Rc::new(Cell::new(0));
    let provider = Provider {
        calls: Rc::clone(&calls),
        word: [0x5a; 32],
    };
    let reference = Ref::new(provider);
    let plan = encoded_profiled_len(&reference, limits()).expect("plan");
    assert_eq!(plan.output_bytes(), 34);
    assert_eq!(calls.get(), 0);
    assert!(format!("{reference:?}").starts_with("Ref(Provider"));
    assert_eq!(calls.get(), 0);
    let mut out = [0xaau8; 40];
    let mut frames = [Frame::empty(); 8];
    let n = to_profiled_slice(&reference, &mut out, &mut frames, limits()).expect("write");
    assert_eq!(n, 34);
    assert_eq!(&out[..2], &[0x58, 0x20]);
    assert_eq!(&out[2..34], &[0x5a; 32]);
    assert_eq!(out[34], 0xaa);
    assert_eq!(calls.get(), 1);
    let read: Ref<[u8; 32]> = from_profiled_slice(&out[..n], &mut frames, limits()).expect("read");
    assert_eq!(read.word(), [0x5a; 32]);
    let profile = Profile::new(Mode::Canonical, Repr::Array, NonePolicy::Explicit);
    assert_eq!(
        from_slice::<Ref<[u8; 32]>>(&out[..n], &profile, &mut frames, limits())
            .expect("raw read")
            .word(),
        [0x5a; 32]
    );
    assert_eq!(
        from_profiled_slice::<Ref<[u8; 32]>>(&[0x41, 0x5a], &mut frames, limits())
            .expect_err("wrong width")
            .kind(),
        ErrorKind::Shape
    );
}

struct PanickingProvider;

impl RefValue for PanickingProvider {
    fn reference_word(&self) -> [u8; 32] {
        panic!("reference callback")
    }
}

/// A reference provider can unwind only after the writer has armed prefix cleanup.
/// ´test:integration:ref-unwind-clears-prefix´
#[test]
fn ref_unwind_clears_prefix() {
    let value = (1u8, Ref::new(PanickingProvider));
    let mut out = [0xaa; 64];
    let mut frames = [Frame::empty(); 8];
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = to_profiled_slice(&value, &mut out, &mut frames, limits());
    }));
    assert!(result.is_err());
    assert!(out[..2].iter().all(|byte| *byte == 0));
    assert!(out[2..].iter().all(|byte| *byte == 0xaa));
}

struct FalseReference;

struct ShortWord;

impl Serialize for ShortWord {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(&[0x5a; 31])
    }
}

struct ShortReference;

impl Serialize for ShortReference {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_newtype_struct("pn.cbor.ref32.v1", &ShortWord)
    }
}

impl Serialize for FalseReference {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_newtype_struct("pn.cbor.ref32.v1", &"12345678901234567890123456789012")
    }
}

/// A named reference writes exactly one 32-byte string.
/// ´test:integration:reference-name-requires-one-byte-string´
#[test]
fn reference_name_requires_one_byte_string() {
    let mut out = [0xaa; 64];
    let mut frames = [Frame::empty(); 8];
    let profile = Profile::new(Mode::Canonical, Repr::Array, NonePolicy::Explicit);
    let error = pn_cbor_serde::to_slice(&(1u8, FalseReference), &profile, &mut out, &mut frames, limits())
        .expect_err("text is not a reference word");
    assert_eq!(error.kind(), ErrorKind::Shape);
    assert!(out[..2].iter().all(|byte| *byte == 0));
    assert!(out[2..].iter().all(|byte| *byte == 0xaa));
    let error = pn_cbor_serde::to_slice(&(1u8, ShortReference), &profile, &mut out, &mut frames, limits())
        .expect_err("short byte string is not a reference word");
    assert_eq!(error.kind(), ErrorKind::Shape);
    assert!(out[..2].iter().all(|byte| *byte == 0));
    assert!(out[2..].iter().all(|byte| *byte == 0xaa));
}
