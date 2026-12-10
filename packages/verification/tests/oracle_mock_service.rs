//! PostgreSQL-backed mock-state service evidence.
//! (´def:oracle:mock-cases´)

use pn_host::{
    Cause, Configuration, ServerError, Session,
    storage::{
        StorageError,
        oracle_mock::{
            MockStore,
            fixture::{self, Fault, FaultPoint},
        },
    },
};
use pn_oracle_consumer::{
    Actor, Amount, Changes, FailedRequirement, Increment, InputRefusal, Interpretation, KeySet, OpaqueTarget, PositionId,
    Prepared, Question, Read, ReadingPort, Replacement, Revision, Row, ScopeId, SelectionRequest, Stage, Subject, Target,
    TotalRow, Truth, Unable, Word, Write,
};
use pn_oracle_mock::Mock;
use std::path::PathBuf;

#[path = "oracle_mock_cases/driver.rs"]
mod driver;

fn word(byte: u8) -> Word {
    Word([byte; 32])
}
fn actor(byte: u8) -> Actor {
    Actor([byte; 32])
}
fn opaque_target(byte: u8) -> OpaqueTarget {
    OpaqueTarget([byte; 32])
}
fn magnitude(byte: u8) -> Amount {
    Amount::from_be_bytes(&[byte]).unwrap()
}

async fn fixture_session(name: &str, runtime: bool) -> Session {
    let root = PathBuf::from(std::env::var("PN_HOST_TEST_ROOT").unwrap());
    let suffix = if runtime { "-runtime" } else { "" };
    let bytes = std::fs::read(root.join(format!("oracle-mock-{name}{suffix}.json"))).unwrap();
    let configuration = Configuration::acquire(Some("host-secured"), &mut bytes.as_slice()).unwrap();
    Session::connect(configuration).await.unwrap()
}

async fn setup_store_in(name: &str, scope: ScopeId) -> MockStore {
    let mut owner = fixture_session(name, false).await;
    fixture::bootstrap(&mut owner).await.unwrap();
    let interpretation = Interpretation([22; 32]);
    fixture::provision_scope(&mut owner, scope, interpretation).await.unwrap();
    let runtime = fixture_session(name, true).await;
    MockStore::open(runtime, scope, interpretation).await.unwrap()
}

async fn setup_store(name: &str) -> MockStore {
    setup_store_in(name, ScopeId([21; 32])).await
}

async fn setup(name: &str) -> Mock {
    Mock::new(setup_store(name).await)
}

fn origin() -> Changes {
    Changes {
        new_rows: vec![Row {
            actor: actor(3),
            keys: vec![KeySet(vec![word(4)])],
        }],
        new_totals: vec![TotalRow {
            target: opaque_target(3),
            amount: magnitude(10),
        }],
        increments: vec![],
        replacements: vec![],
    }
}
fn increment() -> Changes {
    Changes {
        new_rows: vec![],
        new_totals: vec![],
        increments: vec![Increment {
            target: opaque_target(3),
            amount: magnitude(2),
        }],
        replacements: vec![],
    }
}
fn empty() -> Changes {
    Changes {
        new_rows: vec![],
        new_totals: vec![],
        increments: vec![],
        replacements: vec![],
    }
}
fn replacement() -> Changes {
    Changes {
        new_rows: vec![],
        new_totals: vec![],
        increments: vec![],
        replacements: vec![Replacement {
            actor: actor(3),
            keys: vec![KeySet(vec![word(8)])],
        }],
    }
}
fn written<T: std::fmt::Debug>(answer: Write<T>) -> T {
    match answer {
        Write::Success(value) => value,
        other => panic!("expected successful write: {other:?}"),
    }
}
fn reading<T: std::fmt::Debug>(answer: Read<T>) -> T {
    match answer {
        Read::Ready(value) => value,
        other => panic!("expected reading: {other:?}"),
    }
}

fn assert_included(mock: &Mock, prepared: &Prepared, target: u8, amount: Option<u8>) {
    let question = Question::IncludedTotalEquals {
        target: opaque_target(target),
        amount: amount.map(magnitude),
    };
    assert_eq!(reading(mock.compare(prepared, &[question]).outcome), vec![Truth::Holds]);
}

