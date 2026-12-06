//! Development-only facade over the host's closed mock-state operations.
//! (´def:oracle:mock´)

mod observe;

use pn_host::storage::oracle_mock::MockStore;
use pn_oracle_consumer::{
    AcceptanceSuccess, Allowance, Changes, PositionId, Prepared, Question, Read, ReadingPort, Report, Revision, Selection,
    SelectionRequest, Subject, Target, Truth, Word, Write,
};

/// A scoped development-only mock handle.
/// (´def:oracle:mock´)
pub struct Mock {
    store: MockStore,
}

impl Mock {
    /// Own a checked, scoped host storage handle without exposing its session.
    #[must_use]
    pub const fn new(store: MockStore) -> Self {
        Self { store }
    }

    /// Append one immutable content position.
    pub async fn append(
        &mut self,
        parent: Option<PositionId>,
        word: Word,
        changes: &Changes,
        allowance: Allowance,
    ) -> Report<Write<PositionId>> {
        let span = cli_common::observation::scope("ORACLEMOCK", observe::CLAIM, "oracle-mock-append", &(parent, word, changes));
        let result = self.store.append(parent, word, changes, allowance).await;
        span.finish_with(observe::write(&result.outcome), &result.outcome);
        result
    }

    /// Select a complete revision target.
    pub async fn select(&mut self, expected: Revision, target: &Target, allowance: Allowance) -> Report<Write<Revision>> {
        let span = cli_common::observation::scope("ORACLEMOCK", observe::CLAIM, "oracle-mock-select", &(expected, target));
        let result = self.store.select(expected, target, allowance).await;
        span.finish_with(observe::write(&result.outcome), &result.outcome);
        result
    }

    /// Bind an epoch word to its immutable base and publish a revision.
    pub async fn accept_epoch(
        &mut self,
        expected: Revision,
        word: Word,
        changes: &Changes,
        allowance: Allowance,
    ) -> Report<Write<AcceptanceSuccess>> {
        let span = cli_common::observation::scope("ORACLEMOCK", observe::CLAIM, "oracle-mock-accept", &(expected, word, changes));
        let result = self.store.accept_epoch(expected, word, changes, allowance).await;
        span.finish_with(observe::write(&result.outcome), &result.outcome);
        result
    }
}

impl ReadingPort for Mock {
    async fn selection(&mut self, request: SelectionRequest, allowance: Allowance) -> Report<Read<Selection>> {
        let span = cli_common::observation::scope("ORACLEMOCK", observe::CLAIM, "oracle-mock-selection", &request);
        let result = self.store.selection(request, allowance).await;
        span.finish_with(observe::read(&result.outcome), &result.outcome);
        result
    }

    async fn prepare(&mut self, subject: Subject, allowance: Allowance) -> Report<Read<Prepared>> {
        let span = cli_common::observation::scope("ORACLEMOCK", observe::CLAIM, "oracle-mock-prepare", &subject);
        let result = self.store.prepare(subject, allowance).await;
        span.finish_with(observe::read(&result.outcome), &result.outcome);
        result
    }

    fn compare(&self, prepared: &Prepared, questions: &[Question], allowance: Allowance) -> Report<Read<Vec<Truth>>> {
        let span = cli_common::observation::scope("ORACLEMOCK", observe::CLAIM, "oracle-mock-compare", &questions);
        let context = pn_oracle_consumer::Context {
            scope: self.store.scope(),
            interpretation: self.store.interpretation(),
            operation: pn_oracle_consumer::Operation::Compare,
            revision: Some(prepared.revision),
            position: Some(prepared.through),
            word: Some(prepared.word),
            subject: None,
        };
        let result = pn_oracle_consumer::compare_values(context, prepared, questions, allowance);
        span.finish_with(observe::read(&result.outcome), &result.outcome);
        result
    }
}
