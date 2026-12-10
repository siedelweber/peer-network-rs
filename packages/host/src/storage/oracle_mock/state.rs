//! Locked mock revisions and immutable read snapshots.
//! (´[PEERNETWORK-proto:storage:mock-operations]´)

use super::fold::{self, CanonicalState, Failure};
use super::meter::Meter;
use super::{
    MockStore, ResolvedPath, Statement, StatementTransaction, observe_read, observe_write, observed, read_failure, resolved_path,
    target, unavailable, write_failure, write_storage,
};
use pn_oracle_consumer::{
    AcceptanceSuccess, Base, Binding, Changes, Context, InputRefusal, KeySet, Operation, PositionId, Prepared, Read, Report,
    Revision, Row, ScopeId, Selection, SelectionRequest, Stage, Subject, Target, TargetCoverage, TotalRow, Unable, Word, Write,
};

struct RevisionRow {
    revision: i64,
    frontier: i64,
    target: Target,
    target_len: usize,
}

/// Internal checked hand-off from validated acceptance inputs to the insert plan.
pub(super) struct AcceptancePlan {
    pub scope: ScopeId,
    pub offered: Base,
    pub binding_base: Base,
    pub word: Word,
    pub child_word: Word,
    pub establishing: Revision,
    pub planned_revision: Revision,
    pub insert_scopes: [ScopeId; 3],
}

impl AcceptancePlan {
    pub fn assert_complete(&self) {
        // (´[PEERNETWORK-inv:storage:mock-acceptance-publication]´)
        debug_assert_eq!(self.offered, self.binding_base);
        debug_assert_eq!(self.word, self.child_word);
        debug_assert_eq!(self.establishing, self.planned_revision);
        debug_assert!(self.insert_scopes.iter().all(|scope| *scope == self.scope));
    }

    fn handoff(&self) -> &Self {
        self.assert_complete();
        self
    }

    #[cfg(test)]
    pub(super) fn test_handoff_with(&mut self, edit: impl FnOnce(&mut Self)) {
        edit(self);
        self.handoff();
    }
}

/// The already validated word/basis may only leave through its original binding.
pub(super) struct ReusedBinding {
    pub recorded: Base,
    pub offered: Base,
    pub outgoing: Base,
    pub established: Revision,
    pub outgoing_established: Revision,
}

impl ReusedBinding {
    pub fn assert_preserved(&self) {
        // (´[PEERNETWORK-inv:storage:mock-epoch-basis]´)
        debug_assert_eq!(self.recorded, self.offered);
        debug_assert_eq!(self.outgoing, self.recorded);
        debug_assert_eq!(self.outgoing_established, self.established);
    }

    fn handoff(&self) -> &Self {
        self.assert_preserved();
        self
    }

    #[cfg(test)]
    pub(super) fn test_handoff_with(&mut self, edit: impl FnOnce(&mut Self)) {
        edit(self);
        self.handoff();
    }
}

/// One resolved snapshot supplies the whole exposed subject.
pub(super) struct PreparedView {
    pub resolved_revision: Revision,
    pub returned_revision: Revision,
    pub resolved_through: PositionId,
    pub returned_through: PositionId,
    pub resolved_next: Option<PositionId>,
    pub returned_next: Option<PositionId>,
}

impl PreparedView {
    pub fn assert_same_snapshot(&self) {
        // (´[PEERNETWORK-inv:storage:mock-selected-view]´)
        debug_assert_eq!(self.returned_revision, self.resolved_revision);
        debug_assert_eq!(self.returned_through, self.resolved_through);
        debug_assert_eq!(self.returned_next, self.resolved_next);
    }

    fn handoff(&self) -> &Self {
        self.assert_same_snapshot();
        self
    }

    #[cfg(test)]
    pub(super) fn test_handoff_with(&mut self, edit: impl FnOnce(&mut Self)) {
        edit(self);
        self.handoff();
    }
}

fn revision_row(row: &tokio_postgres::Row, meter: &mut Meter) -> Result<RevisionRow, Failure> {
    let revision: i64 = row.get(0);
    let frontier: i64 = row.get(2);
    let bytes: Vec<u8> = row.get(3);
    if revision < 0 || frontier < 0 || frontier > revision {
        return Err(Failure::Unable(Unable::CorruptHistory));
    }
    let target = target::decode(&bytes, meter)?;
    Ok(RevisionRow {
        revision,
        frontier,
        target,
        target_len: bytes.len(),
    })
}