/// Claim: Durable movement inclusions survive append, acceptance and reopening without inheriting an ancestor's inclusion or changing an earlier reading.
/// Zero introduction, existing-target zero, absent-target zero and omission share cumulative controls while exact through-position questions distinguish their content.
/// ´claim:oracle:mock-included-total-persistence´
/// ´test:integration:included-total-persistence´
#[test]
fn included_total_persistence() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let scope = ScopeId([71; 32]);
            let mut mock = Mock::new(setup_store_in("values", scope).await);
            let mut zero_origin = origin();
            zero_origin.new_totals[0].amount = magnitude(0);
            let root = written(mock.append(None, word(0), &zero_origin).await.outcome);
            assert_eq!(written(mock.append(None, word(0), &zero_origin).await.outcome), root);
            written(mock.select(Revision(0), &Target::Position(root)).await.outcome);
            let subject = Subject::Proposed {
                revision: Revision(1),
                word: word(5),
            };
            let before = reading(mock.prepare(subject).await.outcome);
            assert_eq!(before.included_totals[0].amount.as_bytes(), &[0]);
            let mut changes = empty();
            changes.new_totals.push(TotalRow {
                target: opaque_target(9),
                amount: magnitude(0),
            });
            changes.increments.push(Increment {
                target: opaque_target(3),
                amount: magnitude(0),
            });
            changes.increments.push(Increment {
                target: opaque_target(8),
                amount: magnitude(0),
            });
            let appended = written(mock.append(Some(root), word(5), &changes).await.outcome);
            let accepted = written(mock.accept_epoch(Revision(1), word(5), &changes).await.outcome);
            assert_eq!(accepted.position, appended);
            assert_eq!(accepted.revision, Revision(2));
            assert_eq!(
                written(mock.accept_epoch(Revision(1), word(5), &changes).await.outcome),
                accepted
            );
            let child_subject = Subject::Proposed {
                revision: Revision(2),
                word: word(6),
            };
            let child = reading(mock.prepare(child_subject).await.outcome);
            assert_eq!(
                child.included_totals.iter().map(|row| row.target).collect::<Vec<_>>(),
                vec![opaque_target(3), opaque_target(8), opaque_target(9)]
            );
            assert_included(&mock, &child, 8, Some(0));
            let omitted = written(mock.accept_epoch(Revision(2), word(6), &empty()).await.outcome);
            assert_eq!(omitted.revision, Revision(3));
            let after = reading(
                mock.prepare(Subject::Proposed {
                    revision: Revision(3),
                    word: word(7),
                })
                .await
                .outcome,
            );
            assert_eq!(after.totals, child.totals);
            assert_eq!(after.included_totals, [] as [TotalRow; 0]);
            assert_included(&mock, &after, 8, None);
            let gross = Question::GrossEquals {
                target: opaque_target(8),
                amount: magnitude(0),
            };
            assert_eq!(reading(mock.compare(&after, &[gross]).outcome), vec![Truth::Holds]);
            let carried = reading(
                mock.prepare(Subject::Carried {
                    revision: Revision(3),
                    index: 1,
                })
                .await
                .outcome,
            );
            let bound = reading(mock.prepare(Subject::Accepted { word: word(6) }).await.outcome);
            assert_eq!(carried.included_totals, child.included_totals);
            assert_eq!(bound.included_totals, child.included_totals);
            assert_eq!(bound.through, child.through);
            let mut reopened = Mock::new(setup_store_in("values", scope).await);
            assert_eq!(reading(reopened.prepare(subject).await.outcome), before);
            assert_eq!(reading(reopened.prepare(child_subject).await.outcome), child);
            assert_eq!(
                reading(reopened.prepare(Subject::Accepted { word: word(6) }).await.outcome),
                bound
            );
        });
}

