use pn_document::{
    __private::pn_cbor_serde::{DecodeError, Limits as CodecLimits},
    InstanceLimits, NameRecipe, ResourceFailure,
};
use pn_domain_types::{DeclaredReadError, KeyDoc, KeyRecipe};
use pn_envelope::{PairFault, Version};
use pn_hash::Hasher;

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

fn fixture() -> serde_json::Value {
    serde_json::from_str(include_str!("key-documents.json")).expect("fixed producer artifact")
}

/// Literal complete bytes and their independently calculated name match the declared writer.
/// ´claim:domain:key-document-bytes´
/// ´test:integration:key-bytes-and-name´
#[test]
fn key_bytes_and_name() {
    let row = fixture();
    let doc = KeyDoc::try_new(
        word(row["base_key"].as_str().unwrap()),
        word(row["blinder"].as_str().unwrap()),
        limits(),
    )
    .unwrap();
    let canonical = decode(row["canonical"].as_str().unwrap());
    assert_eq!(KeyRecipe::ID, "pn-domain-types/key-document/v0");
    assert_eq!(row["recipe"], KeyRecipe::ID);
    let mut recipe = KeyRecipe::start();
    recipe.write(&canonical);
    assert_eq!(recipe.finish(), word(row["name"].as_str().unwrap()));
    assert_eq!(canonical.len(), 104);
    assert_eq!(doc.bytes().as_ref(), canonical);
    assert_eq!(
        doc.name().as_bytes(),
        &word("0041edcc2eac46016dacb19aa3c204cfb24d1a8aace6d49fd0cf0319531664f4")
    );
    assert_eq!(doc.name().as_bytes(), &word(row["name"].as_str().unwrap()));
}

/// The declared reader refuses changed framing, stamp and body before yielding a Doc.
/// ´claim:domain:key-document-reading´
/// ´test:integration:key-read-order´
#[test]
fn key_read_order() {
    let row = fixture();
    let canonical = decode(row["canonical"].as_str().unwrap());
    let read = KeyDoc::read(&canonical, limits()).unwrap();
    assert_eq!(read.bytes().as_ref(), canonical);
    let mut wrong_stamp = canonical.clone();
    wrong_stamp[31] = 1;
    assert!(matches!(
        KeyDoc::read(&wrong_stamp, limits()),
        Err(DeclaredReadError::Patch(version)) if version == Version::new(1, 0, 0)
    ));
    let mut short_body = canonical.clone();
    short_body.pop();
    assert!(matches!(
        KeyDoc::read(&short_body, limits()),
        Err(DeclaredReadError::Canonical(DecodeError::Truncated { offset: 103 }))
    ));
    let mut wrong_namespace = canonical.clone();
    wrong_namespace[6] ^= 1;
    assert!(matches!(
        KeyDoc::read(&wrong_namespace, limits()),
        Err(DeclaredReadError::Pair(PairFault::Namespace))
    ));
    assert_eq!(&canonical[36..38], &[0x58, 0x20]);
    let mut nonpreferred = canonical.clone();
    nonpreferred[36] = 0x59;
    nonpreferred.insert(37, 0);
    assert!(matches!(
        KeyDoc::read(&nonpreferred, limits()),
        Err(DeclaredReadError::Canonical(DecodeError::NonPreferredHead { offset: 36 }))
    ));
    let mut low = limits();
    low.input_bytes = 103;
    assert!(matches!(
        KeyDoc::read(&canonical, low),
        Err(DeclaredReadError::Resource(ResourceFailure::Limit))
    ));
}

/// The fixed provider and assignment agree with the publication on first use.
/// ´claim:domain:key-document-schema´
/// ´test:integration:key-fixed-evidence´
#[test]
fn key_fixed_evidence() {
    let row = fixture();
    let doc = KeyDoc::read(&decode(row["canonical"].as_str().unwrap()), limits()).unwrap();
    assert_eq!(doc.bytes().as_ref().len(), 104);
    #[cfg(debug_assertions)]
    {
        let schema = pn_domain_types::__schema::key_schema().unwrap();
        let mut text = String::new();
        pn_cddl_serde::write_schema(
            schema,
            &mut text,
            pn_cddl_serde::SchemaLimits {
                source_bytes: 4096,
                output_bytes: 4096,
                allocation_bytes: 8_388_608,
                work: 1_048_576,
                depth: 32,
            },
        )
        .unwrap();
        assert_eq!(text, include_str!("../schema/key.cddl"));
    }
}
