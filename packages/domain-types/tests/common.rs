use pn_document::{__private::pn_cbor_serde::Limits as CodecLimits, FieldError, InstanceLimits, ShapeCause, ShapeKind};
#[cfg(not(debug_assertions))]
use pn_domain_types::ActDocV1;
use pn_domain_types::{ActDoc, ActName, WitnessOpenError, WitnessedActDoc};
use pn_envelope::DeclaredReadError;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::subscriber::Interest;
use tracing::{Event, Level, Metadata, Subscriber};

fn limits() -> InstanceLimits {
    InstanceLimits::new(
        4096,
        8_388_608,
        8_388_608,
        4096,
        8_388_608,
        1_048_576,
        32,
        CodecLimits {
            bytes: 4096,
            items: 128,
            depth: 32,
            scratch: 128,
            work: 1_048_576,
        },
    )
}

fn hex(text: &str) -> Vec<u8> {
    text.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

fn word(text: &str) -> [u8; 32] {
    hex(text).try_into().unwrap()
}

fn fixture() -> serde_json::Value {
    serde_json::from_str(include_str!("common-documents.json")).unwrap()
}

fn act(row: &serde_json::Value) -> ActDoc {
    let words: Vec<_> = row["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| word(value.as_str().unwrap()))
        .collect();
    ActDoc::try_new(words[0], words[1], words[2], words[3], words[4], words[5], words[6], limits()).unwrap()
}

fn witness(row: &serde_json::Value) -> WitnessedActDoc {
    let words: Vec<_> = row["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| word(value.as_str().unwrap()))
        .collect();
    WitnessedActDoc::try_new(ActName::from_bytes(words[0]), words[1], words[2], words[3], limits()).unwrap()
}

/// Literal preimages, generated publications and strict reads agree in both families.
/// ´claim:domain:common-act-canonical´
/// ´test:integration:common-zero-bytes´
#[test]
fn common_zero_bytes() {
    let values = fixture();
    for row in values["cases"].as_array().unwrap() {
        let bytes = hex(row["canonical"].as_str().unwrap());
        let expected = word(row["name"].as_str().unwrap());
        if row["role"] == "act" {
            let doc = act(row);
            assert_eq!(doc.bytes().as_ref(), bytes);
            assert_eq!(doc.name().as_bytes(), &expected);
            let read = ActDoc::read(&bytes, limits()).unwrap();
            assert_eq!(read.bytes().as_ref(), bytes);
        } else {
            let doc = witness(row);
            assert_eq!(doc.bytes().as_ref(), bytes);
            assert_eq!(doc.name().as_bytes(), &expected);
            let read = WitnessedActDoc::read(&bytes, limits()).unwrap();
            assert_eq!(read.bytes().as_ref(), bytes);
        }
    }
}

fn assert_shape(result: &Result<impl Sized, DeclaredReadError>, expected: ShapeCause) {
    match result {
        Err(DeclaredReadError::Fields(FieldError::Shape(cause))) => assert_eq!(*cause, expected),
        _ => panic!("expected one declared body shape refusal"),
    }
}

/// Each malformed neighbour changes one body property after canonical validation.
/// ´claim:domain:common-witness-canonical´
/// ´test:integration:declared-body-refusals´
#[test]
fn declared_body_refusals() {
    let values = fixture();
    let rows = values["cases"].as_array().unwrap();
    for (row, count, is_act) in [(&rows[0], 7_usize, true), (&rows[2], 4_usize, false)] {
        let original = hex(row["canonical"].as_str().unwrap());
        let body = original.len() - (1 + count * 34);
        assert_eq!(original[body], u8::try_from(0x80 + count).unwrap());
        let read = |bytes: &[u8]| {
            if is_act {
                ActDoc::read(bytes, limits()).map(|_| ())
            } else {
                WitnessedActDoc::read(bytes, limits()).map(|_| ())
            }
        };

        let mut fewer = original.clone();
        fewer[body] -= 1;
        fewer.truncate(fewer.len() - 34);
        assert_shape(
            &read(&fewer),
            ShapeCause {
                field: None,
                offset: Some(body),
                kind: ShapeKind::Count,
            },
        );

        if is_act {
            let mut map_body = original.clone();
            map_body[body] = 0xa0;
            map_body.truncate(body + 1);
            assert_shape(
                &read(&map_body),
                ShapeCause {
                    field: None,
                    offset: Some(body),
                    kind: ShapeKind::Type,
                },
            );
        }

        let mut short_word = original.clone();
        short_word[body + 2] = 31;
        short_word.remove(body + 34);
        assert_shape(
            &read(&short_word),
            ShapeCause {
                field: Some(0),
                offset: Some(body + 1),
                kind: ShapeKind::ByteWidth,
            },
        );

        if is_act {
            let mut text_word = original.clone();
            text_word[body + 1] = 0x78;
            text_word[body + 3..body + 35].fill(b'a');
            assert_shape(
                &read(&text_word),
                ShapeCause {
                    field: Some(0),
                    offset: Some(body + 1),
                    kind: ShapeKind::Type,
                },
            );
        }
    }
}

/// Opening compares only the recorded act name with the supplied act.
/// ´test:integration:witness-open´
#[test]
fn witness_open() {
    let values = fixture();
    let rows = values["cases"].as_array().unwrap();
    let act_a = act(&rows[0]);
    let act_b = act(&rows[1]);
    let witness_a = witness(&rows[2]);
    assert_eq!(witness_a.open(&act_a).unwrap().act().name(), act_a.name());
    assert!(matches!(witness_a.open(&act_b), Err(WitnessOpenError::WitnessActName)));
}

type CapturedEvent = (String, Level, BTreeMap<String, String>);

#[derive(Clone)]
struct RefusalCapture {
    level: Level,
    next: Arc<AtomicU64>,
    events: Arc<Mutex<Vec<CapturedEvent>>>,
}

struct RefusalFields(BTreeMap<String, String>);

impl Visit for RefusalFields {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field.name().to_owned(), value.to_owned());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.record_str(field, format!("{value:?}").trim_matches('"'));
    }
}

impl Subscriber for RefusalCapture {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        *metadata.level() <= self.level
    }

    fn register_callsite(&self, metadata: &'static Metadata<'static>) -> Interest {
        if self.enabled(metadata) {
            Interest::always()
        } else {
            Interest::never()
        }
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(self.next.fetch_add(1, Ordering::Relaxed) + 1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn enter(&self, _: &Id) {}
    fn exit(&self, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut fields = RefusalFields(BTreeMap::new());
        event.record(&mut fields);
        self.events.lock().expect("refusal capture lock").push((
            event.metadata().name().to_owned(),
            *event.metadata().level(),
            fields.0,
        ));
    }
}

/// ´test:integration:common-membership-usage-holds´
#[cfg(debug_assertions)]
#[test]
fn common_membership_usage_holds() {
    if std::env::var_os("PN_COMMON_HOLDS_CHILD").is_none() {
        let output = std::process::Command::new(std::env::current_exe().expect("common test executable"))
            .args(["--exact", "common_membership_usage_holds", "--nocapture"])
            .env("PN_COMMON_HOLDS_CHILD", "1")
            .output()
            .expect("isolated membership child");
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        return;
    }
    let capture = RefusalCapture {
        level: Level::DEBUG,
        next: Arc::new(AtomicU64::new(0)),
        events: Arc::new(Mutex::new(Vec::new())),
    };
    let observed = capture.events.clone();
    tracing::subscriber::with_default(capture, || {
        let values = fixture();
        let rows = values["cases"].as_array().expect("fixture cases");
        let act = act(&rows[0]);
        drop(ActDoc::read(act.bytes().as_ref(), limits()).expect("act read"));
        let witness = witness(&rows[2]);
        drop(WitnessedActDoc::read(witness.bytes().as_ref(), limits()).expect("witness read"));
    });
    let events = observed.lock().expect("membership capture");
    let membership: Vec<_> = events
        .iter()
        .filter(|(_, _, fields)| {
            fields
                .get("source_item")
                .is_some_and(|item| item == "assert_envelope_membership")
        })
        .collect();
    assert_eq!(membership.len(), 4);
    for (index, (_, _, fields)) in membership.iter().enumerate() {
        assert_eq!(fields.get("outcome").map(String::as_str), Some("accepted"), "event {index}");
        let values = ["evaluation_work", "evaluation_scratch_bytes", "evaluation_allocation_calls"].map(|name| {
            fields
                .get(name)
                .expect("numeric usage field")
                .parse::<usize>()
                .expect("numeric usage")
        });
        assert!(values.iter().all(|value| *value > 0), "event {index}");
    }
}

/// A contract refusal is a complete, default-visible event; success emits none.
/// ´test:integration:witness-refusal-outcome´
#[test]
fn witness_refusal_outcome() {
    let Some(level) = std::env::var_os("PN_DOMAIN_REFUSAL_CHILD") else {
        for level in ["default", "trace"] {
            let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
                .args(["--exact", "witness_refusal_outcome", "--nocapture"])
                .env("PN_DOMAIN_REFUSAL_CHILD", level)
                .output()
                .expect("isolated observer child");
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        }
        return;
    };
    let level = if level.to_str() == Some("trace") {
        Level::TRACE
    } else {
        Level::INFO
    };
    let capture = RefusalCapture {
        level,
        next: Arc::new(AtomicU64::new(0)),
        events: Arc::new(Mutex::new(Vec::new())),
    };
    let observed = capture.events.clone();
    tracing::subscriber::with_default(capture, || {
        let values = fixture();
        let rows = values["cases"].as_array().expect("fixture cases");
        let act_a = act(&rows[0]);
        let act_b = act(&rows[1]);
        let witness_a = witness(&rows[2]);
        witness_a.open(&act_a).expect("matching association");
        assert!(matches!(witness_a.open(&act_b), Err(WitnessOpenError::WitnessActName)));
    });
    let events = observed.lock().expect("refusal events");
    let refusals: Vec<_> = events
        .iter()
        .filter(|(name, _, _)| name == "inv:identity:document-reference")
        .collect();
    assert_eq!(refusals.len(), 1, "one refused open, no event for success");
    let (_, emitted_level, fields) = refusals[0];
    assert_eq!(*emitted_level, Level::INFO);
    for (name, value) in [
        ("execution_owner", "DOMAIN"),
        ("claim_owner", "PEERNETWORK"),
        ("claim_label", "inv:identity:document-reference"),
        ("source_item", "WitnessedActDoc::open"),
        ("operation", "open"),
        ("event_kind", "completion"),
        ("outcome", "refusal"),
    ] {
        assert_eq!(fields.get(name).map(String::as_str), Some(value), "field {name}");
    }
}

/// The retained name equals a direct backend result over the served bytes.
/// ´test:integration:name-uses-served-bytes´
#[test]
fn name_uses_served_bytes() {
    use pn_hash::{Blake3Hasher, Hasher};
    let values = fixture();
    for row in values["cases"].as_array().unwrap() {
        let mut state = Blake3Hasher::new();
        state.write(&hex(row["canonical"].as_str().unwrap()));
        assert_eq!(state.finish(), word(row["name"].as_str().unwrap()));
        if row["role"] == "act" {
            assert_eq!(act(row).name().as_bytes(), &state.finish());
        } else {
            assert_eq!(witness(row).name().as_bytes(), &state.finish());
        }
    }
}

/// Concurrent demands retain one result and one cell address.
/// ´test:integration:name-cached-once´
#[test]
fn name_cached_once() {
    let values = fixture();
    let doc = std::sync::Arc::new(act(&values["cases"][0]));
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
    std::thread::scope(|scope| {
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let doc = std::sync::Arc::clone(&doc);
                let barrier = std::sync::Arc::clone(&barrier);
                scope.spawn(move || {
                    barrier.wait();
                    assert_eq!(doc.bytes().as_ref(), doc.bytes().as_ref());
                    (std::ptr::from_ref::<ActName>(doc.name()) as usize, *doc.name().as_bytes())
                })
            })
            .collect();
        let mut first = None;
        for thread in threads {
            let (pointer, word) = thread.join().unwrap();
            if let Some(first) = first {
                assert_eq!(pointer, first);
            } else {
                first = Some(pointer);
            }
            assert_eq!(word, *doc.name().as_bytes());
        }
    });
}