/// Claim: immutable origin and child positions fold through selected and accepted paths without changing earlier readings.
/// ´claim:oracle:mock-movements´
/// ´test:integration:oracle-movements´
#[test]
fn oracle_movements() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let mut mock = setup("movements").await;
            let initial = reading(mock.selection(SelectionRequest::Current).await.outcome);
            assert_eq!(initial.revision, Revision(0));
            assert_eq!(initial.target, Target::Empty);
            let p0 = written(mock.append(None, word(0), &origin()).await.outcome);
            assert_eq!(
                written(mock.select(Revision(0), &Target::Position(p0)).await.outcome),
                Revision(1)
            );
            let proposed = reading(
                mock.prepare(Subject::Proposed {
                    revision: Revision(1),
                    word: word(5),
                })
                .await
                .outcome,
            );
            assert_eq!(proposed.totals[0].amount.as_bytes(), &[10]);
            assert_eq!(proposed.through, p0);
            assert_eq!(proposed.next, None);
            let accepted = written(mock.accept_epoch(Revision(1), word(5), &increment()).await.outcome);
            assert_eq!(accepted.revision, Revision(2));
            let carried_subject = Subject::Carried {
                revision: Revision(2),
                index: 0,
            };
            let carried_report = mock
                .prepare(Subject::Carried {
                    revision: Revision(2),
                    index: 0,
                })
                .await;
            assert_eq!(carried_report.stage, Stage::Complete);
            assert_eq!(carried_report.context.subject, Some(carried_subject));
            let carried = reading(carried_report.outcome);
            assert_eq!(carried.totals[0].amount.as_bytes(), &[10]);
            assert_eq!(carried.next, Some(accepted.position));
            let old = reading(
                mock.prepare(Subject::Proposed {
                    revision: Revision(1),
                    word: word(6),
                })
                .await
                .outcome,
            );
            assert_eq!(old.totals[0].amount.as_bytes(), &[10]);
            let selected = reading(mock.selection(SelectionRequest::Current).await.outcome);
            assert_eq!(selected.revision, Revision(2));
            assert_eq!(selected.accepted.len(), 1);
            assert_eq!(selected.accepted[0].base.position, p0);
            let original = reading(mock.prepare(Subject::Accepted { word: word(5) }).await.outcome);
            assert_eq!(original.totals[0].amount.as_bytes(), &[10]);
            assert_eq!(original.next, Some(accepted.position));
            let later = reading(
                mock.prepare(Subject::Proposed {
                    revision: Revision(2),
                    word: word(7),
                })
                .await
                .outcome,
            );
            assert_eq!(later.totals[0].amount.as_bytes(), &[12]);
        });
}

/// Claim: Empty and Error selections do not invent a reading, while their refused accepts preserve the older accepted subject.
/// ´claim:oracle:mock-selection-shapes´
/// ´test:integration:selection-shapes´
#[test]
fn selection_shapes() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let mut mock = setup("selection-shapes").await;
            assert_eq!(
                mock.prepare(Subject::Carried {
                    revision: Revision(0),
                    index: 0
                })
                .await
                .outcome,
                Read::NoReading
            );
            assert_eq!(
                mock.accept_epoch(Revision(0), word(0), &empty()).await.outcome,
                Write::Refused(InputRefusal::InvalidWord)
            );
            assert_eq!(
                mock.accept_epoch(Revision(0), word(5), &empty()).await.outcome,
                Write::Refused(InputRefusal::InvalidSelectedTip)
            );
            let p0 = written(mock.append(None, word(0), &origin()).await.outcome);
            let error = Target::Error {
                failed: vec![FailedRequirement("missing".into())],
                preceding: Some(p0),
            };
            assert_eq!(written(mock.select(Revision(0), &error).await.outcome), Revision(1));
            assert_eq!(
                mock.prepare(Subject::Proposed {
                    revision: Revision(1),
                    word: word(6)
                })
                .await
                .outcome,
                Read::NoReading
            );
            let selected = reading(mock.selection(SelectionRequest::At(Revision(1))).await.outcome);
            assert_eq!(selected.target, error);
            assert_eq!(selected.accepted, Vec::<pn_oracle_consumer::Binding>::new());
            assert_eq!(
                mock.accept_epoch(Revision(1), word(6), &empty()).await.outcome,
                Write::Refused(InputRefusal::InvalidSelectedTip)
            );
            assert_eq!(
                written(mock.select(Revision(1), &Target::Position(p0)).await.outcome),
                Revision(2)
            );
            let accepted = written(mock.accept_epoch(Revision(2), word(5), &increment()).await.outcome);
            assert_eq!(
                reading(mock.prepare(Subject::Accepted { word: word(5) }).await.outcome).next,
                Some(accepted.position)
            );
        });
}

