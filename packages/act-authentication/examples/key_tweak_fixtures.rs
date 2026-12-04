//! Fixed public key-document tweak signatures for tests only.

use pn_hash::{Blake3Hasher, Hasher};
use secp256k1_zkp::{Keypair, Message, Scalar, Secp256k1, XOnlyPublicKey, ffi::types::AlignedType, schnorr::Signature};
use serde_json::json;
use std::fs;
use std::io::Write as _;

const PATH: &str = "packages/act-authentication/tests/key-tweak-vectors.json";
const DOMAIN_PATH: &str = "packages/domain-types/tests/common-documents.json";
const MESSAGE: &str = "f99526883d385d85e9ded7a1b1cba2f216b7b8c7d05f2a89ce3f30b4ac54b395";
const PREFIX: &[u8] = b"org.peer-network.key-document-tweak/v0";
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
        tweak: "0e84b7d5da190490615e99c723b4aaba307e114dd2cc611ac9cc79a338c17292",
        key: "49565d9bcd57c26ef115652123ebd07e65bbe54c1cc322b8473a570e4997b0d3",
        signature: "6448a2508a8c68e384ac6986e40cb189660f4ec5e47753d36363b02830860b0ac2d172049599caecaf54685c968d98e21350a8c2a62861dc68fe371cee3171cb",
        base_parity: "even",
        output_parity: "even",
    },
    Case {
        label: "B",
        scalar: 3,
        blinder: 1,
        base: "f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9",
        name: "5ec712d52d961055b18ee875307aaa58e354b3ecbd4c58535b907cdef603f20f",
        tweak: "e5ae43a6e859436ebea5cad45183e4d74f9b44ce78ca1d8e4da95b2a820edc87",
        key: "2418545925f2c082648dbd583c3f46a9368845777c76fe84ece220e1be54e090",
        signature: "9ceb93a31e8b6a5ca78a23ce3a082ee4fc8c4523c7c96b48f89d3fcd3ca8b756e5b612167a0d7b39cf2c97d89b209301f54a087c790a0f2a84f2b7f7e86954ff",
        base_parity: "even",
        output_parity: "odd",
    },
    Case {
        label: "C",
        scalar: 6,
        blinder: 0,
        base: "fff97bd5755eeea420453a14355235d382f6472f8568a18b2f057a1460297556",
        name: "419d4b4bf97d68c0cd1255d21c190a38cca7478c254cc004bffefd8ffc023f59",
        tweak: "49338343f0ea99b5449aad098ca1c09dc6d3a53537ed4acbabb93e7695389f3c",
        key: "ea8090c17cd2f65c468a157e40404361f36652f4c78fd1db789f93759c0afb2b",
        signature: "26a3e6245f7539af3c8ecb74d2b30221f5e075a262d0882597ea8dfde2b3eb5492e978d0ceae85f4108d7c5e0b9446b3146d432055b32ee416808d00cda3923e",
        base_parity: "odd",
        output_parity: "odd",
    },
    Case {
        label: "D",
        scalar: 6,
        blinder: 5,
        base: "fff97bd5755eeea420453a14355235d382f6472f8568a18b2f057a1460297556",
        name: "5fbc06deb9c5d5436a73e145be3cf0384adbac6e06e104c5eba3231e456b248b",
        tweak: "81748a22745ea4e3cc299560326d02c8261c2c5ce3e9ee3b9ddcca4a90c9a7a7",
        key: "221c59c12db5f7f5815e3051ecd8a789aa6733439d8be18139c7026c13c7f315",
        signature: "f05aea064af754eb43fc4631afdb0c744b057f6f8630a86ff3cf42b195f4a67139f056b70db70be7ae29e5432d3f6e4116433679bcdc19ffe29298fc73142e13",
        base_parity: "odd",
        output_parity: "even",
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
            .try_sign_schnorr_with_aux_rand(&message_native, &pair, &[0; 32])
            .map_err(|_| "native signing failed")?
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
    let artifact = json!({"recipe": "pn-domain-types/key-document/v0", "cases": rows});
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
