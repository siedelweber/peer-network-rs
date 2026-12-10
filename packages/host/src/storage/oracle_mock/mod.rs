//! Closed development-only mock-state storage owner.
//! (´[PEERNETWORK-schema:storage:mock-state]´)

pub(super) mod catalogue;
// Justified: The fixed complete conflict cause remains available without allocating on a refusal.
#[expect(clippy::result_large_err)]
mod codec;
// Justified: The fixed complete conflict cause remains available when normalization fails.
#[expect(clippy::result_large_err, clippy::large_enum_variant)]
mod fold;
mod meter;
// Justified: The fixed complete conflict cause remains available when state construction fails.
#[expect(
    clippy::result_large_err,
    clippy::cast_sign_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::too_many_lines,
    clippy::collapsible_if
)]
mod state;
// Justified: The fixed complete conflict cause remains available when target framing fails.
#[expect(clippy::result_large_err)]
mod target;
// Justified: The fixed complete conflict cause remains available when fixture setup fails.
#[expect(clippy::result_large_err)]
pub mod fixture;
#[cfg(test)]
mod tests;

use super::{Session, Statement, StatementTransaction, StorageError, observed};
use fold::{CanonicalState, Failure};
use meter::Meter;
use pn_oracle_consumer::{
    Changes, Context, InputRefusal, Interpretation, Operation, PositionId, Read, Report, ScopeId, Stage, Unable, Word, Write,
};

fn unavailable(error: StorageError) -> Unable {
    match error {
        StorageError::CorruptHistory | StorageError::SchemaIdentity | StorageError::IndexDefinition => Unable::CorruptHistory,
        _ => Unable::StorageUnavailable,
    }
}

fn write_storage<T>(error: StorageError) -> Write<T> {
    if error == StorageError::CommitUnknown {
        Write::UnknownEffect
    } else {
        Write::Unable(unavailable(error))
    }
}

fn write_failure<T>(error: Failure) -> Write<T> {
    match error {
        Failure::Refused(cause) => Write::Refused(cause),
        Failure::Unable(cause) => Write::Unable(cause),
    }
}

fn observe_write<T: std::fmt::Debug>(outcome: &Write<T>) {
    match outcome {
        Write::Success(_) => tracing::info!(outcome = "success", "return" = ?outcome),
        Write::Refused(_) => tracing::warn!(outcome = "refusal", "return" = ?outcome),
        Write::Unable(_) | Write::UnknownEffect => tracing::error!(outcome = "error", "return" = ?outcome),
    }
}

fn observe_read<T: std::fmt::Debug>(outcome: &Read<T>) {
    match outcome {
        Read::Ready(_) | Read::NoReading => tracing::info!(outcome = "success", "return" = ?outcome),
        Read::Refused(_) => tracing::warn!(outcome = "refusal", "return" = ?outcome),
        Read::Unable(_) => tracing::error!(outcome = "error", "return" = ?outcome),
    }
}

fn read_failure<T>(error: Failure) -> Read<T> {
    match error {
        Failure::Refused(cause) => Read::Refused(cause),
        Failure::Unable(cause) => Read::Unable(cause),
    }
}

fn retained_failure(error: Failure) -> Unable {
    match error {
        Failure::Refused(_) => Unable::CorruptHistory,
        Failure::Unable(cause) => cause,
    }
}

// The admitted position recipe remains positive-only independently of the pure fold.
// (´[PEERNETWORK-def:identity:mock-position]´)
// Justified: The existing fixed input refusal remains inline without allocation.
#[expect(clippy::result_large_err)]
fn admit_position_changes(changes: &fold::CanonicalChanges, meter: &mut Meter) -> Result<(), Failure> {
    for amount in changes
        .new_totals
        .iter()
        .map(|row| row.amount.as_slice())
        .chain(changes.increments.iter().map(|item| item.amount.as_slice()))
    {
        meter.work(1)?;
        if amount == [0] {
            return Err(Failure::Refused(InputRefusal::InvalidAmount));
        }
    }
    Ok(())
}

