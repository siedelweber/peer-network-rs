//! Public test signatures over independently supplied complete-act and role messages.
//! This example is a fixture producer, never an application signing interface.

use std::fs;
use std::io::Write;
use std::path::Path;

use secp256k1_zkp::{Keypair, Message, Secp256k1, XOnlyPublicKey, ffi::types::AlignedType, schnorr::Signature};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const ACT_A: &str = "f99526883d385d85e9ded7a1b1cba2f216b7b8c7d05f2a89ce3f30b4ac54b395";
const ACT_B: &str = "15e06ff4c60cce3e6522828aa1d37633890547ca4181695410b853820271251b";
const KEY: &str = "f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9";
const ACT_RECIPE: &str = "pn-act-authentication/common-act/v0";
const WITNESS_RECIPE: &str = "pn-act-authentication/witnessed-act/v0";
const PUBLICATION_DIGEST: [u8; 32] = [
    0x34, 0xc9, 0xd1, 0xd9, 0xc3, 0xa8, 0x8d, 0x52, 0x4b, 0xc8, 0x07, 0x78, 0x54, 0x0d, 0xc4, 0x3f, 0x83, 0x06, 0xec, 0x24, 0x9a,
    0x74, 0x85, 0x29, 0x30, 0x63, 0xc3, 0x76, 0xdb, 0x85, 0x1c, 0x2d,
];

#[derive(Debug)]
enum ContextStage {
    Signing,
    Verification,
}

#[derive(Debug)]
enum FixtureError {
    Arguments,
    Read,
    Json,
    Hex,
    Width,
    SourceAssociation,
    Reservation,
    ContextCapacity(ContextStage),
    InvalidScalar,
    PublicKeyMismatch,
    KnownAnswerMismatch,
    NativeSigning,
    NativeVerification,
    ArtifactMismatch,
    Write,
}

impl FixtureError {
    fn label(&self) -> &'static str {
        match self {
            Self::Arguments => "arguments",
            Self::Read => "read",
            Self::Json => "json",
            Self::Hex => "hex",
            Self::Width => "width",
            Self::SourceAssociation => "source association",
            Self::Reservation => "reservation",
            Self::ContextCapacity(ContextStage::Signing) => "signing context capacity",
            Self::ContextCapacity(ContextStage::Verification) => "verification context capacity",
            Self::InvalidScalar => "invalid scalar",
            Self::PublicKeyMismatch => "public key mismatch",
            Self::KnownAnswerMismatch => "known answer mismatch",
            Self::NativeSigning => "native signing",
            Self::NativeVerification => "native verification",
            Self::ArtifactMismatch => "artifact mismatch",
            Self::Write => "write",
        }
    }
}

fn decode<const N: usize>(text: &str) -> Result<[u8; N], FixtureError> {
    if text.len() != N * 2 {
        return Err(FixtureError::Width);
    }
    let mut bytes = [0; N];
    for (place, pair) in text.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        let word = std::str::from_utf8(pair).map_err(|_| FixtureError::Hex)?;
        bytes[place] = u8::from_str_radix(word, 16).map_err(|_| FixtureError::Hex)?;
    }
    Ok(bytes)
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut result = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        result.push(char::from(DIGITS[usize::from(byte >> 4)]));
        result.push(char::from(DIGITS[usize::from(byte & 15)]));
    }
    result
}

fn field<'a>(row: &'a Value, name: &str) -> Result<&'a str, FixtureError> {
    row.get(name).and_then(Value::as_str).ok_or(FixtureError::SourceAssociation)
}

fn read_json(path: &Path) -> Result<Value, FixtureError> {
    let bytes = fs::read(path).map_err(|_| FixtureError::Read)?;
    serde_json::from_slice(&bytes).map_err(|_| FixtureError::Json)
}

fn reserve(size: usize) -> Result<Vec<AlignedType>, FixtureError> {
    let mut storage = Vec::new();
    storage.try_reserve_exact(size).map_err(|_| FixtureError::Reservation)?;
    storage.resize(size, AlignedType::zeroed());
    Ok(storage)
}

fn cross_role_cases<F>(roles: &Value, scalar: [u8; 32], key: [u8; 32], sign: &F) -> Result<Vec<Value>, FixtureError>
where
    F: Fn([u8; 32], [u8; 32], [u8; 32], [u8; 32]) -> Result<[u8; 64], FixtureError>,
{
    let role = roles
        .get("rows")
        .and_then(Value::as_array)
        .and_then(|rows| rows.first())
        .ok_or(FixtureError::SourceAssociation)?;
    if role.get("case").and_then(Value::as_u64) != Some(3) {
        return Err(FixtureError::SourceAssociation);
    }
    let messages = role
        .get("messages")
        .and_then(Value::as_array)
        .ok_or(FixtureError::SourceAssociation)?;
    let mut cross_roles = Vec::new();
    for (name, index, recipe) in [
        ("proposal", 0, "pn-act-authentication/actor-proposal/v0"),
        ("approval", 2, "pn-act-authentication/actor-approval/v0"),
    ] {
        let message = decode::<32>(
            messages
                .get(index)
                .and_then(Value::as_str)
                .ok_or(FixtureError::SourceAssociation)?,
        )?;
        let signature = sign(scalar, [0; 32], message, key)?;
        cross_roles.push(json!({
            "source_case": 3, "role": name, "historical_recipe": recipe,
            "message": hex(&message), "key": hex(&key),
            "signature_first": hex(&signature[..32]), "signature_second": hex(&signature[32..]),
        }));
    }
    Ok(cross_roles)
}

