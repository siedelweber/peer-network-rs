use super::{change_header, field, hex};
use pn_act_authentication::v3 as auth;
use pn_act_profile::v3 as profile;
use pn_hash::{DefaultHasher, Hasher};
use pn_interchange::{Array, Bytes, Map, Value};

fn corpus() -> serde_json::Value {
    serde_json::from_str(include_str!("../v3-golden.json")).unwrap()
}

fn role_preimage(recipe: &str, tag: &str, fields: Vec<Value>) -> Vec<u8> {
    let mut preimage = recipe.as_bytes().to_vec();
    preimage.push(0);
    preimage.extend(
        Value::Array(Array::new([
            Value::Text(tag.to_owned().into()),
            Value::Array(Array::new(fields)),
        ]))
        .to_canonical_bytes(),
    );
    preimage
}

/// Each carrier fixture's recorded profile digest belongs to that carrier's own complete preimage.
/// ´claim:authentication:carrier-preimages-match-leaf´
/// ´test:integration:carrier-preimages-match-leaf´
#[test]
fn carrier_preimages_match_leaf() {
    let carrier: serde_json::Value = serde_json::from_str(include_str!("../carrier-golden.json")).unwrap();
    let rows = carrier["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    for row in rows {
        let preimages = row["preimages"].as_object().unwrap();
        assert_eq!(preimages.len(), 7);
        for (tag, output) in [
            ("PN-content-pre-v0", "hy"),
            ("PN-dependency-pre-v0", "hd"),
            ("PN-act-proposal-v0", "p"),
            ("PN-content-v0", "cy"),
            ("PN-dependency-v0", "cd"),
        ] {
            let preimage = hex(preimages[tag].as_str().unwrap());
            let mut hasher = DefaultHasher::new();
            hasher.write(&preimage);
            assert_eq!(hasher.finish().to_vec(), field(row, output), "case={} tag={tag}", row["case"]);
        }
    }
}

fn context(row: &serde_json::Value, body: &profile::ProposalBody) -> auth::MaterialContext {
    auth::MaterialContext {
        selected_run: field(row, "run").try_into().unwrap(),
        act: body.id.clone(),
        expected_host: row["host"].as_str().unwrap().into(),
        header_version: [3, 0, 0],
    }
}

fn opening(row: &serde_json::Value, act: &pn_records::ActId) -> pn_act_profile::DependencyOpening {
    let ids = row["dependencies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| pn_records::ActId {
            author: id[1].as_str().unwrap().into(),
            sequence: id[2].as_u64().unwrap(),
            family: id[3].as_str().unwrap().into(),
        })
        .collect();
    pn_act_profile::DependencyOpening {
        act: act.clone(),
        dependencies: pn_act_profile::DependencyIds(ids),
        host_dependency_blinding_value: field(row, "sd"),
    }
}

fn computed(row: &serde_json::Value, body: &profile::ProposalBody) -> profile::ComputedProposalCommitment {
    let opening = opening(row, &body.id);
    profile::computed_proposal_commitment(
        body,
        &profile::ContentPair {
            payload: field(row, "payload"),
            author_content_blinding_value: field(row, "ny"),
        },
        &field(row, "nd"),
        &opening.dependencies,
    )
    .unwrap()
}

fn changed_recipe(bytes: &[u8], key: u64, recipe: &str) -> Vec<u8> {
    let Value::Map(map) = Value::from_canonical_bytes(bytes).unwrap() else {
        panic!("fixture header map");
    };
    let (_, Value::Array(pair)) = map.iter().find(|(field, _)| **field == Value::Unsigned(key)).unwrap() else {
        panic!("fixture recipe pair");
    };
    change_header(
        bytes,
        key,
        &Value::Array(Array::new([
            Value::Text(recipe.to_owned().into()),
            pair.as_slice()[1].clone(),
        ])),
    )
}

