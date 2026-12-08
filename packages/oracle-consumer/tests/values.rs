use pn_oracle_consumer::{Actor, Amount, InputRefusal, KeySet, ValueError, Word};

/// Claim: Canonical amount validation preserves wide values and keeps actor, word and grouped keys distinct.
/// ´claim:oracle:canonical-values´
/// ´test:integration:canonical-values´
#[test]
fn canonical_values() {
    assert_eq!(
        Amount::from_be_bytes(&[]),
        Err(ValueError::Input(InputRefusal::InvalidAmount))
    );
    assert_eq!(
        Amount::from_be_bytes(&[0, 1]),
        Err(ValueError::Input(InputRefusal::InvalidAmount))
    );
    let wide = Amount::from_be_bytes(&[1, 0, 0, 0, 0, 0, 0, 0, 0]).unwrap();
    assert_eq!(wide.as_bytes(), &[1, 0, 0, 0, 0, 0, 0, 0, 0]);
    let grouped = vec![KeySet(vec![Word([1; 32])]), KeySet(vec![Word([2; 32])])];
    let joined = vec![KeySet(vec![Word([1; 32]), Word([2; 32])])];
    assert_ne!(grouped, joined);
    assert_ne!(format!("{:?}", Actor([1; 32])), format!("{:?}", Word([1; 32])));
}

/// Claim: `NoMovement` retains its established subject and basis apart from empty, error and inability.
/// ´claim:oracle:no-movement-boundary´
/// ´test:integration:no-movement-boundary´
#[test]
fn no_movement_boundary() {
    use pn_oracle_consumer::{FailedRequirement, NoMovement, RoutedAnswer, Unable};
    let answer: RoutedAnswer<u8, u8, u8> = RoutedAnswer::NoMovement(NoMovement { subject: 3, basis: 9 });
    assert!(matches!(
        answer,
        RoutedAnswer::NoMovement(NoMovement { subject: 3, basis: 9 })
    ));
    assert_ne!(
        RoutedAnswer::<u8, u8, u8>::Empty,
        RoutedAnswer::Unable(Unable::StorageUnavailable)
    );
    let error = RoutedAnswer::<u8, u8, u8>::Error {
        failed: vec![FailedRequirement("failed".into())],
        preceding: Some(3),
    };
    assert_ne!(answer, error);
    assert_ne!(answer, RoutedAnswer::Empty);
    assert_ne!(answer, RoutedAnswer::Unable(Unable::StorageUnavailable));
}

/// Claim: Plain-value comparison refuses noncanonical rows and retains ordered logical results.
/// ´claim:oracle:plain-value-comparison´
/// ´test:integration:plain-value-comparison´
#[test]
fn plain_value_comparison() {
    use pn_oracle_consumer::{
        Context, Interpretation, Operation, PositionId, Prepared, Question, Read, Revision, Row, ScopeId, Truth, compare_values,
    };
    let actor = Actor([3; 32]);
    let prepared = Prepared {
        scope: ScopeId([1; 32]),
        interpretation: Interpretation([2; 32]),
        revision: Revision(1),
        index: 0,
        through: PositionId([4; 32]),
        next: None,
        word: Word([5; 32]),
        rows: vec![Row {
            actor,
            gross: Amount::from_be_bytes(&[7]).unwrap(),
            keys: vec![],
        }],
    };
    let context = Context {
        scope: prepared.scope,
        interpretation: prepared.interpretation,
        operation: Operation::Compare,
        revision: Some(prepared.revision),
        position: Some(prepared.through),
        word: Some(prepared.word),
        subject: None,
    };
    let questions = [
        Question::WordEquals(Word([6; 32])),
        Question::GrossEquals {
            actor,
            amount: Amount::from_be_bytes(&[7]).unwrap(),
        },
    ];
    let result = compare_values(context, &prepared, &questions);
    assert_eq!(result.outcome, Read::Ready(vec![Truth::Violated, Truth::NotEvaluated]));
    let mut invalid = prepared;
    invalid.rows.push(Row {
        actor,
        gross: Amount::from_be_bytes(&[1]).unwrap(),
        keys: vec![],
    });
    let result = compare_values(context, &invalid, &questions);
    assert_eq!(result.outcome, Read::Refused(InputRefusal::InvalidChanges));
}

/// Claim: A public comparison reports unrepresentable observed work at Reserve, with no output reservation or partial usage.
/// A public comparison uses about 80 MB of input, near the least public input that overflows observed work; it makes no output reservation.
/// ´claim:oracle:comparison-usage-not-representable´
/// ´test:integration:comparison-usage-not-representable´
#[test]
fn comparison_usage_not_representable() {
    use pn_oracle_consumer::{
        Context, Interpretation, Operation, PositionId, Prepared, Question, Read, Revision, Row, ScopeId, Stage, Unable, Usage,
        compare_values,
    };

    let actor = Actor([3; 32]);
    let words: Vec<_> = (0_u64..700_000)
        .map(|index| {
            let mut word = [0; 32];
            word[24..].copy_from_slice(&index.to_be_bytes());
            Word(word)
        })
        .collect();
    let prepared = Prepared {
        scope: ScopeId([1; 32]),
        interpretation: Interpretation([2; 32]),
        revision: Revision(1),
        index: 0,
        through: PositionId([4; 32]),
        next: None,
        word: Word([5; 32]),
        rows: vec![Row {
            actor,
            gross: Amount::from_be_bytes(&[7]).unwrap(),
            keys: vec![KeySet(words)],
        }],
    };
    let context = Context {
        scope: prepared.scope,
        interpretation: prepared.interpretation,
        operation: Operation::Compare,
        revision: Some(prepared.revision),
        position: Some(prepared.through),
        word: Some(prepared.word),
        subject: None,
    };
    let mut questions = Vec::with_capacity(600_000);
    questions.push(Question::AnyKey {
        actor,
        candidates: vec![Word([0; 32]); 700_000],
    });
    questions.extend(std::iter::repeat_with(|| Question::WordEquals(Word([6; 32]))).take(599_999));

    let report = compare_values(context, &prepared, &questions);
    assert_eq!(report.stage, Stage::Reserve);
    assert_eq!(report.outcome, Read::Unable(Unable::UsageNotRepresentable));
    assert_eq!(report.usage, Usage::default());
}
