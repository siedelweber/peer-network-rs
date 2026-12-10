//! Pure codec and assertion controls; PostgreSQL cases live in verification.

use super::{
    codec, exact_reuse, fold,
    meter::Meter,
    state::{AcceptancePlan, PreparedView, ReusedBinding},
};
use pn_hash::{Blake3Hasher, Hasher};
use pn_oracle_consumer::{
    Actor, Amount, Base, Changes, InputRefusal, Interpretation, KeySet, OpaqueTarget, PositionId, Revision, Row, ScopeId,
    TotalRow, Unable, Word,
};

fn independent_child(
    scope: ScopeId,
    interpretation: Interpretation,
    parent: PositionId,
    word: Word,
    target: OpaqueTarget,
) -> (PositionId, Vec<u8>) {
    let mut bytes = b"PN-oracle-mock-position-v0\0".to_vec();
    bytes.extend_from_slice(&scope.0);
    bytes.extend_from_slice(&interpretation.0);
    bytes.push(1);
    bytes.extend_from_slice(&parent.0);
    bytes.extend_from_slice(&word.0);
    bytes.extend_from_slice(&0_u32.to_be_bytes());
    bytes.extend_from_slice(&0_u32.to_be_bytes());
    bytes.extend_from_slice(&1_u32.to_be_bytes());
    bytes.extend_from_slice(&target.0);
    bytes.extend_from_slice(&1_u32.to_be_bytes());
    bytes.push(2);
    bytes.extend_from_slice(&0_u32.to_be_bytes());
    let mut hasher = Blake3Hasher::new();
    hasher.write(&bytes);
    (PositionId(hasher.finish()), bytes)
}

fn target_changes(totals: &[(u8, u8)], increments: &[(u8, u8)]) -> Changes {
    Changes {
        new_rows: vec![],
        new_totals: totals
            .iter()
            .map(|&(target, amount)| TotalRow {
                target: OpaqueTarget([target; 32]),
                amount: Amount::from_be_bytes(&[amount]).unwrap(),
            })
            .collect(),
        increments: increments
            .iter()
            .map(|&(target, amount)| pn_oracle_consumer::Increment {
                target: OpaqueTarget([target; 32]),
                amount: Amount::from_be_bytes(&[amount]).unwrap(),
            })
            .collect(),
        replacements: vec![],
    }
}