/// Claim: A carried word takes its maps from the preceding position and an accepted word retains its establishing carrier.
/// ´claim:oracle:mock-locked-carrier´
/// ´test:integration:locked-carrier´
#[test]
fn locked_carrier() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let mut mock = setup("locked-carrier").await;
            let p0 = written(mock.append(None, word(0), &origin()).await.outcome);
            written(mock.select(Revision(0), &Target::Position(p0)).await.outcome);
            let first = written(mock.accept_epoch(Revision(1), word(5), &increment()).await.outcome);
            let carrier = reading(
                mock.prepare(Subject::Carried {
                    revision: Revision(2),
                    index: 0,
                })
                .await
                .outcome,
            );
            assert_eq!(carrier.totals[0].amount.as_bytes(), &[10]);
            assert_eq!(carrier.word, word(5));
            assert_eq!(carrier.next, Some(first.position));
            let second = written(mock.accept_epoch(Revision(2), word(6), &replacement()).await.outcome);
            let old = reading(mock.prepare(Subject::Accepted { word: word(5) }).await.outcome);
            assert_eq!(old.revision, Revision(2));
            assert_eq!(old.totals[0].amount.as_bytes(), &[10]);
            assert_eq!(old.next, Some(first.position));
            let newer = reading(mock.prepare(Subject::Accepted { word: word(6) }).await.outcome);
            assert_eq!(newer.revision, Revision(3));
            assert_eq!(newer.totals[0].amount.as_bytes(), &[12]);
            assert_eq!(newer.next, Some(second.position));
            let after = reading(
                mock.prepare(Subject::Proposed {
                    revision: Revision(3),
                    word: word(7),
                })
                .await
                .outcome,
            );
            assert_eq!(after.rows[0].keys, vec![KeySet(vec![word(8)])]);
        });
}

/// Claim: The word's stored base, rather than equal folded maps or Current, controls same-word admission.
/// ´claim:oracle:mock-base-conflict´
/// ´test:integration:base-conflict´
#[test]
fn base_conflict() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let mut mock = setup("base-conflict").await;
            let p0 = written(mock.append(None, word(0), &origin()).await.outcome);
            written(mock.select(Revision(0), &Target::Position(p0)).await.outcome);
            let first = written(mock.accept_epoch(Revision(1), word(5), &increment()).await.outcome);
            let second = written(mock.accept_epoch(Revision(2), word(6), &empty()).await.outcome);
            assert_ne!(first.position, second.position);
            let alternate = written(mock.append(Some(p0), word(7), &increment()).await.outcome);
            assert_ne!(alternate, first.position);
            written(mock.select(Revision(3), &Target::Position(alternate)).await.outcome);
            let outcome = mock.accept_epoch(Revision(4), word(6), &empty()).await.outcome;
            assert!(matches!(outcome, Write::Refused(InputRefusal::EpochBaseConflict { word: w,
            recorded, offered }) if w == word(6) && recorded.position == first.position
                && offered.position == alternate));
            let retained = reading(mock.selection(SelectionRequest::Current).await.outcome);
            assert_eq!(retained.revision, Revision(4));
            let other_base = written(mock.append(Some(alternate), word(5), &empty()).await.outcome);
            written(mock.select(Revision(4), &Target::Position(other_base)).await.outcome);
            let unrelated = reading(mock.selection(SelectionRequest::Current).await.outcome);
            assert_eq!(unrelated.revision, Revision(5));
            assert_eq!(unrelated.accepted, vec![]);
        });
}

/// Claim: A later binding is absent from earlier frontiers, and a bare transition cannot be retried as acceptance.
/// ´claim:oracle:mock-frontier-retry´
/// ´test:integration:frontier-and-bare-select´
#[test]
fn frontier_and_bare_select() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let mut mock = setup("frontier").await;
            let p0 = written(mock.append(None, word(0), &origin()).await.outcome);
            written(mock.select(Revision(0), &Target::Position(p0)).await.outcome);
            let bare_child = written(mock.append(Some(p0), word(5), &increment()).await.outcome);
            written(mock.select(Revision(1), &Target::Position(bare_child)).await.outcome);
            assert_eq!(
                mock.accept_epoch(Revision(1), word(5), &increment()).await.outcome,
                Write::Refused(InputRefusal::TransitionConflict)
            );
            let accepted = written(mock.accept_epoch(Revision(2), word(5), &increment()).await.outcome);
            let earlier = reading(mock.selection(SelectionRequest::At(Revision(1))).await.outcome);
            assert_eq!(earlier.accepted, Vec::<pn_oracle_consumer::Binding>::new());
            assert_eq!(earlier.frontier, Revision(0));
            let current = reading(mock.selection(SelectionRequest::Current).await.outcome);
            assert_eq!(current.accepted.len(), 1);
            assert_eq!(current.frontier, Revision(3));
            let retry = written(mock.accept_epoch(Revision(2), word(5), &increment()).await.outcome);
            assert_eq!(retry, accepted);
        });
}

