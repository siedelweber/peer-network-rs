//! Owner-only disposable catalogue and scope setup.
//! (´[PEERNETWORK-schema:storage:mock-state]´)

use super::{MockStore, Session, Statement, StorageError, catalogue, observed};
use pn_oracle_consumer::{InputRefusal, Interpretation, Read, ScopeId};

/// Create the optional catalogue only in an empty slot, or check it without repair.
/// (´[PEERNETWORK-schema:storage:mock-state]´)
/// # Errors
/// Refuses any occupied partial or mismatched catalogue.
#[tracing::instrument(name = "mock-fixture", fields(execution_owner = "HOST"), skip(session))]
pub async fn bootstrap(session: &mut Session) -> Result<(), StorageError> {
    let transaction = session.client.transaction(session.store_requests.clone()).await?;
    let result = async {
        observed(transaction.query(Statement::BootstrapLock, &[])).await?;
        let row = observed(transaction.query_one(Statement::MockTablesState, &[])).await?;
        let present: [bool; 5] = [row.get(0), row.get(1), row.get(2), row.get(3), row.get(4)];
        if present.iter().any(|value| *value) && !present.iter().all(|value| *value) {
            return Err(StorageError::SchemaIdentity);
        }
        if !present[0] {
            observed(transaction.batch_execute(Statement::MockCreate)).await?;
            observed(transaction.batch_execute(Statement::MockGrantRuntime)).await?;
        }
        let identity = observed(transaction.query(Statement::MockIdentity, &[])).await?;
        if identity.len() != 1 {
            return Err(StorageError::SchemaIdentity);
        }
        catalogue::admit_identity(&identity[0].get::<_, String>(0))?;
        let checked: bool = observed(transaction.query_one(Statement::MockVerifyCatalogue, &[]))
            .await?
            .get(0);
        if !checked {
            return Err(StorageError::IndexDefinition);
        }
        Ok(())
    }
    .await;
    if let Err(error) = result {
        return Err(transaction.refuse(error).await);
    }
    transaction.commit().await
}

/// Provision one scoped, empty revision under the dedicated writer lock.
/// (´[PEERNETWORK-proto:storage:mock-operations]´)
/// # Errors
/// Refuses an incompatible established scope and reports storage inability.
#[tracing::instrument(name = "mock-fixture", fields(execution_owner = "HOST"), skip(session))]
pub async fn provision_scope(session: &mut Session, scope: ScopeId, interpretation: Interpretation) -> Result<(), Read<()>> {
    let transaction = session
        .client
        .transaction(session.store_requests.clone())
        .await
        .map_err(|error| Read::Unable(super::unavailable(error)))?;
    let result = async {
        observed(transaction.batch_execute(Statement::MockLock))
            .await
            .map_err(|error| Read::Unable(super::unavailable(error)))?;
        let rows = observed(transaction.query(Statement::MockReadScope, &[&scope.0.as_slice()]))
            .await
            .map_err(|error| Read::Unable(super::unavailable(error)))?;
        if let Some(row) = rows.first() {
            let stored: Vec<u8> = row.get(0);
            if stored != interpretation.0 {
                return Err(Read::Refused(InputRefusal::IncompatibleInterpretation));
            }
        } else {
            observed(transaction.execute(
                Statement::MockInsertScope,
                &[&scope.0.as_slice(), &interpretation.0.as_slice()],
            ))
            .await
            .map_err(|error| Read::Unable(super::unavailable(error)))?;
            let zero = 0_i64;
            let absent: Option<i64> = None;
            let empty = [0_u8];
            observed(transaction.execute(
                Statement::MockInsertRevision,
                &[&scope.0.as_slice(), &zero, &absent, &zero, &empty.as_slice()],
            ))
            .await
            .map_err(|error| Read::Unable(super::unavailable(error)))?;
        }
        Ok(())
    }
    .await;
    if let Err(error) = result {
        return Err(transaction.refuse(error).await);
    }
    transaction
        .commit()
        .await
        .map_err(|error| Read::Unable(super::unavailable(error)))
}