/// Claim: Complete position framing retains zero inclusions independently of the accumulated amount, with minimal magnitudes and unchanged positive framing.
/// Literal preimages are assembled without the encoder or normalizer; omission, introduction and increment occupy distinct content while the admitted hash backend supplies the residue.
/// ´claim:history:mock-included-total-identity´
/// ´test:unit:included-total-identity-vectors´
#[test]
fn included_total_identity_vectors() {
    let scope = ScopeId([1; 32]);
    let interpretation = Interpretation([2; 32]);
    let parent = PositionId([3; 32]);
    let meter = &mut Meter::new();
    let mut identities = Vec::new();
    for (has_parent, introduction, value) in [(false, true, 0), (true, true, 0), (true, false, 0), (true, false, 2)] {
        let changes = if introduction {
            target_changes(&[(7, value)], &[])
        } else {
            target_changes(&[], &[(7, value)])
        };
        let normalized = fold::normalize(&changes, meter).unwrap();
        let mut literal = b"PN-oracle-mock-position-v0\0".to_vec();
        literal.extend_from_slice(&[1; 32]);
        literal.extend_from_slice(&[2; 32]);
        literal.push(u8::from(has_parent));
        if has_parent {
            literal.extend_from_slice(&[3; 32]);
        }
        literal.extend_from_slice(&[if has_parent { 4 } else { 0 }; 32]);
        literal.extend_from_slice(&0_u32.to_be_bytes());
        literal.extend_from_slice(&u32::from(introduction).to_be_bytes());
        if !introduction {
            literal.extend_from_slice(&1_u32.to_be_bytes());
        }
        literal.extend_from_slice(&[7; 32]);
        literal.extend_from_slice(&1_u32.to_be_bytes());
        literal.push(value);
        if introduction {
            literal.extend_from_slice(&0_u32.to_be_bytes());
        }
        literal.extend_from_slice(&0_u32.to_be_bytes());
        let mut independent = Blake3Hasher::new();
        independent.write(&literal);
        let expected = PositionId(independent.finish());
        let encoded = codec::encode(
            scope,
            interpretation,
            has_parent.then_some(parent),
            Word([if has_parent { 4 } else { 0 }; 32]),
            &normalized,
            meter,
        )
        .unwrap();
        assert_eq!(encoded, (expected, literal));
        let decoded = codec::decode(&encoded.1, scope, interpretation, meter).unwrap();
        assert_eq!(decoded.changes, normalized);
        identities.push(expected);
        if has_parent && !introduction && value == 0 {
            for base in [0, 9] {
                let existing = fold::apply(
                    &fold::CanonicalState::default(),
                    &fold::normalize(&target_changes(&[(7, base)], &[]), meter).unwrap(),
                    meter,
                )
                .unwrap();
                assert_eq!(fold::apply(&existing, &decoded.changes, meter).unwrap(), existing);
            }
            let created = fold::apply(&fold::CanonicalState::default(), &decoded.changes, meter).unwrap();
            assert_eq!(created.totals[0].amount, vec![0]);
        }
    }
    let empty = fold::normalize(&target_changes(&[], &[]), meter).unwrap();
    let omitted = codec::encode(scope, interpretation, Some(parent), Word([4; 32]), &empty, meter)
        .unwrap()
        .0;
    assert!(!identities.contains(&omitted));
    for (index, identity) in identities.iter().enumerate() {
        assert!(!identities[..index].contains(identity));
    }
}

/// Claim: The mock layout admits only its complete allocated name and magic, refusing superseded or mismatched identities before decoding content.
/// The same storage-owned admission function serves bootstrap and runtime open; a matching control and name/magic variations isolate identity from content validity.
/// ´claim:oracle:mock-layout-replacement´
/// ´test:unit:superseded-mock-layout´
#[test]
fn superseded_mock_layout() {
    assert_eq!(super::catalogue::admit_identity("pn-host/oracle-mock/v0#00000004"), Ok(()));
    for identity in [
        "pn-host/oracle-mock/v0",
        "pn-host/oracle-mock/v0#",
        "pn-host/oracle-mock/v0#00000003",
        "wrong#00000004",
    ] {
        assert_eq!(
            super::catalogue::admit_identity(identity),
            Err(super::StorageError::SchemaIdentity)
        );
    }
}

/// Claim: The pure fold retains zero inclusion separately from cumulative state, introduces zero targets and refuses duplicate changes atomically.
/// Equal cumulative results from zero inclusion and omission retain unequal movement content; rejected transitions leave the parent intact.
/// ´claim:history:mock-included-total-fold´
/// ´test:unit:included-total-fold´
#[test]
fn included_total_fold() {
    let meter = &mut Meter::new();
    let origin = fold::normalize(&target_changes(&[(7, 0)], &[]), meter).unwrap();
    let parent = fold::apply(&fold::CanonicalState::default(), &origin, meter).unwrap();
    assert_eq!(parent.totals.len(), 1);
    assert_eq!(parent.totals[0].amount, [0]);
    let empty = fold::normalize(&target_changes(&[], &[]), meter).unwrap();
    let zero = fold::normalize(&target_changes(&[], &[(7, 0)]), meter).unwrap();
    let zero = fold::remove_noop_replacements(&parent, zero, meter).unwrap();
    let omitted = fold::apply(&parent, &empty, meter).unwrap();
    assert_eq!(fold::apply(&parent, &zero, meter).unwrap(), omitted);
    assert_ne!(zero, empty);
    assert_eq!(zero.increments[0].amount, [0]);
    let new_zero = fold::normalize(&target_changes(&[], &[(8, 0)]), meter).unwrap();
    let extended = fold::apply(&parent, &new_zero, meter).unwrap();
    assert_eq!(extended.totals.len(), 2);
    assert_eq!(extended.totals[1].target, OpaqueTarget([8; 32]));
    assert_eq!(extended.totals[1].amount, [0]);
    let positive = fold::normalize(&target_changes(&[], &[(7, 9)]), meter).unwrap();
    let positive_state = fold::apply(&parent, &positive, meter).unwrap();
    assert_eq!(positive_state.totals[0].amount, [9]);
    assert_eq!(fold::apply(&positive_state, &zero, meter).unwrap(), positive_state);
    for duplicate in [target_changes(&[(8, 0), (8, 0)], &[]), target_changes(&[], &[(8, 0), (8, 0)])] {
        assert_eq!(
            fold::normalize(&duplicate, meter),
            Err(fold::Failure::Refused(InputRefusal::DuplicateTarget))
        );
    }
    let overlap = fold::normalize(&target_changes(&[(8, 0)], &[(8, 0)]), meter).unwrap();
    assert_eq!(
        fold::apply(&parent, &overlap, meter),
        Err(fold::Failure::Refused(InputRefusal::InvalidChanges))
    );
    assert_eq!(parent, omitted);
}