async fn revision(
    transaction: &StatementTransaction<'_>,
    scope: ScopeId,
    number: Option<i64>,
    meter: &mut Meter,
) -> Result<Option<RevisionRow>, Failure> {
    meter.rows(1)?;
    let rows = if let Some(number) = number {
        observed(transaction.query(Statement::MockRevisionByNumber, &[&scope.0.as_slice(), &number])).await
    } else {
        observed(transaction.query(Statement::MockCurrentRevision, &[&scope.0.as_slice()])).await
    }
    .map_err(|error| Failure::Unable(unavailable(error)))?;
    rows.first().map(|row| revision_row(row, meter)).transpose()
}

async fn transition(
    transaction: &StatementTransaction<'_>,
    scope: ScopeId,
    expected: i64,
    meter: &mut Meter,
) -> Result<Option<(i64, i64, Vec<u8>)>, Failure> {
    meter.rows(1)?;
    let rows = observed(transaction.query(Statement::MockTransitionByExpected, &[&scope.0.as_slice(), &expected]))
        .await
        .map_err(|error| Failure::Unable(unavailable(error)))?;
    Ok(rows.first().map(|row| (row.get(0), row.get(1), row.get(2))))
}

async fn validate_target(
    transaction: &StatementTransaction<'_>,
    scope: ScopeId,
    interpretation: pn_oracle_consumer::Interpretation,
    target: &Target,
    meter: &mut Meter,
) -> Result<(), Failure> {
    let position = match target {
        Target::Position(position) => Some(*position),
        Target::Error { preceding, .. } => *preceding,
        Target::Empty => None,
    };
    if let Some(position) = position {
        drop(resolved_path(transaction, scope, interpretation, position, meter).await?);
    }
    Ok(())
}

fn number(revision: Revision) -> Result<i64, InputRefusal> {
    i64::try_from(revision.0).map_err(|_| InputRefusal::BoundExceeded)
}

fn map_write<T>(error: Failure) -> Write<T> {
    write_failure(error)
}
fn map_read<T>(error: Failure) -> Read<T> {
    read_failure(error)
}

fn prepared_delivery_length(state: &CanonicalState, changes: &super::fold::CanonicalChanges) -> Result<u64, Unable> {
    let mut total = 144_usize;
    for amount in changes
        .new_totals
        .iter()
        .map(|row| &row.amount)
        .chain(changes.increments.iter().map(|row| &row.amount))
    {
        total = total
            .checked_add(32 + 4 + amount.len())
            .ok_or(Unable::UsageNotRepresentable)?;
    }
    for row in &state.rows {
        total = total.checked_add(32 + 4).ok_or(Unable::UsageNotRepresentable)?;
        for set in &row.keys {
            total = set
                .len()
                .checked_mul(32)
                .and_then(|length| length.checked_add(4))
                .and_then(|length| total.checked_add(length))
                .ok_or(Unable::UsageNotRepresentable)?;
        }
    }
    for row in &state.totals {
        total = total
            .checked_add(32 + 4 + row.amount.len())
            .ok_or(Unable::UsageNotRepresentable)?;
    }
    u64::try_from(total).map_err(|_| Unable::UsageNotRepresentable)
}

fn prepared_included_totals(changes: &super::fold::CanonicalChanges, meter: &mut Meter) -> Result<Vec<TotalRow>, Unable> {
    let count = changes
        .new_totals
        .len()
        .checked_add(changes.increments.len())
        .ok_or(Unable::UsageNotRepresentable)?;
    let mut included_totals = meter.vector::<TotalRow>(count)?;
    let mut introduced = changes.new_totals.iter().peekable();
    let mut increments = changes.increments.iter().peekable();
    while introduced.peek().is_some() || increments.peek().is_some() {
        meter.work(1)?;
        let take_new = match (introduced.peek(), increments.peek()) {
            (Some(left), Some(right)) => {
                let (order, work) = fold::cmp_target(left.target, right.target);
                meter.work(work)?;
                order.is_lt()
            }
            (Some(_), None) => true,
            _ => false,
        };
        let (target, bytes) = if take_new {
            let row = introduced.next().ok_or(Unable::CorruptHistory)?;
            (row.target, &row.amount)
        } else {
            let row = increments.next().ok_or(Unable::CorruptHistory)?;
            (row.target, &row.amount)
        };
        meter.work(u64::try_from(bytes.len()).map_err(|_| Unable::UsageNotRepresentable)?)?;
        meter.allocation(u64::try_from(bytes.len()).map_err(|_| Unable::UsageNotRepresentable)?)?;
        included_totals.push(TotalRow {
            target,
            amount: fold::amount(bytes).map_err(super::retained_failure)?,
        });
    }
    Ok(included_totals)
}

