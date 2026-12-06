use pn_interchange::{Map, Value};

#[path = "encoding/v3_cases.rs"]
mod v3_cases;

fn hex(text: &str) -> Vec<u8> {
    text.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}
fn field(row: &serde_json::Value, name: &str) -> Vec<u8> {
    hex(row[name].as_str().unwrap())
}
fn change_header(input: &[u8], key: u64, value: &Value) -> Vec<u8> {
    let Value::Map(m) = Value::from_canonical_bytes(input).unwrap() else {
        panic!("fixture map")
    };
    Value::Map(
        Map::new(m.iter().map(|(k, v)| {
            (
                k.clone(),
                if *k == Value::Unsigned(key) {
                    value.clone()
                } else {
                    v.clone()
                },
            )
        }))
        .unwrap(),
    )
    .to_canonical_bytes()
}
