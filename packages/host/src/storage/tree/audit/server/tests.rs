use super::super::{AuditBudget, AuditFailure, AuditMeter, AuditUsage};
use crate::Session;
use crate::storage::tree::server::{ServerTree, tests};
use crate::storage::tree::{MemoryTree, Usage};
use crate::storage::{StorageError, catalogue};

async fn empty_store() -> ServerTree {
    let root = std::env::var_os("PN_HOST_TEST_ROOT").expect("registered PostgreSQL fixture root");
    let mut input =
        std::fs::File::open(std::path::Path::new(&root).join("storage-tree-audit.json")).expect("audit fixture configuration");
    let configuration = crate::Configuration::acquire(Some("host-secured"), &mut input).expect("fixture configuration accepted");
    let mut session = Session::connect(configuration).await.expect("audit fixture connection");
    catalogue::open(&mut session).await.expect("audit catalogue");
    session.client().batch_execute(
        "TRUNCATE pn_epoch_debit_chunks,pn_epoch_result_debits,pn_epoch_debits,pn_epoch_references,pn_epoch_package_chunks,pn_epoch_results,pn_epoch_branches,pn_epoch_scopes,pn_admission_versions,pn_admission_closures,pn_admission_generations,pn_versions,pn_closures"
    ).await.expect("empty audit fixture");
    ServerTree::open(session).await.expect("verified audit tree")
}

async fn refuse_foreign_identities(tree: &mut ServerTree, session: &Session, sufficient: usize) {
    for identity in ["pn-host/effective-history/v0#00000003", &"x".repeat(38)] {
        session
            .client()
            .execute("UPDATE pn_store_identity SET identity=$1", &[&identity])
            .await
            .unwrap();
        let row = session
            .client()
            .query_one(crate::storage::Statement::AuditStoreIdentity.sql(), &[])
            .await
            .unwrap();
        assert_eq!(row.get::<_, i64>(0), 1);
        assert_eq!(row.get::<_, i64>(2), i64::try_from(identity.len()).unwrap());
        assert_eq!(row.get::<_, &str>(1), if identity.len() > 37 { "" } else { identity });
        let mut usage = AuditUsage::default();
        assert!(matches!(
            tree.audit(
                AuditBudget {
                    page_rows: 1,
                    rows: Some(15),
                    allocation_bytes: Some(sufficient),
                    retained_bytes: 0,
                    items: 5
                },
                &mut usage
            )
            .await,
            Err(AuditFailure::Refused {
                error: crate::storage::tree::Error::Storage(StorageError::CorruptHistory),
                ..
            })
        ));
    }
    session
        .client()
        .execute(
            "UPDATE pn_store_identity SET identity=$1",
            &[&"pn-host/effective-history/v0#00000002"],
        )
        .await
        .unwrap();
}

/// Claim: The complete empty server audit admits its stated row, allocation and logical ceilings, while one byte below the first history delivery boundary refuses before FETCH and a fresh invocation succeeds on the same session.
/// ´claim:history:tree-audit-server-limits´
/// ´test:unit:tree-audit-server-limits´
#[test]
fn tree_audit_server_limits() {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(async {
        let mut tree = empty_store().await;
        let root = std::env::var_os("PN_HOST_TEST_ROOT").unwrap();
        let mut file = std::fs::File::open(std::path::Path::new(&root).join("storage-tree-audit.json")).unwrap();
        let config = crate::Configuration::acquire(Some("host-secured"), &mut file).unwrap();
        let mut session = Session::connect(config).await.unwrap();
        let transaction = session.client.snapshot(session.store_requests.clone()).await.unwrap();
        let identity_budget = |allocation_bytes| AuditBudget {
            page_rows: 1,
            rows: Some(1),
            allocation_bytes: Some(allocation_bytes),
            retained_bytes: 0,
            items: 0,
        };
        let mut one_below = AuditMeter::new(identity_budget(66));
        assert!(matches!(
            super::identity(&transaction, &mut one_below).await,
            Err(AuditFailure::Refused {
                error: crate::storage::tree::Error::Storage(StorageError::ReadLimit),
                ..
            })
        ));
        let mut exact = AuditMeter::new(identity_budget(67));
        super::identity(&transaction, &mut exact).await.unwrap();
        assert_eq!(exact.usage().allocation_bytes, 67);
        transaction.commit().await.unwrap();
        let value_size = std::mem::size_of::<pn_interchange::Value>();
        let sufficient = (2194 + 4 * value_size).max(266_593);
        let mut usage = AuditUsage::default();
        tests::reset_fetches();
        let refusal = tree
            .audit(
                AuditBudget {
                    page_rows: 1,
                    rows: Some(15),
                    allocation_bytes: Some(266_592),
                    retained_bytes: 0,
                    items: 5,
                },
                &mut usage,
            )
            .await
            .expect_err("one byte below first history delivery");
        assert!(matches!(
            refusal,
            AuditFailure::Refused {
                error: crate::storage::tree::Error::Storage(StorageError::ReadLimit),
                ..
            }
        ));
        assert_eq!(tests::fetches(), 0);
        let inventory = tree
            .audit(
                AuditBudget {
                    page_rows: 1,
                    rows: Some(15),
                    allocation_bytes: Some(sufficient),
                    retained_bytes: 0,
                    items: 5,
                },
                &mut usage,
            )
            .await
            .expect("fresh complete empty audit");
        assert_eq!(inventory.counts(), (0, 0, 0, 0, 0, 5));
        assert_eq!(usage.rows, 14);
        assert_eq!(usage.allocation_bytes, 2194 + 4 * value_size);
        assert_eq!(usage.allocation_requests, 16);
        assert_eq!(tests::fetches(), 2);
        refuse_foreign_identities(&mut tree, &session, sufficient).await;
    });
}

