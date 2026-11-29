use std::collections::BTreeMap;
use std::fmt;

use pn_cbor_serde::serde;
use serde::Deserialize;
use serde::de::{DeserializeSeed, SeqAccess, Visitor};
use serde::ser::{Serialize, SerializeMap, SerializeSeq, SerializeStruct, SerializeTuple};

use super::{BridgeError, deserialize_validated, serialize_reserved};
use crate::internal::budget::{AllocationLedger, ReservedBytes, ResourceFailure};
use pn_cbor_serde::decode::{CanonicalUsage, view::validate_view};
use pn_cbor_serde::test_support as budget_tests;

#[derive(Debug, PartialEq, Eq)]
struct FixedWord([u8; 2]);

impl Serialize for FixedWord {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(&self.0)
    }
}

impl<'de> serde::Deserialize<'de> for FixedWord {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct WordVisitor;

        impl<'de> Visitor<'de> for WordVisitor {
            type Value = FixedWord;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("two bytes")
            }

            fn visit_borrowed_bytes<E: serde::de::Error>(self, bytes: &'de [u8]) -> Result<Self::Value, E> {
                let array = <[u8; 2]>::try_from(bytes).map_err(|_| E::custom("two bytes required"))?;
                Ok(FixedWord(array))
            }
        }

        deserializer.deserialize_bytes(WordVisitor)
    }
}

struct ClosedSeed;

struct BoolSeed;

impl<'de> DeserializeSeed<'de> for BoolSeed {
    type Value = bool;

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        bool::deserialize(deserializer)
    }
}

impl<'de> DeserializeSeed<'de> for ClosedSeed {
    type Value = (u64, FixedWord);

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        struct TupleVisitor;

        impl<'de> Visitor<'de> for TupleVisitor {
            type Value = (u64, FixedWord);

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a fixed two-element tuple")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<Self::Value, A::Error> {
                let number = sequence
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::custom("missing number"))?;
                let word = sequence
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::custom("missing word"))?;
                Ok((number, word))
            }
        }

        deserializer.deserialize_tuple(2, TupleVisitor)
    }
}

fn closed_tuple() -> (u64, FixedWord) {
    (42, FixedWord([1, 2]))
}

/// A closed tuple round trips through literal canonical bytes and a validated seed.
/// ´test:unit:reserved-tuple-round-trip´
#[test]
fn reserved_tuple_round_trip() {
    let mut ledger = AllocationLedger::new(6);
    let mut output = ReservedBytes::new(6, &mut ledger).unwrap();
    serialize_reserved(&closed_tuple(), &mut output).unwrap();
    assert_eq!(output.as_slice(), [0x82, 0x18, 0x2a, 0x42, 1, 2]);
    let mut usage = CanonicalUsage::default();
    let view = validate_view(output.as_slice(), 1024, &mut usage).unwrap();
    assert_eq!(deserialize_validated(ClosedSeed, view).unwrap(), closed_tuple());

    let mut map = BTreeMap::new();
    map.insert(1u64, true);
    map.insert(2u64, false);
    let mut map_ledger = AllocationLedger::new(5);
    let mut map_output = ReservedBytes::new(5, &mut map_ledger).unwrap();
    serialize_reserved(&map, &mut map_output).unwrap();
    assert_eq!(map_output.as_slice(), [0xa2, 1, 0xf5, 2, 0xf4]);

    let mut bool_ledger = AllocationLedger::new(1);
    let mut bool_output = ReservedBytes::new(1, &mut bool_ledger).unwrap();
    serialize_reserved(&true, &mut bool_output).unwrap();
    assert_eq!(bool_output.as_slice(), [0xf5]);
    let bool_view = validate_view(bool_output.as_slice(), 1024, &mut usage).unwrap();
    assert!(deserialize_validated(BoolSeed, bool_view).unwrap());
}

struct UnknownSequence;

impl Serialize for UnknownSequence {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let sequence = serializer.serialize_seq(None)?;
        sequence.end()
    }
}

struct NamedStruct;

impl Serialize for NamedStruct {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut structure = serializer.serialize_struct("NamedStruct", 1)?;
        structure.serialize_field("name", &1u64)?;
        structure.end()
    }
}

struct DescendingMap;

impl Serialize for DescendingMap {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(2))?;
        map.serialize_entry(&2u64, &true)?;
        map.serialize_entry(&1u64, &false)?;
        map.end()
    }
}

struct TextKeyMap;

impl Serialize for TextKeyMap {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(1))?;
        map.serialize_entry("key", &true)?;
        map.end()
    }
}

