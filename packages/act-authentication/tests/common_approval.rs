use pn_act_authentication::common::{ApprovalError, verify_act_approval};
use pn_act_authentication::v3 as historical_auth;
use pn_act_authentication::verification::{VerificationError, VerificationKey};
use pn_act_profile::v3 as historical_profile;
use pn_document::{__private::pn_cbor_serde::Limits as CodecLimits, InstanceLimits};
use pn_domain_types::{ActDoc, ActName, WitnessOpenError, WitnessedActDoc};

fn hex(text: &str) -> Vec<u8> {
    text.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}
fn word(text: &str) -> [u8; 32] {
    hex(text).try_into().unwrap()
}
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
fn corpora() -> (serde_json::Value, serde_json::Value) {
    (
        serde_json::from_str(include_str!("../../domain-types/tests/common-documents.json")).unwrap(),
        serde_json::from_str(include_str!("common-approvals.json")).unwrap(),
    )
}
fn act(row: &serde_json::Value) -> ActDoc {
    let words: Vec<_> = row["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| word(value.as_str().unwrap()))
        .collect();
    ActDoc::try_new(words[0], words[1], words[2], words[3], words[4], words[5], words[6], limits()).unwrap()
}
fn witness(row: &serde_json::Value) -> WitnessedActDoc {
    WitnessedActDoc::try_new(
        ActName::from_bytes(word(row["message"].as_str().unwrap())),
        word(row["key"].as_str().unwrap()),
        word(row["signature_first"].as_str().unwrap()),
        word(row["signature_second"].as_str().unwrap()),
        limits(),
    )
    .unwrap()
}

/// Signed fixtures verify the independent complete act names and recorded keys.
/// ´claim:authentication:common-act-approval´
/// ´test:integration:complete-act-signed-cases´
#[test]
fn complete_act_signed_cases() {
    let (source, signed) = corpora();
    for index in 0..2 {
        let act = act(&source["cases"][index]);
        let witness = witness(&signed["cases"][index]);
        let opened = witness.open(&act).unwrap();
        let approval = verify_act_approval(&opened).unwrap();
        assert_eq!(approval.act_name(), *act.name());
        assert_eq!(approval.key(), witness.key());
    }
}

/// Association is checked before key parsing, and key parsing before the equation.
/// ´claim:authentication:common-act-approval-refusals´
/// ´test:integration:complete-act-refusal-order´
#[test]
fn complete_act_refusal_order() {
    let (source, signed) = corpora();
    let act_a = act(&source["cases"][0]);
    let act_b = act(&source["cases"][1]);
    let row = &signed["cases"][0];
    let wrong = WitnessedActDoc::try_new(
        *act_b.name(),
        [0; 32],
        word(row["signature_first"].as_str().unwrap()),
        word(row["signature_second"].as_str().unwrap()),
        limits(),
    )
    .unwrap();
    assert!(matches!(wrong.open(&act_a), Err(WitnessOpenError::WitnessActName)));
    let bad_key = WitnessedActDoc::try_new(
        *act_a.name(),
        [0; 32],
        word(row["signature_first"].as_str().unwrap()),
        word(row["signature_second"].as_str().unwrap()),
        limits(),
    )
    .unwrap();
    assert_eq!(verify_act_approval(&bad_key.open(&act_a).unwrap()), Err(ApprovalError::Key));
    let wrong_signature = WitnessedActDoc::try_new(
        *act_a.name(),
        word(row["key"].as_str().unwrap()),
        word(row["signature_first"].as_str().unwrap()),
        [255; 32],
        limits(),
    )
    .unwrap();
    assert_eq!(
        verify_act_approval(&wrong_signature.open(&act_a).unwrap()),
        Err(ApprovalError::Signature)
    );
    let signed_a = witness(row);
    assert!(matches!(signed_a.open(&act_b), Err(WitnessOpenError::WitnessActName)));
}

/// Historical role signatures cannot replace complete act approval signatures.
/// ´claim:authentication:common-act-approval-cross-role´
/// ´test:integration:complete-act-cross-role´
#[test]
fn complete_act_cross_role() {
    let (source, signed) = corpora();
    let act = act(&source["cases"][0]);
    for row in signed["cross_roles"].as_array().unwrap() {
        let forged = witness(&serde_json::json!({
            "message": hex_name(act.name().as_bytes()),
            "key": row["key"],
            "signature_first": row["signature_first"],
            "signature_second": row["signature_second"],
        }));
        assert_eq!(
            verify_act_approval(&forged.open(&act).unwrap()),
            Err(ApprovalError::Signature)
        );
    }

    let historical: serde_json::Value = serde_json::from_str(include_str!("v3-golden.json")).unwrap();
    let row = &historical["rows"][0];
    let header = historical_auth::decode_header(&hex(row["header"].as_str().unwrap())).unwrap();
    let body = &header.parts().body;
    let context = historical_auth::MaterialContext {
        selected_run: word(row["run"].as_str().unwrap()),
        act: body.id.clone(),
        expected_host: row["host"].as_str().unwrap().into(),
        header_version: [3, 0, 0],
    };
    let material = historical_auth::decode_material(&hex(row["material"].as_str().unwrap()), &context).unwrap();
    let dependencies = row["dependencies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| pn_records::ActId {
            author: id[1].as_str().unwrap().into(),
            sequence: id[2].as_u64().unwrap(),
            family: id[3].as_str().unwrap().into(),
        })
        .collect();
    let opening = pn_act_profile::DependencyOpening {
        act: body.id.clone(),
        dependencies: pn_act_profile::DependencyIds(dependencies),
        host_dependency_blinding_value: hex(row["sd"].as_str().unwrap()),
    };
    let commitment = historical_profile::computed_proposal_commitment(
        body,
        &historical_profile::ContentPair {
            payload: hex(row["payload"].as_str().unwrap()),
            author_content_blinding_value: hex(row["ny"].as_str().unwrap()),
        },
        &hex(row["nd"].as_str().unwrap()),
        &opening.dependencies,
    )
    .unwrap();
    let proposal_message = historical_auth::proposal_message(&commitment);
    let approval_message = historical_auth::approval_message(
        &material,
        &context,
        &header,
        &hex(row["seal"].as_str().unwrap()).try_into().unwrap(),
    )
    .unwrap();
    for (index, case) in signed["cross_roles"].as_array().unwrap().iter().enumerate() {
        let key = VerificationKey::parse(&word(case["key"].as_str().unwrap())).unwrap();
        let mut signature = hex(case["signature_first"].as_str().unwrap());
        signature.extend(hex(case["signature_second"].as_str().unwrap()));
        let message = if index == 0 {
            proposal_message.bytes()
        } else {
            approval_message.bytes()
        };
        assert_eq!(key.verify(&signature, message), Ok(()));
    }
    for case in signed["cases"].as_array().unwrap() {
        let key = VerificationKey::parse(&word(case["key"].as_str().unwrap())).unwrap();
        let mut signature = hex(case["signature_first"].as_str().unwrap());
        signature.extend(hex(case["signature_second"].as_str().unwrap()));
        assert_eq!(
            key.verify(&signature, proposal_message.bytes()),
            Err(VerificationError::InvalidSignature)
        );
        assert_eq!(
            key.verify(&signature, approval_message.bytes()),
            Err(VerificationError::InvalidSignature)
        );
    }
}

fn hex_name(bytes: &[u8; 32]) -> String {
    use std::fmt::Write as _;
    let mut output = String::new();
    for byte in bytes {
        write!(&mut output, "{byte:02x}").unwrap();
    }
    output
}
