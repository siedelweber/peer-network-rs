//! Bounded authored-order replay over two scoped PostgreSQL handles.
//! (´[PEERNETWORK-rule:harness:generated-order]´)

use super::*;

async fn replay_generated(left: &mut Mock, positions: [PositionId; 3], seed: u8, transcript: &mut Vec<String>) {
    // Generate five distinct calls in their original order; no sort changes that order.
    let mut state = u64::from(seed);
    for step in 0..5 {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let parent = positions[(state % 3) as usize];
        let generated_word = word(30 + step + seed);
        let answer = left.append(Some(parent), generated_word, &empty(), limits()).await;
        transcript.push(format!(
            "caller=left generated={step} seed={seed} parent={parent:?} word={generated_word:?} answer={answer:?}"
        ));
        assert!(matches!(answer.outcome, Write::Success(_)));
    }
}

pub(super) async fn run(name: &str, seed: u8) -> Vec<String> {
    let scope = ScopeId([20 + seed; 32]);
    let mut left = Mock::new(setup_store_in(name, scope).await);
    let mut right = Mock::new(setup_store_in(name, scope).await);
    let mut transcript = vec![format!(
        "generator=1 shrinker=prefix seed={seed} scope={scope:?} interpretation={:?} origin={:?} profile=mock-state limits={:?}",
        Interpretation([22; 32]),
        origin(),
        limits()
    )];

    let p0 = written(left.append(None, word(0), &origin(), limits()).await.outcome);
    transcript.push(format!(
        "caller=left append origin parent=None word={:?} position={p0:?}",
        word(0)
    ));
    let selected = written(right.select(Revision(0), &Target::Position(p0), limits()).await.outcome);
    transcript.push(format!("caller=right select expected=0 target={p0:?} revision={selected:?}"));
    let e1 = written(left.accept_epoch(Revision(1), word(5), &increment(), limits()).await.outcome);
    transcript.push(format!(
        "caller=left accept expected=1 word={:?} changes={:?} answer={e1:?}",
        word(5),
        increment()
    ));
    let e2 = written(
        right
            .accept_epoch(Revision(2), word(6), &replacement(), limits())
            .await
            .outcome,
    );
    transcript.push(format!(
        "caller=right accept expected=2 word={:?} changes={:?} answer={e2:?}",
        word(6),
        replacement()
    ));
    assert_ne!(p0, e1.position);
    assert_ne!(e1.position, e2.position);

    replay_generated(&mut left, [p0, e1.position, e2.position], seed, &mut transcript).await;

    let bad_parent = PositionId([99; 32]);
    let bad = right.append(Some(bad_parent), word(70), &empty(), limits()).await;
    assert_eq!(bad.outcome, Write::Refused(InputRefusal::UnknownPosition));
    transcript.push(format!("caller=right invalid parent={bad_parent:?} answer={bad:?}"));
    let old = right.prepare(Subject::Accepted { word: word(5) }, limits()).await;
    let Read::Ready(prepared) = &old.outcome else {
        panic!("expected accepted reading: {old:?}")
    };
    assert_eq!(prepared.through, p0);
    transcript.push(format!("caller=right accepted word={:?} answer={old:?}", word(5)));
    let questions = [
        Question::WordEquals(word(5)),
        Question::GrossEquals {
            actor: actor(3),
            amount: magnitude(10),
        },
    ];
    let verdict = left.compare(prepared, &questions, limits());
    assert_eq!(verdict.outcome, Read::Ready(vec![Truth::Holds, Truth::Holds]));
    transcript.push(format!("caller=left questions={questions:?} answer={verdict:?}"));

    // One retained answer is deliberately withheld after COMMIT; complete retry reads it back.
    let mut lost = Mock::new(fixture::with_fault(
        setup_store_in(name, scope).await,
        FaultPoint::AfterCommitBeforeDelivery,
    ));
    let answer = lost.select(Revision(3), &Target::Position(e2.position), limits()).await;
    assert_eq!(answer.outcome, Write::UnknownEffect);
    transcript.push(format!(
        "caller=lost select expected=3 target={:?} answer={answer:?}",
        e2.position
    ));
    let retry = left.select(Revision(3), &Target::Position(e2.position), limits()).await;
    assert_eq!(retry.outcome, Write::Success(Revision(4)));
    transcript.push(format!(
        "caller=left retry expected=3 target={:?} answer={retry:?}",
        e2.position
    ));

    // A rendezvous makes completion order explicit while both handles read one snapshot.
    let (complete, mut completions) = tokio::sync::mpsc::unbounded_channel();
    let (release, wait) = tokio::sync::oneshot::channel();
    let first_sender = complete.clone();
    let first = tokio::task::spawn_local(async move {
        let answer = left.selection(SelectionRequest::Current, limits()).await;
        first_sender.send("left-selection").unwrap();
        release.send(()).unwrap();
        answer
    });
    let second = tokio::task::spawn_local(async move {
        wait.await.unwrap();
        let answer = right.prepare(Subject::Accepted { word: word(6) }, limits()).await;
        complete.send("right-prepare").unwrap();
        answer
    });
    let selection = first.await.unwrap();
    let accepted = second.await.unwrap();
    let order = [completions.try_recv().unwrap(), completions.try_recv().unwrap()];
    assert!(matches!(&selection.outcome, Read::Ready(value) if value.revision == Revision(4)));
    assert!(matches!(&accepted.outcome, Read::Ready(value) if value.through == e1.position));
    transcript.push(format!(
        "schedule=[left-selection,right-prepare] completion={order:?} selection={selection:?} accepted={accepted:?}"
    ));
    transcript.push("held=production-fork; no mock result substituted".into());
    assert!(transcript.len() <= 64);
    transcript
}
