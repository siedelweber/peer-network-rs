#![cfg(feature = "hash-protocol")]

use pn_document::{InstanceLimits, NameRecipe, NameRole, NativeBytes, NativeNameRole, ResourceFailure};
use pn_hash::{Hash, Hasher};
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone, Copy, Default)]
struct ToyState {
    sum: u8,
    length: u8,
}

impl Hasher for ToyState {
    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.sum = self.sum.wrapping_add(*byte);
            self.length = self.length.wrapping_add(1);
        }
    }

    fn finish(&self) -> [u8; 32] {
        let snapshot = *self;
        let mut word = [0; 32];
        word[0] = snapshot.sum;
        word[1] = snapshot.length;
        word
    }
}

struct ToyRecipe;
impl NameRecipe for ToyRecipe {
    type State = ToyState;
    const ID: &'static str = "test:toy:sum-length";
    const WORK_PER_BYTE: usize = 2;
    const FIXED_WORK: usize = 3;
    const AUXILIARY_BYTES: usize = 4;
    fn start() -> Self::State {
        ToyState::default()
    }
}

/// This role is used only for native test preimages; it is not an admitted identity.
struct ToyRole;
impl NameRole for ToyRole {}
impl NativeNameRole for ToyRole {
    type Recipe = ToyRecipe;
}

struct OffsetRecipe;
impl NameRecipe for OffsetRecipe {
    type State = ToyState;
    const ID: &'static str = "test:toy:offset-sum-length";
    const WORK_PER_BYTE: usize = 2;
    const FIXED_WORK: usize = 3;
    const AUXILIARY_BYTES: usize = 4;
    fn start() -> Self::State {
        ToyState { sum: 7, length: 0 }
    }
}
/// This second native role has a distinct fixed recipe.
struct OffsetRole;
impl NameRole for OffsetRole {}
impl NativeNameRole for OffsetRole {
    type Recipe = OffsetRecipe;
}

fn limits(n: usize) -> InstanceLimits {
    InstanceLimits::new(
        n,
        0,
        std::mem::size_of::<NativeBytes<ToyRole>>() + pn_document::__private::shared_owner_size(),
        n,
        std::mem::size_of::<ToyState>() + ToyRecipe::AUXILIARY_BYTES,
        n * 3 + ToyRecipe::FIXED_WORK,
        0,
        pn_cbor_serde::Limits {
            bytes: 0,
            items: 0,
            depth: 0,
            scratch: 0,
            work: 0,
        },
    )
}

/// ´test:integration:full-retained-feed-and-recipe-vector´
#[test]
fn full_retained_feed_and_recipe_vector() {
    for source in [vec![], vec![0xff], vec![0xff, 0x00, 0xa0, 0x7f]] {
        let mut source = source;
        let expected = source.clone();
        let carrier = NativeBytes::<ToyRole>::retain(&source, &limits(source.len())).expect("admitted bytes");
        source.fill(0);
        assert_eq!(carrier.bytes().as_ref(), expected);
        assert_eq!(carrier.len(), expected.len());
        assert_eq!(carrier.is_empty(), expected.is_empty());
        let mut word = [0; 32];
        word[0] = expected.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte));
        word[1] = u8::try_from(expected.len()).expect("short hand-authored vector");
        assert_eq!(*carrier.name().as_bytes(), word);
        let lease = carrier.bytes();
        drop(carrier);
        assert_eq!(lease.as_ref(), expected);
    }
}

/// ´test:integration:changed-input-and-recipe-change-the-word´
#[test]
fn changed_input_and_recipe_change_the_word() {
    let first = NativeBytes::<ToyRole>::retain(&[0x49], &limits(1)).expect("first");
    let changed = NativeBytes::<ToyRole>::retain(&[0x4a], &limits(1)).expect("changed input");
    let offset = NativeBytes::<OffsetRole>::retain(&[0x49], &limits(1)).expect("changed recipe");
    assert_eq!(first.name().as_bytes()[..2], [0x49, 1]);
    assert_eq!(changed.name().as_bytes()[..2], [0x4a, 1]);
    assert_eq!(offset.name().as_bytes()[..2], [0x50, 1]);
}

/// ´test:integration:toy-protocol-conformance´
#[test]
fn toy_protocol_conformance() {
    assert!(ToyRecipe::AUXILIARY_BYTES >= std::mem::size_of::<ToyState>());
    let whole = {
        let mut state = ToyState::default();
        state.write(&[1, 2, 3]);
        state.finish()
    };
    let mut split = ToyState::default();
    split.write(&[1]);
    split.write(&[2, 3]);
    assert_eq!(split.finish(), whole);
    let mut one_byte = ToyState::default();
    for byte in [1, 2, 3] {
        one_byte.write(&[byte]);
    }
    assert_eq!(one_byte.finish(), whole);
    assert_eq!(split.finish(), whole);
    split.write(&[4]);
    let mut full = ToyState::default();
    full.write(&[1, 2, 3, 4]);
    assert_eq!(split.finish(), full.finish());
}