/// Three independent canonical headers agree with the selected pure producer and comparator.
/// ´claim:authentication:version-three-header-values´
/// ´test:integration:header-values´
#[test]
fn header_values() {
    let corpus = corpus();
    for row in corpus["rows"].as_array().unwrap() {
        let bytes = field(row, "header");
        let decoded = auth::decode_header(&bytes).unwrap();
        assert_eq!(auth::encode_header(decoded.parts()).unwrap().bytes(), bytes);
        assert_eq!(auth::compare_header(&bytes, decoded.parts()), Ok(()));
        assert_eq!(profile::encode_body(&decoded.parts().body).unwrap(), field(row, "body"));
    }
}

/// Header byte, field and adjacent-overlap refusals preserve the admitted order.
/// ´claim:authentication:version-three-header-refusal-order´
/// ´test:integration:header-order´
#[test]
fn header_order() {
    let corpus = corpus();
    let row = &corpus["rows"][0];
    let bytes = field(row, "header");
    let header = auth::decode_header(&bytes).unwrap();
    let mut wrong = header.parts().clone();
    wrong.body.signed_extension.push(1);
    wrong.commitments.proposal.bytes[0] ^= 1;
    assert_eq!(auth::compare_header(&bytes, &wrong), Err(auth::EncodingError::Body));
    let mut wrong = header.parts().clone();
    wrong.commitments.proposal.bytes[0] ^= 1;
    wrong.commitments.content.bytes[0] ^= 1;
    assert_eq!(auth::compare_header(&bytes, &wrong), Err(auth::EncodingError::Proposal));
    let mut wrong = header.parts().clone();
    wrong.commitments.content.bytes[0] ^= 1;
    assert_eq!(auth::compare_header(&bytes, &wrong), Err(auth::EncodingError::Content));
    let mut wrong = header.parts().clone();
    wrong.commitments.dependency.bytes[0] ^= 1;
    assert_eq!(auth::compare_header(&bytes, &wrong), Err(auth::EncodingError::Dependency));
    let mut wrong = header.parts().clone();
    wrong.actor_signature[0] ^= 1;
    assert_eq!(auth::compare_header(&bytes, &wrong), Err(auth::EncodingError::ActorSignature));
    for (key, recipe) in [
        (3, "pn-act-profile/act-proposal/not-selected"),
        (5, "pn-act-profile/act-content/not-selected"),
        (6, "pn-act-profile/act-dependency/not-selected"),
    ] {
        assert_eq!(
            auth::decode_header(&changed_recipe(&bytes, key, recipe)),
            Err(auth::EncodingError::Recipe)
        );
    }
    assert_eq!(
        auth::decode_header(&change_header(&bytes, 7, &Value::Text("2".to_owned().into()))),
        Err(auth::EncodingError::ContentEdition)
    );
    assert_eq!(
        auth::decode_header(&change_header(&bytes, 8, &Value::Text("2".to_owned().into()))),
        Err(auth::EncodingError::DependencyEdition)
    );
    let changed = change_header(&bytes, 1, &Value::Array(Array::new([3, 0, 1].map(Value::Unsigned))));
    assert_eq!(auth::decode_header(&changed), Err(auth::EncodingError::Edition));
    let changed = change_header(&bytes, 0, &Value::Text("foreign".to_owned().into()));
    assert_eq!(auth::decode_header(&changed), Err(auth::EncodingError::Edition));
    let changed = change_header(&bytes, 0, &Value::Unsigned(7));
    assert_eq!(auth::decode_header(&changed), Err(auth::EncodingError::Edition));
    let Value::Map(map) = Value::from_canonical_bytes(&bytes).unwrap() else {
        panic!("fixture map");
    };
    let missing = Value::Map(
        Map::new(
            map.iter()
                .filter(|(key, _)| **key != Value::Unsigned(4))
                .map(|(key, value)| (key.clone(), value.clone())),
        )
        .unwrap(),
    );
    assert_eq!(
        auth::decode_header(&missing.to_canonical_bytes()),
        Err(auth::EncodingError::Shape)
    );
    let mut malformed = bytes.clone();
    malformed.push(0);
    assert_eq!(auth::decode_header(&malformed), Err(auth::EncodingError::Canonical));
    assert_eq!(auth::decode_header(&vec![0xff; 2_097_153]), Err(auth::EncodingError::Bound));
}