/// Claim: A server invocation returns the complete logical inventory of the empty, declaration-only two-scope and finite fork fixtures, matching the memory source without treating physical placement as an inventory field.
/// ´claim:history:tree-audit-server-inventory´
/// ´test:unit:tree-audit-server-inventory´
#[test]
fn tree_audit_server_inventory() {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(async {
        let mut tree = empty_store().await;
        let allowance = AuditBudget {
            page_rows: 64,
            rows: Some(1_000_000),
            allocation_bytes: Some(1_000_000_000),
            retained_bytes: 1_000_000_000,
            items: 10_000_000,
        };
        let mut usage = AuditUsage::default();
        let empty = tree.audit(allowance, &mut usage).await.expect("complete empty server audit");
        let expected = MemoryTree::default().audit(allowance, &mut AuditUsage::default()).unwrap();
        assert_eq!(empty.fields(), expected.fields());
        assert_eq!(empty.counts(), expected.counts());
        let first = crate::storage::tree::tests::declared();
        let mut second = crate::storage::tree::tests::declared();
        second.scope.history = "second".to_owned();
        for version in &mut second.versions {
            version.key = "5:6:second1:p1:e1:s1:k".to_owned();
        }
        for closure in &mut second.closures {
            closure.key = "5:6:second1:p1:e1:s1:k".to_owned();
        }
        let mut memory = MemoryTree::default();
        for generation in [&first, &second] {
            memory
                .install_generation(generation, crate::storage::tree::tests::budget(), &mut Usage::default())
                .unwrap();
            assert!(
                tree.install_generation(generation, crate::storage::tree::tests::budget(), &mut Usage::default())
                    .await
                    .unwrap()
            );
        }
        let server = tree
            .audit(allowance, &mut usage)
            .await
            .expect("complete declaration-only server audit");
        let expected = memory.audit(allowance, &mut AuditUsage::default()).unwrap();
        assert_eq!(server.fields(), expected.fields());
        assert_eq!(server.counts(), expected.counts());
        let fork_memory = tests::setup_named(false, "storage-tree-audit.json").await;
        let server = tree.audit(allowance, &mut usage).await.expect("complete fork server audit");
        let expected = fork_memory.audit(allowance, &mut AuditUsage::default()).unwrap();
        assert_eq!(server.fields(), expected.fields());
        assert_eq!(server.counts(), expected.counts());
    });
}