/// Claim: Parent-relative failure in retained positions is corruption, while the same supplied change remains an input refusal and usage inability stays inability.
/// Two locally shaped positive nodes repeat a target introduction; only the retained fold changes the outcome's category.
/// ´claim:history:mock-retained-fold-corruption´
/// ´test:unit:retained-fold-corruption´
#[test]
fn retained_fold_corruption() {
    let meter = &mut Meter::new();
    let origin = fold::normalize(&target_changes(&[(7, 1)], &[]), meter).unwrap();
    let child = fold::normalize(&target_changes(&[(7, 2)], &[]), meter).unwrap();
    let parent = fold::apply(&fold::CanonicalState::default(), &origin, meter).unwrap();
    assert_eq!(
        fold::apply(&parent, &child, meter),
        Err(fold::Failure::Refused(InputRefusal::DuplicateTarget))
    );
    let path = super::ResolvedPath {
        nodes: vec![
            super::PathNode {
                position: PositionId([1; 32]),
                decoded: codec::DecodedPosition {
                    parent: None,
                    word: Word([0; 32]),
                    changes: origin,
                },
            },
            super::PathNode {
                position: PositionId([2; 32]),
                decoded: codec::DecodedPosition {
                    parent: Some(PositionId([1; 32])),
                    word: Word([3; 32]),
                    changes: child,
                },
            },
        ],
    };
    assert_eq!(path.fold_through(0, meter), Ok(parent));
    assert_eq!(path.fold_through(1, meter), Err(Unable::CorruptHistory));
    assert_eq!(path.fold_through(2, meter), Err(Unable::CorruptHistory));
    let mut exhausted = Meter::new();
    exhausted.work(u64::MAX).unwrap();
    assert_eq!(path.fold_through(0, &mut exhausted), Err(Unable::UsageNotRepresentable));
}

fn check_position_size_boundary(scope: ScopeId, interpretation: Interpretation, meter: &mut Meter) {
    let rows = |last_width| Changes {
        new_rows: vec![],
        new_totals: (0_u8..16)
            .map(|index| TotalRow {
                target: OpaqueTarget([index + 1; 32]),
                amount: Amount::from_be_bytes(&vec![1; if index == 15 { last_width } else { 4096 }]).unwrap(),
            })
            .collect(),
        increments: vec![],
        replacements: vec![],
    };
    let exact = fold::normalize(&rows(3380), meter).unwrap();
    let one_over = fold::normalize(&rows(3381), meter).unwrap();
    assert_eq!(
        codec::encode(scope, interpretation, None, Word([0; 32]), &exact, meter)
            .unwrap()
            .1
            .len(),
        65_536
    );
    assert_eq!(
        codec::encode(scope, interpretation, None, Word([0; 32]), &one_over, meter),
        Err(fold::Failure::Refused(InputRefusal::BoundExceeded))
    );
}

