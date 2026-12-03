//! Independent, literal-preimage fixtures for the initial common documents.
//!
//! This finite producer does not use a document serializer or its name cell.

use pn_hash::{Blake3Hasher, Hasher};
use std::fmt::Write as _;

const ACT_PREFIX: &[u8] = b"\xa3\x00\x78\x19org.peer-network.test.act\x01\x83\x00\x00\x00\x02\x87";
const WITNESS_PREFIX: &[u8] = b"\xa3\x00\x78\x21org.peer-network.test.act.witness\x01\x83\x00\x00\x00\x02\x84";
const KEY_PREFIX: &[u8] = b"\xa3\x00\x78\x19org.peer-network.test.key\x01\x83\x00\x00\x00\x02\x82";
const PATH: &str = "packages/domain-types/tests/common-documents.json";
const KEY_PATH: &str = "packages/domain-types/tests/key-documents.json";

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(&mut out, "{byte:02x}").expect("writing to String cannot fail");
    }
    out
}

fn complete(prefix: &[u8], words: &[[u8; 32]]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(prefix.len() + words.len() * 34);
    bytes.extend_from_slice(prefix);
    for word in words {
        bytes.extend_from_slice(&[0x58, 0x20]);
        bytes.extend_from_slice(word);
    }
    bytes
}

fn name(bytes: &[u8]) -> [u8; 32] {
    let mut state = Blake3Hasher::new();
    state.write(bytes);
    state.finish()
}

fn row(label: &str, role: &str, words: &[[u8; 32]], prefix: &[u8]) -> serde_json::Value {
    let canonical = complete(prefix, words);
    serde_json::json!({
        "label": label,
        "role": role,
        "members": words.iter().map(|word| hex(word)).collect::<Vec<_>>(),
        "canonical": hex(&canonical),
        "name": hex(&name(&canonical)),
        "length": canonical.len(),
        "recipe": if role == "act" { "pn-act-authentication/common-act/v2" } else { "pn-act-authentication/witnessed-act/v2" },
    })
}

fn artifact() -> String {
    let a = std::array::from_fn::<_, 7, _>(|index| [u8::try_from(index + 1).expect("fixed index"); 32]);
    let mut b = a;
    b[6] = [8; 32];
    let a_bytes = complete(ACT_PREFIX, &a);
    let b_bytes = complete(ACT_PREFIX, &b);
    let witness_a = [name(&a_bytes), [9; 32], [10; 32], [11; 32]];
    let witness_b = [name(&b_bytes), [9; 32], [10; 32], [11; 32]];
    let value = serde_json::json!({
        "source": "Literal CBOR prefixes and fixed public words; names are direct pn-hash/blake3 results.",
        "cases": [
            row("act-a", "act", &a, ACT_PREFIX),
            row("act-b", "act", &b, ACT_PREFIX),
            row("witness-a", "witness", &witness_a, WITNESS_PREFIX),
            row("witness-b", "witness", &witness_b, WITNESS_PREFIX),
        ],
    });
    let mut output = serde_json::to_string_pretty(&value).expect("finite JSON value");
    output.push('\n');
    output
}

fn key_artifact() -> String {
    let base = [
        0xf9, 0x30, 0x8a, 0x01, 0x92, 0x58, 0xc3, 0x10, 0x49, 0x34, 0x4f, 0x85, 0xf8, 0x9d, 0x52, 0x29, 0xb5, 0x31, 0xc8, 0x45,
        0x83, 0x6f, 0x99, 0xb0, 0x86, 0x01, 0xf1, 0x13, 0xbc, 0xe0, 0x36, 0xf9,
    ];
    let words = [base, [0; 32]];
    let canonical = complete(KEY_PREFIX, &words);
    let value = serde_json::json!({
        "source": "Literal CBOR prefix and public scalar-three base; direct ordinary BLAKE3 name.",
        "recipe": "pn-domain-types/key-document/v1",
        "case": "scalar-three",
        "base_key": hex(&base),
        "blinder": hex(&words[1]),
        "canonical": hex(&canonical),
        "name": hex(&name(&canonical)),
        "length": canonical.len(),
    });
    let mut output = serde_json::to_string_pretty(&value).expect("finite JSON value");
    output.push('\n');
    output
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mode = std::env::args().nth(1);
    let expected = artifact();
    let key_expected = key_artifact();
    match mode.as_deref() {
        Some("--write") => {
            std::fs::write(PATH, expected)?;
            std::fs::write(KEY_PATH, key_expected)?;
        }
        Some("--check") => {
            if std::fs::read_to_string(PATH)? != expected {
                return Err("common document artifact differs from literal producer".into());
            }
            if std::fs::read_to_string(KEY_PATH)? != key_expected {
                return Err("key document artifact differs from literal producer".into());
            }
        }
        _ => return Err("use --write or --check".into()),
    }
    Ok(())
}