/// Claim: One complete history cursor pass uses only the one-row and sixty-four-row fetch rungs, includes its last row and terminal empty fetch, and leaves the cursor names reusable by a fresh invocation.
/// ´claim:history:tree-audit-server-cursor´
/// ´test:unit:tree-audit-server-cursor´
#[test]
fn tree_audit_server_cursor() {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(async {
        let mut tree = empty_store().await;
        let mut generation = crate::storage::tree::tests::declared();
        generation.versions.clear();
        generation.closures.clear();
        let key = "5:1:h1:p1:e1:s1:k";
        for at in 0..65u64 {
            let edition = format!("v{at:03}");
            generation.versions.push(crate::storage::Version {
                family: crate::storage::Family::Rule,
                key: key.to_owned(),
                edition: edition.clone(),
                announced_at: at,
                opens_at: at + 1,
                payload: None,
            });
            if at < 64 {
                generation.closures.push(crate::storage::tree::Closure {
                    family: crate::storage::Family::Rule,
                    key: key.to_owned(),
                    edition,
                    closes_at: at + 2,
                });
            }
        }
        assert!(
            tree.install_generation(&generation, crate::storage::tree::tests::budget(), &mut Usage::default())
                .await
                .unwrap()
        );
        let mut memory = MemoryTree::default();
        memory
            .install_generation(&generation, crate::storage::tree::tests::budget(), &mut Usage::default())
            .unwrap();
        let allowance = AuditBudget {
            page_rows: 64,
            rows: Some(1_000_000),
            allocation_bytes: Some(1_000_000_000),
            retained_bytes: 1_000_000_000,
            items: 10_000_000,
        };
        let expected = memory.audit(allowance, &mut AuditUsage::default()).unwrap();
        for (page_rows, expected_fetches) in [(1, 131), (64, 5), (64, 5)] {
            tests::reset_fetches();
            let mut usage = AuditUsage::default();
            let inventory = tree.audit(AuditBudget { page_rows, ..allowance }, &mut usage).await.unwrap();
            assert_eq!(inventory.fields(), expected.fields());
            assert_eq!(inventory.counts(), expected.counts());
            assert_eq!(tests::fetches(), expected_fetches);
        }
    });
}

/// Claim: A malformed signed package-chunk ordinal, an unmapped closure and a debit without its introduction each retain the complete referrer key, refuse `CorruptHistory` without inventory, and leave the repaired fixture auditable.
/// ´claim:history:tree-audit-server-location´
/// ´test:unit:tree-audit-server-location´
#[test]
fn tree_audit_server_location() {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(async {
        let mut tree = empty_store().await;
        let memory = tests::setup_named(false, "storage-tree-audit.json").await;
        let (scope, identity) = tests::audit_root();
        let allowance = AuditBudget {
            page_rows: 64,
            rows: Some(1_000_000),
            allocation_bytes: Some(1_000_000_000),
            retained_bytes: 1_000_000_000,
            items: 10_000_000,
        };
        let mut usage = AuditUsage::default();
        let before = tree.audit(allowance, &mut usage).await.unwrap();
        assert_eq!(
            before.fields(),
            memory.audit(allowance, &mut AuditUsage::default()).unwrap().fields()
        );
        tests::audit_negative_chunk(&mut tree, &scope, identity).await;
        let failure = tree
            .audit(allowance, &mut usage)
            .await
            .expect_err("negative original ordinal refuses");
        let AuditFailure::Refused {
            error: crate::storage::tree::Error::Storage(StorageError::CorruptHistory),
            location,
        } = failure
        else {
            panic!("exact corruption class and location: {failure:?}");
        };
        assert_eq!(location.relation(), Some("pn_epoch_package_chunks"));
        assert_eq!(location.key_len(), 3);
        assert_eq!(location.key_text(0), Some(tests::audit_scope(&scope).as_str()));
        assert_eq!(location.key_bytes(1), Some(identity.as_slice()));
        assert_eq!(location.key_integer(2), Some(-1));
        tests::audit_clear_negative_chunk(&mut tree, &scope, identity).await;
        assert_eq!(tree.audit(allowance, &mut usage).await.unwrap().fields(), before.fields());

        let closure = tests::audit_unmapped_closure(&mut tree).await;
        let failure = tree.audit(allowance, &mut usage).await.expect_err("unmapped closure refuses");
        let AuditFailure::Refused {
            error: crate::storage::tree::Error::Storage(StorageError::CorruptHistory),
            location,
        } = failure
        else {
            panic!("unmapped closure class and location: {failure:?}");
        };
        assert_eq!(location.relation(), Some("pn_closures"));
        assert_eq!(location.key_len(), 3);
        assert_eq!(location.key_text(0), Some(closure.0.as_str()));
        assert_eq!(location.key_text(1), Some(closure.1.as_str()));
        assert_eq!(location.key_text(2), Some(closure.2.as_str()));
        tests::audit_clear_unmapped_closure(&mut tree, &closure).await;
        assert_eq!(tree.audit(allowance, &mut usage).await.unwrap().fields(), before.fields());

        let debit = tests::audit_debit_without_introduction(&mut tree).await;
        let failure = tree
            .audit(allowance, &mut usage)
            .await
            .expect_err("unintroduced debit refuses");
        let AuditFailure::Refused {
            error: crate::storage::tree::Error::Storage(StorageError::CorruptHistory),
            location,
        } = failure
        else {
            panic!("unintroduced debit class and location: {failure:?}");
        };
        assert_eq!(location.relation(), Some("pn_epoch_debits"));
        assert_eq!(location.key_len(), 5);
        assert_eq!(location.key_text(0), Some(debit.0.as_str()));
        assert_eq!(location.key_bytes(1), Some(debit.1.as_slice()));
        assert_eq!(location.key_text(2), Some(debit.2.as_str()));
        assert_eq!(location.key_text(3), Some(debit.3.as_str()));
        assert_eq!(location.key_text(4), Some(debit.4.as_str()));
        tests::audit_clear_debit_without_introduction(&mut tree, &debit).await;
        assert_eq!(tree.audit(allowance, &mut usage).await.unwrap().fields(), before.fields());
    });
}