fn check_actor_and_set_boundaries(meter: &mut Meter) {
    let rows = |count| {
        (0_u16..count)
            .map(|number| {
                let mut identity = [0; 32];
                identity[..2].copy_from_slice(&number.to_be_bytes());
                Row {
                    actor: Actor(identity),
                    keys: vec![],
                }
            })
            .collect::<Vec<_>>()
    };
    let with_rows = |new_rows| Changes {
        new_rows,
        new_totals: vec![],
        increments: vec![],
        replacements: vec![],
    };
    assert_eq!(fold::normalize(&with_rows(rows(4096)), meter).unwrap().new_rows.len(), 4096);
    assert_eq!(
        fold::normalize(&with_rows(rows(4097)), meter),
        Err(fold::Failure::Refused(InputRefusal::BoundExceeded))
    );

    let sets = |count| {
        (0_u16..count)
            .map(|number| {
                let mut identity = [0; 32];
                identity[..2].copy_from_slice(&number.to_be_bytes());
                KeySet(vec![Word(identity)])
            })
            .collect::<Vec<_>>()
    };
    let with_sets = |keys| {
        with_rows(vec![Row {
            actor: Actor([1; 32]),
            keys,
        }])
    };
    assert_eq!(
        fold::normalize(&with_sets(sets(256)), meter).unwrap().new_rows[0].keys.len(),
        256
    );
    assert_eq!(
        fold::normalize(&with_sets(sets(257)), meter),
        Err(fold::Failure::Refused(InputRefusal::BoundExceeded))
    );
}

fn check_effect_boundaries(meter: &mut Meter) {
    let increments = |count| {
        (0_u16..count)
            .map(|number| {
                let mut identity = [0; 32];
                identity[..2].copy_from_slice(&number.to_be_bytes());
                pn_oracle_consumer::Increment {
                    target: OpaqueTarget(identity),
                    amount: Amount::from_be_bytes(&[1]).unwrap(),
                }
            })
            .collect::<Vec<_>>()
    };
    let with_increments = |increments| Changes {
        new_rows: vec![],
        new_totals: vec![],
        increments,
        replacements: vec![],
    };
    assert_eq!(
        fold::normalize(&with_increments(increments(4096)), meter)
            .unwrap()
            .increments
            .len(),
        4096
    );
    assert_eq!(
        fold::normalize(&with_increments(increments(4097)), meter),
        Err(fold::Failure::Refused(InputRefusal::BoundExceeded))
    );
    let sized_increment = |width| {
        with_increments(vec![pn_oracle_consumer::Increment {
            target: OpaqueTarget([1; 32]),
            amount: Amount::from_be_bytes(&vec![1; width]).unwrap(),
        }])
    };
    assert_eq!(fold::normalize(&sized_increment(4096), meter).unwrap().increments.len(), 1);
    assert_eq!(
        fold::normalize(&sized_increment(4097), meter),
        Err(fold::Failure::Refused(InputRefusal::BoundExceeded))
    );

    let replacements = |count| {
        (0_u16..count)
            .map(|number| {
                let mut identity = [0; 32];
                identity[..2].copy_from_slice(&number.to_be_bytes());
                pn_oracle_consumer::Replacement {
                    actor: Actor(identity),
                    keys: vec![],
                }
            })
            .collect::<Vec<_>>()
    };
    let with_replacements = |replacements| Changes {
        new_rows: vec![],
        new_totals: vec![],
        increments: vec![],
        replacements,
    };
    assert_eq!(
        fold::normalize(&with_replacements(replacements(4096)), meter)
            .unwrap()
            .replacements
            .len(),
        4096
    );
    assert_eq!(
        fold::normalize(&with_replacements(replacements(4097)), meter),
        Err(fold::Failure::Refused(InputRefusal::BoundExceeded))
    );
}

