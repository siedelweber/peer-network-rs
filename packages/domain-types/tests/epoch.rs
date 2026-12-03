#[path = "support/family.rs"]
mod family;
#[path = "support/observe.rs"]
mod observe_support;

use family::{fixture, hex, limits, pairs, row, word};
use pn_domain_types::{ActDoc, ActName, ActsDoc, ActsName, EpochDoc, EpochOpenError, FrameDoc, FrameName, WitnessedActDoc};
use pn_envelope::{DeclaredReadError, PairFault, Version};
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};
use tracing::Level;

fn act(row: &serde_json::Value) -> ActDoc {
    let words: Vec<_> = row["members"]
        .as_array()
        .expect("members")
        .iter()
        .map(|value| word(value.as_str().expect("word")))
        .collect();
    ActDoc::try_new(words[0], words[1], words[2], words[3], words[4], words[5], words[6], limits()).expect("act")
}
fn witness(row: &serde_json::Value) -> WitnessedActDoc {
    let words: Vec<_> = row["members"]
        .as_array()
        .expect("members")
        .iter()
        .map(|value| word(value.as_str().expect("word")))
        .collect();
    WitnessedActDoc::try_new(ActName::from_bytes(words[0]), words[1], words[2], words[3], limits()).expect("witness")
}

/// Literal two-reference bytes, including both neighboring wrong references.
/// ´claim:domain:common-epoch-canonical´
/// ´test:integration:epoch-zero-bytes´
#[test]
fn epoch_zero_bytes() {
    let values = fixture();
    for label in ["epoch-a", "epoch-wrong-acts", "epoch-wrong-frame"] {
        let expected = row(&values, label);
        let bytes = hex(expected["canonical"].as_str().expect("canonical"));
        assert_eq!(bytes.len(), 106);
        let members = expected["members"].as_array().expect("members");
        let doc = EpochDoc::try_new(
            pn_domain_types::ActsName::from_bytes(word(members[0].as_str().expect("acts"))),
            pn_domain_types::FrameName::from_bytes(word(members[1].as_str().expect("frame"))),
            limits(),
        )
        .expect("construct");
        assert_eq!(doc.bytes().as_ref(), bytes);
        assert_eq!(EpochDoc::read(&bytes, limits()).expect("read").bytes().as_ref(), bytes);
    }
}

fn with_subjects(f: impl FnOnce(&EpochDoc, &pn_domain_types::Acts<'_, '_>, &FrameDoc)) {
    let values = fixture();
    let a = act(row(&values, "act-a"));
    let b = act(row(&values, "act-b"));
    let wa = witness(row(&values, "witness-a"));
    let wb = witness(row(&values, "witness-b"));
    let opened = [wa.open(&a).expect("first"), wb.open(&b).expect("second")];
    let acts = ActsDoc::try_new(pairs(row(&values, "acts-two")), limits()).expect("acts");
    let opened_acts = acts.open(&opened).expect("association");
    let frame = FrameDoc::try_new(pairs(row(&values, "frame-two")), limits()).expect("frame");
    let epoch = EpochDoc::try_new(*acts.name(), *frame.name(), limits()).expect("epoch");
    f(&epoch, &opened_acts, &frame);
}

