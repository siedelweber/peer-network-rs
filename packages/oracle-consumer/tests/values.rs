use pn_oracle_consumer::{Actor, Amount, InputRefusal, KeySet, OpaqueTarget, ValueError, Word};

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
    assert_ne!(format!("{:?}", Actor([1; 32])), format!("{:?}", OpaqueTarget([1; 32])));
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
        Context, Interpretation, Operation, PositionId, Prepared, Question, Read, Revision, Row, ScopeId, TargetCoverage,
        TotalRow, Truth, compare_values,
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
        rows: vec![Row { actor, keys: vec![] }],
        totals: vec![TotalRow {
            target: OpaqueTarget([3; 32]),
            amount: Amount::from_be_bytes(&[7]).unwrap(),
        }],
        target_coverage: TargetCoverage::Complete,
        included_totals: vec![],
        included_total_coverage: pn_oracle_consumer::TargetCoverage::Complete,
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
            target: OpaqueTarget([3; 32]),
            amount: Amount::from_be_bytes(&[7]).unwrap(),
        },
    ];
    let result = compare_values(context, &prepared, &questions);
    assert_eq!(result.outcome, Read::Ready(vec![Truth::Violated, Truth::NotEvaluated]));
    let mut invalid = prepared;
    invalid.rows.push(Row { actor, keys: vec![] });
    let result = compare_values(context, &invalid, &questions);
    assert_eq!(result.outcome, Read::Refused(InputRefusal::InvalidChanges));
}