fn check_normalization_order(meter: &mut Meter) {
    let set = |words: Vec<u8>| KeySet(words.into_iter().map(|value| Word([value; 32])).collect());
    let row = |keys| Row {
        actor: Actor([1; 32]),
        keys,
    };
    let changes = |keys| Changes {
        new_rows: vec![row(keys)],
        new_totals: vec![],
        increments: vec![],
        replacements: vec![],
    };
    let unsorted = changes(vec![set(vec![3, 1]), set(vec![2])]);
    let sorted = changes(vec![set(vec![2]), set(vec![1, 3])]);
    assert_eq!(fold::normalize(&unsorted, meter), fold::normalize(&sorted, meter));
    let duplicate = Changes {
        new_rows: vec![row(vec![]), row(vec![])],
        new_totals: vec![],
        increments: vec![],
        replacements: vec![],
    };
    assert_eq!(
        fold::normalize(&duplicate, meter),
        Err(fold::Failure::Refused(InputRefusal::DuplicateActor))
    );
}

/// Claim: The complete normalized position preimage defines its address and refuses a different retained body at one address.
/// ´claim:history:mock-identity´
/// ´test:unit:identity-vectors´
#[test]
fn identity_vectors() {
    assert_eq!(codec::POSITION_RECIPE, "pn-host/oracle-mock-position/v0");
    let scope = ScopeId([1; 32]);
    let interpretation = Interpretation([2; 32]);
    let actor = Actor([3; 32]);
    let key = Word([4; 32]);
    let changes = Changes {
        new_rows: vec![Row {
            actor,
            keys: vec![KeySet(vec![key, key])],
        }],
        new_totals: vec![TotalRow {
            target: OpaqueTarget(actor.0),
            amount: Amount::from_be_bytes(&[10]).unwrap(),
        }],
        increments: vec![],
        replacements: vec![],
    };
    let mut meter = Meter::new();
    let normalized = fold::normalize(&changes, &mut meter).unwrap();
    let (position, encoded) = codec::encode(scope, interpretation, None, Word([0; 32]), &normalized, &mut meter).unwrap();
    // Independent literal framing: prefix, scope, interpretation, absent parent,
    // zero word, one row, one magnitude, one set and one deduplicated key.
    let mut literal = b"PN-oracle-mock-position-v0\0".to_vec();
    literal.extend_from_slice(&[1; 32]);
    literal.extend_from_slice(&[2; 32]);
    literal.push(0);
    literal.extend_from_slice(&[0; 32]);
    literal.extend_from_slice(&1_u32.to_be_bytes());
    literal.extend_from_slice(&[3; 32]);
    literal.extend_from_slice(&1_u32.to_be_bytes());
    literal.extend_from_slice(&1_u32.to_be_bytes());
    literal.extend_from_slice(&[4; 32]);
    literal.extend_from_slice(&1_u32.to_be_bytes());
    literal.extend_from_slice(&[3; 32]);
    literal.extend_from_slice(&1_u32.to_be_bytes());
    literal.push(10);
    literal.extend_from_slice(&0_u32.to_be_bytes());
    literal.extend_from_slice(&0_u32.to_be_bytes());
    assert_eq!(encoded, literal);
    let mut independent = Blake3Hasher::new();
    independent.write(&literal);
    assert_eq!(position, PositionId(independent.finish()));
    assert_eq!(exact_reuse(&literal, &encoded), Ok(()));
    let mut tampered = literal.clone();
    tampered[40] ^= 1;
    assert_eq!(exact_reuse(&tampered, &encoded), Err(Unable::CorruptHistory));
    let (same, _) = codec::encode(scope, interpretation, None, Word([0; 32]), &normalized, &mut meter).unwrap();
    assert_eq!(same, position);
    check_identity_variants(scope, interpretation, actor, position, &normalized, &mut meter);
    check_order_and_grouping(scope, interpretation, actor, key, position, &mut meter);
    check_position_size_boundary(scope, interpretation, &mut meter);
    check_actor_and_set_boundaries(&mut meter);
    check_effect_boundaries(&mut meter);
    check_normalization_order(&mut meter);
    check_word_boundary(actor, &mut meter);
}

