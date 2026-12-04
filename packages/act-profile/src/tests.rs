use super::*;
use pn_records::{EdgeId, Quantity};

fn id(sequence: u64, family: &str) -> ActId {
    ActId {
        author: format!("pn-devnet-v1/{}/{}", "12".repeat(32), "34".repeat(32)),
        sequence,
        family: family.into(),
    }
}

/// A maximum admitted payload fits the hash caller's ordinary encoding budget;
/// its next byte and next reservation request refuse at their separate ceilings.
/// ´test:unit:ordinary-hash-caller-budget-boundary´
#[test]
fn ordinary_hash_caller_budget_boundary() {
    let tag = "profile-boundary";
    let fields = vec![bytes(vec![0; 65_536])];
    let value = array([text(tag), array(fields.clone())]);
    let mut usage = EncodingUsage::default();
    let encoded = value.to_canonical_bytes_budgeted(2_097_152, &mut usage, |_| Ok(())).unwrap();
    let output = encoded.len();
    let allocation = usage.allocation_bytes;
    assert_eq!((output, allocation - output, allocation), (65_560, 24, 65_584));
    assert!(hash_with_limits(PROPOSAL_RECIPE, tag, fields.clone(), output, allocation).is_ok());
    assert_eq!(
        hash_with_limits(PROPOSAL_RECIPE, tag, fields.clone(), output - 1, allocation),
        Err(ProfileError::Bound)
    );
    assert_eq!(
        hash_with_limits(PROPOSAL_RECIPE, tag, fields, output, allocation - 1),
        Err(ProfileError::Bound)
    );
}

/// A paired payload fits at its completed output bound and refuses one byte past it.
/// ´test:unit:ordinary-payload-render-boundary´
#[test]
fn ordinary_payload_render_boundary() {
    let a = vec![0; 65_531];
    let mut usage = EncodingUsage::default();
    let encoded = array([bytes(a.clone()), bytes(Vec::<u8>::new())])
        .to_canonical_bytes_budgeted(131_072, &mut usage, |_| Ok(()))
        .unwrap();
    assert_eq!(
        (encoded.len(), usage.allocation_bytes - encoded.len(), usage.allocation_bytes),
        (65_536, 24, 65_560)
    );
    assert_eq!(render_payload("Participant", &a, Some(&[])), Ok(encoded));
    assert_eq!(
        render_payload("Participant", &vec![0; 65_532], Some(&[])),
        Err(ProfileError::Bound)
    );
}
fn ordinary_bytes(bytes: &[u8]) -> Vec<u8> {
    bytes.to_vec()
}
fn list(ids: Vec<ActId>) -> DependencyIds {
    DependencyIds(ids)
}
fn author_blinding_value(sequence: u64) -> Vec<u8> {
    let mut bytes = sequence.to_be_bytes().to_vec();
    bytes.extend(0..32);
    ordinary_bytes(&bytes)
}
fn host_blinding_value(counter: u128, start: u8) -> Vec<u8> {
    let mut bytes = counter.to_be_bytes().to_vec();
    bytes.extend(start..start + 32);
    ordinary_bytes(&bytes)
}
fn named(namespace: &str, name: &str) -> PublicReference {
    PublicReference::Named {
        namespace: namespace.into(),
        name: name.into(),
    }
}
fn body(family: &str) -> ProposalBody {
    let id = id(2, family);
    let (layout, coordinates) = schema(family).unwrap();
    let roles: &[Role] = match layout {
        Layout::Binary => &[Role::Binary],
        Layout::Paired => &[Role::A, Role::T],
    };
    let mut quantities = Vec::new();
    for (name, _) in coordinates {
        for (part, value) in [("denominator", 2), ("numerator", 1)] {
            quantities.push((
                format!("{name}.{part}"),
                Quantity {
                    value,
                    unit: "one".into(),
                    vintage: 0,
                },
            ));
        }
    }
    quantities.sort_by(|a, b| a.0.cmp(&b.0));
    let settlement = match family {
        "Accept" => Some(pn_records::SettlementReferences::Accept {
            settles: super::tests::id(1, "Bid"),
        }),
        "Ratify" => Some(pn_records::SettlementReferences::Ratify {
            settles: super::tests::id(1, "Bid"),
            accepts: super::tests::id(1, "Accept"),
        }),
        _ => None,
    };
    ProposalBody {
        legs: roles
            .iter()
            .map(|role| CandidateLeg {
                id: EdgeId {
                    act: id.clone(),
                    role: *role,
                },
                source: named(if *role == Role::T { "prof" } else { "addr" }, &id.author),
                target: named("prof", &id.author),
                removal: None,
            })
            .collect(),
        id,
        body: StructuralBody {
            settlement,
            license: None,
            asserted_parents: Vec::new(),
            layout,
            quantities,
        },
        protocol_references: Vec::new(),
        content: ContentRequest::Full,
        dependency: DependencyRequest::Full,
    }
}
fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut result = String::new();
    for byte in bytes {
        write!(&mut result, "{byte:02x}").unwrap();
    }
    result
}

fn fixture_digest(value: &[u8], expected: &str) -> bool {
    hex(value) == expected
}