/// ´test:integration:every-used-limit-and-overflow´
#[test]
fn every_used_limit_and_overflow() {
    for n in [0, 1, 67] {
        let bytes = vec![3; n];
        let minimum = limits(n);
        NativeBytes::<ToyRole>::retain(&bytes, &minimum).expect("derived minima");
        let mut short = minimum;
        if n > 0 {
            short.input_bytes -= 1;
            assert!(matches!(
                NativeBytes::<ToyRole>::retain(&bytes, &short),
                Err(ResourceFailure::Limit)
            ));
            short = minimum;
            short.output_bytes -= 1;
            assert!(matches!(
                NativeBytes::<ToyRole>::retain(&bytes, &short),
                Err(ResourceFailure::Limit)
            ));
        }
        short = minimum;
        short.typed_bytes -= 1;
        assert!(matches!(
            NativeBytes::<ToyRole>::retain(&bytes, &short),
            Err(ResourceFailure::Limit)
        ));
        short = minimum;
        short.scratch_bytes -= 1;
        assert!(matches!(
            NativeBytes::<ToyRole>::retain(&bytes, &short),
            Err(ResourceFailure::Limit)
        ));
        short = minimum;
        short.validation_work -= 1;
        assert!(matches!(
            NativeBytes::<ToyRole>::retain(&bytes, &short),
            Err(ResourceFailure::Limit)
        ));
    }
    let mut overflow = limits(1);
    overflow.input_bytes = usize::MAX;
    overflow.output_bytes = usize::MAX;
    assert!(matches!(
        NativeBytes::<OverflowRole>::retain(&[1], &overflow),
        Err(ResourceFailure::Representation)
    ));
}

struct OverflowRecipe;
impl NameRecipe for OverflowRecipe {
    type State = ToyState;
    const ID: &'static str = "test:toy:overflow";
    const WORK_PER_BYTE: usize = usize::MAX;
    const FIXED_WORK: usize = 0;
    const AUXILIARY_BYTES: usize = 0;
    fn start() -> Self::State {
        ToyState::default()
    }
}
/// Native `OverflowRecipe` role for supplied-work overflow refusal.
struct OverflowRole;
impl NameRole for OverflowRole {}
impl NativeNameRole for OverflowRole {
    type Recipe = OverflowRecipe;
}

/// ´test:integration:allocation-refusal-at-byte-reservation´
#[test]
fn allocation_refusal_at_byte_reservation() {
    pn_cbor_serde::test_support::clear();
    pn_cbor_serde::test_support::fail_next();
    let result = NativeBytes::<ToyRole>::retain(&[9], &limits(1));
    assert!(matches!(result, Err(ResourceFailure::Allocation)));
    pn_cbor_serde::test_support::clear();
}

/// ´test:integration:generic-feed-appends-retained-bytes´
#[test]
fn generic_feed_appends_retained_bytes() {
    let carrier = NativeBytes::<ToyRole>::retain(&[1, 2], &limits(2)).expect("admitted bytes");
    let mut state = ToyState::default();
    state.write(&[8]);
    Hash::hash(&carrier, &mut state);
    assert_eq!(state.finish()[..2], [11, 3]);
    Hash::hash(&carrier, &mut state);
    assert_eq!(state.finish()[..2], [14, 5]);
}

/// A toy domain wrapper must validate before it gains domain standing.
struct ToyDoc(NativeBytes<ToyRole>);
impl ToyDoc {
    fn read(bytes: &[u8]) -> Option<Self> {
        let carrier = NativeBytes::<ToyRole>::retain(bytes, &limits(bytes.len())).ok()?;
        (carrier.bytes().as_ref().first() == Some(&0x42)).then_some(Self(carrier))
    }
}

/// ´test:integration:matching-transport-pair-can-fail-toy-domain´
#[test]
fn matching_transport_pair_can_fail_toy_domain() {
    let pair = NativeBytes::<ToyRole>::retain(&[0x41], &limits(1)).expect("transport pair");
    assert_eq!(pair.name().as_bytes()[0], 0x41);
    assert!(ToyDoc::read(pair.bytes().as_ref()).is_none());
    let accepted = ToyDoc::read(&[0x42]).expect("toy-valid form");
    assert_eq!(accepted.0.bytes().as_ref(), &[0x42]);
}