/// Claim: An empty package chunk and an empty vintage chunk, each appended with a matching header count after the chunk-length constraint is dropped, refuse `CorruptHistory` at the chunk's complete key without inventory, and the repaired fixture audits unchanged.
/// ´claim:history:tree-audit-server-chunk-bound´
/// ´test:unit:tree-audit-server-chunk-bound´
#[test]
fn tree_audit_server_chunk_bound() {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(async {
        let mut tree = empty_store().await;
        let memory = tests::setup_named(false, "storage-tree-audit.json").await;
        let (scope, identity) = tests::audit_root();
        let allowance = AuditBudget {
            page_rows: 64,
            rows: Some(1_000_000),
            allocation_bytes: Some(1_000_000_000),
            retained_bytes: 1_000_000_000,
            items: 10_000_000,
        };
        let mut usage = AuditUsage::default();
        let before = tree.audit(allowance, &mut usage).await.unwrap();
        assert_eq!(
            before.fields(),
            memory.audit(allowance, &mut AuditUsage::default()).unwrap().fields()
        );

        let ordinal = tests::audit_empty_chunk(&mut tree, &scope, identity).await;
        let failure = tree
            .audit(allowance, &mut usage)
            .await
            .expect_err("empty package chunk refuses");
        let AuditFailure::Refused {
            error: crate::storage::tree::Error::Storage(StorageError::CorruptHistory),
            location,
        } = failure
        else {
            panic!("empty package chunk class and location: {failure:?}");
        };
        assert_eq!(location.relation(), Some("pn_epoch_package_chunks"));
        assert_eq!(location.key_len(), 3);
        assert_eq!(location.key_text(0), Some(tests::audit_scope(&scope).as_str()));
        assert_eq!(location.key_bytes(1), Some(identity.as_slice()));
        assert_eq!(location.key_integer(2), Some(i128::from(ordinal)));
        tests::audit_clear_empty_chunk(&mut tree, &scope, identity, ordinal).await;
        assert_eq!(tree.audit(allowance, &mut usage).await.unwrap().fields(), before.fields());

        let chunk = tests::audit_empty_vintage_chunk(&mut tree).await;
        let failure = tree
            .audit(allowance, &mut usage)
            .await
            .expect_err("empty vintage chunk refuses");
        let AuditFailure::Refused {
            error: crate::storage::tree::Error::Storage(StorageError::CorruptHistory),
            location,
        } = failure
        else {
            panic!("empty vintage chunk class and location: {failure:?}");
        };
        assert_eq!(location.relation(), Some("pn_epoch_debit_chunks"));
        assert_eq!(location.key_len(), 6);
        assert_eq!(location.key_text(0), Some(chunk.0.as_str()));
        assert_eq!(location.key_bytes(1), Some(chunk.1.as_slice()));
        assert_eq!(location.key_text(2), Some(chunk.2.as_str()));
        assert_eq!(location.key_text(3), Some(chunk.3.as_str()));
        assert_eq!(location.key_text(4), Some(chunk.4.as_str()));
        assert_eq!(location.key_integer(5), Some(i128::from(chunk.5)));
        tests::audit_clear_empty_vintage_chunk(&mut tree, &chunk).await;
        assert_eq!(tree.audit(allowance, &mut usage).await.unwrap().fields(), before.fields());
    });
}