/// Three material values agree under independently selected run and host contexts.
/// ´claim:authentication:version-three-material-values´
/// ´test:integration:material-values´
#[test]
fn material_values() {
    let corpus = corpus();
    for row in corpus["rows"].as_array().unwrap() {
        let body = profile::decode_body(&field(row, "body")).unwrap();
        let context = context(row, &body);
        let bytes = field(row, "material");
        let material = auth::decode_material(&bytes, &context).unwrap();
        assert_eq!(auth::encode_material(&material, &context).unwrap(), bytes);
    }
}

/// Material refuses first on shape, edition, run, host and header version.
/// ´claim:authentication:version-three-material-refusal-order´
/// ´test:integration:material-order´
#[test]
fn material_order() {
    let corpus = corpus();
    let row = &corpus["rows"][0];
    let body = profile::decode_body(&field(row, "body")).unwrap();
    let context = context(row, &body);
    let bytes = field(row, "material");
    let mut changed = context.clone();
    changed.selected_run[0] ^= 1;
    assert_eq!(auth::decode_material(&bytes, &changed), Err(auth::EncodingError::Run));
    let mut changed = context.clone();
    changed.expected_host.push('x');
    changed.header_version = [2, 0, 0];
    assert_eq!(auth::decode_material(&bytes, &changed), Err(auth::EncodingError::Host));
    let mut changed = context.clone();
    changed.header_version = [2, 0, 0];
    assert_eq!(auth::decode_material(&bytes, &changed), Err(auth::EncodingError::Edition));
    let Value::Array(material) = Value::from_canonical_bytes(&bytes).unwrap() else {
        panic!("fixture material");
    };
    let mut fields = material.as_slice().to_vec();
    fields[0] = Value::Text("pn-act-authentication/author-token-bip340/v2".to_owned().into());
    assert_eq!(
        auth::decode_material(&Value::Array(Array::new(fields)).to_canonical_bytes(), &context),
        Err(auth::EncodingError::Edition)
    );
    for index in 1..5 {
        let mut malformed = material.as_slice().to_vec();
        malformed[index] = Value::Unsigned(7);
        assert_eq!(
            auth::decode_material(&Value::Array(Array::new(malformed)).to_canonical_bytes(), &context),
            Err(auth::EncodingError::Shape)
        );
    }
    let mut malformed = material.as_slice().to_vec();
    malformed.pop();
    assert_eq!(
        auth::decode_material(&Value::Array(Array::new(malformed)).to_canonical_bytes(), &context),
        Err(auth::EncodingError::Shape)
    );
    let mut wrong_key = material.as_slice().to_vec();
    wrong_key[4] = Value::Bytes(Bytes::from(vec![0; 32]));
    assert_eq!(
        auth::decode_material(&Value::Array(Array::new(wrong_key)).to_canonical_bytes(), &context),
        Err(auth::EncodingError::Host)
    );
    assert_eq!(
        auth::decode_material(&vec![0xff; 513], &context),
        Err(auth::EncodingError::Bound)
    );
    assert_eq!(auth::decode_material(&[0xff], &context), Err(auth::EncodingError::Canonical));
}