impl MockStore {
    /// Atomically bind one epoch word to its immutable base and publish a revision.
    /// (´[PEERNETWORK-proto:storage:mock-operations]´)
    #[tracing::instrument(
        name = "proto:storage:mock-operations",
        fields(
            execution_owner = "HOST",
            claim_owner = "PEERNETWORK",
            claim_label = "proto:storage:mock-operations",
            source_item = "storage::oracle_mock::MockStore::accept_epoch",
            asynchronous = true
        ),
        skip(self)
    )]
    pub async fn accept_epoch(&mut self, expected: Revision, word: Word, changes: &Changes) -> Report<Write<AcceptanceSuccess>> {
        let context = Context {
            revision: Some(expected),
            word: Some(word),
            ..self.context(Operation::AcceptEpoch)
        };
        let mut meter = Meter::new();
        let mut stage = Stage::Input;
        let outcome = self.accept_inner(expected, word, changes, &mut meter, &mut stage).await;
        observe_write(&outcome);
        Report {
            context,
            stage: if matches!(&outcome, Write::Success(_)) {
                Stage::Complete
            } else {
                stage
            },
            outcome,
            usage: meter.usage(),
        }
    }

    async fn accept_inner(
        &mut self,
        expected: Revision,
        word: Word,
        changes: &Changes,
        meter: &mut Meter,
        stage: &mut Stage,
    ) -> Write<AcceptanceSuccess> {
        let fault = self.fault.take();
        if fault == Some(super::fixture::FaultPoint::BeforeSubmission) {
            return Write::Unable(Unable::StorageUnavailable);
        }
        if word.0 == [0; 32] {
            return Write::Refused(InputRefusal::InvalidWord);
        }
        let expected = match number(expected) {
            Ok(value) => value,
            Err(error) => return Write::Refused(error),
        };
        *stage = Stage::Reserve;
        if let Err(error) = meter.fixed_outcome() {
            return Write::Unable(error);
        }
        *stage = Stage::Scope;
        let transaction = match self.session.client.transaction(self.session.store_requests.clone()).await {
            Ok(value) => value,
            Err(error) => return write_storage(error),
        };
        let result = async {
            observed(transaction.batch_execute(Statement::MockLock))
                .await
                .map_err(write_storage)?;
            let chosen = revision(&transaction, self.scope, Some(expected), meter)
                .await
                .map_err(map_write)?
                .ok_or(Write::Refused(InputRefusal::UnknownRevision))?;
            let Target::Position(base_position) = chosen.target else {
                return Err(Write::Refused(InputRefusal::InvalidSelectedTip));
            };
            *stage = Stage::Resolve;
            let basis = resolved_path(&transaction, self.scope, self.interpretation, base_position, meter)
                .await
                .map_err(map_write)?;
            let base_index = i64::try_from(basis.len() - 1).map_err(|_| Write::Refused(InputRefusal::BoundExceeded))?;
            let offered = Base {
                scope: self.scope,
                interpretation: self.interpretation,
                position: base_position,
            };
            meter.rows(1).map_err(Write::Unable)?;
            let bindings = observed(transaction.query(
                Statement::MockAcceptanceByWord,
                &[&self.scope.0.as_slice(), &word.0.as_slice()],
            ))
            .await
            .map_err(write_storage)?;
            let existing_binding = if let Some(row) = bindings.first() {
                let bytes: Vec<u8> = row.get(0);
                let established: i64 = row.get(1);
                let recorded_index: i64 = row.get(2);
                if bytes.len() != 32 || established <= 0 || !(0..=4095).contains(&recorded_index) {
                    return Err(Write::Unable(Unable::CorruptHistory));
                }
                let recorded = Base {
                    scope: self.scope,
                    interpretation: self.interpretation,
                    position: PositionId(bytes.try_into().map_err(|_| Write::Unable(Unable::CorruptHistory))?),
                };
                if recorded != offered {
                    return Err(Write::Refused(InputRefusal::EpochBaseConflict { word, recorded, offered }));
                }
                if recorded_index != base_index {
                    return Err(Write::Unable(Unable::CorruptHistory));
                }
                let reused = ReusedBinding {
                    recorded,
                    offered,
                    outgoing: recorded,
                    established: Revision(established as u64),
                    outgoing_established: Revision(established as u64),
                };
                reused.handoff();
                Some(reused)
            } else {
                None
            };
            *stage = Stage::Normalize;
            let normalized = fold::normalize(changes, meter).map_err(map_write)?;
            let parent_rows = basis.fold_through(basis.len() - 1, meter).map_err(Write::Unable)?;
            let normalized = fold::remove_noop_replacements(&parent_rows, normalized, meter).map_err(map_write)?;
            let _future_rows = fold::apply(&parent_rows, &normalized, meter).map_err(map_write)?;
            let child_depth = i64::try_from(basis.len()).map_err(|_| Write::Refused(InputRefusal::BoundExceeded))?;
            if child_depth > 4095 {
                return Err(Write::Refused(InputRefusal::BoundExceeded));
            }
            *stage = Stage::Evaluate;
            let (child, content) =
                super::codec::encode(self.scope, self.interpretation, Some(base_position), word, &normalized, meter)
                    .map_err(map_write)?;
            let target_bytes = target::encode(&Target::Position(child), meter).map_err(map_write)?;
            if let Some((number, frontier, bytes)) = transition(&transaction, self.scope, expected, meter)
                .await
                .map_err(map_write)?
            {
                if number != expected + 1 || bytes != target_bytes {
                    return Err(Write::Refused(InputRefusal::TransitionConflict));
                }
                if frontier < 0 {
                    return Err(Write::Unable(Unable::CorruptHistory));
                }
                if existing_binding
                    .as_ref()
                    .is_none_or(|binding| binding.outgoing_established.0 > frontier as u64)
                {
                    return Err(Write::Refused(InputRefusal::TransitionConflict));
                }
                let retained = resolved_path(&transaction, self.scope, self.interpretation, child, meter)
                    .await
                    .map_err(map_write)?;
                if retained.nodes.last().is_none_or(|node| {
                    node.decoded.parent
                        != Some(
                            existing_binding
                                .as_ref()
                                .map_or(base_position, |binding| binding.outgoing.position),
                        )
                        || node.decoded.word != word
                        || node.decoded.changes != normalized
                }) {
                    return Err(Write::Unable(Unable::CorruptHistory));
                }
                // A retained complete transition is a retry, even after Current moves.
                meter.delivery(40).map_err(Write::Unable)?;
                return Ok(AcceptanceSuccess {
                    position: child,
                    revision: Revision(number as u64),
                });
            }
            let current = revision(&transaction, self.scope, None, meter)
                .await
                .map_err(map_write)?
                .ok_or(Write::Unable(Unable::CorruptHistory))?;
            if current.revision != expected {
                return Err(Write::Refused(InputRefusal::TransitionConflict));
            }
            let next = expected.checked_add(1).ok_or(Write::Refused(InputRefusal::BoundExceeded))?;
            let plan = if existing_binding.is_none() {
                Some(AcceptancePlan {
                    scope: self.scope,
                    offered,
                    binding_base: offered,
                    word,
                    child_word: word,
                    establishing: Revision(next as u64),
                    planned_revision: Revision(next as u64),
                    insert_scopes: [self.scope; 3],
                })
            } else {
                None
            };
            let plan = plan.as_ref().map(AcceptancePlan::handoff);
            *stage = Stage::Establish;
            let position_scope = plan.map_or(self.scope, |value| value.insert_scopes[0]);
            let revision_scope = plan.map_or(self.scope, |value| value.insert_scopes[2]);
            let planned_revision = plan.map_or(next, |value| value.planned_revision.0 as i64);
            meter.delivery(40).map_err(Write::Unable)?;
            meter.rows(1).map_err(Write::Unable)?;
            let existing =
                observed(transaction.query(Statement::MockPositionById, &[&self.scope.0.as_slice(), &child.0.as_slice()]))
                    .await
                    .map_err(write_storage)?;
            if let Some(row) = existing.first() {
                let prior_parent: Option<Vec<u8>> = row.get(0);
                let prior_depth: i64 = row.get(1);
                let prior_content: Vec<u8> = row.get(2);
                if prior_parent.as_deref() != Some(base_position.0.as_slice())
                    || prior_depth != child_depth
                    || super::exact_reuse(&prior_content, &content).is_err()
                {
                    return Err(Write::Unable(Unable::CorruptHistory));
                }
            } else {
                meter.rows(1).map_err(Write::Unable)?;
                let parent_bytes = Some(base_position.0.as_slice());
                let inserted = observed(transaction.execute(
                    Statement::MockInsertPosition,
                    &[
                        &position_scope.0.as_slice(),
                        &child.0.as_slice(),
                        &parent_bytes,
                        &child_depth,
                        &content.as_slice(),
                    ],
                ))
                .await
                .map_err(write_storage)?;
                if inserted != 1 {
                    return Err(Write::Unable(Unable::CorruptHistory));
                }
            }
            let frontier = if existing_binding.is_some() { current.frontier } else { next };
            if existing_binding.is_none() {
                let plan = plan.ok_or(Write::Unable(Unable::CorruptHistory))?;
                let established = i64::try_from(plan.establishing.0).map_err(|_| Write::Refused(InputRefusal::BoundExceeded))?;
                meter.rows(1).map_err(Write::Unable)?;
                let inserted = observed(transaction.execute(
                    Statement::MockInsertAcceptance,
                    &[
                        &plan.insert_scopes[1].0.as_slice(),
                        &plan.word.0.as_slice(),
                        &plan.binding_base.position.0.as_slice(),
                        &established,
                        &base_index,
                    ],
                ))
                .await
                .map_err(write_storage)?;
                if inserted != 1 {
                    return Err(Write::Unable(Unable::CorruptHistory));
                }
            }
            meter.rows(1).map_err(Write::Unable)?;
            let inserted = observed(transaction.execute(
                Statement::MockInsertRevision,
                &[
                    &revision_scope.0.as_slice(),
                    &planned_revision,
                    &Some(expected),
                    &frontier,
                    &target_bytes.as_slice(),
                ],
            ))
            .await
            .map_err(write_storage)?;
            if inserted != 1 {
                return Err(Write::Unable(Unable::CorruptHistory));
            }
            Ok(AcceptanceSuccess {
                position: child,
                revision: Revision(next as u64),
            })
        }
        .await;
        let value = match result {
            Ok(value) => value,
            Err(error) => return transaction.refuse(error).await,
        };
        if fault == Some(super::fixture::FaultPoint::AfterInsertBeforeCommit) {
            return transaction.refuse(Write::Unable(Unable::StorageUnavailable)).await;
        }
        match transaction.commit().await {
            Ok(()) if fault == Some(super::fixture::FaultPoint::AfterCommitBeforeDelivery) => Write::UnknownEffect,
            Ok(()) => Write::Success(value),
            Err(error) => write_storage(error),
        }
    }

    /// Select a complete target under the dedicated writer lock.
    /// (´[PEERNETWORK-proto:storage:mock-operations]´)
    #[tracing::instrument(
        name = "proto:storage:mock-operations",
        fields(
            execution_owner = "HOST",
            claim_owner = "PEERNETWORK",
            claim_label = "proto:storage:mock-operations",
            source_item = "storage::oracle_mock::MockStore::select",
            asynchronous = true
        ),
        skip(self)
    )]
    pub async fn select(&mut self, expected: Revision, target: &Target) -> Report<Write<Revision>> {
        let context = Context {
            revision: Some(expected),
            ..self.context(Operation::Select)
        };
        let mut meter = Meter::new();
        let mut stage = Stage::Input;
        let outcome = self.select_inner(expected, target, &mut meter, &mut stage).await;
        observe_write(&outcome);
        Report {
            context,
            stage: if matches!(&outcome, Write::Success(_)) {
                Stage::Complete
            } else {
                stage
            },
            outcome,
            usage: meter.usage(),
        }
    }

    async fn select_inner(
        &mut self,
        expected: Revision,
        target: &Target,
        meter: &mut Meter,
        stage: &mut Stage,
    ) -> Write<Revision> {
        let fault = self.fault.take();
        if fault == Some(super::fixture::FaultPoint::BeforeSubmission) {
            return Write::Unable(Unable::StorageUnavailable);
        }
        let expected = match number(expected) {
            Ok(value) => value,
            Err(error) => return Write::Refused(error),
        };
        *stage = Stage::Reserve;
        if let Err(error) = meter.fixed_outcome() {
            return Write::Unable(error);
        }
        *stage = Stage::Normalize;
        let target_bytes = match target::encode(target, meter) {
            Ok(value) => value,
            Err(error) => return map_write(error),
        };
        *stage = Stage::Scope;
        let transaction = match self.session.client.transaction(self.session.store_requests.clone()).await {
            Ok(value) => value,
            Err(error) => return write_storage(error),
        };
        let result = async {
            observed(transaction.batch_execute(Statement::MockLock))
                .await
                .map_err(write_storage)?;
            let existing = revision(&transaction, self.scope, Some(expected), meter)
                .await
                .map_err(map_write)?
                .ok_or(Write::Refused(InputRefusal::UnknownRevision))?;
            *stage = Stage::Resolve;
            validate_target(&transaction, self.scope, self.interpretation, target, meter)
                .await
                .map_err(map_write)?;
            if let Some((number, frontier, bytes)) = transition(&transaction, self.scope, expected, meter)
                .await
                .map_err(map_write)?
            {
                if number != expected + 1 || frontier < existing.frontier {
                    return Err(Write::Unable(Unable::CorruptHistory));
                }
                return if bytes == target_bytes {
                    Ok(Revision(number as u64))
                } else {
                    Err(Write::Refused(InputRefusal::TransitionConflict))
                };
            }
            let current = revision(&transaction, self.scope, None, meter)
                .await
                .map_err(map_write)?
                .ok_or(Write::Unable(Unable::CorruptHistory))?;
            if current.revision != expected {
                return Err(Write::Refused(InputRefusal::TransitionConflict));
            }
            let next = expected.checked_add(1).ok_or(Write::Refused(InputRefusal::BoundExceeded))?;
            *stage = Stage::Establish;
            meter.delivery(8).map_err(Write::Unable)?;
            meter.rows(1).map_err(Write::Unable)?;
            let inserted = observed(transaction.execute(
                Statement::MockInsertRevision,
                &[
                    &self.scope.0.as_slice(),
                    &next,
                    &Some(expected),
                    &current.frontier,
                    &target_bytes.as_slice(),
                ],
            ))
            .await
            .map_err(write_storage)?;
            if inserted != 1 {
                return Err(Write::Unable(Unable::CorruptHistory));
            }
            Ok(Revision(next as u64))
        }
        .await;
        if let Err(error) = result {
            return transaction.refuse(error).await;
        }
        if fault == Some(super::fixture::FaultPoint::AfterInsertBeforeCommit) {
            return transaction.refuse(Write::Unable(Unable::StorageUnavailable)).await;
        }
        match transaction.commit().await {
            Ok(()) if fault == Some(super::fixture::FaultPoint::AfterCommitBeforeDelivery) => Write::UnknownEffect,
            Ok(()) => Write::Success(result.unwrap_or(Revision(0))),
            Err(error) => write_storage(error),
        }
    }

    /// Read one selected revision from a fixed snapshot.
    /// (´[PEERNETWORK-proto:storage:mock-operations]´)
    #[tracing::instrument(
        name = "proto:storage:mock-operations",
        fields(
            execution_owner = "HOST",
            claim_owner = "PEERNETWORK",
            claim_label = "proto:storage:mock-operations",
            source_item = "storage::oracle_mock::MockStore::selection",
            asynchronous = true
        ),
        skip(self)
    )]
    pub async fn selection(&mut self, request: SelectionRequest) -> Report<Read<Selection>> {
        let context = Context {
            revision: match request {
                SelectionRequest::At(value) => Some(value),
                SelectionRequest::Current => None,
            },
            ..self.context(Operation::Selection)
        };
        let mut meter = Meter::new();
        let mut stage = Stage::Input;
        let outcome = self.selection_inner(request, &mut meter, &mut stage).await;
        observe_read(&outcome);
        Report {
            context,
            stage: if matches!(&outcome, Read::Ready(_)) {
                Stage::Complete
            } else {
                stage
            },
            outcome,
            usage: meter.usage(),
        }
    }

    async fn selection_inner(&mut self, request: SelectionRequest, meter: &mut Meter, stage: &mut Stage) -> Read<Selection> {
        let fault = self.fault.take();
        if fault == Some(super::fixture::FaultPoint::BeforeSubmission) {
            return Read::Unable(Unable::StorageUnavailable);
        }
        let selected = match request {
            SelectionRequest::At(value) => match number(value) {
                Ok(value) => Some(value),
                Err(error) => return Read::Refused(error),
            },
            SelectionRequest::Current => None,
        };
        *stage = Stage::Reserve;
        if let Err(error) = meter.fixed_outcome() {
            return Read::Unable(error);
        }
        *stage = Stage::Resolve;
        let transaction = match self.session.client.snapshot(self.session.store_requests.clone()).await {
            Ok(value) => value,
            Err(error) => return Read::Unable(unavailable(error)),
        };
        let result = async {
            let chosen = revision(&transaction, self.scope, selected, meter)
                .await
                .map_err(map_read)?
                .ok_or(Read::Refused(InputRefusal::UnknownRevision))?;
            let position = match &chosen.target {
                Target::Position(value) => Some(*value),
                Target::Error { preceding, .. } => *preceding,
                Target::Empty => None,
            };
            let path = if let Some(position) = position {
                Some(
                    resolved_path(&transaction, self.scope, self.interpretation, position, meter)
                        .await
                        .map_err(map_read)?,
                )
            } else {
                None
            };
            let accepted = if let Some(path) = path.as_ref() {
                accepted_path(&transaction, self.scope, self.interpretation, path, chosen.frontier, meter)
                    .await
                    .map_err(map_read)?
            } else {
                Vec::new()
            };
            *stage = Stage::Reserve;
            let delivered = u64::try_from(accepted.len())
                .ok()
                .and_then(|count| count.checked_mul(140))
                .and_then(|length| length.checked_add(u64::try_from(chosen.target_len).ok()?))
                .and_then(|length| length.checked_add(16))
                .ok_or(Read::Unable(Unable::UsageNotRepresentable))?;
            meter.delivery(delivered).map_err(Read::Unable)?;
            Ok(Selection {
                revision: Revision(chosen.revision as u64),
                target: chosen.target,
                frontier: Revision(chosen.frontier as u64),
                accepted,
            })
        }
        .await;
        if let Err(error) = result {
            return transaction.refuse(error).await;
        }
        *stage = Stage::Establish;
        match transaction.commit().await {
            Ok(()) if fault == Some(super::fixture::FaultPoint::ReadEnd) => Read::Unable(Unable::StorageUnavailable),
            Ok(()) => Read::Ready(result.unwrap_or_else(|_| unreachable!())),
            Err(error) => Read::Unable(unavailable(error)),
        }
    }

    /// Prepare a carried, proposed or accepted subject from one fixed snapshot.
    /// (´[PEERNETWORK-proto:storage:mock-operations]´)
    #[tracing::instrument(
        name = "proto:storage:mock-operations",
        fields(
            execution_owner = "HOST",
            claim_owner = "PEERNETWORK",
            claim_label = "proto:storage:mock-operations",
            source_item = "storage::oracle_mock::MockStore::prepare",
            asynchronous = true
        ),
        skip(self)
    )]
    pub async fn prepare(&mut self, subject: Subject) -> Report<Read<Prepared>> {
        let context = Context {
            revision: match subject {
                Subject::Carried { revision, .. } | Subject::Proposed { revision, .. } => Some(revision),
                Subject::Accepted { .. } => None,
            },
            word: match subject {
                Subject::Proposed { word, .. } | Subject::Accepted { word } => Some(word),
                Subject::Carried { .. } => None,
            },
            subject: Some(subject),
            ..self.context(Operation::Prepare)
        };
        let mut meter = Meter::new();
        let mut stage = Stage::Input;
        let outcome = self.prepare_inner(subject, &mut meter, &mut stage).await;
        observe_read(&outcome);
        Report {
            context,
            stage: if matches!(&outcome, Read::Ready(_)) {
                Stage::Complete
            } else {
                stage
            },
            outcome,
            usage: meter.usage(),
        }
    }

    async fn prepare_inner(&mut self, subject: Subject, meter: &mut Meter, stage: &mut Stage) -> Read<Prepared> {
        let fault = self.fault.take();
        if fault == Some(super::fixture::FaultPoint::BeforeSubmission) {
            return Read::Unable(Unable::StorageUnavailable);
        }
        if let Subject::Proposed { word, .. } = subject {
            if word.0 == [0; 32] {
                return Read::Refused(InputRefusal::InvalidWord);
            }
        }
        match subject {
            Subject::Carried { revision, .. } | Subject::Proposed { revision, .. } => {
                if let Err(error) = number(revision) {
                    return Read::Refused(error);
                }
            }
            Subject::Accepted { .. } => {}
        }
        *stage = Stage::Reserve;
        if let Err(error) = meter.fixed_outcome() {
            return Read::Unable(error);
        }
        *stage = Stage::Resolve;
        let scope = self.scope;
        let interpretation = self.interpretation;
        let transaction = match self.session.client.snapshot(self.session.store_requests.clone()).await {
            Ok(value) => value,
            Err(error) => return Read::Unable(unavailable(error)),
        };
        let result = async {
            let (revision_number, index, proposed_word) = match subject {
                Subject::Carried { revision, index } => (revision, index, None),
                Subject::Proposed { revision, word } => (revision, 0, Some(word)),
                Subject::Accepted { word } => {
                    meter.rows(1).map_err(Read::Unable)?;
                    let rows = observed(transaction.query(
                        Statement::MockAcceptanceByWord,
                        &[&self.scope.0.as_slice(), &word.0.as_slice()],
                    ))
                    .await
                    .map_err(|error| Read::Unable(unavailable(error)))?;
                    let Some(row) = rows.first() else {
                        return Err(Read::NoReading);
                    };
                    let base: Vec<u8> = row.get(0);
                    let established: i64 = row.get(1);
                    let base_index: i64 = row.get(2);
                    if established < 1 || !(0..=4095).contains(&base_index) || base.len() != 32 {
                        return Err(Read::Unable(Unable::CorruptHistory));
                    }
                    let basis: PositionId = PositionId(base.try_into().map_err(|_| Read::Unable(Unable::CorruptHistory))?);
                    let revision_number = Revision(established as u64);
                    let index = base_index as u32;
                    let result = prepare_path(
                        &transaction,
                        scope,
                        interpretation,
                        (revision_number, index, None),
                        meter,
                        stage,
                    )
                    .await?;
                    if result.through != basis || result.next.is_none() || result.word != word {
                        return Err(Read::Unable(Unable::CorruptHistory));
                    }
                    return Ok(result);
                }
            };
            prepare_path(
                &transaction,
                scope,
                interpretation,
                (revision_number, index, proposed_word),
                meter,
                stage,
            )
            .await
        }
        .await;
        if let Err(error) = result {
            return transaction.refuse(error).await;
        }
        *stage = Stage::Establish;
        match transaction.commit().await {
            Ok(()) if fault == Some(super::fixture::FaultPoint::ReadEnd) => Read::Unable(Unable::StorageUnavailable),
            Ok(()) => Read::Ready(result.unwrap_or_else(|_| unreachable!())),
            Err(error) => Read::Unable(unavailable(error)),
        }
    }
}