/// Claim: Independently authored fixed preimages bind both private intermediates and all three public residues; typed controls preserve the profile's boundaries.
/// ´claim:profile:fixed-recipes-bind-exact-authored-inputs´
/// ´test:unit:fixed-recipes-and-controls´
#[test]
fn fixed_recipes_and_controls() {
    let vectors: serde_json::Value = serde_json::from_str(include_str!("../tests/fixtures/commitments.json")).unwrap();
    let expected = |name: &str| {
        vectors["vectors"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["name"] == name)
            .unwrap()["digest"]
            .as_str()
            .unwrap()
    };
    let proposal_body = body("Registration");
    let author_proposal_blinding_value = author_blinding_value(2);
    let payload = ordinary_bytes(b"fixture private aggregate");
    let dependency_ids = list(vec![id(1, "Registration")]);
    let hy = hash(
        PROPOSAL_RECIPE,
        "PN-content-pre-v1",
        vec![
            identifier(&proposal_body.id),
            bytes(author_proposal_blinding_value.clone()),
            bytes(payload.clone()),
        ],
    )
    .unwrap();
    let hd = hash(
        PROPOSAL_RECIPE,
        "PN-dependency-pre-v1",
        vec![
            identifier(&proposal_body.id),
            bytes(author_proposal_blinding_value.clone()),
            dependencies(&dependency_ids, None).unwrap().0,
        ],
    )
    .unwrap();
    assert!(fixture_digest(&hy, expected("content-pre")));
    assert!(fixture_digest(&hd, expected("dependency-pre")));
    let proposal = proposal_commitment(&proposal_body, &author_proposal_blinding_value, &payload, &dependency_ids).unwrap();
    assert_eq!(hex(&proposal.bytes), expected("proposal"));
    let host_content_blinding_value = host_blinding_value(1, 32);
    let host_dependency_blinding_value = host_blinding_value(2, 64);
    let cy = content_commitment(&proposal_body.id, &proposal, &host_content_blinding_value, &payload).unwrap();
    assert_eq!(hex(&cy.bytes), expected("content"));
    let cd = dependency_commitment(&proposal_body.id, &proposal, &host_dependency_blinding_value, &dependency_ids).unwrap();
    assert_eq!(hex(&cd.bytes), expected("dependency"));
    assert!(
        proposal_matches_supplied_commitment(
            &proposal_body,
            &proposal,
            &author_proposal_blinding_value,
            &payload,
            &dependency_ids
        )
        .is_ok()
    );
    assert!(
        content_matches_supplied_commitment(&proposal_body.id, &proposal, &cy, &host_content_blinding_value, &payload).is_ok()
    );
    assert!(
        dependencies_match_supplied_commitment(
            &proposal_body.id,
            &proposal,
            &cd,
            &host_dependency_blinding_value,
            &dependency_ids
        )
        .is_ok()
    );
    fixed_recipe_refusals(
        &proposal_body,
        &proposal,
        &cy,
        &cd,
        &host_content_blinding_value,
        &host_dependency_blinding_value,
        &dependency_ids,
    );
    representation_controls();
    retained_field_controls();
}

fn fixed_recipe_refusals(
    proposal_body: &ProposalBody,
    proposal: &ProposalCommitment,
    cy: &ContentCommitment,
    cd: &DependencyCommitment,
    host_content_blinding_value: &[u8],
    host_dependency_blinding_value: &[u8],
    dependency_ids: &DependencyIds,
) {
    let payload = ordinary_bytes(b"fixture private aggregate");
    assert!(
        content_matches_supplied_commitment(&proposal_body.id, proposal, cy, host_dependency_blinding_value, &payload).is_err()
    );
    assert!(
        content_matches_supplied_commitment(
            &proposal_body.id,
            proposal,
            cy,
            host_content_blinding_value,
            &ordinary_bytes(b"other")
        )
        .is_err()
    );
    assert!(
        dependencies_match_supplied_commitment(
            &id(3, "Registration"),
            proposal,
            cd,
            host_dependency_blinding_value,
            dependency_ids
        )
        .is_err()
    );
    assert!(
        dependencies_match_supplied_commitment(&proposal_body.id, proposal, cd, host_content_blinding_value, dependency_ids)
            .is_err()
    );
    assert!(
        dependencies_match_supplied_commitment(
            &proposal_body.id,
            proposal,
            cd,
            host_dependency_blinding_value,
            &list(Vec::new())
        )
        .is_err()
    );
    let fabricated = ProposalCommitment {
        recipe: PROPOSAL_RECIPE.into(),
        bytes: [19; 32],
    };
    assert!(
        dependencies_match_supplied_commitment(
            &proposal_body.id,
            &fabricated,
            cd,
            host_dependency_blinding_value,
            dependency_ids
        )
        .is_err()
    );
    let replacement =
        dependency_commitment(&proposal_body.id, &fabricated, host_dependency_blinding_value, dependency_ids).unwrap();
    assert!(
        dependencies_match_supplied_commitment(
            &proposal_body.id,
            &fabricated,
            &replacement,
            host_dependency_blinding_value,
            dependency_ids
        )
        .is_ok()
    );
}