/// Claim: Supplied value questions are validated and reserved before evaluation, with the first false stopping later verdicts.
/// ´claim:oracle:mock-value-questions´
/// ´test:integration:value-questions´
#[test]
fn value_questions() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let mut mock = setup("values").await;
            let p0 = written(mock.append(None, word(0), &origin()).await.outcome);
            written(mock.select(Revision(0), &Target::Position(p0)).await.outcome);
            let prepared = reading(
                mock.prepare(Subject::Proposed {
                    revision: Revision(1),
                    word: word(5),
                })
                .await
                .outcome,
            );
            let questions = [
                Question::WordEquals(word(5)),
                Question::GrossEquals {
                    target: opaque_target(3),
                    amount: magnitude(11),
                },
                Question::AnyKey {
                    actor: actor(3),
                    candidates: vec![word(4)],
                },
            ];
            assert_eq!(
                reading(mock.compare(&prepared, &questions).outcome),
                vec![Truth::Holds, Truth::Violated, Truth::NotEvaluated]
            );
            let absent = [Question::AnyKey {
                actor: actor(99),
                candidates: vec![],
            }];
            assert_eq!(reading(mock.compare(&prepared, &absent).outcome), vec![Truth::Violated]);
            let invalid = Prepared {
                rows: vec![Row {
                    actor: actor(3),
                    keys: vec![KeySet(vec![])],
                }],
                ..prepared
            };
            assert_eq!(
                mock.compare(&invalid, &[]).outcome,
                Read::Refused(InputRefusal::InvalidChanges)
            );
        });
}

/// Claim: Fixed input refusals differ from missing persisted subjects.
/// ´claim:oracle:mock-bounds´
/// ´test:integration:bounded-refusals´
#[test]
fn bounded_refusals() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let mut mock = setup("bounds").await;
            let mut at_bound = origin();
            at_bound.new_totals[0].amount = Amount::from_be_bytes(&vec![1; 4096]).unwrap();
            assert!(matches!(
                mock.append(None, word(0), &at_bound).await.outcome,
                Write::Success(_)
            ));
            at_bound.new_totals[0].amount = Amount::from_be_bytes(&vec![1; 4097]).unwrap();
            assert_eq!(
                mock.append(None, word(0), &at_bound).await.outcome,
                Write::Refused(InputRefusal::BoundExceeded)
            );
            assert_eq!(
                mock.append(Some(PositionId([77; 32])), word(6), &empty()).await.outcome,
                Write::Refused(InputRefusal::UnknownPosition)
            );
            let p0 = written(mock.append(None, word(0), &origin()).await.outcome);
            assert_eq!(
                mock.append(Some(p0), word(0), &empty()).await.outcome,
                Write::Refused(InputRefusal::InvalidWord)
            );
            assert_eq!(
                mock.accept_epoch(Revision(0), word(0), &empty()).await.outcome,
                Write::Refused(InputRefusal::InvalidWord)
            );
            let selected = reading(mock.selection(SelectionRequest::Current).await.outcome);
            assert_eq!(selected.revision, Revision(0));
            let requirements = (0..32)
                .map(|index| FailedRequirement(format!("{index:03}{}", "x".repeat(125))))
                .collect();
            let max_error = Target::Error {
                failed: requirements,
                preceding: None,
            };
            assert_eq!(
                mock.select(Revision(0), &max_error).await.outcome,
                Write::Success(Revision(1))
            );
            let one_more = Target::Error {
                failed: (0..33).map(|index| FailedRequirement(format!("r{index:02}"))).collect(),
                preceding: None,
            };
            assert_eq!(
                mock.select(Revision(1), &one_more).await.outcome,
                Write::Refused(InputRefusal::BoundExceeded)
            );
            let long = Target::Error {
                failed: vec![FailedRequirement("x".repeat(129))],
                preceding: None,
            };
            assert_eq!(
                mock.select(Revision(1), &long).await.outcome,
                Write::Refused(InputRefusal::BoundExceeded)
            );
            let subject = Subject::Carried {
                revision: Revision(0),
                index: 7,
            };
            let refused = mock.prepare(subject).await;
            assert_eq!(refused.stage, Stage::Resolve);
            assert_eq!(refused.context.subject, Some(subject));
            assert_eq!(refused.outcome, Read::NoReading);
            let mut failed = fixture::with_fault(setup_store("bounds").await, FaultPoint::BeforeSubmission);
            let unavailable = failed.prepare(subject).await;
            assert_eq!(unavailable.stage, Stage::Input);
            assert_eq!(unavailable.context.subject, Some(subject));
            assert_eq!(unavailable.outcome, Read::Unable(Unable::StorageUnavailable));
        });
}