async fn prepare_path(
    transaction: &StatementTransaction<'_>,
    scope: ScopeId,
    interpretation: pn_oracle_consumer::Interpretation,
    requested: (Revision, u32, Option<Word>),
    meter: &mut Meter,
    stage: &mut Stage,
) -> Result<Prepared, Read<Prepared>> {
    let (revision_number, index, proposed_word) = requested;
    let number = number(revision_number).map_err(Read::Refused)?;
    let chosen = revision(transaction, scope, Some(number), meter)
        .await
        .map_err(map_read)?
        .ok_or(Read::Refused(InputRefusal::UnknownRevision))?;
    let Target::Position(tip) = chosen.target else {
        return Err(Read::NoReading);
    };
    let path = resolved_path(transaction, scope, interpretation, tip, meter)
        .await
        .map_err(map_read)?;
    let index = if proposed_word.is_some() {
        path.len().saturating_sub(1)
    } else {
        index as usize
    };
    if index >= path.len() || (proposed_word.is_none() && index + 1 >= path.len()) {
        return Err(Read::NoReading);
    }
    let through = path.position(index).ok_or(Read::Unable(Unable::CorruptHistory))?;
    let next = if proposed_word.is_some() {
        None
    } else {
        path.position(index + 1)
    };
    let word = if let Some(word) = proposed_word {
        word
    } else {
        path.word(index + 1).ok_or(Read::Unable(Unable::CorruptHistory))?
    };
    let canonical = path.fold_through(index, meter).map_err(Read::Unable)?;
    *stage = Stage::Reserve;
    let changes = &path
        .nodes
        .get(index)
        .ok_or(Read::Unable(Unable::CorruptHistory))?
        .decoded
        .changes;
    let delivery = prepared_delivery_length(&canonical, changes).map_err(Read::Unable)?;
    meter.delivery(delivery).map_err(Read::Unable)?;
    let mut rows = meter.vector::<Row>(canonical.rows.len()).map_err(Read::Unable)?;
    for item in canonical.rows {
        let mut keys = meter.vector::<KeySet>(item.keys.len()).map_err(Read::Unable)?;
        for set in item.keys {
            keys.push(KeySet(set));
        }
        rows.push(Row { actor: item.actor, keys });
    }
    let mut totals = meter.vector::<TotalRow>(canonical.totals.len()).map_err(Read::Unable)?;
    for item in canonical.totals {
        totals.push(TotalRow {
            target: item.target,
            amount: fold::amount(&item.amount).map_err(|error| Read::Unable(super::retained_failure(error)))?,
        });
    }
    let included_totals = prepared_included_totals(changes, meter).map_err(Read::Unable)?;
    let view = PreparedView {
        resolved_revision: revision_number,
        returned_revision: revision_number,
        resolved_through: through,
        returned_through: through,
        resolved_next: next,
        returned_next: next,
    };
    let view = view.handoff();
    let prepared = Prepared {
        scope,
        interpretation,
        revision: view.returned_revision,
        index: index as u32,
        through: view.returned_through,
        next: view.returned_next,
        word,
        rows,
        totals,
        target_coverage: TargetCoverage::Complete,
        included_totals,
        included_total_coverage: TargetCoverage::Complete,
    };
    Ok(prepared)
}