fn representation_controls() {
    let proposal_body = body("Registration");
    let author_proposal_blinding_value = author_blinding_value(2);
    let payload = ordinary_bytes(b"fixture private aggregate");
    let dependency_ids = list(vec![id(1, "Registration")]);
    let proposal = proposal_commitment(&proposal_body, &author_proposal_blinding_value, &payload, &dependency_ids).unwrap();
    let host_dependency_blinding_value = host_blinding_value(2, 64);
    let host_content_blinding_value = host_blinding_value(1, 32);
    let mut wrong = proposal.clone();
    wrong.recipe.push_str("-other");
    assert!(dependency_commitment(&proposal_body.id, &wrong, &host_dependency_blinding_value, &dependency_ids).is_err());
    assert!(proposal_commitment(&proposal_body, &author_blinding_value(3), &payload, &dependency_ids).is_err());
    assert!(proposal_commitment(&proposal_body, &ordinary_bytes(&[0; 39]), &payload, &dependency_ids).is_err());
    assert!(content_commitment(&proposal_body.id, &proposal, &ordinary_bytes(&[0; 47]), &payload).is_err());
    assert!(content_commitment(&proposal_body.id, &proposal, &ordinary_bytes(&[0; 49]), &payload).is_err());
    assert!(
        proposal_commitment(
            &proposal_body,
            &author_proposal_blinding_value,
            &payload,
            &list(vec![proposal_body.id.clone()])
        )
        .is_err()
    );
    assert!(
        dependency_commitment(
            &proposal_body.id,
            &proposal,
            &host_dependency_blinding_value,
            &list(vec![proposal_body.id.clone()])
        )
        .is_ok()
    );
    assert!(
        dependency_commitment(
            &proposal_body.id,
            &proposal,
            &host_dependency_blinding_value,
            &list(vec![id(1, "Registration"), id(1, "Registration")])
        )
        .is_err()
    );
    assert!(
        dependency_commitment(
            &proposal_body.id,
            &proposal,
            &host_dependency_blinding_value,
            &list(vec![id(3, "Registration"), id(1, "Registration")])
        )
        .is_err()
    );
    representation_bounds(
        &proposal_body,
        &proposal,
        &host_content_blinding_value,
        &host_dependency_blinding_value,
    );
    let mut empty = proposal_body.clone();
    empty.content = ContentRequest::FullEmpty;
    empty.dependency = DependencyRequest::FullEmpty;
    assert!(
        proposal_commitment(
            &empty,
            &author_proposal_blinding_value,
            &ordinary_bytes(b""),
            &list(Vec::new())
        )
        .is_ok()
    );
    assert!(proposal_commitment(&empty, &author_proposal_blinding_value, &payload, &dependency_ids).is_err());
    family_controls();
}

fn representation_bounds(
    proposal_body: &ProposalBody,
    proposal: &ProposalCommitment,
    host_content_blinding_value: &[u8],
    host_dependency_blinding_value: &[u8],
) {
    // Records' family order is lexical, unlike CBOR's encoded text-length order.
    let affinity = id(1, "Affinity");
    let bid = id(1, "Bid");
    assert!(affinity < bid);
    assert!(identifier(&affinity).to_canonical_bytes() > identifier(&bid).to_canonical_bytes());
    assert!(
        dependency_commitment(
            &proposal_body.id,
            proposal,
            host_dependency_blinding_value,
            &list(vec![affinity.clone(), bid.clone()])
        )
        .is_ok()
    );
    assert!(
        dependency_commitment(
            &proposal_body.id,
            proposal,
            host_dependency_blinding_value,
            &list(vec![bid, affinity])
        )
        .is_err()
    );
    assert!(
        content_commitment(
            &proposal_body.id,
            proposal,
            host_content_blinding_value,
            &ordinary_bytes(&vec![42; 65_536])
        )
        .is_ok()
    );
    assert!(
        content_commitment(
            &proposal_body.id,
            proposal,
            host_content_blinding_value,
            &ordinary_bytes(&vec![42; 65_537])
        )
        .is_err()
    );
    assert!(
        dependency_commitment(
            &proposal_body.id,
            proposal,
            host_dependency_blinding_value,
            &list((0..1024).map(|i| id(i, "Registration")).collect())
        )
        .is_ok()
    );
    assert!(
        dependency_commitment(
            &proposal_body.id,
            proposal,
            host_dependency_blinding_value,
            &list((0..1025).map(|i| id(i, "Registration")).collect())
        )
        .is_err()
    );
}

fn family_controls() {
    let author_proposal_blinding_value = author_blinding_value(2);
    let payload = ordinary_bytes(b"fixture private aggregate");
    let dependency_ids = list(vec![id(1, "Registration")]);
    for family in [
        "Registration",
        "Publish",
        "Opinion",
        "Affinity",
        "Participant",
        "Owner",
        "Join Request",
        "Invitation",
        "De-invite",
        "Tag",
        "Review",
        "Reference",
        "Bid",
        "Send",
        "Accept",
        "Ratify",
        "Withdraw",
        "Rescind",
        "Leave",
    ] {
        let candidate = body(family);
        assert!(
            proposal_commitment(&candidate, &author_proposal_blinding_value, &payload, &dependency_ids).is_ok(),
            "{family}"
        );
        let mut changed = candidate.clone();
        changed.legs[0].id.role = Role::T;
        assert!(proposal_commitment(&changed, &author_proposal_blinding_value, &payload, &dependency_ids).is_err());
        let t = (candidate.body.layout == Layout::Paired).then(|| ordinary_bytes(b""));
        assert!(render_payload(family, &payload, t.as_deref()).is_ok());
        if !candidate.body.quantities.is_empty() {
            let original = proposal_commitment(&candidate, &author_proposal_blinding_value, &payload, &dependency_ids).unwrap();
            let mut equivalent = candidate.clone();
            for (_, q) in &mut equivalent.body.quantities {
                q.value *= 2;
            }
            assert_ne!(
                original,
                proposal_commitment(&equivalent, &author_proposal_blinding_value, &payload, &dependency_ids).unwrap()
            );
        }
    }
    for family in ["Invitation", "De-invite", "Tag", "Reference"] {
        assert!(render_payload(family, &payload, Some(&payload)).is_err());
    }
    assert!(render_payload("Review", &ordinary_bytes(b""), Some(&ordinary_bytes(b""))).is_ok());
    assert!(render_payload("Review", &ordinary_bytes(&vec![7; 65_531]), Some(&ordinary_bytes(b""))).is_ok());
    assert!(render_payload("Review", &ordinary_bytes(&vec![7; 65_532]), Some(&ordinary_bytes(b""))).is_err());
}