fn exact_reuse(previous: &[u8], candidate: &[u8]) -> Result<(), Unable> {
    if previous == candidate {
        Ok(())
    } else {
        Err(Unable::CorruptHistory)
    }
}

/// A scoped mock-state handle over one guarded host session.
/// (´def:storage:mock-operations´)
pub struct MockStore {
    session: Session,
    scope: ScopeId,
    interpretation: Interpretation,
    fault: Option<fixture::FaultPoint>,
}

struct PathNode {
    position: PositionId,
    decoded: codec::DecodedPosition,
}

struct ResolvedPath {
    nodes: Vec<PathNode>,
}

impl ResolvedPath {
    fn len(&self) -> usize {
        self.nodes.len()
    }

    fn position(&self, index: usize) -> Option<PositionId> {
        self.nodes.get(index).map(|node| node.position)
    }

    fn word(&self, index: usize) -> Option<Word> {
        self.nodes.get(index).map(|node| node.decoded.word)
    }

    fn fold_through(&self, index: usize, meter: &mut Meter) -> Result<CanonicalState, Unable> {
        let mut state = CanonicalState::default();
        for node in self.nodes.get(..=index).ok_or(Unable::CorruptHistory)? {
            state = fold::apply(&state, &node.decoded.changes, meter).map_err(retained_failure)?;
        }
        Ok(state)
    }
}

// Justified: The fixed complete refusal cause avoids an allocation while resolving a path.
#[expect(clippy::result_large_err)]
async fn resolved_path(
    transaction: &StatementTransaction<'_>,
    scope: ScopeId,
    interpretation: Interpretation,
    tip: PositionId,
    meter: &mut Meter,
) -> Result<ResolvedPath, Failure> {
    let mut current = Some(tip);
    let mut nodes = Vec::new();
    let mut expected_depth = None;
    while let Some(position) = current {
        meter.allocation(131_072)?;
        meter.rows(1)?;
        let rows = observed(transaction.query(Statement::MockPositionById, &[&scope.0.as_slice(), &position.0.as_slice()]))
            .await
            .map_err(|error| Failure::Unable(unavailable(error)))?;
        let [row] = rows.as_slice() else {
            return Err(if nodes.is_empty() {
                Failure::Refused(InputRefusal::UnknownPosition)
            } else {
                Failure::Unable(Unable::CorruptHistory)
            });
        };
        let parent_bytes: Option<Vec<u8>> = row.get(0);
        let depth: i64 = row.get(1);
        let content: Vec<u8> = row.get(2);
        meter.work(u64::try_from(content.len()).map_err(|_| Unable::UsageNotRepresentable)?)?;
        if !(0..=4095).contains(&depth)
            || expected_depth.is_some_and(|value| value != depth)
            || codec::digest(&content) != position
        {
            return Err(Failure::Unable(Unable::CorruptHistory));
        }
        let decoded = codec::decode(&content, scope, interpretation, meter)?;
        let parent = match parent_bytes {
            Some(bytes) => Some(PositionId(bytes.try_into().map_err(|_| Unable::CorruptHistory)?)),
            None => None,
        };
        if decoded.parent != parent || parent.is_none() != (depth == 0) {
            return Err(Failure::Unable(Unable::CorruptHistory));
        }
        if nodes.is_empty() {
            let count = usize::try_from(depth + 1).map_err(|_| Unable::CorruptHistory)?;
            nodes = meter.vector::<PathNode>(count)?;
        }
        nodes.push(PathNode { position, decoded });
        current = parent;
        expected_depth = depth.checked_sub(1);
    }
    nodes.reverse();
    Ok(ResolvedPath { nodes })
}

impl MockStore {
    fn context(&self, operation: Operation) -> Context {
        Context {
            scope: self.scope,
            interpretation: self.interpretation,
            operation,
            revision: None,
            position: None,
            word: None,
            subject: None,
        }
    }

