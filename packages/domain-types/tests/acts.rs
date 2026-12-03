#[path = "support/family.rs"]
mod family;
#[path = "support/observe.rs"]
mod observe_support;

use family::{fixture, hex, limits, pairs, row, word};
use pn_document::{FieldError, InstanceLimits, ShapeKind};
use pn_domain_types::{ActDoc, ActName, ActsDoc, ActsOpenError, WitnessedActDoc};
use pn_envelope::{DeclaredConstructError, DeclaredReadError};
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};
use tracing::Level;

fn act(row: &serde_json::Value) -> ActDoc {
    let words: Vec<_> = row["members"]
        .as_array()
        .expect("members")
        .iter()
        .map(|value| word(value.as_str().expect("word")))
        .collect();
    ActDoc::try_new(words[0], words[1], words[2], words[3], words[4], words[5], words[6], limits()).expect("act")
}
fn witness(row: &serde_json::Value) -> WitnessedActDoc {
    let words: Vec<_> = row["members"]
        .as_array()
        .expect("members")
        .iter()
        .map(|value| word(value.as_str().expect("word")))
        .collect();
    WitnessedActDoc::try_new(ActName::from_bytes(words[0]), words[1], words[2], words[3], limits()).expect("witness")
}

/// Literal array order, complete bytes and names agree for four lists.
/// ´claim:domain:common-acts-canonical´
/// ´test:integration:acts-zero-bytes´
#[test]
fn acts_zero_bytes() {
    let values = fixture();
    for label in ["acts-empty", "acts-one", "acts-two", "acts-reverse"] {
        let expected = row(&values, label);
        let pairs = pairs(expected);
        let bytes = hex(expected["canonical"].as_str().expect("canonical"));
        let doc = ActsDoc::try_new(pairs.clone(), limits()).expect("construct");
        assert_eq!(doc.pairs(), pairs);
        assert_eq!(doc.bytes().as_ref(), bytes);
        assert_eq!(doc.name().as_bytes(), &word(expected["name"].as_str().expect("name")));
        assert_eq!(ActsDoc::read(&bytes, limits()).expect("read").bytes().as_ref(), bytes);
    }
}

/// Count, first act and first witness name are compared in that order.
/// ´claim:domain:common-acts-pair´
/// ´test:integration:acts-open-order´
#[test]
fn acts_open_order() {
    let values = fixture();
    let act_a = act(row(&values, "act-a"));
    let act_b = act(row(&values, "act-b"));
    let witness_a = witness(row(&values, "witness-a"));
    let witness_b = witness(row(&values, "witness-b"));
    let opened = [
        witness_a.open(&act_a).expect("first"),
        witness_b.open(&act_b).expect("second"),
    ];
    let doc = ActsDoc::try_new(pairs(row(&values, "acts-two")), limits()).expect("list");
    let empty = ActsDoc::try_new(Vec::new(), limits()).expect("empty list");
    assert!(empty.open(&[]).expect("empty association").witnesses().is_empty());
    assert_eq!(
        doc.open(&opened[..1]).unwrap_err(),
        ActsOpenError::Count { expected: 2, actual: 1 }
    );
    assert_eq!(doc.open(&opened).expect("match").witnesses().len(), 2);
    let wrong = [
        witness_b.open(&act_b).expect("second"),
        witness_a.open(&act_a).expect("first"),
    ];
    assert_eq!(
        doc.open(&wrong[..1]).unwrap_err(),
        ActsOpenError::Count { expected: 2, actual: 1 }
    );
    assert_eq!(doc.open(&wrong).unwrap_err(), ActsOpenError::PairActName { index: 0 });
    let mut wrong_pair = pairs(row(&values, "acts-two"));
    wrong_pair[0].1[31] ^= 1;
    let mismatched = ActsDoc::try_new(wrong_pair, limits()).expect("mismatched list");
    let capture = observe_support::RefusalCapture {
        level: Level::INFO,
        next: Arc::new(AtomicU64::new(0)),
        events: Arc::new(Mutex::new(Vec::new())),
    };
    let events = Arc::clone(&capture.events);
    tracing::subscriber::with_default(capture, || {
        assert_eq!(
            mismatched.open(&opened).unwrap_err(),
            ActsOpenError::PairWitnessName { index: 0 }
        );
    });
    let events = events.lock().expect("capture");
    let refusals: Vec<_> = events
        .iter()
        .filter(|(name, _, _)| name == "inv:identity:document-reference")
        .collect();
    assert_eq!(refusals.len(), 1);
    assert_eq!(refusals[0].2.get("operation").map(String::as_str), Some("acts-open"));
    assert_eq!(refusals[0].2.get("source_item").map(String::as_str), Some("ActsDoc::open"));
}

/// ´test:integration:acts-body-refusals´
#[test]
fn acts_body_refusals() {
    let values = fixture();
    let mut bytes = hex(row(&values, "acts-one")["canonical"].as_str().expect("canonical"));
    let body = bytes.len() - 70;
    bytes[body] = 0x82;
    assert!(matches!(
        ActsDoc::read(&bytes, limits()),
        Err(DeclaredReadError::Canonical(_))
    ));
    let mut same = pairs(row(&values, "acts-one"));
    same.push(same[0]);
    assert!(matches!(
        ActsDoc::try_new(same, limits()),
        Err(DeclaredConstructError::Fields(FieldError::Rule(_)))
    ));
    let mut two = hex(row(&values, "acts-two")["canonical"].as_str().expect("canonical"));
    let stamp = two.windows(5).position(|w| w == [0x01, 0x83, 0, 0, 0]).expect("stamp");
    let first_act = 42 + 1 + 1 + 2;
    let second_act = first_act + 69;
    let first_name = two[first_act..first_act + 32].to_vec();
    two[second_act..second_act + 32].copy_from_slice(&first_name);
    two[stamp + 2] = 1;
    two[stamp + 4] = 1;
    assert!(matches!(
        ActsDoc::read(&two, limits()),
        Err(DeclaredReadError::Fields(FieldError::Rule(_)))
    ));
    let last_width = two.len() - 33;
    two[last_width] = 31;
    two.pop();
    assert!(matches!(ActsDoc::read(&two, limits()),
        Err(DeclaredReadError::Fields(FieldError::Rows(cause)))
        if (cause.field, cause.row, cause.cell, cause.kind)
            == (0, 1, Some(1), ShapeKind::ByteWidth)));
}

/// ´test:integration:acts-storage-boundary´
#[test]
fn acts_storage_boundary() {
    let values = fixture();
    let pairs = pairs(row(&values, "acts-two"));
    let threshold = (0..4096)
        .find(|&bound| {
            let mut cap: InstanceLimits = limits();
            cap.typed_bytes = bound;
            ActsDoc::try_new(pairs.clone(), cap).is_ok()
        })
        .expect("threshold");
    let mut cap = limits();
    cap.typed_bytes = threshold - 1;
    assert!(ActsDoc::try_new(pairs, cap).is_err());
}