fn retained_field_controls() {
    let proposal_body = body("Registration");
    let author_proposal_blinding_value = author_blinding_value(2);
    let payload = ordinary_bytes(b"fixture private aggregate");
    let dependency_ids = list(vec![id(1, "Registration")]);
    let proposal = proposal_commitment(&proposal_body, &author_proposal_blinding_value, &payload, &dependency_ids).unwrap();
    let host_content_blinding_value = host_blinding_value(1, 32);
    let host_dependency_blinding_value = host_blinding_value(2, 64);
    retained_identity_bounds(&proposal_body, &author_proposal_blinding_value, &payload, &dependency_ids);
    let mut changed = proposal_body.clone();
    changed.content = ContentRequest::Reduced;
    assert_ne!(
        proposal,
        proposal_commitment(&changed, &author_proposal_blinding_value, &payload, &dependency_ids).unwrap()
    );
    changed = proposal_body.clone();
    changed.dependency = DependencyRequest::Tombstoned;
    assert_ne!(
        proposal,
        proposal_commitment(&changed, &author_proposal_blinding_value, &payload, &dependency_ids).unwrap()
    );
    changed = proposal_body.clone();
    changed.body.asserted_parents = vec![id(1, "Registration")];
    assert_ne!(
        proposal,
        proposal_commitment(&changed, &author_proposal_blinding_value, &payload, &dependency_ids).unwrap()
    );
    changed = proposal_body.clone();
    changed.legs[0].target = named("name", "different typed endpoint");
    assert_ne!(
        proposal,
        proposal_commitment(&changed, &author_proposal_blinding_value, &payload, &dependency_ids).unwrap()
    );
    changed = proposal_body.clone();
    changed.protocol_references.push(named("name", "unsupported"));
    assert!(proposal_commitment(&changed, &author_proposal_blinding_value, &payload, &dependency_ids).is_err());
    changed = proposal_body.clone();
    changed.body.layout = Layout::Paired;
    assert!(proposal_commitment(&changed, &author_proposal_blinding_value, &payload, &dependency_ids).is_err());
    let mut accept = body("Accept");
    let prior = proposal_commitment(&accept, &author_proposal_blinding_value, &payload, &dependency_ids).unwrap();
    accept.body.settlement = Some(pn_records::SettlementReferences::Accept { settles: id(9, "Bid") });
    assert_ne!(
        prior,
        proposal_commitment(&accept, &author_proposal_blinding_value, &payload, &dependency_ids).unwrap()
    );
    let mut publish = body("Publish");
    publish.legs[0].target = PublicReference::Minted(publish.id.clone());
    assert!(proposal_commitment(&publish, &author_proposal_blinding_value, &payload, &dependency_ids).is_err());
    let degree = pn_records::LicenseDegree {
        numerator: 1,
        denominator: 2,
    };
    publish.body.license = Some(pn_records::LicenseQualifiers {
        attribution: degree,
        provenance: degree,
    });
    let licensed = proposal_commitment(&publish, &author_proposal_blinding_value, &payload, &dependency_ids).unwrap();
    publish.body.license.as_mut().unwrap().attribution = pn_records::LicenseDegree {
        numerator: 2,
        denominator: 4,
    };
    assert_ne!(
        licensed,
        proposal_commitment(&publish, &author_proposal_blinding_value, &payload, &dependency_ids).unwrap()
    );
    publish.body.license.as_mut().unwrap().provenance.denominator = 0;
    assert!(proposal_commitment(&publish, &author_proposal_blinding_value, &payload, &dependency_ids).is_err());
    let mut bad_content = content_commitment(&proposal_body.id, &proposal, &host_content_blinding_value, &payload).unwrap();
    bad_content.recipe.push('x');
    assert!(
        content_matches_supplied_commitment(
            &proposal_body.id,
            &proposal,
            &bad_content,
            &host_content_blinding_value,
            &payload
        )
        .is_err()
    );
    let mut wrong_dependencies =
        dependency_commitment(&proposal_body.id, &proposal, &host_dependency_blinding_value, &dependency_ids).unwrap();
    wrong_dependencies.recipe.push('x');
    assert!(
        dependencies_match_supplied_commitment(
            &proposal_body.id,
            &proposal,
            &wrong_dependencies,
            &host_dependency_blinding_value,
            &dependency_ids
        )
        .is_err()
    );
    canonical_substrate_controls();
}

fn retained_identity_bounds(
    proposal_body: &ProposalBody,
    author_proposal_blinding_value: &[u8],
    payload: &[u8],
    dependency_ids: &DependencyIds,
) {
    let mut typed = proposal_body.clone();
    typed.legs[0].target = named("name", &"a".repeat(1024));
    assert!(proposal_commitment(&typed, author_proposal_blinding_value, payload, dependency_ids).is_ok());
    typed.legs[0].target = named("name", &"a".repeat(1025));
    assert!(proposal_commitment(&typed, author_proposal_blinding_value, payload, dependency_ids).is_err());
    let mut parents = proposal_body.clone();
    parents.body.asserted_parents = (100..1124).map(|sequence| id(sequence, "Registration")).collect();
    assert!(proposal_commitment(&parents, author_proposal_blinding_value, payload, dependency_ids).is_ok());
    parents.body.asserted_parents.push(id(1124, "Registration"));
    assert!(proposal_commitment(&parents, author_proposal_blinding_value, payload, dependency_ids).is_err());
}

