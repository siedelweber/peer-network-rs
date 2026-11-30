use pn_act_authentication::common::{
    ActDocument, ActDocumentName, ApprovalError, BudgetReason, CommonError, Limits, WitnessedActDocument, verify_act_approval,
};
use pn_act_authentication::v3 as historical_auth;
use pn_act_authentication::verification::{VerificationError, VerificationKey};
use pn_act_authentication::{
    AssetId, KeyHash, QualificationRefusal, RecipeError, initial_asset_id, key_script, qualification_script, signing_key_hash,
};
use pn_act_profile::v3 as historical_profile;

fn hex(text: &str) -> Vec<u8> {
    text.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|chunk| u8::from_str_radix(std::str::from_utf8(chunk).unwrap(), 16).unwrap())
        .collect()
}

fn approval_word(text: &str) -> [u8; 32] {
    hex(text).try_into().unwrap()
}

fn approval_limits() -> Limits {
    Limits {
        input_bytes: 1024,
        output_bytes: 1024,
        canonical_allocation_bytes: 8192,
        max_pairs: 0,
        collection_allocation_bytes: 0,
    }
}

fn approval_act(row: &serde_json::Value) -> ActDocument {
    let words: Vec<_> = row["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| approval_word(value.as_str().unwrap()))
        .collect();
    ActDocument::new(words[0], words[1], words[2], words[3], words[4], words[5], words[6])
}

fn approval_witness(row: &serde_json::Value) -> WitnessedActDocument {
    WitnessedActDocument::new(
        approval_word(row["message"].as_str().unwrap()),
        approval_word(row["key"].as_str().unwrap()),
        approval_word(row["signature_first"].as_str().unwrap()),
        approval_word(row["signature_second"].as_str().unwrap()),
    )
}

fn approval_corpora() -> (serde_json::Value, serde_json::Value) {
    (
        serde_json::from_str(include_str!("common-documents.json")).unwrap(),
        serde_json::from_str(include_str!("common-approvals.json")).unwrap(),
    )
}

/// Both signed witnesses approve their corresponding act under their recorded key.
/// ´claim:authentication:common-act-approval´
/// ´test:integration:complete-act-signed-cases´
#[test]
fn complete_act_signed_cases() {
    let (original, signed) = approval_corpora();
    for index in 0..2 {
        let act = approval_act(&original["cases"][index]);
        let witness = approval_witness(&signed["cases"][index]);
        let name = ActDocumentName::from_bytes(approval_word(signed["cases"][index]["message"].as_str().unwrap()));
        let result = verify_act_approval(&act, &witness, name, approval_limits()).unwrap();
        assert_eq!(result.act_name(), name);
        assert_eq!(result.key(), witness.key());
    }
}

/// Message resources and the two associations precede key and equation work.
/// ´claim:authentication:common-act-approval-refusals´
/// ´test:integration:complete-act-refusal-order´
#[test]
fn complete_act_refusal_order() {
    let (original, signed) = approval_corpora();
    let act_a = approval_act(&original["cases"][0]);
    let act_b = approval_act(&original["cases"][1]);
    let row_a = &signed["cases"][0];
    let row_b = &signed["cases"][1];
    let witness_a = approval_witness(row_a);
    let name_a = ActDocumentName::from_bytes(approval_word(row_a["message"].as_str().unwrap()));
    let name_b = ActDocumentName::from_bytes(approval_word(row_b["message"].as_str().unwrap()));
    let mut limited = approval_limits();
    limited.output_bytes = 273;
    assert_eq!(
        verify_act_approval(&act_a, &witness_a, name_b, limited),
        Err(ApprovalError::Message(CommonError::UnavailableBudget {
            reason: BudgetReason::OutputBytes,
            charged_bytes: 0,
        }))
    );
    assert_eq!(
        verify_act_approval(&act_a, &witness_a, name_b, approval_limits()),
        Err(ApprovalError::PairActName)
    );
    let wrong_reference = WitnessedActDocument::new(
        *name_b.as_bytes(),
        *witness_a.key(),
        *witness_a.signature_first(),
        *witness_a.signature_second(),
    );
    assert_eq!(
        verify_act_approval(&act_a, &wrong_reference, name_b, approval_limits()),
        Err(ApprovalError::PairActName)
    );
    assert_eq!(
        verify_act_approval(&act_a, &wrong_reference, name_a, approval_limits()),
        Err(ApprovalError::WitnessActName)
    );
    let invalid_key = WitnessedActDocument::new(
        *name_a.as_bytes(),
        [0; 32],
        *witness_a.signature_first(),
        *witness_a.signature_second(),
    );
    let wrong_reference_and_key = WitnessedActDocument::new(
        *name_b.as_bytes(),
        [0; 32],
        *witness_a.signature_first(),
        *witness_a.signature_second(),
    );
    assert_eq!(
        verify_act_approval(&act_a, &wrong_reference_and_key, name_a, approval_limits()),
        Err(ApprovalError::WitnessActName)
    );
    assert_eq!(
        verify_act_approval(&act_a, &invalid_key, name_a, approval_limits()),
        Err(ApprovalError::Key)
    );
    let another_key = approval_word("dff1d77f2a671c5f36183726db2341be58feae1da2deced843240f7b502ba659");
    let changed_key = WitnessedActDocument::new(
        *name_a.as_bytes(),
        another_key,
        *witness_a.signature_first(),
        *witness_a.signature_second(),
    );
    assert_eq!(
        verify_act_approval(&act_a, &changed_key, name_a, approval_limits()),
        Err(ApprovalError::Signature)
    );
    let high_scalar = WitnessedActDocument::new(*name_a.as_bytes(), *witness_a.key(), *witness_a.signature_first(), [255; 32]);
    assert_eq!(
        verify_act_approval(&act_a, &high_scalar, name_a, approval_limits()),
        Err(ApprovalError::Signature)
    );
    let changed_act = WitnessedActDocument::new(
        *name_b.as_bytes(),
        *witness_a.key(),
        *witness_a.signature_first(),
        *witness_a.signature_second(),
    );
    assert_eq!(
        verify_act_approval(&act_b, &changed_act, name_b, approval_limits()),
        Err(ApprovalError::Signature)
    );
}

/// Historical proposal and approval signatures cannot substitute for this act's approval.
/// ´claim:authentication:common-act-approval-cross-role´
/// ´test:integration:complete-act-cross-role´
#[test]
fn complete_act_cross_role() {
    let (original, signed) = approval_corpora();
    let act = approval_act(&original["cases"][0]);
    let name = act.name(approval_limits()).unwrap();
    for row in signed["cross_roles"].as_array().unwrap() {
        let witness = WitnessedActDocument::new(
            *name.as_bytes(),
            approval_word(row["key"].as_str().unwrap()),
            approval_word(row["signature_first"].as_str().unwrap()),
            approval_word(row["signature_second"].as_str().unwrap()),
        );
        assert_eq!(
            verify_act_approval(&act, &witness, name, approval_limits()),
            Err(ApprovalError::Signature)
        );
    }

    let historical: serde_json::Value = serde_json::from_str(include_str!("v3-golden.json")).unwrap();
    let row = &historical["rows"][0];
    let header = historical_auth::decode_header(&hex(row["header"].as_str().unwrap())).unwrap();
    let body = &header.parts().body;
    let context = historical_auth::MaterialContext {
        selected_run: approval_word(row["run"].as_str().unwrap()),
        act: body.id.clone(),
        expected_host: row["host"].as_str().unwrap().into(),
        header_version: [3, 0, 0],
    };
    let material = historical_auth::decode_material(&hex(row["material"].as_str().unwrap()), &context).unwrap();
    let dependency_ids = row["dependencies"]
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
        dependencies: Box::new(pn_act_profile::DependencyIds(dependency_ids)).into(),
        host_dependency_blinding_value: hex(row["sd"].as_str().unwrap()).into(),
    };
    let commitment = historical_profile::computed_proposal_commitment(
        body,
        &historical_profile::ContentPair {
            payload: hex(row["payload"].as_str().unwrap()).into(),
            author_content_blinding_value: hex(row["ny"].as_str().unwrap()).into(),
        },
        &hex(row["nd"].as_str().unwrap()).into(),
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
    assert!(proposal_message.matches_bytes(&hex(row["messages"][0].as_str().unwrap())));
    assert!(approval_message.matches_bytes(&hex(row["messages"][2].as_str().unwrap())));
    for (index, case) in signed["cross_roles"].as_array().unwrap().iter().enumerate() {
        let key = VerificationKey::parse(&approval_word(case["key"].as_str().unwrap())).unwrap();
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
        let key = VerificationKey::parse(&approval_word(case["key"].as_str().unwrap())).unwrap();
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

/// Three daemon-issued identifiers agree in display order with independent
/// `RustCrypto` compression; reversing the input or output fails these values.
/// ´claim:authentication:asset-identifiers-match-daemon´
/// ´test:integration:asset-identifiers´
#[test]
fn asset_identifiers() {
    let values: serde_json::Value = serde_json::from_str(include_str!("golden.json")).unwrap();
    let assets = values["assets"].as_array().unwrap();
    assert!(
        assets.iter().any(|row| row["vout"].as_u64().unwrap() != 0),
        "daemon corpus includes a nonzero issuance index"
    );
    for index in [2, 0, 1] {
        let row = &assets[index];
        let txid = hex(row["prevout"].as_str().unwrap()).try_into().unwrap();
        let contract = hex(row["contract"].as_str().unwrap()).try_into().unwrap();
        let expected = AssetId(hex(row["asset"].as_str().unwrap()).try_into().unwrap());
        assert_eq!(
            initial_asset_id(txid, u32::try_from(row["vout"].as_u64().unwrap()).unwrap(), contract),
            Ok(expected)
        );
    }
    assert_eq!(
        initial_asset_id([0; 32], 0x8000_0000, [0; 32]),
        Err(RecipeError::PrevoutIndex)
    );
}

/// Opaque bytes, including invalid curve encodings, hash as Python hashlib
/// records; only length is refused here. Every script byte is significant.
/// ´claim:authentication:key-hashes-and-scripts-match-independent-values´
/// ´test:integration:key-declarations´
#[test]
fn key_declarations() {
    let values: serde_json::Value = serde_json::from_str(include_str!("golden.json")).unwrap();
    for index in [1, 2, 0] {
        let row = &values["keys"][index];
        let expected = KeyHash(hex(row["digest"].as_str().unwrap()).try_into().unwrap());
        assert_eq!(signing_key_hash(&hex(row["encoding"].as_str().unwrap())), Ok(expected));
        let script = hex(row["script"].as_str().unwrap());
        assert_eq!(key_script(&script), Some(expected));
        for at in [6, 0, 3, 1] {
            let mut bad = script.clone();
            bad[at] ^= 1;
            assert_eq!(key_script(&bad), None);
        }
        assert_eq!(key_script(&script[..38]), None);
        let mut trailing = script;
        trailing.push(0);
        assert_eq!(key_script(&trailing), None);
    }
    for length in [33, 0, 31] {
        assert_eq!(signing_key_hash(&vec![0; length]), Err(RecipeError::KeyLength));
    }
}

/// The qualification retains the run and consensus prevout unchanged; malformed
/// pushes, flags, versions and lengths have distinct typed refusals.
/// ´claim:authentication:qualification-is-one-canonical-script´
/// ´test:integration:qualification´
#[test]
fn qualification() {
    let mut script = b"\x6a\x4aPNAT\x02".to_vec();
    let run = std::array::from_fn::<_, 32, _>(|i| u8::try_from(i).unwrap());
    let mut prevout = [9; 36];
    prevout[32..].copy_from_slice(&0x0102_0304_u32.to_le_bytes());
    script.extend(run);
    script.extend(prevout);
    script.push(0);
    let value = qualification_script(&script).unwrap();
    let mut wrong_tag_version = script.clone();
    wrong_tag_version[5] ^= 1;
    wrong_tag_version[6] = 3;
    assert_eq!(qualification_script(&wrong_tag_version), Err(QualificationRefusal::Tag));
    assert_eq!(value.run, run);
    assert_eq!(value.prevout, prevout);
    for (at, refusal) in [
        (75, QualificationRefusal::Flags),
        (6, QualificationRefusal::Version),
        (1, QualificationRefusal::Push),
        (0, QualificationRefusal::Push),
        (5, QualificationRefusal::Tag),
    ] {
        let mut bad = script.clone();
        bad[at] ^= 1;
        assert_eq!(qualification_script(&bad), Err(refusal));
    }
    for end in [75, 7, 0] {
        assert_eq!(qualification_script(&script[..end]), Err(QualificationRefusal::Length));
    }
    script.push(0);
    assert_eq!(qualification_script(&script), Err(QualificationRefusal::Length));
    let mut old = b"\x6a\x2aPNAT\x01".to_vec();
    old.extend([7; 32]);
    old.extend([0; 5]);
    assert_eq!(qualification_script(&old), Err(QualificationRefusal::Version));
}
