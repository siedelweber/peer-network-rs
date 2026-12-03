//! Fixed public key-document tweak signatures for tests only.

use pn_hash::{Blake3Hasher, Hasher};
use secp256k1_zkp::{Keypair, Message, Scalar, Secp256k1, XOnlyPublicKey, ffi::types::AlignedType, schnorr::Signature};
use serde_json::json;
use std::fs;
use std::io::Write as _;

const PATH: &str = "packages/act-authentication/tests/key-tweak-vectors.json";
const DOMAIN_PATH: &str = "packages/domain-types/tests/common-documents.json";
const MESSAGE: &str = "f99526883d385d85e9ded7a1b1cba2f216b7b8c7d05f2a89ce3f30b4ac54b395";
const PREFIX: &[u8] = b"org.peer-network.key-document-tweak/v1";
const DOCUMENT_PREFIX: &[u8] = b"\xa3\x00\x78\x19org.peer-network.test.key\x01\x83\x00\x00\x00\x02\x82";

struct Case {
    label: &'static str,
    scalar: u8,
    blinder: u8,
    base: &'static str,
    name: &'static str,
    tweak: &'static str,
    key: &'static str,
    signature: &'static str,
    base_parity: &'static str,
    output_parity: &'static str,
}

const CASES: [Case; 4] = [
    Case {
        label: "A",
        scalar: 3,
        blinder: 0,
        base: "f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9",
        name: "0041edcc2eac46016dacb19aa3c204cfb24d1a8aace6d49fd0cf0319531664f4",
        tweak: "cff29bcee58f11585e99c407d865a6ddf18d96b4267119ef9fc34d4c496ffb73",
        key: "bc8da0198ba22317e5ab779d27d501f4819a071bd6f233134a23973a5161925b",
        signature: "377ea965e0a7ba5a5e350f117f9952f7d599cfa9b98c0b780f270bac64d30110c8ec1e47ebf967a0d7d4eefadbb19db4a1f1c7d9a63276f09dadc7896633184f",
        base_parity: "even",
        output_parity: "odd",
    },
    Case {
        label: "B",
        scalar: 3,
        blinder: 1,
        base: "f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9",
        name: "5ec712d52d961055b18ee875307aaa58e354b3ecbd4c58535b907cdef603f20f",
        tweak: "bf00a0cf152485acaaabee8252347ee76aeb158fb889d86f8b96ae6d1cbb147c",
        key: "7cf965c89e8d5b6b72c854f82f970fc096abdcba5218bfc4cf61b932592cfed3",
        signature: "58e6b74bcbc63ccdfe9d8807a4b019f6a9bdc5ed1c83fde3a126f6f64c03eb78ac6f0fa68e069757b2f6ba8c1a035febfcc6198c2ce4488ebed94db6e4d0d87a",
        base_parity: "even",
        output_parity: "even",
    },
    Case {
        label: "C",
        scalar: 6,
        blinder: 0,
        base: "fff97bd5755eeea420453a14355235d382f6472f8568a18b2f057a1460297556",
        name: "419d4b4bf97d68c0cd1255d21c190a38cca7478c254cc004bffefd8ffc023f59",
        tweak: "9f439dddb4822b412205c055aaade9b11b9d36a8114c8a21a3e3940ff5f958b7",
        key: "ee9e85b1499238fd86d92a277d246be558932377e60d246de3d3d7847ceebb08",
        signature: "12342149cbb0b81ce4862f1549b4e5a663a91fa73ddf5d3cc9e4695c9f11b989ce6ce884a0b746c3f1c958265b6ecb6d5ed81c9e4dbfa48d4d78abd1a9e276a9",
        base_parity: "odd",
        output_parity: "even",
    },
    Case {
        label: "D",
        scalar: 6,
        blinder: 5,
        base: "fff97bd5755eeea420453a14355235d382f6472f8568a18b2f057a1460297556",
        name: "5fbc06deb9c5d5436a73e145be3cf0384adbac6e06e104c5eba3231e456b248b",
        tweak: "22716fa8b0df6389968cae8236aec9090d0461616653a116819882c67ea45ffd",
        key: "0b6f4048f7c924eeceee2c03833643fbd7dfef785c3e0998e0b506b67fd44ea1",
        signature: "bd950f80164d3b62e443fccb900f1df9144fd67bca2d85e5d90e763312c728d750ae07aaaca7f198a8105f1199da0446e6cc088afb670ac7775604ed9a2abd72",
        base_parity: "odd",
        output_parity: "odd",
    },
];