/// Claim: Serialized handles give one transition identity, distinguish conflicts, and retry after an injected uncertain result without treating a failed read as an uncertain write.
/// ´claim:oracle:mock-completion´
/// ´test:integration:concurrent-completion´
#[test]
fn concurrent_completion() {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
        .block_on(tokio::task::LocalSet::new().run_until(async {
            let mut first = setup("concurrent").await;
            let mut second = setup("concurrent").await;
            let p0 = written(first.append(None, word(0), &origin()).await.outcome);
            let target = Target::Position(p0);
            let other_target = Target::Position(p0);
            let other = tokio::task::spawn_local(async move {
                let result = second.select(Revision(0), &other_target).await;
                (second, result)
            });
            let left = first.select(Revision(0), &target).await;
            let (mut second, right) = other.await.unwrap();
            assert_eq!(written(left.outcome), Revision(1));
            assert_eq!(written(right.outcome), Revision(1));
            let different = written(first.append(Some(p0), word(7), &empty()).await.outcome);
            assert_eq!(
                second.select(Revision(0), &Target::Position(different)).await.outcome,
                Write::Refused(InputRefusal::TransitionConflict)
            );
            let mut lost = Mock::new(fixture::with_fault(
                setup_store("concurrent").await,
                FaultPoint::AfterCommitBeforeDelivery,
            ));
            let uncertain = lost.accept_epoch(Revision(1), word(5), &increment()).await.outcome;
            assert_eq!(uncertain, Write::UnknownEffect);
            let established = written(first.accept_epoch(Revision(1), word(5), &increment()).await.outcome);
            assert_eq!(established.revision, Revision(2));
            let selected = reading(second.selection(SelectionRequest::Current).await.outcome);
            assert_eq!(selected.revision, Revision(2));
            let mut read_end = Mock::new(fixture::with_fault(setup_store("concurrent").await, FaultPoint::ReadEnd));
            assert_eq!(
                read_end.selection(SelectionRequest::Current).await.outcome,
                Read::Unable(Unable::StorageUnavailable)
            );
        }));
}

