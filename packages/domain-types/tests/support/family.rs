use pn_document::{__private::pn_cbor_serde::Limits as CodecLimits, InstanceLimits};

pub fn limits() -> InstanceLimits {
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

pub fn fixture() -> serde_json::Value {
    serde_json::from_str(include_str!("../common-documents.json")).expect("literal fixture")
}

pub fn hex(text: &str) -> Vec<u8> {
    text.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).expect("hex pair"), 16).expect("hex word"))
        .collect()
}

pub fn word(text: &str) -> [u8; 32] {
    hex(text).try_into().expect("32-byte word")
}

pub fn row<'a>(value: &'a serde_json::Value, label: &str) -> &'a serde_json::Value {
    value["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .find(|row| row["label"] == label)
        .expect("fixture row")
}

pub fn pairs(row: &serde_json::Value) -> Vec<([u8; 32], [u8; 32])> {
    row["members"]
        .as_array()
        .expect("pairs")
        .iter()
        .map(|pair| {
            (
                word(pair[0].as_str().expect("first")),
                word(pair[1].as_str().expect("second")),
            )
        })
        .collect()
}