/// ´test:integration:accessors-do-not-repeat-hashing´
#[test]
fn accessors_do_not_repeat_hashing() {
    let carrier = NativeBytes::<CountRole>::retain(&[3], &limits(1)).expect("admitted bytes");
    let starts = COUNT_STARTS.load(Ordering::SeqCst);
    let writes = COUNT_WRITES.load(Ordering::SeqCst);
    let finishes = COUNT_FINISHES.load(Ordering::SeqCst);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            let carrier = &carrier;
            scope.spawn(move || {
                for _ in 0..20 {
                    assert_eq!(carrier.bytes().as_ref(), &[3]);
                    assert_eq!(carrier.name().as_bytes()[0], 3);
                }
            });
        }
    });
    assert_eq!(COUNT_STARTS.load(Ordering::SeqCst), starts);
    assert_eq!(COUNT_WRITES.load(Ordering::SeqCst), writes);
    assert_eq!(COUNT_FINISHES.load(Ordering::SeqCst), finishes);
}

static COUNT_STARTS: AtomicUsize = AtomicUsize::new(0);
static COUNT_WRITES: AtomicUsize = AtomicUsize::new(0);
static COUNT_FINISHES: AtomicUsize = AtomicUsize::new(0);
struct CountState(ToyState);
impl Hasher for CountState {
    fn write(&mut self, bytes: &[u8]) {
        COUNT_WRITES.fetch_add(1, Ordering::SeqCst);
        self.0.write(bytes);
    }
    fn finish(&self) -> [u8; 32] {
        COUNT_FINISHES.fetch_add(1, Ordering::SeqCst);
        self.0.finish()
    }
}
struct CountRecipe;
impl NameRecipe for CountRecipe {
    type State = CountState;
    const ID: &'static str = "test:toy:count";
    const WORK_PER_BYTE: usize = 2;
    const FIXED_WORK: usize = 3;
    const AUXILIARY_BYTES: usize = 4;
    fn start() -> Self::State {
        COUNT_STARTS.fetch_add(1, Ordering::SeqCst);
        CountState(ToyState::default())
    }
}
/// Native `CountRecipe` role for retained-name repeat-demand counts.
struct CountRole;
impl NameRole for CountRole {}
impl NativeNameRole for CountRole {
    type Recipe = CountRecipe;
}

/// A carrier computes the word used by `packages/envelope/tests/declarations.rs::native_reference_association`.
/// ´test:integration:native-reference-word-crosscheck´
#[test]
fn native_reference_word_crosscheck() {
    const TOY_REFERENCE_WORD: [u8; 32] = {
        let mut word = [0; 32];
        word[0] = 0x43;
        word[1] = 1;
        word
    };
    let decode = |hex: &str| {
        assert_eq!(hex.len() % 2, 0);
        hex.as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).expect("hex pair"), 16).expect("hex byte"))
            .collect::<Vec<_>>()
    };
    let mut fields = include_str!("native-reference-word.hex")
        .lines()
        .filter(|line| !line.starts_with('#'));
    let preimage = decode(fields.next().expect("preimage hex"));
    let word = decode(fields.next().expect("name hex"));
    assert!(fields.next().is_none());
    assert_eq!(preimage, [0x43]);
    assert_eq!(word, TOY_REFERENCE_WORD);
    let carrier = NativeBytes::<ToyRole>::retain(&preimage, &limits(preimage.len())).expect("native carrier");
    assert_eq!(carrier.name().as_bytes().as_slice(), word.as_slice());
}

// This dual-bound specimen compiles; it exposes the review obligation, not its discharge.
struct DualBoundRole;
impl NameRole for DualBoundRole {}
impl NativeNameRole for DualBoundRole {
    type Recipe = ToyRecipe;
}
#[cfg(feature = "naming")]
impl pn_document::DeclaredNameRole for DualBoundRole {
    type Recipe = OffsetRecipe;
}
fn dual_bound_specimen(_: pn_document::Name<DualBoundRole>, _: NativeBytes<DualBoundRole>) {}
#[cfg(feature = "naming")]
fn dual_declared_specimen<R: pn_document::DeclaredNameRole>() {}

/// ´test:integration:dual-bound-compiles-but-needs-review´
#[test]
fn dual_bound_compiles_but_needs_review() {
    let carrier = NativeBytes::<DualBoundRole>::retain(&[1], &limits(1)).expect("admitted bytes");
    dual_bound_specimen(pn_document::Name::from_bytes([1; 32]), carrier);
    #[cfg(feature = "naming")]
    dual_declared_specimen::<DualBoundRole>();
}