fn read_publication(root: &Path) -> Result<String, FixtureError> {
    let bytes = fs::read(root.join("tests/bip340.csv")).map_err(|_| FixtureError::Read)?;
    let digest: [u8; 32] = Sha256::digest(&bytes).into();
    if digest != PUBLICATION_DIGEST {
        return Err(FixtureError::SourceAssociation);
    }
    String::from_utf8(bytes).map_err(|_| FixtureError::SourceAssociation)
}

fn run() -> Result<(), FixtureError> {
    let mode = match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => false,
        [arg] if arg == "--check" => false,
        [arg] if arg == "--write" => true,
        _ => return Err(FixtureError::Arguments),
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let source = read_json(&root.join("../domain-types/tests/common-documents.json"))?;
    let roles = read_json(&root.join("tests/v3-golden.json"))?;
    let publication = read_publication(root)?;

    let signing_size = Secp256k1::preallocate_signing_size();
    let mut signing_storage = reserve(signing_size)?;
    let mut signing = Secp256k1::preallocated_signing_only(&mut signing_storage)
        .map_err(|_| FixtureError::ContextCapacity(ContextStage::Signing))?;
    signing.seeded_randomize(&[1; 32]);
    let mut verification_storage = reserve(64)?;
    let verification = Secp256k1::preallocated_verification_only(&mut verification_storage)
        .map_err(|_| FixtureError::ContextCapacity(ContextStage::Verification))?;

    let sign = |secret: [u8; 32], auxiliary: [u8; 32], message: [u8; 32], expected_key: [u8; 32]| {
        let pair = Keypair::from_seckey_slice(&signing, &secret).map_err(|_| FixtureError::InvalidScalar)?;
        let (public, _) = XOnlyPublicKey::from_keypair(&pair);
        if public.serialize() != expected_key {
            return Err(FixtureError::PublicKeyMismatch);
        }
        let message = Message::from_digest(message);
        let signature = signing
            .try_sign_schnorr_with_aux_rand(&message, &pair, &auxiliary)
            .map_err(|_| FixtureError::NativeSigning)?;
        let bytes = signature.serialize();
        let parsed = Signature::from_slice(&bytes).map_err(|_| FixtureError::NativeVerification)?;
        let public = XOnlyPublicKey::from_slice(&expected_key).map_err(|_| FixtureError::PublicKeyMismatch)?;
        verification
            .verify_schnorr(&parsed, &message, &public)
            .map_err(|_| FixtureError::NativeVerification)?;
        Ok::<[u8; 64], FixtureError>(bytes)
    };

    let mut publication_rows = 0;
    for (index, line) in publication.lines().skip(1).take(4).enumerate() {
        let fields: Vec<_> = line.trim_end_matches('\r').split(',').collect();
        if fields.len() < 7 || fields[0] != index.to_string() || fields[6] != "TRUE" {
            return Err(FixtureError::SourceAssociation);
        }
        let actual = sign(decode(fields[1])?, decode(fields[3])?, decode(fields[4])?, decode(fields[2])?)?;
        if actual != decode(fields[5])? {
            return Err(FixtureError::KnownAnswerMismatch);
        }
        publication_rows += 1;
    }
    if publication_rows != 4 {
        return Err(FixtureError::SourceAssociation);
    }

    let cases = source
        .get("cases")
        .and_then(Value::as_array)
        .ok_or(FixtureError::SourceAssociation)?;
    let scalar = decode::<32>("0000000000000000000000000000000000000000000000000000000000000003")?;
    let key = decode::<32>(KEY)?;
    let mut signed = Vec::new();
    for (label, input, expected_message) in [("signed-witness-a", "act-a", ACT_A), ("signed-witness-b", "act-b", ACT_B)] {
        let row = cases
            .iter()
            .find(|row| row.get("label").and_then(Value::as_str) == Some(input))
            .ok_or(FixtureError::SourceAssociation)?;
        if field(row, "recipe")? != ACT_RECIPE
            || field(row, "name")? != expected_message
            || row.get("length").and_then(Value::as_u64) != Some(274)
        {
            return Err(FixtureError::SourceAssociation);
        }
        let message = decode::<32>(expected_message)?;
        let signature = sign(scalar, [0; 32], message, key)?;
        signed.push(json!({
            "label": label, "input_case": input, "act_recipe": ACT_RECIPE, "witness_recipe": WITNESS_RECIPE,
            "message": hex(&message), "key": hex(&key),
            "signature_first": hex(&signature[..32]), "signature_second": hex(&signature[32..]),
        }));
    }

    let cross_roles = cross_role_cases(&roles, scalar, key, &sign)?;

    let artifact = json!({
        "source": "Independent literal common corpus and selected authentication row 0 messages; public BIP-340 scalar 3",
        "recipe": "pn-act-authentication/complete-act-approval/v0",
        "cases": signed,
        "cross_roles": cross_roles,
    });
    let mut encoded = serde_json::to_vec_pretty(&artifact).map_err(|_| FixtureError::Json)?;
    encoded.push(b'\n');
    let output = root.join("tests/common-approvals.json");
    if mode {
        fs::write(output, encoded).map_err(|_| FixtureError::Write)?;
    } else if fs::read(output).map_err(|_| FixtureError::Read)? != encoded {
        return Err(FixtureError::ArtifactMismatch);
    }
    writeln!(
        std::io::stdout(),
        "COMMON-APPROVAL-FIXTURES known_answers=4 signed_cases=2 cross_roles=2 mode={}",
        if mode { "write" } else { "check" }
    )
    .map_err(|_| FixtureError::Write)?;
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        drop(writeln!(
            std::io::stderr(),
            "common approval fixture refusal: {}",
            error.label()
        ));
        std::process::exit(1);
    }
}
