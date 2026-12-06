use super::*;
use pn_records::{EdgeId, Quantity, StructuralBody};
use sha2::{Digest, Sha256};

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
    assert!(hash_with_limits(v3::PROPOSAL_RECIPE, tag, fields.clone(), output, allocation).is_ok());
    assert_eq!(
        hash_with_limits(v3::PROPOSAL_RECIPE, tag, fields.clone(), output - 1, allocation),
        Err(ProfileError::Bound)
    );
    assert_eq!(
        hash_with_limits(v3::PROPOSAL_RECIPE, tag, fields, output, allocation - 1),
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
fn body(family: &str) -> v3::ProposalBody {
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
    v3::ProposalBody {
        retirement_point: [0; 32],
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
        signed_extension: Vec::new(),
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
    let content_pair = v3::ContentPair {
        payload: ordinary_bytes(b"fixture private aggregate"),
        author_content_blinding_value: author_blinding_value(2),
    };
    let author_dependency_blinding_value = author_blinding_value(2);
    let dependency_ids = list(vec![id(1, "Registration")]);
    let host_content_blinding_value = host_blinding_value(1, 32);
    let host_dependency_blinding_value = host_blinding_value(2, 64);
    let anchor = (recipe != "proposal").then(|| {
        v3::computed_proposal_commitment(
            &proposal_body,
            &content_pair,
            &author_dependency_blinding_value,
            &dependency_ids,
        )
        .unwrap()
    });
    let content = (recipe == "content").then(|| v3::content_pre_digest(&proposal_body.id, &content_pair).unwrap());
    let prepared = total_started.elapsed();
    let capture_started = std::time::Instant::now();
    let guard = cli_common::init_json_tracing(tracing::Level::TRACE, RECORDS_CATALOGUE).unwrap();
    let bytes = match recipe {
        "proposal" => {
            v3::computed_proposal_commitment(
                &proposal_body,
                &content_pair,
                &author_dependency_blinding_value,
                &dependency_ids,
            )
            .unwrap()
            .as_recorded()
            .bytes
        }
        "content" => {
            v3::content_commitment(
                &proposal_body.id,
                anchor.as_ref().unwrap().as_recorded(),
                &host_content_blinding_value,
                content.as_ref().unwrap(),
            )
            .unwrap()
            .bytes
        }
        "dependency" => {
            v3::dependency_commitment(
                &proposal_body.id,
                anchor.as_ref().unwrap().as_recorded(),
                &host_dependency_blinding_value,
                &dependency_ids,
            )
            .unwrap()
            .bytes
        }
        _ => panic!("unknown capture recipe"),
    };
    assert_eq!(bytes.len(), 32);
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
    assert_eq!(started["counter"], if recipe == "proposal" { 4 } else { 2 });
}

/// Claim: Ordinary selected commitment inputs complete in default and trace runs whose child status confirms the complete-evidence route; dependency Debug includes the ordinary identifier.
/// ´claim:profile:ordinary-selected-capture-completeness´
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

fn history_act(mut body: v3::ProposalBody, author: &str, sequence: u64, position: u64) -> pn_records::CandidateAct {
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
    let proposal = pn_records::commitments::ProposalCommitment {
        recipe: v3::PROPOSAL_RECIPE.into(),
        bytes: [29; 32],
    };
    let content_pair = v3::ContentPair {
        payload: Vec::new(),
        author_content_blinding_value: author_blinding_value(act.id.sequence),
    };
    let content_pre_digest = v3::content_pre_digest(&act.id, &content_pair).unwrap();
    let content = v3::content_commitment(&act.id, &proposal, &host_blinding_value(1, 32), &content_pre_digest).unwrap();
    let dependency = v3::dependency_commitment(&act.id, &proposal, &host_blinding_value(2, 64), &list(ids)).unwrap();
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

#[path = "../../../ci/generated/records_operations.rs"]
mod compiled_records_operations;
const RECORDS_CATALOGUE: cli_common::observation::OperationCatalogue =
    cli_common::observation::OperationCatalogue::new(&compiled_records_operations::RECORDS_OPERATIONS);