fn target_reading() -> (pn_oracle_consumer::Context, pn_oracle_consumer::Prepared) {
    use pn_oracle_consumer::{Context, Interpretation, Operation, PositionId, Prepared, Revision, ScopeId, TargetCoverage};
    let prepared = Prepared {
        scope: ScopeId([1; 32]),
        interpretation: Interpretation([2; 32]),
        revision: Revision(1),
        index: 0,
        through: PositionId([3; 32]),
        next: None,
        word: Word([4; 32]),
        rows: vec![],
        totals: vec![],
        target_coverage: TargetCoverage::Complete,
        included_totals: vec![],
        included_total_coverage: pn_oracle_consumer::TargetCoverage::Complete,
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
    (context, prepared)
}

/// Claim: A target absent from a complete prepared reading compares as zero.
/// ´claim:oracle:absent-target-zero´
/// ´test:integration:absent-target-zero´
#[test]
fn absent_target_zero() {
    use pn_oracle_consumer::{Question, Read, Truth, compare_values};
    let (context, prepared) = target_reading();
    let question = [Question::GrossEquals {
        target: OpaqueTarget([7; 32]),
        amount: Amount::from_be_bytes(&[0]).unwrap(),
    }];
    assert_eq!(
        compare_values(context, &prepared, &question).outcome,
        Read::Ready(vec![Truth::Holds])
    );
}

/// Claim: Missing target coverage produces inability, never an amount comparison.
/// ´claim:oracle:missing-target-coverage´
/// ´test:integration:missing-target-coverage´
#[test]
fn missing_target_coverage() {
    use pn_oracle_consumer::{Question, Read, TargetCoverage, Unable, compare_values};
    let (context, mut prepared) = target_reading();
    prepared.target_coverage = TargetCoverage::Missing;
    let question = [Question::GrossEquals {
        target: OpaqueTarget([7; 32]),
        amount: Amount::from_be_bytes(&[0]).unwrap(),
    }];
    assert_eq!(
        compare_values(context, &prepared, &question).outcome,
        Read::Unable(Unable::TargetCoverageMissing)
    );
}

/// Claim: A present zero is a retained cumulative row, compares numerically like warranted absence, and supplies no missing coverage.
/// The same question is applied to an absent row, a present zero, missing coverage and malformed duplicate rows.
/// ´claim:oracle:present-target-zero´
/// ´test:integration:present-target-zero´
#[test]
fn present_target_zero() {
    use pn_oracle_consumer::{Question, Read, TargetCoverage, TotalRow, Truth, Unable, compare_values};
    let (context, mut prepared) = target_reading();
    let zero = || TotalRow {
        target: OpaqueTarget([7; 32]),
        amount: Amount::from_be_bytes(&[0]).unwrap(),
    };
    let question = [Question::GrossEquals {
        target: OpaqueTarget([7; 32]),
        amount: Amount::from_be_bytes(&[0]).unwrap(),
    }];
    assert_eq!(
        compare_values(context, &prepared, &question).outcome,
        Read::Ready(vec![Truth::Holds])
    );
    assert_eq!(prepared.totals, [] as [TotalRow; 0]);
    prepared.totals.push(zero());
    assert_eq!(
        compare_values(context, &prepared, &question).outcome,
        Read::Ready(vec![Truth::Holds])
    );
    assert_eq!(prepared.totals, vec![zero()]);
    prepared.target_coverage = TargetCoverage::Missing;
    assert_eq!(
        compare_values(context, &prepared, &question).outcome,
        Read::Unable(Unable::TargetCoverageMissing)
    );
    prepared.target_coverage = TargetCoverage::Complete;
    prepared.totals.push(zero());
    assert_eq!(
        compare_values(context, &prepared, &question).outcome,
        Read::Refused(InputRefusal::InvalidChanges)
    );
}

/// Claim: Equal target and Actor bytes do not join the gross and key domains.
/// ´claim:oracle:separate-target-token-domains´
/// ´test:integration:separate-target-token-domains´
#[test]
fn separate_target_token_domains() {
    use pn_oracle_consumer::{Question, Read, Row, Truth, compare_values};
    let (context, mut prepared) = target_reading();
    prepared.rows.push(Row {
        actor: Actor([7; 32]),
        keys: vec![KeySet(vec![Word([8; 32])])],
    });
    let questions = [
        Question::GrossEquals {
            target: OpaqueTarget([7; 32]),
            amount: Amount::from_be_bytes(&[0]).unwrap(),
        },
        Question::AnyKey {
            actor: Actor([7; 32]),
            candidates: vec![Word([8; 32])],
        },
    ];
    assert_eq!(
        compare_values(context, &prepared, &questions).outcome,
        Read::Ready(vec![Truth::Holds, Truth::Holds])
    );
}

/// Claim: A public comparison reports unrepresentable observed work at Reserve, with no output reservation or partial usage.
/// A public comparison uses about 80 MB of input, near the least public input that overflows observed work; it makes no output reservation.
/// ´claim:oracle:comparison-usage-not-representable´
/// ´test:integration:comparison-usage-not-representable´
#[test]
fn comparison_usage_not_representable() {
    use pn_oracle_consumer::{
        Context, Interpretation, Operation, PositionId, Prepared, Question, Read, Revision, Row, ScopeId, Stage, TargetCoverage,
        Unable, Usage, compare_values,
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
            keys: vec![KeySet(words)],
        }],
        totals: vec![],
        target_coverage: TargetCoverage::Complete,
        included_totals: vec![],
        included_total_coverage: pn_oracle_consumer::TargetCoverage::Complete,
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

/// Claim: Movement-local equality distinguishes present zero, warranted absence and unavailable coverage independently of cumulative Gross.
/// Positive and zero inclusions, omission, independent coverage flags and malformed supplied rows exercise each answer boundary.
/// ´claim:oracle:included-total-questions´
/// ´test:integration:included-total-questions´
#[test]
fn included_total_questions() {
    use pn_oracle_consumer::{Question, Read, TargetCoverage, TotalRow, Truth, Unable, compare_values};
    let target = OpaqueTarget([7; 32]);
    let amount = |value| Amount::from_be_bytes(&[value]).unwrap();
    let (context, mut prepared) = target_reading();
    prepared.totals.push(TotalRow {
        target,
        amount: amount(9),
    });
    prepared.included_totals.push(TotalRow {
        target,
        amount: amount(0),
    });
    let question = |value: Option<u8>| Question::IncludedTotalEquals {
        target,
        amount: value.map(amount),
    };
    for (value, truth) in [(Some(0), Truth::Holds), (None, Truth::Violated), (Some(1), Truth::Violated)] {
        assert_eq!(
            compare_values(context, &prepared, &[question(value)]).outcome,
            Read::Ready(vec![truth])
        );
    }
    prepared.included_totals[0].amount = amount(2);
    assert_eq!(
        compare_values(context, &prepared, &[question(Some(2))]).outcome,
        Read::Ready(vec![Truth::Holds])
    );
    prepared.included_totals.clear();
    assert_eq!(
        compare_values(context, &prepared, &[question(None), question(Some(0)), question(None)]).outcome,
        Read::Ready(vec![Truth::Holds, Truth::Violated, Truth::NotEvaluated])
    );
    prepared.included_total_coverage = TargetCoverage::Missing;
    assert_eq!(
        compare_values(context, &prepared, &[question(None)]).outcome,
        Read::Unable(Unable::TargetCoverageMissing)
    );
    assert_eq!(
        compare_values(
            context,
            &prepared,
            &[Question::GrossEquals {
                target,
                amount: amount(9)
            }]
        )
        .outcome,
        Read::Ready(vec![Truth::Holds])
    );
    prepared.included_total_coverage = TargetCoverage::Complete;
    prepared.target_coverage = TargetCoverage::Missing;
    assert_eq!(
        compare_values(context, &prepared, &[question(None)]).outcome,
        Read::Ready(vec![Truth::Holds])
    );
    for targets in [[target, target], [OpaqueTarget([8; 32]), target]] {
        prepared.included_totals = targets
            .into_iter()
            .map(|target| TotalRow {
                target,
                amount: amount(0),
            })
            .collect();
        assert_eq!(
            compare_values(context, &prepared, &[question(None)]).outcome,
            Read::Refused(pn_oracle_consumer::InputRefusal::InvalidChanges)
        );
    }
}