fn check_identity_variants(
    scope: ScopeId,
    interpretation: Interpretation,
    actor: Actor,
    position: PositionId,
    normalized: &fold::CanonicalChanges,
    meter: &mut Meter,
) {
    for changed in [(Interpretation([9; 32]), None), (interpretation, Some(PositionId([7; 32])))] {
        let (other, _) = codec::encode(scope, changed.0, changed.1, Word([0; 32]), normalized, meter).unwrap();
        assert_ne!(other, position);
    }
    let (other_scope, _) = codec::encode(ScopeId([9; 32]), interpretation, None, Word([0; 32]), normalized, meter).unwrap();
    assert_ne!(other_scope, position);
    let (other_word, _) = codec::encode(scope, interpretation, None, Word([9; 32]), normalized, meter).unwrap();
    assert_ne!(other_word, position);
    let child_changes = Changes {
        new_rows: vec![],
        new_totals: vec![],
        increments: vec![pn_oracle_consumer::Increment {
            target: OpaqueTarget(actor.0),
            amount: Amount::from_be_bytes(&[2]).unwrap(),
        }],
        replacements: vec![],
    };
    let child = fold::normalize(&child_changes, meter).unwrap();
    let (child_position, child_bytes) =
        codec::encode(scope, interpretation, Some(position), Word([5; 32]), &child, meter).unwrap();
    assert_eq!(
        (child_position, child_bytes),
        independent_child(scope, interpretation, position, Word([5; 32]), OpaqueTarget(actor.0))
    );
    let (changed_parent, _) =
        codec::encode(scope, interpretation, Some(PositionId([7; 32])), Word([5; 32]), &child, meter).unwrap();
    let (changed_word, _) = codec::encode(scope, interpretation, Some(position), Word([6; 32]), &child, meter).unwrap();
    assert_ne!(changed_parent, child_position);
    assert_ne!(changed_word, child_position);
}

fn check_order_and_grouping(
    scope: ScopeId,
    interpretation: Interpretation,
    actor: Actor,
    key: Word,
    position: PositionId,
    meter: &mut Meter,
) {
    let unsorted = Changes {
        new_rows: vec![
            Row {
                actor: Actor([8; 32]),
                keys: vec![],
            },
            Row {
                actor,
                keys: vec![KeySet(vec![key])],
            },
        ],
        new_totals: vec![],
        increments: vec![],
        replacements: vec![],
    };
    let sorted = Changes {
        new_rows: vec![
            Row {
                actor,
                keys: vec![KeySet(vec![key])],
            },
            Row {
                actor: Actor([8; 32]),
                keys: vec![],
            },
        ],
        new_totals: vec![],
        increments: vec![],
        replacements: vec![],
    };
    let unsorted = fold::normalize(&unsorted, meter).unwrap();
    let sorted = fold::normalize(&sorted, meter).unwrap();
    assert_eq!(unsorted, sorted);
    let (different_effect, _) = codec::encode(scope, interpretation, None, Word([0; 32]), &unsorted, meter).unwrap();
    assert_ne!(different_effect, position);
    let grouped = Changes {
        new_rows: vec![Row {
            actor,
            keys: vec![KeySet(vec![Word([2; 32])]), KeySet(vec![Word([1; 32])])],
        }],
        new_totals: vec![],
        increments: vec![],
        replacements: vec![],
    };
    let joined = Changes {
        new_rows: vec![Row {
            actor,
            keys: vec![KeySet(vec![Word([2; 32]), Word([1; 32])])],
        }],
        new_totals: vec![],
        increments: vec![],
        replacements: vec![],
    };
    let empty_keys = Changes {
        new_rows: vec![Row { actor, keys: vec![] }],
        new_totals: vec![],
        increments: vec![],
        replacements: vec![],
    };
    let grouped = fold::normalize(&grouped, meter).unwrap();
    let joined = fold::normalize(&joined, meter).unwrap();
    let empty_keys = fold::normalize(&empty_keys, meter).unwrap();
    let grouped_id = codec::encode(scope, interpretation, None, Word([0; 32]), &grouped, meter)
        .unwrap()
        .0;
    let joined_id = codec::encode(scope, interpretation, None, Word([0; 32]), &joined, meter)
        .unwrap()
        .0;
    let empty_id = codec::encode(scope, interpretation, None, Word([0; 32]), &empty_keys, meter)
        .unwrap()
        .0;
    assert_ne!(grouped_id, joined_id);
    assert_ne!(grouped_id, empty_id);
}