fn hex_bytes(text: &str) -> Vec<u8> {
    let (pairs, remainder) = text.as_bytes().as_chunks::<2>();
    assert_eq!(remainder, &[0_u8; 0]);
    pairs
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

fn key_authority_fixture() -> (Vec<u8>, pn_domain_types::ActDoc, [u8; 32]) {
    use pn_domain_types::{ActDoc, KeyDocumentName};
    let acts: serde_json::Value = serde_json::from_str(include_str!("../../domain-types/tests/common-documents.json")).unwrap();
    let row = acts["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["label"] == "act-a")
        .unwrap();
    let words: Vec<[u8; 32]> = row["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| hex_bytes(value.as_str().unwrap()).try_into().unwrap())
        .collect();
    let document = pn_document::InstanceLimits::new(
        4096,
        8_388_608,
        8_388_608,
        4096,
        8_388_608,
        1_048_576,
        32,
        pn_document::__private::pn_cbor_serde::Limits {
            bytes: 4096,
            items: 128,
            depth: 32,
            scratch: 128,
            work: 1_048_576,
        },
    );
    let act = ActDoc::try_new(words[0], words[1], words[2], words[3], words[4], words[5], words[6], document).unwrap();
    let keys: serde_json::Value = serde_json::from_str(include_str!("../../domain-types/tests/key-documents.json")).unwrap();
    let bytes = hex_bytes(keys["canonical"].as_str().unwrap());
    let name = KeyDocumentName::from_bytes(hex_bytes(keys["name"].as_str().unwrap()).try_into().unwrap());
    (bytes, act, *name.as_bytes())
}

/// Claim: A supplied valid key opening contributes its singleton name to value membership; missing supply refuses preparation.
/// ´claim:oracle:mock-key-membership´
/// ´test:integration:prepared-key-membership´
#[test]
fn prepared_key_membership() {
    use pn_domain_types::WitnessedActDoc;
    use pn_host::key_authority::{
        KeyOpeningSupply, KeyPreparationError, KeyPreparationLimits, NamedKeyOpening, prepare_key_authority,
    };
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let (bytes, act, name) = key_authority_fixture();
            let document = pn_document::InstanceLimits::new(
                4096,
                8_388_608,
                8_388_608,
                4096,
                8_388_608,
                1_048_576,
                32,
                pn_document::__private::pn_cbor_serde::Limits {
                    bytes: 4096,
                    items: 128,
                    depth: 32,
                    scratch: 128,
                    work: 1_048_576,
                },
            );
            let witness_doc = WitnessedActDoc::try_new(
                *act.name(),
                hex_bytes("49565d9bcd57c26ef115652123ebd07e65bbe54c1cc322b8473a570e4997b0d3")
                    .try_into()
                    .unwrap(),
                [0; 32],
                [0; 32],
                document,
            )
            .unwrap();
            let witness = witness_doc.open(&act).unwrap();
            let row = NamedKeyOpening {
                advertised: pn_domain_types::KeyDocumentName::from_bytes(name),
                bytes: &bytes,
            };
            let limits_key = KeyPreparationLimits {
                document,
                candidates: 2,
                total_bytes: 208,
            };
            let operand = prepare_key_authority(&witness, KeyOpeningSupply::Complete(&[row]), limits_key).unwrap();
            assert_eq!(operand.key_names(), &[name]);
            assert!(matches!(
                prepare_key_authority(&witness, KeyOpeningSupply::Unavailable, limits_key),
                Err(KeyPreparationError::Missing)
            ));
            let mut mock = setup("key-membership").await;
            let origin = Changes {
                new_rows: vec![Row {
                    actor: actor(3),
                    keys: vec![KeySet(vec![Word(name)])],
                }],
                ..empty()
            };
            let p0 = written(mock.append(None, word(0), &origin).await.outcome);
            written(mock.select(Revision(0), &Target::Position(p0)).await.outcome);
            let prepared = reading(
                mock.prepare(Subject::Proposed {
                    revision: Revision(1),
                    word: word(5),
                })
                .await
                .outcome,
            );
            let question = [Question::AnyKey {
                actor: actor(3),
                candidates: operand.key_names().iter().copied().map(Word).collect(),
            }];
            assert_eq!(reading(mock.compare(&prepared, &question).outcome), vec![Truth::Holds]);
            let p1 = written(mock.append(Some(p0), word(6), &replacement()).await.outcome);
            written(mock.select(Revision(1), &Target::Position(p1)).await.outcome);
            let removed = reading(
                mock.prepare(Subject::Proposed {
                    revision: Revision(2),
                    word: word(5),
                })
                .await
                .outcome,
            );
            assert_eq!(reading(mock.compare(&removed, &question).outcome), vec![Truth::Violated]);
        });
}

/// Claim: Exact optional catalogue categories and runtime rights are checked independently of ordinary mock writes.
/// ´claim:oracle:mock-catalogue´
/// ´test:integration:catalogue-and-privileges´
#[test]
fn catalogue_and_privileges() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let mut mock = setup("catalogue").await;
            let p0 = written(mock.append(None, word(0), &origin()).await.outcome);
            written(mock.select(Revision(0), &Target::Position(p0)).await.outcome);
            assert_eq!(
                reading(
                    mock.prepare(Subject::Proposed {
                        revision: Revision(1),
                        word: word(5)
                    })
                    .await
                    .outcome
                )
                .totals[0]
                    .amount
                    .as_bytes(),
                &[10]
            );
            let mut owner = fixture_session("catalogue", false).await;
            fixture::host_row_probe(&mut owner).await.unwrap();
            let mut update = fixture_session("catalogue", true).await;
            let mut delete = fixture_session("catalogue", true).await;
            let mut host_row = fixture_session("catalogue", true).await;
            let denied = fixture::forbidden_actions([&mut update, &mut delete, &mut host_row])
                .await
                .unwrap();
            assert!(
                denied
                    .into_iter()
                    .all(|result| result == Err(StorageError::Server(ServerError::Failed(Cause::PermissionDenied))))
            );
            for (name, fault) in [
                ("catalogue-missing-relation", Fault::MissingRelation),
                ("catalogue-wrong-column", Fault::WrongColumn),
                ("catalogue-missing-constraint", Fault::MissingConstraint),
                ("catalogue-wrong-identity", Fault::WrongIdentity),
                ("catalogue-extra-runtime-grant", Fault::ExtraRuntimeGrant),
                ("catalogue-column-runtime-grant", Fault::ColumnRuntimeGrant),
            ] {
                drop(setup_store(name).await);
                let mut owner = fixture_session(name, false).await;
                fixture::damage(&mut owner, fault).await.unwrap();
                let runtime = fixture_session(name, true).await;
                assert!(matches!(
                    MockStore::open(runtime, ScopeId([21; 32]), Interpretation([22; 32])).await,
                    Err(Read::Unable(Unable::CorruptHistory))
                ));
                if matches!(fault, Fault::WrongIdentity) {
                    // The owner refuses the old name and unequal magic before reading any retained position.
                    // (´[HOST-claim:oracle:mock-layout-replacement]´)
                    assert_eq!(fixture::bootstrap(&mut owner).await, Err(StorageError::SchemaIdentity));
                    for obsolete in [Fault::SupersededIdentity, Fault::UnequalMagic] {
                        fixture::damage(&mut owner, obsolete).await.unwrap();
                        assert_eq!(fixture::bootstrap(&mut owner).await, Err(StorageError::SchemaIdentity));
                        let runtime = fixture_session(name, true).await;
                        assert!(matches!(
                            MockStore::open(runtime, ScopeId([21; 32]), Interpretation([22; 32])).await,
                            Err(Read::Unable(Unable::CorruptHistory))
                        ));
                    }
                }
            }
        });
}