/// The first reference is checked before the second; the successful view retains both.
/// ´claim:domain:epoch-association´
/// ´test:integration:epoch-open-order´
#[test]
fn epoch_open_order() {
    let Some(level) = std::env::var_os("PN_EPOCH_REFUSAL_CHILD") else {
        for level in ["default", "trace"] {
            let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
                .args(["--exact", "epoch_open_order", "--nocapture"])
                .env("PN_EPOCH_REFUSAL_CHILD", level)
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
    with_subjects(|epoch, acts, frame| {
        assert_eq!(epoch.open(acts, frame).expect("match").acts().doc().name(), acts.doc().name());
        let values = fixture();
        let wrong = EpochDoc::read(
            &hex(row(&values, "epoch-wrong-acts")["canonical"].as_str().expect("canonical")),
            limits(),
        )
        .expect("wrong acts doc");
        let capture = observe_support::RefusalCapture {
            level,
            next: Arc::new(AtomicU64::new(0)),
            events: Arc::new(Mutex::new(Vec::new())),
        };
        let events = Arc::clone(&capture.events);
        tracing::subscriber::with_default(capture, || {
            assert_eq!(wrong.open(acts, frame).unwrap_err(), EpochOpenError::ActsName);
        });
        let events = events.lock().expect("events");
        let refusals: Vec<_> = events
            .iter()
            .filter(|(name, _, _)| name == "inv:identity:document-reference")
            .collect();
        assert_eq!(refusals.len(), 1);
        let (_, emitted_level, fields) = refusals[0];
        assert_eq!(*emitted_level, Level::INFO);
        for (name, value) in [
            ("execution_owner", "DOMAIN"),
            ("claim_owner", "PEERNETWORK"),
            ("claim_label", "inv:identity:document-reference"),
            ("source_item", "EpochDoc::open"),
            ("operation", "epoch-open"),
            ("event_kind", "completion"),
            ("outcome", "refusal"),
        ] {
            assert_eq!(fields.get(name).map(String::as_str), Some(value), "field {name}");
        }
        drop(events);
        let both_wrong = EpochDoc::try_new(ActsName::from_bytes([0; 32]), FrameName::from_bytes([0; 32]), limits())
            .expect("two mismatched references");
        assert_eq!(both_wrong.open(acts, frame).unwrap_err(), EpochOpenError::ActsName);
    });
}

/// The second reference cannot lend amounts from a different frame.
/// ´claim:domain:frame-document-epoch-reference´
/// ´test:integration:epoch-frame-reference´
#[test]
fn epoch_frame_reference() {
    with_subjects(|epoch, acts, frame| {
        let values = fixture();
        let wrong = EpochDoc::read(
            &hex(row(&values, "epoch-wrong-frame")["canonical"].as_str().expect("canonical")),
            limits(),
        )
        .expect("wrong frame doc");
        assert_eq!(wrong.open(acts, frame).unwrap_err(), EpochOpenError::FrameName);
        assert_eq!(epoch.open(acts, frame).expect("match").frame().entries(), frame.entries());
    });
}

/// ´test:integration:epoch-body-refusals´
#[test]
fn epoch_body_refusals() {
    let values = fixture();
    let bytes = hex(row(&values, "epoch-a")["canonical"].as_str().expect("canonical"));
    let mut count_one = bytes.clone();
    count_one[37] = 0x81;
    count_one.truncate(72);
    assert!(matches!(
        EpochDoc::read(&count_one, limits()),
        Err(DeclaredReadError::Fields(_))
    ));
    let mut short_word = bytes.clone();
    short_word[39] = 31;
    short_word.remove(71);
    assert!(matches!(
        EpochDoc::read(&short_word, limits()),
        Err(DeclaredReadError::Fields(_))
    ));
    let mut nonpreferred = bytes.clone();
    nonpreferred.splice(0..1, [0xb8, 0x03]);
    assert!(matches!(
        EpochDoc::read(&nonpreferred, limits()),
        Err(DeclaredReadError::Canonical(_))
    ));
    let stamp = bytes.windows(5).position(|w| w == [0x01, 0x83, 0, 0, 0]).expect("stamp");
    let mut pre_v1_patch = bytes.clone();
    pre_v1_patch[stamp + 4] = 1;
    assert!(matches!(
        EpochDoc::read(&pre_v1_patch, limits()),
        Err(DeclaredReadError::Pair(PairFault::Major))
    ));
    let mut major_one_patch = pre_v1_patch;
    major_one_patch[stamp + 2] = 1;
    assert!(matches!(EpochDoc::read(&major_one_patch, limits()),
        Err(DeclaredReadError::Patch(version)) if version == Version::new(1, 0, 1)));
}