fn check_word_boundary(actor: Actor, meter: &mut Meter) {
    let distinct = (0_u16..=4096)
        .map(|number| {
            let mut bytes = [0; 32];
            bytes[..2].copy_from_slice(&number.to_be_bytes());
            Word(bytes)
        })
        .collect::<Vec<_>>();
    let bounded = |words: Vec<Word>| Changes {
        new_rows: vec![Row {
            actor,
            keys: vec![KeySet(words)],
        }],
        new_totals: vec![],
        increments: vec![],
        replacements: vec![],
    };
    assert_eq!(
        fold::normalize(&bounded(distinct[..4096].to_vec()), meter).unwrap().new_rows[0].keys[0].len(),
        4096
    );
    assert_eq!(
        fold::normalize(&bounded(distinct), meter),
        Err(fold::Failure::Refused(InputRefusal::BoundExceeded))
    );
}

/// Claim: A positive burn contribution creates a target without a token row.
/// ´claim:history:mock-target-creation´
/// ´test:unit:mock-target-creation´
#[test]
fn mock_target_creation() {
    let changes = Changes {
        new_rows: vec![],
        new_totals: vec![],
        increments: vec![pn_oracle_consumer::Increment {
            target: OpaqueTarget([7; 32]),
            amount: Amount::from_be_bytes(&[2]).unwrap(),
        }],
        replacements: vec![],
    };
    let mut meter = Meter::new();
    let normalized = fold::normalize(&changes, &mut meter).unwrap();
    let state = fold::apply(&fold::CanonicalState::default(), &normalized, &mut meter).unwrap();
    assert_eq!(state.rows, []);
    assert_eq!(state.totals.len(), 1);
    assert_eq!(state.totals[0].target, OpaqueTarget([7; 32]));
    assert_eq!(state.totals[0].amount, [2]);
}

/// Claim: Private mutated plans reach the three debug assertion sites for complete publication, retained basis and one selected view.
/// ´claim:history:mock-assertion-sites´
/// ´test:unit:invariant-sites´
#[cfg(debug_assertions)]
#[test]
fn invariant_sites() {
    let scope = ScopeId([1; 32]);
    let base = Base {
        scope,
        interpretation: Interpretation([2; 32]),
        position: PositionId([3; 32]),
    };
    let plan = AcceptancePlan {
        scope,
        offered: base,
        binding_base: base,
        word: Word([4; 32]),
        child_word: Word([4; 32]),
        establishing: Revision(2),
        planned_revision: Revision(2),
        insert_scopes: [scope; 3],
    };
    plan.assert_complete();
    let mut missing_binding = plan;
    assert!(
        std::panic::catch_unwind(move || {
            missing_binding.test_handoff_with(|value| value.insert_scopes[1] = ScopeId([9; 32]));
        })
        .is_err()
    );
    let retained = ReusedBinding {
        recorded: base,
        offered: base,
        outgoing: base,
        established: Revision(2),
        outgoing_established: Revision(2),
    };
    retained.assert_preserved();
    let mut later_carrier = retained;
    assert!(
        std::panic::catch_unwind(move || {
            later_carrier.test_handoff_with(|value| value.outgoing_established = Revision(3));
        })
        .is_err()
    );
    let view = PreparedView {
        resolved_revision: Revision(2),
        returned_revision: Revision(2),
        resolved_through: base.position,
        returned_through: base.position,
        resolved_next: Some(PositionId([5; 32])),
        returned_next: Some(PositionId([5; 32])),
    };
    view.assert_same_snapshot();
    let mut mixed = view;
    assert!(
        std::panic::catch_unwind(move || {
            mixed.test_handoff_with(|value| value.returned_revision = Revision(3));
        })
        .is_err()
    );
}