/// Claim: A bounded authored-order two-caller schedule replays to the same scoped subjects and keeps its failure prefix.
/// ´claim:oracle:mock-generated-order´
/// ´test:integration:chaotic-readings´
#[test]
fn chaotic_readings() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(tokio::task::LocalSet::new().run_until(async {
            for seed in 1..=3 {
                let original = driver::run("chaotic-a", seed).await;
                let replay = driver::run("chaotic-b", seed).await;
                if original != replay {
                    let first = original
                        .iter()
                        .zip(&replay)
                        .position(|(a, b)| a != b)
                        .unwrap_or(original.len().min(replay.len()));
                    let minimized = &original[..original.len().min(first + 1)];
                    panic!("mock schedule mismatch: seed={seed} original={original:?} replay={replay:?} minimized={minimized:?}");
                }
            }
        }));
}

/// Claim: The mock facade records one complete refusal by default and bounded values at trace level without exposing a credential sentinel.
/// ´claim:oracle:mock-observation´
/// ´test:integration:observation´
#[test]
fn observation() {
    const OPERATIONS: &[&str] = &[
        "oracle-mock-append",
        "oracle-mock-select",
        "oracle-mock-accept",
        "oracle-mock-selection",
        "oracle-mock-prepare",
        "oracle-mock-compare",
    ];
    if std::env::var_os("PN_MOCK_OBSERVE_CHILD").is_some() {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let mut mock = setup("observation").await;
                let guard = cli_common::observation::bootstrap(
                    true,
                    false,
                    tracing::Level::INFO,
                    cli_common::observation::OperationCatalogue::new(OPERATIONS),
                )
                .unwrap();
                assert_eq!(
                    mock.append(Some(PositionId([7; 32])), word(0), &empty()).await.outcome,
                    Write::Refused(InputRefusal::InvalidWord)
                );
                drop(guard);
            });
        return;
    }
    for level in ["default", "trace"] {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "observation", "--nocapture"])
            .env("PN_MOCK_OBSERVE_CHILD", "1")
            .env_remove("PN_OBSERVE_DISABLE")
            .env("PN_OBSERVE_LEVEL", level)
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let stderr = String::from_utf8(output.stderr).unwrap();
        let records: Vec<serde_json::Value> = stderr.lines().filter_map(|line| serde_json::from_str(line).ok()).collect();
        assert!(
            records.iter().any(|row| row.to_string().contains("MockStore::append")),
            "{stderr}"
        );
        assert!(!stderr.contains("private_password_fixture_731"));
        assert!(!stderr.contains("public-mock-role-fixture"));
        if level == "trace" {
            assert!(records.iter().any(|row| row.to_string().contains("InvalidWord")));
        }
    }
}