/// Release accounting includes exactly the layout it retains, including the name cell.
/// ´test:integration:name-cell-release-layout´
#[cfg(not(debug_assertions))]
#[test]
fn name_cell_release_layout() {
    let values = fixture();
    let row = &values["cases"][0];
    let words: Vec<_> = row["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| word(value.as_str().unwrap()))
        .collect();
    let construct = |limit| {
        ActDocV1::try_new(
            pn_domain_types::CommonCase::Initial,
            words[0],
            words[1],
            words[2],
            words[3],
            words[4],
            words[5],
            words[6],
            InstanceLimits::new(4096, 8_388_608, limit, 4096, 8_388_608, 1_048_576, 32, limits().codec),
        )
    };
    let threshold = (0..4096).find(|&limit| construct(limit).is_ok()).unwrap();
    // The independently measured release layout plus the shared lease owner is
    // exactly the smallest admitted typed reservation.
    assert_eq!(
        threshold.checked_sub(pn_document::__private::shared_owner_size()),
        Some(std::mem::size_of::<ActDocV1>())
    );
    assert!(construct(threshold - 1).is_err());
}

/// A name borrow stays valid across a shorter association borrow.
/// ´test:integration:name-survives-other-borrows´
#[test]
fn name_survives_other_borrows() {
    let values = fixture();
    let rows = values["cases"].as_array().unwrap();
    let act = act(&rows[0]);
    let witness = witness(&rows[2]);
    let name = witness.name();
    {
        let opened = witness.open(&act).unwrap();
        assert_eq!(opened.act().name(), act.name());
    }
    assert_eq!(name.as_bytes(), &word(rows[2]["name"].as_str().unwrap()));
}

/// Act and witness names have distinct role types.
/// ´test:integration:name-roles-are-distinct´
#[test]
fn name_roles_are_distinct() {
    assert_ne!(
        std::any::TypeId::of::<ActName>(),
        std::any::TypeId::of::<pn_domain_types::WitnessedActName>()
    );
}