fn canonical_substrate_controls() {
    // Public substrate controls: no external profile envelope decoder is admitted.
    // A hostile claimed length is refused from a short slice before collections
    // can be sized by it; alternate preferred heads cannot change recipe bytes.
    for raw in [
        &[24, 0][..],
        &[159, 255],
        &[155, 255, 255, 255, 255, 255, 255, 255, 255],
        &[91, 255, 255, 255, 255, 255, 255, 255, 255],
    ] {
        assert!(Value::from_canonical_bytes(raw).is_err());
    }
}

fn expand_artifacts(value: &mut serde_json::Value, root: &std::path::Path) {
    if value["encoding"] == "json" && value.get("artifact").is_some() {
        let artifact = &value["artifact"];
        let bytes = std::fs::read(root.join(artifact["path"].as_str().unwrap())).unwrap();
        assert_eq!(
            u64::try_from(bytes.len()).unwrap(),
            artifact["length_bytes"].as_u64().unwrap()
        );
        assert_eq!(hex(&Sha256::digest(&bytes)), artifact["digest"].as_str().unwrap());
        *value = serde_json::from_slice(&bytes).unwrap();
    }
    match value {
        serde_json::Value::Object(fields) => fields.values_mut().for_each(|value| expand_artifacts(value, root)),
        serde_json::Value::Array(elements) => elements.iter_mut().for_each(|value| expand_artifacts(value, root)),
        _ => {}
    }
}

fn capture_timing(name: &str, value: &serde_json::Value) {
    if let Some(directory) = std::env::var_os("PN_PROFILE_TIMING_DIR") {
        let path = std::path::Path::new(&directory).join(format!("{name}.json"));
        std::fs::write(path, serde_json::to_vec(value).unwrap()).unwrap();
    }
}

fn captured_recipe(recipe: &str) {
    let total_started = std::time::Instant::now();
    let proposal_body = body("Registration");
    let author_proposal_blinding_value = author_blinding_value(2);
    let payload = ordinary_bytes(b"fixture private aggregate");
    let dependency_ids = list(vec![id(1, "Registration")]);
    let host_content_blinding_value = host_blinding_value(1, 32);
    let host_dependency_blinding_value = host_blinding_value(2, 64);
    // Prepare the supplied anchor before capture; each child captures one
    // complete recipe so its burst fits even when the writer is not scheduled.
    let anchor = (recipe != "proposal")
        .then(|| proposal_commitment(&proposal_body, &author_proposal_blinding_value, &payload, &dependency_ids).unwrap());
    let prepared = total_started.elapsed();
    let capture_started = std::time::Instant::now();
    let guard = cli_common::init_json_tracing(tracing::Level::TRACE, RECORDS_CATALOGUE).unwrap();
    let bytes = match recipe {
        "proposal" => {
            proposal_commitment(&proposal_body, &author_proposal_blinding_value, &payload, &dependency_ids)
                .unwrap()
                .bytes
        }
        "content" => {
            content_commitment(
                &proposal_body.id,
                anchor.as_ref().unwrap(),
                &host_content_blinding_value,
                &payload,
            )
            .unwrap()
            .bytes
        }
        "dependency" => {
            dependency_commitment(
                &proposal_body.id,
                anchor.as_ref().unwrap(),
                &host_dependency_blinding_value,
                &dependency_ids,
            )
            .unwrap()
            .bytes
        }
        _ => panic!("unknown capture recipe"),
    };
    let vectors: serde_json::Value = serde_json::from_str(include_str!("../tests/fixtures/commitments.json")).unwrap();
    let row = vectors["vectors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == recipe)
        .unwrap();
    assert_eq!(hex(&bytes), row["digest"].as_str().unwrap());
    let computed = capture_started.elapsed();
    let drain_started = std::time::Instant::now();
    drop(guard);
    capture_timing(
        &format!("{}-{recipe}", std::env::var("PN_OBSERVE_LEVEL").unwrap()),
        &serde_json::json!({
            "recipe":recipe, "prepare_s":prepared.as_secs_f64(), "compute_s":computed.as_secs_f64(), "drain_s":drain_started.elapsed().as_secs_f64()
        }),
    );
}

fn await_capture(mut child: std::process::Child) -> (std::process::Output, bool) {
    use std::io::Read;
    let stdout = child.stdout.take().map(|mut stream| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            stream.read_to_end(&mut bytes).unwrap();
            bytes
        })
    });
    let stderr = child.stderr.take().map(|mut stream| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            stream.read_to_end(&mut bytes).unwrap();
            bytes
        })
    });
    let started = std::time::Instant::now();
    let mut hung = false;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        // Hang containment only: the child exit and capture contents decide.
        if started.elapsed() >= std::time::Duration::from_secs(600) {
            hung = true;
            child.kill().unwrap();
            break child.wait().unwrap();
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    let output = std::process::Output {
        status,
        stdout: stdout.map_or_else(Vec::new, |reader| reader.join().unwrap()),
        stderr: stderr.map_or_else(Vec::new, |reader| reader.join().unwrap()),
    };
    (output, hung)
}

