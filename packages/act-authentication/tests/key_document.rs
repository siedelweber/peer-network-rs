use pn_act_authentication::key_document::{KeyDerivationError, WitnessKeyBindingError, bind_witness_key, derive_key};
use pn_act_authentication::verification::VerificationKey;
use pn_document::{__private::pn_cbor_serde::Limits as CodecLimits, InstanceLimits};
use pn_domain_types::{ActDoc, KeyDoc, WitnessedActDoc};

fn limits() -> InstanceLimits {
    InstanceLimits::new(
        4096,
        8_388_608,
        8_388_608,
        4096,
        8_388_608,
        1_048_576,
        32,
        CodecLimits {
            bytes: 4096,
            items: 128,
            depth: 32,
            scratch: 128,
            work: 1_048_576,
        },
    )
}

fn decode(text: &str) -> Vec<u8> {
    text.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            u8::from_str_radix(std::str::from_utf8(pair).expect("fixed ASCII fixture"), 16).expect("fixed hexadecimal fixture")
        })
        .collect()
}

fn word(text: &str) -> [u8; 32] {
    decode(text).try_into().expect("fixed 32-byte fixture")
}

fn rows() -> Vec<serde_json::Value> {
    serde_json::from_str::<serde_json::Value>(include_str!("key-tweak-vectors.json")).unwrap()["cases"]
        .as_array()
        .unwrap()
        .clone()
}

fn key_doc(row: &serde_json::Value) -> KeyDoc {
    KeyDoc::try_new(
        word(row["base"].as_str().unwrap()),
        word(row["blinder"].as_str().unwrap()),
        limits(),
    )
    .unwrap()
}

fn act() -> ActDoc {
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("../../domain-types/tests/common-documents.json")).unwrap();
    let row = fixture["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["label"] == "act-a")
        .unwrap();
    let words: Vec<_> = row["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| word(value.as_str().unwrap()))
        .collect();
    ActDoc::try_new(words[0], words[1], words[2], words[3], words[4], words[5], words[6], limits()).unwrap()
}

fn witness(act: &ActDoc, key: [u8; 32]) -> WitnessedActDoc {
    WitnessedActDoc::try_new(*act.name(), key, [0; 32], [0; 32], limits()).unwrap()
}

/// Independently calculated public D, N, H and q agree for every parity case.
/// ´claim:authentication:key-document-derivation´
/// ´test:integration:independent-derivation´
#[test]
fn independent_derivation() {
    let rows = rows();
    assert_eq!(rows.len(), 4);
    for row in rows {
        let doc = key_doc(&row);
        assert_eq!(doc.bytes().as_ref(), decode(row["document"].as_str().unwrap()));
        assert_eq!(doc.name().as_bytes(), &word(row["name"].as_str().unwrap()));
        assert_eq!(derive_key(&doc).unwrap(), word(row["key"].as_str().unwrap()));
    }
}

/// Binding compares the exact witness key and returns this document's typed name.
/// ´claim:authentication:witness-key-binding´
/// ´test:integration:witness-binding´
#[test]
fn witness_binding() {
    let act = act();
    let row = &rows()[0];
    let doc = key_doc(row);
    let key = word(row["key"].as_str().unwrap());
    let witness_doc = witness(&act, key);
    let bound = bind_witness_key(&doc, &witness_doc.open(&act).unwrap()).unwrap();
    assert_eq!(bound.key(), &key);
    assert_eq!(bound.name(), *doc.name());
    assert_eq!(bound.names(), [*doc.name()]);
    let mismatch = witness(&act, [0; 32]);
    assert_eq!(
        bind_witness_key(&doc, &mismatch.open(&act).unwrap()),
        Err(WitnessKeyBindingError::WitnessKeyMismatch)
    );
    let invalid = KeyDoc::try_new([0; 32], [0; 32], limits()).unwrap();
    assert_eq!(derive_key(&invalid), Err(KeyDerivationError::InvalidBase));
}

/// Each published signature verifies only under its derived key and chosen act message.
/// ´claim:authentication:key-document-signature´
/// ´test:integration:derived-signature´
#[test]
fn derived_signature() {
    for row in rows() {
        let key = VerificationKey::parse(&decode(row["key"].as_str().unwrap())).unwrap();
        let signature = decode(row["signature"].as_str().unwrap());
        let message = decode(row["message"].as_str().unwrap());
        key.verify(&signature, &message).unwrap();
        let base = VerificationKey::parse(&decode(row["base"].as_str().unwrap())).unwrap();
        assert!(base.verify(&signature, &message).is_err());
        let mut wrong_message = message;
        wrong_message[0] ^= 1;
        assert!(key.verify(&signature, &wrong_message).is_err());
    }
}