/// The proposal P and two independently framed role preimages agree with recorded admitted-leaf goldens and production messages, without asserting signatures.
/// ´claim:authentication:version-three-roles-values´
/// ´test:integration:roles-values´
#[test]
fn roles_values() {
    let corpora = [
        corpus(),
        serde_json::from_str(include_str!("../carrier-golden.json")).unwrap(),
    ];
    for corpus in &corpora {
        let rows = corpus["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(
            rows.iter().map(|row| row["case"].as_u64().unwrap()).collect::<Vec<_>>(),
            [3, 0, 7]
        );
        for row in rows {
            let header = auth::decode_header(&field(row, "header")).unwrap();
            let context = context(row, &header.parts().body);
            let material = auth::decode_material(&field(row, "material"), &context).unwrap();
            let proposal = auth::proposal_message(&computed(row, &header.parts().body));
            let seal = auth::seal_message(&material, &context, &header).unwrap();
            let approval = auth::approval_message(&material, &context, &header, &field(row, "seal").try_into().unwrap()).unwrap();
            assert!(proposal.matches_bytes(&hex(row["messages"][0].as_str().unwrap())));
            for (recipe, tag, fields, production, golden) in [
                (
                    "pn-act-authentication/host-seal/v0",
                    "PN-verified-act-v0",
                    vec![
                        Value::Bytes(Bytes::from(field(row, "run"))),
                        Value::Text(row["host"].as_str().unwrap().to_owned().into()),
                        Value::Bytes(Bytes::from(field(row, "header"))),
                    ],
                    seal.bytes().as_slice(),
                    row["messages"][1].as_str().unwrap(),
                ),
                (
                    "pn-act-authentication/actor-approval/v0",
                    "PN-act-approval-v0",
                    vec![
                        Value::Bytes(Bytes::from(field(row, "run"))),
                        Value::Text(row["host"].as_str().unwrap().to_owned().into()),
                        Value::Bytes(Bytes::from(field(row, "header"))),
                        Value::Bytes(Bytes::from(field(row, "seal"))),
                    ],
                    approval.bytes().as_slice(),
                    row["messages"][2].as_str().unwrap(),
                ),
            ] {
                let preimage = role_preimage(recipe, tag, fields);
                assert_eq!(preimage, hex(row["preimages"][tag].as_str().unwrap()));
                let mut leaf = DefaultHasher::new();
                leaf.write(&preimage);
                assert_eq!(leaf.finish().as_slice(), hex(golden), "case={} tag={tag}", row["case"]);
                assert_eq!(production, hex(golden), "case={} tag={tag}", row["case"]);
            }
            assert!(!proposal.matches_bytes(seal.bytes()));
            assert!(!seal.matches_bytes(approval.bytes()));
            assert!(!approval.matches_bytes(proposal.bytes()));
        }
    }
}

/// Role framing refuses invalid material and major-version context first.
/// ´claim:authentication:version-three-roles-refusal-order´
/// ´test:integration:roles-order´
#[test]
fn roles_order() {
    let corpus = corpus();
    let row = &corpus["rows"][0];
    let header = auth::decode_header(&field(row, "header")).unwrap();
    let context = context(row, &header.parts().body);
    let material = auth::decode_material(&field(row, "material"), &context).unwrap();
    let mut changed = context.clone();
    changed.expected_host.push('x');
    changed.header_version = [2, 0, 0];
    assert_eq!(
        auth::seal_message(&material, &changed, &header),
        Err(auth::EncodingError::Host)
    );
    assert_eq!(
        auth::approval_message(&material, &changed, &header, &field(row, "seal").try_into().unwrap()),
        Err(auth::EncodingError::Host)
    );
    let mut changed = context.clone();
    changed.header_version = [2, 0, 0];
    assert_eq!(
        auth::seal_message(&material, &changed, &header),
        Err(auth::EncodingError::Edition)
    );
    let foreign = auth::decode_header(&field(&corpus["rows"][1], "header")).unwrap();
    assert_ne!(foreign.parts().body.id.author, header.parts().body.id.author);
    assert_eq!(
        auth::seal_message(&material, &context, &foreign),
        Err(auth::EncodingError::Run)
    );
    assert_eq!(
        auth::approval_message(&material, &context, &foreign, &field(row, "seal").try_into().unwrap()),
        Err(auth::EncodingError::Run)
    );
}