fn verify_capture(level: &str, recipe: &str, sink: &std::path::Path, output: &std::process::Output) {
    let stderr = std::fs::read(sink).unwrap();
    assert!(
        output.status.success(),
        "{level}/{recipe}: {output:?} {}",
        String::from_utf8_lossy(&stderr)
    );
    let mut records: Vec<serde_json::Value> = String::from_utf8(stderr)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    for value in &mut records {
        expand_artifacts(value, sink.parent().unwrap());
    }
    let status: Vec<_> = records.iter().filter(|row| row["kind"] == "observation_status").collect();
    assert_eq!(
        status.len(),
        1,
        "{level}/{recipe}: exit={} records={records:?}",
        output.status
    );
    let evidence = format!("{level}/{recipe}: exit={} status={}", output.status, status[0]);
    assert_eq!(
        status[0]["drain_route"], "complete-evidence",
        "complete evidence selected: {evidence}"
    );
    assert!(
        status[0]["attempted_records"].as_u64().unwrap() <= u64::try_from(cli_common::observation::QUEUE_RECORDS).unwrap(),
        "{level}/{recipe}: {}",
        status[0]
    );
    capture_timing(
        &format!("volume-{level}-{recipe}"),
        &serde_json::json!({"attempted":status[0]["attempted_records"], "capacity":cli_common::observation::QUEUE_RECORDS}),
    );
    assert_eq!(status[0]["lost_records"], 0, "{evidence}");
    assert_eq!(status[0]["undelivered_records"], 0, "{evidence}");
    assert!(status[0]["delivered_records"].as_u64().unwrap() > 0, "{evidence}");
    assert_eq!(
        status[0]["in_flight_records"], 0,
        "OBSERVATION-CAPTURE-INCOMPLETE: in flight; {evidence}"
    );
    assert_eq!(
        status[0]["drain_timeouts"], 0,
        "OBSERVATION-CAPTURE-INCOMPLETE: drain timeout; {evidence}"
    );
    assert_eq!(
        status[0]["delivered_records"].as_u64().unwrap(),
        u64::try_from(records.len() - 1).unwrap(),
        "OBSERVATION-CAPTURE-INCOMPLETE: captured records; {evidence}"
    );
    let metrics = records.iter().find(|row| row["kind"] == "metric_summary").unwrap();
    let started = metrics["metrics"]["instruments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "actprofile__peernetwork__amend__decomposition__act_profile__started_operations")
        .unwrap();
    assert_eq!(started["counter"], if recipe == "proposal" { 2 } else { 1 });
}

/// Claim: Ordinary commitment inputs produce the three fixed residues in complete default and trace runs whose child status confirms the complete-evidence route; dependency Debug includes the ordinary identifier.
/// ´claim:profile:ordinary-inputs-retain-fixed-commitments´
/// ´test:unit:commitment-trace-ordinary´
#[test]
fn commitment_trace_ordinary() {
    let total_started = std::time::Instant::now();
    assert!(format!("{:?}", DependencyIds(vec![id(1, "Registration")])).contains("Registration"));
    if let Ok(recipe) = std::env::var("PN_PROFILE_TRACE_CHILD") {
        captured_recipe(&recipe);
        return;
    }
    let spawn_started = std::time::Instant::now();
    let mut children = Vec::new();
    for (level, recipe) in ["default", "trace"]
        .into_iter()
        .flat_map(|level| ["proposal", "content", "dependency"].map(|recipe| (level, recipe)))
    {
        let artifacts = std::env::temp_dir().join(format!("pn-act-profile-trace-{}-{level}-{recipe}", std::process::id()));
        std::fs::create_dir(&artifacts).unwrap();
        let sink = artifacts.join("stderr.jsonl");
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::commitment_trace_ordinary", "--nocapture"])
            .env("PN_PROFILE_TRACE_CHILD", recipe)
            .env("PN_OBSERVE_COMPLETE_EVIDENCE", "1")
            .env("PN_OBSERVE_LEVEL", level)
            .env("PN_OBSERVE_ARTIFACT_DIR", &artifacts)
            .stderr(std::fs::File::create(&sink).unwrap())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        children.push((level, recipe, artifacts, sink, child));
    }
    let spawn = spawn_started.elapsed();
    let mut wait = std::time::Duration::ZERO;
    let mut decode = std::time::Duration::ZERO;
    // Reap the finite child roster before any capture assertion, including a
    // route-selection failure, so failed evidence leaves no sibling running.
    let mut captures = Vec::new();
    for (level, recipe, artifacts, sink, child) in children {
        let wait_started = std::time::Instant::now();
        let (output, hung) = await_capture(child);
        wait += wait_started.elapsed();
        captures.push((level, recipe, artifacts, sink, output, hung));
    }
    for (level, recipe, artifacts, sink, output, hung) in captures {
        assert!(
            !hung,
            "HANG awaiting capture child {level}/{recipe}; last state=running; output={output:?}"
        );
        let decode_started = std::time::Instant::now();
        verify_capture(level, recipe, &sink, &output);
        std::fs::remove_dir_all(&artifacts).unwrap();
        decode += decode_started.elapsed();
    }
    capture_timing(
        "parent",
        &serde_json::json!({"spawn_s":spawn.as_secs_f64(), "wait_s":wait.as_secs_f64(), "decode_s":decode.as_secs_f64(), "total_s":total_started.elapsed().as_secs_f64()}),
    );
}

#[derive(Debug)]
struct FixtureApproval;
impl pn_graph::registration::RegistrationVerifier for FixtureApproval {
    fn approval(&self, _: &pn_records::ValidatedAct) -> bool {
        true
    }
    fn removal(&self, _: &pn_records::ValidatedAct, _: pn_graph::registration::OpeningKind, _: pn_records::Position) -> bool {
        true
    }
}

fn history_act(mut body: ProposalBody, author: &str, sequence: u64, position: u64) -> pn_records::CandidateAct {
    body.id.author = author.into();
    body.id.sequence = sequence;
    for leg in &mut body.legs {
        leg.id.act = body.id.clone();
    }
    body.legs[0].source = named("addr", author);
    pn_records::CandidateAct {
        id: body.id,
        body: body.body,
        legs: body.legs,
        protocol_references: Vec::new(),
        projections: pn_records::RemovableProjections {
            content: pn_records::Removal::Live,
            dependency: pn_records::DependencyProjection::FullEmpty,
        },
        commitments: None,
        authentication_evidence: pn_records::authentication::AuthenticationFields {
            proposal_precommitment: b"fixture-P".to_vec(),
            actor_proposal_signature: vec![1],
            content_edition: "fixture-content".into(),
            dependency_edition: "fixture-dependency".into(),
            verified_header: b"fixture-V".to_vec(),
            host_seal: b"fixture-seal".to_vec(),
            approval_binding: b"fixture-approval".to_vec(),
            authentication_edition: "fixture-authentication".into(),
            public_verification_material: b"fixture-public-key".to_vec(),
        },
        finalization_epoch: 1,
        authoritative_position: position,
        logical_time: 0,
    }
}

fn settlement_history() -> Vec<pn_records::CandidateAct> {
    let seller = id(1, "Owner").author;
    let buyer = seller.replace(&"34".repeat(32), &"56".repeat(32));
    let mut owner = history_act(body("Owner"), &seller, 1, 1);
    let item = PublicReference::Minted(owner.id.clone());
    owner.legs[0].target = item.clone();
    let mut bid = history_act(body("Bid"), &buyer, 1, 2);
    bid.legs[0].target = item.clone();
    bid.legs[1].source = item;
    bid.legs[1].target = PublicReference::Minted(bid.id.clone());
    bid.projections.dependency = pn_records::DependencyProjection::Full(vec![owner.id.clone()]);
    let mut accept = history_act(body("Accept"), &seller, 2, 3);
    accept.legs[0].target = named("addr", &buyer);
    accept.body.settlement = Some(pn_records::SettlementReferences::Accept { settles: bid.id.clone() });
    let mut ratify = history_act(body("Ratify"), &buyer, 2, 4);
    ratify.legs[0].target = named("addr", &seller);
    ratify.body.settlement = Some(pn_records::SettlementReferences::Ratify {
        settles: bid.id.clone(),
        accepts: accept.id.clone(),
    });
    vec![owner, bid, accept, ratify]
}

fn attach_anchor(act: &mut pn_records::CandidateAct, ids: Vec<ActId>) {
    let proposal = ProposalCommitment {
        recipe: PROPOSAL_RECIPE.into(),
        bytes: [29; 32],
    };
    let content = content_commitment(&act.id, &proposal, &host_blinding_value(1, 32), &ordinary_bytes(b"")).unwrap();
    let dependency = dependency_commitment(&act.id, &proposal, &host_blinding_value(2, 64), &list(ids)).unwrap();
    act.commitments = Some(pn_records::commitments::ActCommitments {
        proposal,
        content,
        dependency,
    });
}

fn opened(
    history: &pn_records::ValidatedHistory,
    act: &ActId,
    ids: Vec<ActId>,
) -> Result<pn_records::ValidatedHistory, pn_records::commitments::OpeningError> {
    pn_records::replay_openings(
        history,
        &DependencyOpenings(vec![DependencyOpening {
            act: act.clone(),
            host_dependency_blinding_value: host_blinding_value(2, 64),
            dependencies: list(ids),
        }]),
    )
}

/// Claim: Matching tombstone openings restore exact recurrence and retain placement faults without changing settlement verdicts or title; missing or refused evidence never authenticates anchors or replaces retained carriage.
/// ´claim:profile:opened-replay-preserves-structure-and-title´
/// ´test:unit:opened-replay´
#[test]
fn opened_replay() {
    use pn_records::{DependencyProjection, replay_openings, validate_history};
    let mut acts = settlement_history();
    let dependency = acts[0].id.clone();
    let target = acts[1].id.clone();
    attach_anchor(&mut acts[1], vec![dependency.clone()]);
    let full = validate_history(&acts, &[]).unwrap();
    acts[1].projections.dependency = DependencyProjection::Tombstoned((1, 9));
    let retained = validate_history(&acts, &[]).unwrap();
    assert!(retained.unavailable_dependencies().contains(&target));
    let restored = opened(&retained, &target, vec![dependency.clone()]).unwrap();
    assert_eq!(full.time_evidence(), restored.time_evidence());
    assert_eq!(retained.acts(), restored.acts());
    assert!(restored.unavailable_dependencies().is_empty());
    let missing = replay_openings(&retained, &DependencyOpenings(Vec::new())).unwrap();
    assert_eq!(missing.time_evidence(), retained.time_evidence());
    assert!(opened(&full, &target, vec![dependency.clone()]).is_err());
    assert!(opened(&retained, &target, Vec::new()).is_err());
    assert!(opened(&retained, &target, vec![dependency.clone(), dependency.clone()]).is_err());
    assert!(
        replay_openings(
            &retained,
            &DependencyOpenings(vec![DependencyOpening {
                act: target.clone(),
                host_dependency_blinding_value: ordinary_bytes(&[0; 47]),
                dependencies: list(vec![dependency.clone()])
            }])
        )
        .is_err()
    );
    let baseline_graph = pn_graph::formation::reconstruct_replay(&full, &FixtureApproval).unwrap();
    let baseline = pn_graph::title::replay_title(&baseline_graph, &full, &FixtureApproval, 1).unwrap();
    assert_eq!(baseline.events.len(), 1);
    assert!(baseline.boundaries[0].candidates[0].recognized);
    for history in [&retained, &restored] {
        let graph = pn_graph::formation::reconstruct_replay(history, &FixtureApproval).unwrap();
        let title = pn_graph::title::replay_title(&graph, history, &FixtureApproval, 1).unwrap();
        assert_eq!(baseline.certificate, title.certificate);
        assert_eq!(baseline.events, title.events);
        assert_eq!(baseline.consumed, title.consumed);
        assert_eq!(
            baseline.boundaries[0].candidates[0].clauses,
            title.boundaries[0].candidates[0].clauses
        );
        assert_eq!(
            baseline.boundaries[0].candidates[0].recognized,
            title.boundaries[0].candidates[0].recognized
        );
    }
    for fault in [id(999, "Registration"), acts[3].id.clone(), target.clone()] {
        let mut faulty = acts.clone();
        attach_anchor(&mut faulty[1], vec![fault.clone()]);
        let retained = validate_history(&faulty, &[]).unwrap();
        let result = opened(&retained, &target, vec![fault]).unwrap();
        assert_ne!(result.non_compliance(), []);
        assert_eq!(retained.acts(), result.acts());
        let graph = pn_graph::formation::reconstruct_replay(&result, &FixtureApproval).unwrap();
        let title = pn_graph::title::replay_title(&graph, &result, &FixtureApproval, 1).unwrap();
        assert_eq!(baseline.certificate, title.certificate);
        assert_eq!(baseline.events, title.events);
        assert_eq!(
            baseline.boundaries[0].candidates[0].clauses,
            title.boundaries[0].candidates[0].clauses
        );
    }
}

/// Claim: Independently authored proposal vectors bind both layouts, every reference constructor, signed and nonnegative exact pairs, both license states, all settlement states and all content and dependency request states.
/// ´claim:profile:proposal-vectors-cover-projection-branches´
/// ´test:unit:proposal-projection-vectors´
#[test]
fn proposal_projection_vectors() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!("../tests/fixtures/commitments.json")).unwrap();
    for (name, family) in [
        ("publish", "Publish"),
        ("opinion-act", "Opinion"),
        ("participant-edge-a", "Participant"),
        ("reference-edge-t", "Reference"),
        ("registration-edge-binary", "Registration"),
        ("registration-name", "Registration"),
        ("accept", "Accept"),
        ("ratify", "Ratify"),
        ("empty", "Registration"),
        ("reduced", "Registration"),
    ] {
        let mut candidate = body(family);
        candidate.body.asserted_parents.push(id(1, "Registration"));
        for (coordinate, quantity) in &mut candidate.body.quantities {
            if ["attachment", "responsibility"]
                .iter()
                .any(|prefix| coordinate.starts_with(prefix))
            {
                quantity.value = if coordinate.ends_with("denominator") {
                    4
                } else if coordinate.starts_with("attachment") {
                    -2
                } else {
                    2
                };
            } else if [
                "polarity.numerator",
                "interactivity.numerator",
                "effort.numerator",
                "equity.numerator",
            ]
            .contains(&coordinate.as_str())
            {
                quantity.value = -1;
            }
        }
        let target = match name {
            "publish" => {
                candidate.body.license = Some(pn_records::LicenseQualifiers {
                    attribution: pn_records::LicenseDegree {
                        numerator: 1,
                        denominator: 2,
                    },
                    provenance: pn_records::LicenseDegree {
                        numerator: 2,
                        denominator: 4,
                    },
                });
                PublicReference::Minted(candidate.id.clone())
            }
            "opinion-act" => PublicReference::Act(id(1, "Registration")),
            "participant-edge-a" => PublicReference::Edge(EdgeId {
                act: id(1, "Reference"),
                role: Role::A,
            }),
            "reference-edge-t" => PublicReference::Edge(EdgeId {
                act: id(1, "Reference"),
                role: Role::T,
            }),
            "registration-edge-binary" => PublicReference::Edge(EdgeId {
                act: id(1, "Registration"),
                role: Role::Binary,
            }),
            "registration-name" => named("name", "fixture-name"),
            _ => named("prof", &candidate.id.author),
        };
        candidate.legs.last_mut().unwrap().target = target;
        let (payload, dependencies) = if name == "empty" {
            candidate.content = ContentRequest::FullEmpty;
            candidate.dependency = DependencyRequest::FullEmpty;
            (ordinary_bytes(b""), list(Vec::new()))
        } else {
            if name == "reduced" {
                candidate.content = ContentRequest::Reduced;
                candidate.dependency = DependencyRequest::Tombstoned;
            }
            (
                ordinary_bytes(b"fixture private aggregate"),
                list(vec![id(1, "Registration")]),
            )
        };
        let result = proposal_commitment(&candidate, &author_blinding_value(2), &payload, &dependencies).unwrap();
        let vector_name = format!("proposal-{name}");
        let expected = fixture["vectors"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == vector_name)
            .unwrap();
        assert_eq!(hex(&result.bytes), expected["digest"].as_str().unwrap(), "{name}");
    }
}

#[path = "../../../ci/generated/records_operations.rs"]
mod compiled_records_operations;
const RECORDS_CATALOGUE: cli_common::observation::OperationCatalogue =
    cli_common::observation::OperationCatalogue::new(&compiled_records_operations::RECORDS_OPERATIONS);