/// A closed fixture-only catalogue fault.
/// (´[PEERNETWORK-schema:storage:mock-state]´)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    MissingRelation,
    WrongColumn,
    MissingConstraint,
    WrongIdentity,
    SupersededIdentity,
    UnequalMagic,
    ExtraRuntimeGrant,
    ColumnRuntimeGrant,
}

/// Apply one closed owner-only catalogue change in a disposable database.
/// (´[PEERNETWORK-schema:storage:mock-state]´)
/// # Errors
/// Reports fixture storage failure without repairing any catalogue row.
#[tracing::instrument(name = "mock-fixture", fields(execution_owner = "HOST"), skip(session))]
pub async fn damage(session: &mut Session, fault: Fault) -> Result<(), StorageError> {
    let statement = match fault {
        Fault::MissingRelation => Statement::MockDamageMissingRelation,
        Fault::WrongColumn => Statement::MockDamageWrongColumn,
        Fault::MissingConstraint => Statement::MockDamageMissingConstraint,
        Fault::WrongIdentity => Statement::MockDamageWrongIdentity,
        Fault::SupersededIdentity => Statement::MockDamageSupersededIdentity,
        Fault::UnequalMagic => Statement::MockDamageUnequalMagic,
        Fault::ExtraRuntimeGrant => Statement::MockDamageExtraRuntimeGrant,
        Fault::ColumnRuntimeGrant => Statement::MockDamageColumnRuntimeGrant,
    };
    let transaction = session.client.transaction(session.store_requests.clone()).await?;
    if let Err(error) = observed(transaction.batch_execute(statement)).await {
        return Err(transaction.refuse(error).await);
    }
    transaction.commit().await
}

/// Install an owner-only host row used to prove that the mock runtime cannot read it.
/// (´[PEERNETWORK-schema:storage:mock-state]´)
/// # Errors
/// Reports a disposable fixture setup failure.
#[tracing::instrument(name = "mock-fixture", fields(execution_owner = "HOST"), skip(session))]
pub async fn host_row_probe(session: &mut Session) -> Result<(), StorageError> {
    let transaction = session.client.transaction(session.store_requests.clone()).await?;
    if let Err(error) = observed(transaction.batch_execute(Statement::MockCreateHostProbe)).await {
        return Err(transaction.refuse(error).await);
    }
    transaction.commit().await
}

/// Try the three forbidden actions through the guarded runtime statement owner.
/// (´[PEERNETWORK-schema:storage:mock-state]´)
/// # Errors
/// Reports an inability to open a fixture transaction; the three returned results are the attempted actions.
#[tracing::instrument(name = "mock-fixture", fields(execution_owner = "HOST"), skip(sessions))]
pub async fn forbidden_actions(sessions: [&mut Session; 3]) -> Result<[Result<(), StorageError>; 3], StorageError> {
    let mut answers = [Ok(()); 3];
    for ((answer, session), statement) in answers.iter_mut().zip(sessions).zip([
        Statement::MockProbeUpdate,
        Statement::MockProbeDelete,
        Statement::MockProbeHostRow,
    ]) {
        let transaction = session.client.transaction(session.store_requests.clone()).await?;
        let attempt = observed(transaction.batch_execute(statement)).await;
        *answer = match attempt {
            Ok(()) => transaction.commit().await,
            Err(error) => Err(transaction.refuse(error).await),
        };
    }
    Ok(answers)
}

/// A one-shot fixture-only completion boundary, never a semantic mock input.
/// (´[PEERNETWORK-proto:storage:mock-operations]´)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultPoint {
    BeforeSubmission,
    AfterInsertBeforeCommit,
    AfterCommitBeforeDelivery,
    ReadEnd,
}

/// Arm one closed boundary before putting the handle into the public facade.
#[must_use]
#[tracing::instrument(name = "mock-fixture", fields(execution_owner = "HOST"), skip(store))]
pub fn with_fault(mut store: MockStore, point: FaultPoint) -> MockStore {
    store.fault = Some(point);
    store
}
