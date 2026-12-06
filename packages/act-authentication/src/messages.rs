//! Shared ordinary BLAKE3 framing for the selected seal and approval messages.
use pn_hash::{Blake3Hasher, Hasher};
use pn_interchange::{Array, Text, Value};

fn text(value: &str) -> Value {
    Value::Text(Text::from(value.to_owned()))
}

fn array(values: impl IntoIterator<Item = Value>) -> Value {
    Value::Array(Array::new(values))
}

pub(crate) fn framed(recipe: &str, tag: &str, fields: Vec<Value>) -> [u8; 32] {
    let mut hash = Blake3Hasher::new();
    hash.write(recipe.as_bytes());
    hash.write(&[0]);
    hash.write(&array([text(tag), array(fields)]).to_canonical_bytes());
    hash.finish()
}
