//! Disposable service smoke for the development-only mock reading.

use pn_host::{
    Configuration, Session,
    storage::oracle_mock::{MockStore, fixture},
};
use pn_oracle_consumer::{
    Actor, Allowance, Amount, Changes, Interpretation, KeySet, Read, ReadingPort, Revision, Row, ScopeId, SelectionRequest,
    Target, Word, Write,
};
use pn_oracle_mock::Mock;
use std::io::Write as IoWrite;
use std::path::Path;

fn limits() -> Allowance {
    Allowance {
        rows: 1_000_000,
        work: 100_000_000,
        allocation: 100_000_000,
        delivery: 100_000_000,
    }
}

async fn session(root: &Path, runtime: bool) -> Session {
    let suffix = if runtime { "-runtime" } else { "" };
    let bytes = std::fs::read(root.join(format!("oracle-mock-example{suffix}.json"))).unwrap();
    let config = Configuration::acquire(Some("host-secured"), &mut bytes.as_slice()).unwrap();
    Session::connect(config).await.unwrap()
}

fn main() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let root = std::env::var("PN_HOST_TEST_ROOT").unwrap();
            let root = Path::new(&root);
            let scope = ScopeId([21; 32]);
            let interpretation = Interpretation([22; 32]);
            let mut owner = session(root, false).await;
            fixture::bootstrap(&mut owner).await.unwrap();
            fixture::provision_scope(&mut owner, scope, interpretation).await.unwrap();
            let runtime = session(root, true).await;
            let mut mock = Mock::new(MockStore::open(runtime, scope, interpretation).await.unwrap());
            let changes = Changes {
                new_rows: vec![Row {
                    actor: Actor([3; 32]),
                    gross: Amount::from_be_bytes(&[10]).unwrap(),
                    keys: vec![KeySet(vec![Word([4; 32])])],
                }],
                increments: vec![],
                replacements: vec![],
            };
            let appended = mock.append(None, Word([0; 32]), &changes, limits()).await;
            let Write::Success(position) = appended.outcome else {
                panic!("mock origin refused")
            };
            let selected = mock.select(Revision(0), &Target::Position(position), limits()).await;
            assert_eq!(selected.outcome, Write::Success(Revision(1)));
            let reading = mock.selection(SelectionRequest::Current, limits()).await;
            let Read::Ready(reading) = reading.outcome else {
                panic!("mock selection unavailable")
            };
            let report = serde_json::json!({"kind":"oracle-mock-reading",
            "revision": reading.revision.0, "accepted": reading.accepted.len(),
            "target": "position"})
            .to_string();
            std::io::stdout().write_all(report.as_bytes()).unwrap();
            std::io::stdout().write_all(b"\n").unwrap();
        });
}