async fn accepted_path(
    transaction: &StatementTransaction<'_>,
    scope: ScopeId,
    interpretation: pn_oracle_consumer::Interpretation,
    path: &ResolvedPath,
    frontier: i64,
    meter: &mut Meter,
) -> Result<Vec<Binding>, Failure> {
    let mut result = meter.vector::<Binding>(path.len().saturating_sub(1))?;
    for (index, pair) in path.nodes.windows(2).enumerate() {
        let word = pair[1].decoded.word;
        meter.rows(1)?;
        let rows = observed(transaction.query(Statement::MockAcceptanceByWord, &[&scope.0.as_slice(), &word.0.as_slice()]))
            .await
            .map_err(|error| Failure::Unable(unavailable(error)))?;
        if let Some(row) = rows.first() {
            let base: Vec<u8> = row.get(0);
            let established: i64 = row.get(1);
            let base_index: i64 = row.get(2);
            if base.len() != 32 {
                return Err(Failure::Unable(Unable::CorruptHistory));
            }
            if base != pair[0].position.0 {
                continue;
            }
            if established < 1 || base_index != index as i64 || pair[1].decoded.parent != Some(pair[0].position) {
                return Err(Failure::Unable(Unable::CorruptHistory));
            }
            if established <= frontier {
                result.push(Binding {
                    word,
                    base: pn_oracle_consumer::Base {
                        scope,
                        interpretation,
                        position: pair[0].position,
                    },
                    established: Revision(established as u64),
                    index: index as u32,
                });
            }
        }
    }
    Ok(result)
}
