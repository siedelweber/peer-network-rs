//! Shared SHA-256 framing for the selected seal and approval messages.
//! Their frame changes in the following authentication cut.
use pn_interchange::{Array, Text, Value};
use sha2::{Digest, Sha256};

fn text(value: &str) -> Value {
    Value::Text(Text::from(value.to_owned()))
}

fn array(values: impl IntoIterator<Item = Value>) -> Value {
    Value::Array(Array::new(values))
}

pub(crate) fn framed(recipe: &str, tag: &str, fields: Vec<Value>) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(recipe.as_bytes());
    hash.update([0]);
    hash.update(array([text(tag), array(fields)]).to_canonical_bytes());
    hash.finalize().into()
}