    /// Append or reuse an exact immutable scoped position.
    /// (´[PEERNETWORK-proto:storage:mock-operations]´)
    #[tracing::instrument(
        name = "proto:storage:mock-operations",
        fields(
            execution_owner = "HOST",
            claim_owner = "PEERNETWORK",
            claim_label = "proto:storage:mock-operations",
            source_item = "storage::oracle_mock::MockStore::append",
            asynchronous = true
        ),
        skip(self)
    )]
    pub async fn append(&mut self, parent: Option<PositionId>, word: Word, changes: &Changes) -> Report<Write<PositionId>> {
        let context = Context {
            position: parent,
            word: Some(word),
            ..self.context(Operation::Append)
        };
        let mut meter = Meter::new();
        let mut stage = Stage::Input;
        let result = self.append_inner(parent, word, changes, &mut meter, &mut stage).await;
        let outcome = match result {
            Ok(value) => Write::Success(value),
            Err(error) => error,
        };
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

    // Justified: The complete transaction and its fixed refusal cause remain in one ordered path.
    #[expect(clippy::result_large_err, clippy::too_many_lines)]
    async fn append_inner(
        &mut self,
        parent: Option<PositionId>,
        word: Word,
        changes: &Changes,
        meter: &mut Meter,
        stage: &mut Stage,
    ) -> Result<PositionId, Write<PositionId>> {
        let fault = self.fault.take();
        if fault == Some(fixture::FaultPoint::BeforeSubmission) {
            return Err(Write::Unable(Unable::StorageUnavailable));
        }
        if parent.is_none() && word.0 != [0; 32] {
            return Err(Write::Refused(InputRefusal::InvalidOrigin));
        }
        if parent.is_some() && word.0 == [0; 32] {
            return Err(Write::Refused(InputRefusal::InvalidWord));
        }
        *stage = Stage::Reserve;
        meter.fixed_outcome().map_err(Write::Unable)?;
        *stage = Stage::Normalize;
        let mut normalized = fold::normalize(changes, meter).map_err(write_failure)?;
        *stage = Stage::Scope;
        let transaction = self
            .session
            .client
            .transaction(self.session.store_requests.clone())
            .await
            .map_err(write_storage)?;
        let result = async {
            observed(transaction.batch_execute(Statement::MockLock))
                .await
                .map_err(write_storage)?;
            meter.rows(1).map_err(Write::Unable)?;
            let scope = observed(transaction.query(Statement::MockReadScope, &[&self.scope.0.as_slice()]))
                .await
                .map_err(write_storage)?;
            if scope.len() != 1 {
                return Err(Write::Refused(InputRefusal::UnknownScope));
            }
            *stage = Stage::Resolve;
            let depth = if let Some(position) = parent {
                let path = resolved_path(&transaction, self.scope, self.interpretation, position, meter)
                    .await
                    .map_err(write_failure)?;
                let parent_rows = path.fold_through(path.len() - 1, meter).map_err(Write::Unable)?;
                normalized = fold::remove_noop_replacements(&parent_rows, normalized, meter).map_err(write_failure)?;
                let _result_rows = fold::apply(&parent_rows, &normalized, meter).map_err(write_failure)?;
                i64::try_from(path.len()).map_err(|_| Write::Refused(InputRefusal::BoundExceeded))?
            } else {
                if !normalized.increments.is_empty() || !normalized.replacements.is_empty() {
                    return Err(Write::Refused(InputRefusal::InvalidOrigin));
                }
                let _result_rows = fold::apply(&CanonicalState::default(), &normalized, meter).map_err(write_failure)?;
                0_i64
            };
            if depth > 4095 {
                return Err(Write::Refused(InputRefusal::BoundExceeded));
            }
            *stage = Stage::Evaluate;
            admit_position_changes(&normalized, meter).map_err(write_failure)?;
            let (identity, content) =
                codec::encode(self.scope, self.interpretation, parent, word, &normalized, meter).map_err(write_failure)?;
            meter.rows(1).map_err(Write::Unable)?;
            let existing = observed(transaction.query(
                Statement::MockPositionById,
                &[&self.scope.0.as_slice(), &identity.0.as_slice()],
            ))
            .await
            .map_err(write_storage)?;
            if let Some(row) = existing.first() {
                let prior_parent: Option<Vec<u8>> = row.get(0);
                let prior_depth: i64 = row.get(1);
                let prior_content: Vec<u8> = row.get(2);
                if prior_parent.as_deref() != parent.as_ref().map(|value| value.0.as_slice())
                    || prior_depth != depth
                    || exact_reuse(&prior_content, &content).is_err()
                {
                    return Err(Write::Unable(Unable::CorruptHistory));
                }
            } else {
                *stage = Stage::Establish;
                meter.delivery(32).map_err(Write::Unable)?;
                meter.rows(1).map_err(Write::Unable)?;
                let parent_bytes = parent.as_ref().map(|value| value.0.as_slice());
                let written = observed(transaction.execute(
                    Statement::MockInsertPosition,
                    &[
                        &self.scope.0.as_slice(),
                        &identity.0.as_slice(),
                        &parent_bytes,
                        &depth,
                        &content,
                    ],
                ))
                .await
                .map_err(write_storage)?;
                if written != 1 {
                    return Err(Write::Unable(Unable::CorruptHistory));
                }
            }
            Ok(identity)
        }
        .await;
        if let Err(error) = result {
            return Err(transaction.refuse(error).await);
        }
        if fault == Some(fixture::FaultPoint::AfterInsertBeforeCommit) {
            *stage = Stage::Establish;
            return Err(transaction.refuse(Write::Unable(Unable::StorageUnavailable)).await);
        }
        *stage = Stage::Establish;
        transaction.commit().await.map_err(write_storage)?;
        if fault == Some(fixture::FaultPoint::AfterCommitBeforeDelivery) {
            return Err(Write::UnknownEffect);
        }
        result
    }

    /// Validate the optional catalogue and exact scoped interpretation.
    /// (´[PEERNETWORK-schema:storage:mock-state]´)
    /// # Errors
    /// Refuses a missing or incompatible scope and reports catalogue/transport inability.
    // Justified: The fixed complete refusal cause avoids an allocation during scoped opening.
    #[expect(clippy::result_large_err)]
    #[tracing::instrument(name = "mock-fixture", fields(execution_owner = "HOST"), skip(session))]
    pub async fn open(mut session: Session, scope: ScopeId, interpretation: Interpretation) -> Result<Self, Read<()>> {
        let transaction = session
            .client
            .snapshot(session.store_requests.clone())
            .await
            .map_err(|error| Read::Unable(unavailable(error)))?;
        let result = async {
            let identity = observed(transaction.query(Statement::MockIdentity, &[]))
                .await
                .map_err(|error| Read::Unable(unavailable(error)))?;
            if identity.len() != 1 || identity[0].get::<_, String>(0) != catalogue::IDENTITY {
                return Err(Read::Unable(Unable::CorruptHistory));
            }
            let checked: bool = observed(transaction.query_one(Statement::MockVerifyCatalogue, &[]))
                .await
                .map_err(|error| Read::Unable(unavailable(error)))?
                .get(0);
            if !checked {
                return Err(Read::Unable(Unable::CorruptHistory));
            }
            let rows = observed(transaction.query(Statement::MockReadScope, &[&scope.0.as_slice()]))
                .await
                .map_err(|error| Read::Unable(unavailable(error)))?;
            let [row] = rows.as_slice() else {
                return Err(Read::Refused(InputRefusal::UnknownScope));
            };
            let stored: Vec<u8> = row.get(0);
            let profile: i32 = row.get(1);
            if profile != 1 || stored.len() != 32 {
                return Err(Read::Unable(Unable::CorruptHistory));
            }
            if stored != interpretation.0 {
                return Err(Read::Refused(InputRefusal::IncompatibleInterpretation));
            }
            Ok(())
        }
        .await;
        if let Err(error) = result {
            return Err(transaction.refuse(error).await);
        }
        transaction.commit().await.map_err(|error| Read::Unable(unavailable(error)))?;
        Ok(Self {
            session,
            scope,
            interpretation,
            fault: None,
        })
    }

    #[must_use]
    pub const fn scope(&self) -> ScopeId {
        self.scope
    }

    #[must_use]
    pub const fn interpretation(&self) -> Interpretation {
        self.interpretation
    }
}