struct ShortMap;

impl Serialize for ShortMap {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(2))?;
        map.serialize_entry(&1u64, &true)?;
        map.end()
    }
}

struct SwallowedElementRefusal;

impl Serialize for SwallowedElementRefusal {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut tuple = serializer.serialize_tuple(1)?;
        drop(tuple.serialize_element(&-1i64));
        tuple.serialize_element(&1u64)?;
        tuple.end()
    }
}

fn assert_refusal<T: Serialize>(output: &mut ReservedBytes, value: &T, failure: BridgeError) {
    assert_eq!(serialize_reserved(value, output), Err(failure));
    assert_eq!(output.as_slice(), &[0u8; 0]);
}

/// Unsupported or misshaped serde events refuse without publishing a partial value, and the seed refuses mismatched validated input.
/// ´test:unit:unsupported-event-refuses´
#[test]
fn unsupported_event_refuses() {
    let mut ledger = AllocationLedger::new(16);
    let mut output = ReservedBytes::new(16, &mut ledger).unwrap();
    assert_refusal(&mut output, &UnknownSequence, BridgeError::Unsupported);
    assert_refusal(&mut output, &NamedStruct, BridgeError::Unsupported);
    assert_refusal(&mut output, &-1i64, BridgeError::Unsupported);
    assert_refusal(&mut output, &DescendingMap, BridgeError::Shape);
    assert_refusal(&mut output, &TextKeyMap, BridgeError::Shape);
    assert_refusal(&mut output, &ShortMap, BridgeError::Shape);
    assert_refusal(&mut output, &(1u64, -1i64), BridgeError::Unsupported);
    assert_refusal(&mut output, &SwallowedElementRefusal, BridgeError::Unsupported);

    let mut usage = CanonicalUsage::default();
    let float_view = validate_view(&[0xfa, 0, 0, 0, 0x14], 1024, &mut usage).unwrap();
    assert_eq!(deserialize_validated(BoolSeed, float_view), Err(BridgeError::Shape));
    let wide_word = [0x82, 0x18, 0x2a, 0x43, 1, 2, 3];
    let wide_view = validate_view(&wide_word, 1024, &mut usage).unwrap();
    assert_eq!(deserialize_validated(ClosedSeed, wide_view), Err(BridgeError::Shape));
}

/// Exact capacity succeeds while length, ceiling and allocation refusals retain their category.
/// ´test:unit:reserved-capacity-and-allocator-refuse´
#[test]
fn reserved_capacity_and_allocator_refuse() {
    let mut exact_ledger = AllocationLedger::new(6);
    let mut exact = ReservedBytes::new(6, &mut exact_ledger).unwrap();
    serialize_reserved(&closed_tuple(), &mut exact).unwrap();
    assert_eq!(exact.as_slice().len(), 6);
    assert_eq!(exact_ledger.usage().allocation_calls, 1);
    assert_eq!(exact_ledger.usage().allocation_bytes, 6);

    let mut short_ledger = AllocationLedger::new(5);
    let mut short = ReservedBytes::new(5, &mut short_ledger).unwrap();
    assert_eq!(
        serialize_reserved(&closed_tuple(), &mut short),
        Err(BridgeError::Resource(ResourceFailure::Limit))
    );
    assert_eq!(short.as_slice(), &[0u8; 0]);

    let mut below_reservation = AllocationLedger::new(5);
    assert_eq!(
        ReservedBytes::new(6, &mut below_reservation).unwrap_err(),
        ResourceFailure::Limit
    );

    let mut overflow_ledger = AllocationLedger::new(usize::MAX);
    assert_eq!(
        overflow_ledger.reserve(&mut Vec::<u16>::new(), usize::MAX),
        Err(ResourceFailure::Representation)
    );

    budget_tests::clear();
    budget_tests::fail_next();
    let mut failing_ledger = AllocationLedger::new(6);
    assert_eq!(
        ReservedBytes::new(6, &mut failing_ledger).unwrap_err(),
        ResourceFailure::Allocation
    );
    budget_tests::clear();
}

/// A broken private reservation reaches the reserved-write invariant assertion.
/// ´test:unit:reserved-overrun-panics´
#[test]
#[should_panic(expected = "inv:xchg:document-budget: reserved write fits")]
fn reserved_overrun_panics() {
    let mut ledger = AllocationLedger::new(6);
    let mut output = ReservedBytes::new(6, &mut ledger).unwrap();
    output.discard_reservation_for_test();
    let _ = serialize_reserved(&closed_tuple(), &mut output);
}