fn decode<const N: usize>(text: &str) -> Result<[u8; N], &'static str> {
    if text.len() != N * 2 {
        return Err("width");
    }
    let mut bytes = [0; N];
    for (index, pair) in text.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        bytes[index] = u8::from_str_radix(std::str::from_utf8(pair).map_err(|_| "hex")?, 16).map_err(|_| "hex")?;
    }
    Ok(bytes)
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut text = String::new();
    for byte in bytes {
        write!(&mut text, "{byte:02x}").expect("writing to String cannot fail");
    }
    text
}

fn hash(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = Blake3Hasher::new();
    hasher.write(bytes);
    hasher.finish()
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let write = match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [arg] if arg == "--write" => true,
        [arg] if arg == "--check" => false,
        _ => return Err("use --write or --check".into()),
    };
    let source: serde_json::Value = serde_json::from_slice(&fs::read(DOMAIN_PATH)?)?;
    let act_a = source["cases"]
        .as_array()
        .ok_or("source cases")?
        .iter()
        .find(|row| row["label"] == "act-a")
        .ok_or("act-a")?;
    if act_a["name"] != MESSAGE {
        return Err("act-a message differs".into());
    }
    let message = decode::<32>(MESSAGE)?;
    let message_native = Message::from_digest(message);
    let size = Secp256k1::preallocate_size();
    let mut storage = Vec::new();
    storage.try_reserve_exact(size)?;
    storage.resize(size, AlignedType::zeroed());
    let mut context = Secp256k1::preallocated_new(&mut storage)?;
    context.seeded_randomize(&[1; 32]);
    let mut rows = Vec::new();
    for case in CASES {
        let mut secret = [0; 32];
        secret[31] = case.scalar;
        let pair = Keypair::from_seckey_slice(&context, &secret)?;
        let (base, base_parity) = XOnlyPublicKey::from_keypair(&pair);
        if base.serialize() != decode::<32>(case.base)? {
            return Err("base key differs".into());
        }
        let mut blinder = [0; 32];
        blinder[31] = case.blinder;
        let mut document = Vec::from(DOCUMENT_PREFIX);
        document.extend_from_slice(&[0x58, 0x20]);
        document.extend_from_slice(&base.serialize());
        document.extend_from_slice(&[0x58, 0x20]);
        document.extend_from_slice(&blinder);
        if document.len() != 104 || hash(&document) != decode::<32>(case.name)? {
            return Err("document name differs".into());
        }
        let mut framed = Vec::from(PREFIX);
        framed.push(0);
        framed.extend_from_slice(&document);
        if framed.len() != 143 {
            return Err("tweak framing length differs".into());
        }
        let tweak_bytes = hash(&framed);
        if tweak_bytes != decode::<32>(case.tweak)? {
            return Err("tweak differs".into());
        }
        let tweak = Scalar::from_be_bytes(tweak_bytes).map_err(|_| "tweak range")?;
        let pair = pair.add_xonly_tweak(&context, &tweak)?;
        let (public, output_parity) = XOnlyPublicKey::from_keypair(&pair);
        if public.serialize() != decode::<32>(case.key)? {
            return Err("derived key differs".into());
        }
        let signature = context
            .sign_schnorr_with_aux_rand(&message_native, &pair, &[0; 32])
            .serialize();
        if signature != decode::<64>(case.signature)? {
            return Err("signature differs".into());
        }
        let parsed = Signature::from_slice(&signature)?;
        context.verify_schnorr(&parsed, &message_native, &public)?;
        let base_parity = format!("{base_parity:?}").to_lowercase();
        let output_parity = format!("{output_parity:?}").to_lowercase();
        if base_parity != case.base_parity || output_parity != case.output_parity {
            return Err("parity differs".into());
        }
        rows.push(json!({
            "case": case.label, "scalar": hex(&secret), "blinder": hex(&blinder),
            "base": case.base, "base_parity": base_parity, "output_parity": output_parity,
            "document": hex(&document), "name": case.name, "tweak": case.tweak,
            "key": case.key, "message": MESSAGE, "auxiliary": hex(&[0; 32]), "signature": case.signature,
        }));
    }
    let artifact = json!({"recipe": "pn-domain-types/key-document/v1", "cases": rows});
    let mut encoded = serde_json::to_vec_pretty(&artifact)?;
    encoded.push(b'\n');
    if write {
        fs::write(PATH, encoded)?;
    } else if fs::read(PATH)? != encoded {
        return Err("key tweak artifact differs".into());
    }
    writeln!(
        std::io::stdout().lock(),
        "KEY-TWEAK-FIXTURES cases=4 mode={}",
        if write { "write" } else { "check" }
    )?;
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        drop(writeln!(std::io::stderr().lock(), "key tweak fixture refusal: {error}"));
        std::process::exit(1);
    }
}
