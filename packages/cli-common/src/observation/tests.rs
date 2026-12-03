#[track_caller]
fn receive<T>(receiver: &mpsc::Receiver<T>, event: &str) -> T {
    let caller = std::panic::Location::caller();
    receiver.recv_timeout(Duration::from_secs(600)).unwrap_or_else(|error| {
        panic!("HANG awaiting observation test event {event}; caller={caller}; last state={error}");
    })
}

use super::*;
use std::ffi::OsString;

fn stored_artifact(root: &std::path::Path, artifact: &Value) -> std::path::PathBuf {
    let relative = std::path::Path::new(artifact["path"].as_str().unwrap());
    assert!(!relative.is_absolute());
    root.join(relative)
}

/// Runs `test` as the only test of a child process and returns whether the caller is that child.
/// A span callsite first registered by a thread without a subscriber, while another thread's scoped subscriber is the only dispatcher, caches no interest for the whole process, so a sibling test can hide a shared product span from this witness.
/// The parent passes only when the child succeeds having run exactly one test.
pub(crate) fn isolated_span_witness(test: &str) -> bool {
    if std::env::var_os("PN_CLI_SPAN_WITNESS_CHILD").is_some() {
        return true;
    }
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env("PN_CLI_SPAN_WITNESS_CHILD", "1")
        .output()
        .unwrap();
    assert!(child.status.success(), "isolated span witness: {child:?}");
    assert!(
        String::from_utf8_lossy(&child.stdout).contains("running 1 test"),
        "isolated test was not selected: {child:?}"
    );
    false
}

#[derive(clap::Parser)]
#[command(name = "environment-fixture")]
struct EnvironmentFixtureArgs {
    #[command(flatten)]
    environment: crate::EnvironmentArgs,
}

impl crate::EnvironmentOption for EnvironmentFixtureArgs {
    fn environment_args(&self) -> &crate::EnvironmentArgs {
        &self.environment
    }
}

/// A successful shared parse fixes one process selection; a later completion returns that same decision.
/// ´test:unit:environment-selection-lifecycle´
#[test]
fn environment_selection_lifecycle() {
    if !isolated_span_witness("observation::tests::environment_selection_lifecycle") {
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "observation::tests::environment_selection_lifecycle",
                "--nocapture",
            ])
            .env("PN_CLI_SPAN_WITNESS_CHILD", "1")
            .env("PN_CLI_ENV_DENIED_CHILD", "1")
            .output()
            .unwrap();
        assert!(child.status.success(), "denied selection witness: {child:?}");
        return;
    }
    if std::env::var_os("PN_CLI_ENV_DENIED_CHILD").is_some() {
        let shared = [OsString::from("environment-fixture")];
        let token = crate::EnvironmentParse { _private: () };
        let (_, selected, arguments) = token
            .parse::<EnvironmentFixtureArgs>(
                EnvironmentSelection::denied().value(shared.to_vec()),
                &EnvironmentSelection::denied().value(shared.to_vec()),
            )
            .unwrap();
        assert_eq!(serde_json::to_value(arguments).unwrap(), ENVIRONMENT_WITHHELD);
        assert_eq!(
            serde_json::to_value(selected.value("host-path")).unwrap(),
            ENVIRONMENT_WITHHELD
        );
        return;
    }
    let (observation, _, capture) = fixture();
    observation.emit(json!({"kind":"fixture", "environment":process_environment_selection().value("host-path")}));
    let token = crate::EnvironmentParse { _private: () };
    let shared = ["environment-fixture", "--log-environment-context"]
        .into_iter()
        .map(OsString::from)
        .collect::<Vec<_>>();
    let (_, selected, arguments) = token
        .parse::<EnvironmentFixtureArgs>(
            EnvironmentSelection::denied().value(shared.clone()),
            &EnvironmentSelection::denied().value(shared),
        )
        .unwrap();
    assert_eq!(
        serde_json::to_value(arguments).unwrap(),
        json!([b"environment-fixture".to_vec(), b"--log-environment-context".to_vec()])
    );
    let second_shared = vec![OsString::from("environment-fixture")];
    let (_, second, _) = crate::EnvironmentParse { _private: () }
        .parse::<EnvironmentFixtureArgs>(
            EnvironmentSelection::denied().value(second_shared.clone()),
            &EnvironmentSelection::denied().value(second_shared),
        )
        .unwrap();
    observation.emit(json!({"kind":"fixture", "environment":selected.value("host-path")}));
    let rows = records(&observation, &capture);
    let emitted: Vec<_> = rows.iter().filter(|row| row["kind"] == "fixture").collect();
    assert_eq!(emitted.len(), 2);
    assert_eq!(emitted[0]["environment"], ENVIRONMENT_WITHHELD);
    assert_eq!(emitted[0]["process_id"], ENVIRONMENT_WITHHELD);
    assert_eq!(emitted[1]["environment"], "host-path");
    assert_eq!(emitted[1]["process_id"], std::process::id());
    assert_eq!(serde_json::to_value(second.value("host-path")).unwrap(), "host-path");
}

#[tracing::instrument(
    name = "rule:observe:spans",
    ret,
    fields(
        execution_owner = "CLICOMMON",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "environment_capture_fixture"
    )
)]
fn environment_capture_fixture(value: EnvironmentValue<&'static str>) -> EnvironmentValue<&'static str> {
    tracing::info!(field = ?value, "environment carrier capture");
    value
}

/// Claim: Generic span arguments, returns and events use the carrier's guarded Debug, while JSON follows the same decision and unrelated public fields remain whole.
/// ´claim:cli:environment-carrier-generic-capture´
/// ´test:unit:environment-generic-capture´
#[test]
fn environment_generic_capture() {
    if !isolated_span_witness("observation::tests::environment_generic_capture") {
        return;
    }
    let (observation, _, capture) = fixture();
    with_fixture_subscriber(&observation, || {
        let denied = environment_capture_fixture(EnvironmentSelection::denied().value("planted-environment"));
        observation.emit(json!({"kind":"fixture", "field":denied, "domain":"public-domain", "exchange":17}));
        let selected = EnvironmentSelection::allowed_for_test();
        observation.emit(json!({"kind":"allowed-token"}));
        let allowed = environment_capture_fixture(selected.value("planted-environment"));
        observation.emit(json!({"kind":"fixture", "field":allowed}));
    });
    let rows = records(&observation, &capture);
    let fixture_rows: Vec<_> = rows.iter().filter(|row| row["kind"] == "fixture").collect();
    assert_eq!(fixture_rows.len(), 2);
    assert_eq!(fixture_rows[0]["field"], ENVIRONMENT_WITHHELD);
    assert_eq!(fixture_rows[0]["domain"], "public-domain");
    assert_eq!(fixture_rows[0]["exchange"], 17);
    assert_eq!(fixture_rows[1]["field"], "planted-environment");
    let allowed_at = rows.iter().position(|row| row["kind"] == "allowed-token").unwrap();
    let denied_rows: Vec<_> = rows[..allowed_at].iter().filter(|row| row["kind"] == "trace").collect();
    assert!(denied_rows.len() >= 2, "denied argument and return must be captured");
    assert!(denied_rows.iter().all(|row| !row.to_string().contains("planted-environment")));
    assert!(
        denied_rows
            .iter()
            .any(|row| row["spans"][0]["fields"]["value"]["content"]["data"] == ENVIRONMENT_WITHHELD)
    );
    assert!(
        denied_rows
            .iter()
            .any(|row| row["fields"]["field"]["content"]["data"] == ENVIRONMENT_WITHHELD)
    );
    assert!(
        denied_rows
            .iter()
            .any(|row| row["fields"]["return"]["content"]["data"] == ENVIRONMENT_WITHHELD)
    );
    assert!(
        rows[allowed_at..]
            .iter()
            .any(|row| row.to_string().contains("planted-environment"))
    );
}

/// Claim: Both kinds check disable spelling first; valid debug disable is refused, while only release retains the silent level conflict.
/// ´claim:cli:build-kind-mode-admission´
/// ´test:unit:build-kind-mode-admission´
#[test]
fn build_kind_mode_admission() {
    use std::ffi::OsStr;
    let setting = |disable: Option<&str>, level: Option<&str>, kind| {
        EmissionPolicy::select(disable.map(OsStr::new), level.map(OsStr::new), kind)
    };
    for kind in [BuildKind::Release, BuildKind::Debug] {
        assert_eq!(setting(None, None, kind), Ok(EmissionPolicy::Default));
        for (word, selected) in [
            ("error", EmissionPolicy::Error),
            ("default", EmissionPolicy::Default),
            ("trace", EmissionPolicy::Trace),
        ] {
            assert_eq!(setting(None, Some(word), kind), Ok(selected));
        }
        for invalid in ["", "off", "TRACE", "0"] {
            assert_eq!(
                setting(None, Some(invalid), kind),
                Err(EmissionConfigurationError::UnknownLevel)
            );
        }
        for invalid in ["", "0", "false", "true", " 1 "] {
            assert_eq!(
                setting(Some(invalid), None, kind),
                Err(EmissionConfigurationError::InvalidDisable)
            );
        }
        assert_eq!(
            setting(Some("invalid"), Some("invalid"), kind),
            Err(EmissionConfigurationError::InvalidDisable)
        );
        for level in ["default", "invalid"] {
            let expected = if kind == BuildKind::Release {
                EmissionConfigurationError::ConflictingInputs
            } else {
                EmissionConfigurationError::DebugCannotDisable
            };
            assert_eq!(setting(Some("1"), Some(level), kind), Err(expected));
        }
    }
    assert_eq!(setting(Some("1"), None, BuildKind::Release), Ok(EmissionPolicy::Off));
    assert_eq!(
        setting(Some("1"), None, BuildKind::Debug),
        Err(EmissionConfigurationError::DebugCannotDisable)
    );
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let invalid = OsStr::from_bytes(&[255]);
        assert_eq!(
            EmissionPolicy::select(Some(invalid), None, BuildKind::Release),
            Err(EmissionConfigurationError::NonUtf8Disable)
        );
        assert_eq!(
            EmissionPolicy::select(None, Some(invalid), BuildKind::Release),
            Err(EmissionConfigurationError::NonUtf8Level)
        );
        assert_eq!(
            EmissionPolicy::select(Some(invalid), Some(invalid), BuildKind::Release),
            Err(EmissionConfigurationError::NonUtf8Disable)
        );
    }
}

/// Claim: Valid release off skips the delivery initializer and closing publication, while enabled selection invokes it.
/// ´claim:cli:disabled-bootstrap-skips-delivery´
/// ´test:unit:disabled-bootstrap-skips-delivery´
#[test]
fn disabled_bootstrap_skips_delivery() {
    let mut calls = 0;
    let guard = install_selected(EmissionPolicy::Off, || {
        calls += 1;
        Ok(BootstrapGuard(None))
    })
    .unwrap();
    assert_eq!(calls, 0);
    assert!(guard.0.is_none());
    drop(guard);
    let _enabled = install_selected(EmissionPolicy::Default, || {
        calls += 1;
        Ok(BootstrapGuard(None))
    })
    .unwrap();
    assert_eq!(calls, 1);
    let mut installed = OriginInstallation::from_guard(BootstrapGuard(None), json!({"command":"fixture"}));
    assert!(installed.take_root().is_ok());
    assert!(matches!(installed.take_root(), Err(RootAlreadyTaken)));
}

/// Claim: Error filtering delivers terminal errors alone while keeping operation accounting, and default still delivers recovery warnings and summaries.
/// ´claim:cli:error-emission-is-terminal-only´
/// ´test:unit:error-emission-is-terminal-only´
#[test]
fn error_emission_is_terminal_only() {
    for error_only in [true, false] {
        let (mut observation, _clock, capture) = fixture();
        observation.error_only = error_only;
        let subscriber = tracing_subscriber::registry().with(AccountingLayer(observation.clone(), None));
        tracing::subscriber::with_default(subscriber, || {
            let operation = observation.operation(OperationKind::Command, json!({"public":"fixture"}));
            tracing::warn!("recovered condition");
            tracing::error!("terminal failure");
            operation.finish(Outcome::Error, json!({"error":"fixture"}));
        });
        observation.summarize();
        if !error_only {
            observation.final_status();
        }
        let rows = records(&observation, &capture);
        let levels: Vec<_> = rows
            .iter()
            .filter_map(|row| row.get("level").and_then(Value::as_str))
            .collect();
        assert!(levels.contains(&"ERROR"));
        if error_only {
            assert!(!levels.contains(&"WARN"));
            assert!(!rows.iter().any(|row| matches!(
                row["kind"].as_str(),
                Some("metering" | "metric_summary" | "observation_status")
            )));
        } else {
            assert!(levels.contains(&"WARN"));
            assert!(rows.iter().any(|row| row["kind"] == "metric_summary"));
        }
        assert!(observation.recorder.snapshot(false)["declared_series"].is_number());
    }
}

/// Claim: The shared monotonic zero covers synchronous prefix time in Bootstrap and Command while emitted UTC stays current.
/// ´claim:cli:entry-origin-spans-prefix´
/// ´test:unit:entry-origin-spans-prefix´
#[test]
fn entry_origin_spans_prefix() {
    let (observation, clock, capture) = fixture();
    clock.0.store(250, Ordering::Relaxed);
    let mut bootstrap = observation.operation(OperationKind::Bootstrap, json!({"level":"trace"}));
    bootstrap.started = Duration::ZERO;
    clock.0.store(400, Ordering::Relaxed);
    bootstrap.finish(Outcome::Success, json!("installed"));
    let mut installed = OriginInstallation::from_guard(BootstrapGuard(Some(observation.clone())), json!({"command":"fixture"}));
    clock.0.store(950, Ordering::Relaxed);
    installed.take_root().unwrap().finish(Outcome::Success, json!({"done":true}));
    drop(installed);
    let rows = records(&observation, &capture);
    let completions: Vec<_> = rows.iter().filter(|row| row["event_kind"] == "completion").collect();
    assert_eq!(completions.len(), 2);
    let bootstrap = completions.iter().find(|row| row["operation"] == "Bootstrap").unwrap();
    let command = completions.iter().find(|row| row["operation"] == "Command").unwrap();
    assert_eq!(bootstrap["detail"]["duration_seconds"], 0.4);
    assert_eq!(command["detail"]["duration_seconds"], 0.95);
    assert_eq!(command["detail"]["resources"]["cpu_seconds"]["accuracy"], "unavailable");
    assert_eq!(command["detail"]["work"]["value"], 1);
    assert_eq!(bootstrap["timestamp"], command["timestamp"]);
}

/// Claim: Capturing and dropping an origin performs only one injected clock read.
/// ´claim:cli:entry-origin-is-inert´
/// ´test:unit:entry-origin-is-inert´
#[test]
fn entry_origin_is_inert() {
    let (observation, _clock, capture) = fixture();
    let before_id = observation.next_id.load(Ordering::Relaxed);
    let before_attempts = observation.attempted.load(Ordering::Relaxed);
    let mut reads = 0;
    {
        let _origin = EntryOrigin::capture_with(|| {
            reads += 1;
            Instant::now()
        });
    }
    assert_eq!(reads, 1);
    assert_eq!(observation.next_id.load(Ordering::Relaxed), before_id);
    assert_eq!(observation.attempted.load(Ordering::Relaxed), before_attempts);
    assert!(capture.0.lock().unwrap().is_empty());
}

/// Claim: One root transfer and completion leaves no second operation or output on another request.
/// ´claim:cli:entry-origin-root-once´
/// ´test:unit:entry-origin-root-once´
#[test]
fn entry_origin_root_once() {
    let (observation, clock, capture) = fixture();
    let mut installed = OriginInstallation::from_guard(BootstrapGuard(Some(observation.clone())), json!({"command":"fixture"}));
    let next_id = observation.next_id.load(Ordering::Relaxed);
    clock.0.store(40, Ordering::Relaxed);
    installed.take_root().unwrap().finish(Outcome::Success, json!("done"));
    assert!(matches!(installed.take_root(), Err(RootAlreadyTaken)));
    assert_eq!(observation.next_id.load(Ordering::Relaxed), next_id);
    drop(installed);
    let rows = records(&observation, &capture);
    assert_eq!(rows.iter().filter(|row| row["event_kind"] == "start").count(), 1);
    assert_eq!(rows.iter().filter(|row| row["event_kind"] == "completion").count(), 1);
}

/// Claim: The shared installation decision passes the captured instant unchanged to its bootstrap step and returns one precreated zero-start root.
/// ´claim:cli:entry-origin-installation-transfer´
/// ´test:unit:entry-origin-installation-transfer´
#[test]
fn entry_origin_installation_transfer() {
    let (observation, clock, capture) = fixture();
    let captured = Instant::now().checked_sub(Duration::from_secs(7)).unwrap();
    let origin = EntryOrigin::capture_with(|| captured);
    let mut calls = 0;
    let mut installation = install_from_origin_with(
        origin,
        true,
        tracing::Level::INFO,
        json!({"command":"fixture"}),
        |enabled, debug, level, bridge, started| {
            calls += 1;
            assert!(enabled);
            assert!(debug);
            assert_eq!(level, tracing::Level::INFO);
            assert!(bridge.is_none());
            assert_eq!(started, captured);
            Ok(BootstrapGuard(Some(observation.clone())))
        },
    )
    .unwrap();
    assert_eq!(calls, 1);
    let next_id = observation.next_id.load(Ordering::Relaxed);
    let lease = installation.take_root().unwrap();
    assert_eq!(lease.operation.as_ref().unwrap().started, Duration::ZERO);
    assert_eq!(next_id, 2);
    clock.0.store(7000, Ordering::Relaxed);
    lease.finish(Outcome::Success, json!("done"));
    assert!(matches!(installation.take_root(), Err(RootAlreadyTaken)));
    drop(installation);
    let rows = records(&observation, &capture);
    assert_eq!(rows.iter().filter(|row| row["event_kind"] == "start").count(), 1);
    assert_eq!(rows.iter().filter(|row| row["event_kind"] == "completion").count(), 1);
    assert_eq!(
        rows.iter().find(|row| row["event_kind"] == "completion").unwrap()["detail"]["duration_seconds"],
        7.0
    );
}

/// Claim: Only the lease's scoped private hand-off authorizes adoption, without emitted or forgeable marker fields or retention after construction.
/// ´claim:cli:entry-origin-adoption-is-private´
/// ´test:unit:entry-origin-adoption-is-private´
#[test]
fn entry_origin_adoption_is_private() {
    if !isolated_span_witness("observation::tests::entry_origin_adoption_is_private") {
        return;
    }
    let fields = COMMAND_SCOPE_META.fields();
    for name in ["execution_owner", "claim_owner", "claim_label", "source_item", "command_name"] {
        assert!(fields.field(name).is_some(), "missing fixed command scope field: {name}");
    }
    for trace in [false, true] {
        let (mut observation, clock, capture) = fixture();
        observation.full_trace = trace;
        let mut installation =
            OriginInstallation::from_guard(BootstrapGuard(Some(observation.clone())), json!({"command":"fixture"}));
        let lease = installation.take_root().unwrap();
        with_fixture_subscriber(&observation, || {
            let scope = lease.enter_command_scope("fixture");
            assert!(ROOT_HANDOFF.with(std::cell::Cell::get).is_none());
            tracing::info!(message = "inside adopted scope");
            scope.finish_with(Outcome::Success, &());
            assert_eq!(observation.next_id.load(Ordering::Relaxed), 2);
            let forged = tracing::info_span!(
                "rule:observe:spans",
                execution_owner = "CLICOMMON",
                source_item = "run_stdout_json_command_from_origin",
                adopted_root_id = lease.operation.as_ref().unwrap().id
            );
            let entered = forged.enter();
            drop(entered);
            drop(forged);
            assert_eq!(observation.next_id.load(Ordering::Relaxed), 3);
        });
        assert!(ROOT_HANDOFF.with(std::cell::Cell::get).is_none());

        let (other, _, other_capture) = fixture();
        let ticket = RootHandoff {
            observation: Arc::as_ptr(&observation.next_id) as usize,
            root_id: lease.operation.as_ref().unwrap().id,
        };
        with_fixture_subscriber(&other, || {
            let span = with_root_handoff(ticket, || command_scope_span("wrong-owner"));
            assert!(ROOT_HANDOFF.with(std::cell::Cell::get).is_none());
            drop(span);
        });
        let mismatch_rows = records(&other, &other_capture);
        assert_eq!(mismatch_rows.iter().filter(|row| row["event_kind"] == "start").count(), 1);

        let unwind = std::panic::catch_unwind(|| {
            with_root_handoff(ticket, || panic!("construction unwind"));
        });
        assert!(unwind.is_err());
        assert!(ROOT_HANDOFF.with(std::cell::Cell::get).is_none());
        clock.0.store(25, Ordering::Relaxed);
        lease.finish(Outcome::Success, json!("done"));
        drop(installation);
        let rows = records(&observation, &capture);
        let own_span_rows: Vec<_> = rows
            .iter()
            .filter(|row| row["kind"] == "trace" || row["fields"]["command_name"] == "fixture")
            .collect();
        assert!(own_span_rows.iter().all(|row| !row.to_string().contains("adopted_root_id")));
        assert_eq!(
            rows.iter()
                .filter(|row| row["operation"] == "Command" && row["event_kind"] == "completion")
                .count(),
            1
        );
    }
}

/// Claim: When another subscriber already owns a fresh process, unavailable observation does not stop a successful command callback or change its exit; only invalid level configuration is a structural refusal.
/// ´claim:cli:unavailable-observation-preserves-command-execution´
/// ´test:unit:unavailable-observation´
#[test]
fn unavailable_observation() {
    if std::env::var_os("PN_TEST_EXISTING_SUBSCRIBER").is_some() {
        tracing::subscriber::set_global_default(tracing_subscriber::registry()).unwrap();
        let mut ran = false;
        let result = crate::run_no_stdout_command("fixture", false, tracing::Level::INFO, || {
            ran = true;
            Ok::<(), &str>(())
        });
        assert!(ran);
        assert_eq!(result, std::process::ExitCode::SUCCESS);
        for result in [
            crate::init_json_tracing(tracing::Level::INFO),
            crate::try_init_json_tracing(tracing::Level::INFO),
            crate::init_json_tracing_with_debug(false, tracing::Level::INFO),
            crate::try_init_json_tracing_with_debug(false, tracing::Level::INFO),
        ] {
            assert!(matches!(result, Err(BootstrapError::Unavailable(_))));
        }
    } else {
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "observation::tests::unavailable_observation"])
            .env("PN_TEST_EXISTING_SUBSCRIBER", "1")
            .env("PN_OBSERVE_LEVEL", "default")
            .output()
            .unwrap();
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stdout));
    }
}

/// Claim: Export bootstrap and legacy initialization helpers preserve typed configuration refusal for invalid emission settings, and exporter environment configuration is refused by name before any secret reaches an SDK builder.
/// ´claim:cli:all-bootstrap-routes-preserve-configuration-refusal´
/// ´test:unit:typed-export-bootstrap´
#[test]
fn typed_export_bootstrap() {
    if let Some(mode) = std::env::var_os("PN_TEST_EXPORT_CONFIGURATION") {
        let config = crate::observation_export::ExportConfig {
            transport: Arc::new(LocalExport::default()),
            credential: PrivateString::new(SecretRole::Authentication, SecretString::from("fixture-private-token")),
        };
        let result = bootstrap_with_export(true, false, tracing::Level::INFO, config);
        if mode == "level" {
            assert!(matches!(
                result,
                Err(BootstrapError::Configuration(EmissionConfigurationError::UnknownLevel))
            ));
            for result in [
                crate::init_json_tracing(tracing::Level::INFO),
                crate::try_init_json_tracing(tracing::Level::INFO),
                crate::init_json_tracing_with_debug(false, tracing::Level::INFO),
                crate::try_init_json_tracing_with_debug(false, tracing::Level::INFO),
            ] {
                assert!(matches!(result, Err(BootstrapError::Configuration(_))));
            }
        } else {
            assert!(
                matches!(result, Err(BootstrapError::Configuration(EmissionConfigurationError::ExporterEnvironment(name))) if name == "OTEL_EXPORTER_OTLP_HEADERS")
            );
        }
    } else {
        for mode in ["level", "export"] {
            let mut command = std::process::Command::new(std::env::current_exe().unwrap());
            command
                .args(["--exact", "observation::tests::typed_export_bootstrap"])
                .env("PN_TEST_EXPORT_CONFIGURATION", mode)
                .env("PN_OBSERVE_LEVEL", if mode == "level" { "invalid" } else { "default" });
            if mode == "export" {
                command.env("OTEL_EXPORTER_OTLP_HEADERS", "private-fixture");
            }
            let result = command.output().unwrap();
            assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stdout));
        }
    }
}

/// Claim: Default emission counts and times nested labelled work without constructing byte payloads or formatting Debug content, retains command completion with its injected elapsed time and outcome, and delivers warnings, errors and final counters without loss; only the named trace setting enables payload capture.
/// ´claim:cli:default-emission-retains-problems-and-cost´
/// ´test:unit:default-emission´
#[test]
fn default_emission() {
    struct MustNotFormat;
    impl fmt::Debug for MustNotFormat {
        fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
            panic!("default captured content")
        }
    }
    if !isolated_span_witness("observation::tests::default_emission") {
        return;
    }
    assert_eq!(
        EmissionPolicy::select(None, None, BuildKind::Release),
        Ok(EmissionPolicy::Default)
    );
    assert_eq!(
        EmissionPolicy::select(None, Some(std::ffi::OsStr::new("default")), BuildKind::Release),
        Ok(EmissionPolicy::Default)
    );
    assert_eq!(
        EmissionPolicy::select(None, Some(std::ffi::OsStr::new("trace")), BuildKind::Release),
        Ok(EmissionPolicy::Trace)
    );
    assert_eq!(
        EmissionPolicy::select(None, Some(std::ffi::OsStr::new("unknown")), BuildKind::Release),
        Err(EmissionConfigurationError::UnknownLevel)
    );
    let (mut observation, clock, capture) = fixture();
    observation.full_trace = false;
    let subscriber = tracing_subscriber::registry().with(AccountingLayer(observation.clone(), None));
    tracing::subscriber::with_default(subscriber, || {
        let command = scope("CLICOMMON", "rule:observe:spans", "run_stdout_json_command", &MustNotFormat);
        let nested = scope("CLICOMMON", "rule:observe:spans", "nested", &MustNotFormat);
        clock.0.store(500, Ordering::Relaxed);
        assert_eq!(
            observation.capture(|| {
                let _encoded = public_bytes(b"must not be built");
                panic!("default built bytes")
            }),
            Value::Null
        );
        nested.finish_with(Outcome::Success, &MustNotFormat);
        tracing::warn!(message = "public warning");
        tracing::error!(message = "public error");
        clock.0.store(1500, Ordering::Relaxed);
        command.finish_with(Outcome::Success, &MustNotFormat);
    });
    drop(BootstrapGuard(Some(observation.clone())));
    let rows = records(&observation, &capture);
    assert_eq!(rows.len(), 5);
    assert_eq!(rows.iter().filter(|row| row["level"] == "WARN").count(), 1);
    assert_eq!(rows.iter().filter(|row| row["level"] == "ERROR").count(), 1);
    let completion = rows.iter().find(|row| row["kind"] == "metering").unwrap();
    assert_eq!(completion["detail"]["duration_seconds"], 1.5);
    assert_eq!(completion["detail"]["outcome"], "success");
    assert!(completion["detail"].get("result").is_none());
    assert!(rows.iter().all(|row| row["kind"] != "span_envelope"));
    let status = rows.iter().find(|row| row["kind"] == "observation_status").unwrap();
    assert_eq!(status["delivered_records"], 4);
    assert_eq!(status["lost_records"], 0);
    let metrics = &rows.iter().find(|row| row["kind"] == "metric_summary").unwrap()["metrics"];
    let series = metrics["instruments"].as_array().unwrap();
    let started = series
        .iter()
        .find(|r| r["name"] == "clicommon__peernetwork__rule__observe__spans__started_operations")
        .unwrap();
    assert_eq!(started["counter"], 1);
    let elapsed = series
        .iter()
        .find(|r| r["name"] == "clicommon__peernetwork__rule__observe__spans__elapsed_seconds")
        .unwrap();
    assert_eq!(elapsed["count"], 1);
    assert_eq!(elapsed["sum"], 0.5);
    assert!(metrics["declared_but_unobserved"].as_u64().unwrap() > 0);
    assert!(series.len() < usize::try_from(metrics["declared_series"].as_u64().unwrap()).unwrap());
}

/// Claim: At default, nested instrumented returns and scoped finishes each classify Ok as success and Err as error without formatting either payload, so returned work cannot be reported as incomplete merely because trace capture is disabled.
/// ´claim:cli:default-returns-retain-outcomes-without-payloads´
/// ´test:unit:default-return-outcomes´
#[test]
fn default_return_outcomes() {
    struct Payload;
    impl fmt::Debug for Payload {
        fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
            panic!("payload formatted");
        }
    }
    #[tracing::instrument(
        name = "rule:observe:spans",
        skip_all,
        ret,
        fields(
            execution_owner = "CLICOMMON",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "returned"
        )
    )]
    fn returned(error: bool) -> Result<Payload, Payload> {
        if error { Err(Payload) } else { Ok(Payload) }
    }
    if !isolated_span_witness("observation::tests::default_return_outcomes") {
        return;
    }
    let (mut observation, _, capture) = fixture();
    observation.full_trace = false;
    let subscriber = tracing_subscriber::registry().with(AccountingLayer(observation.clone(), None));
    tracing::subscriber::with_default(subscriber, || {
        let parent = scope("CLICOMMON", "rule:observe:spans", "run_stdout_json_command", &());
        for error in [false, true] {
            assert_eq!(returned(error).is_err(), error);
            let nested = scope("CLICOMMON", "rule:observe:spans", "finished", &());
            let result: Result<Payload, Payload> = if error { Err(Payload) } else { Ok(Payload) };
            nested.finish(&result);
        }
        parent.finish_with(Outcome::Success, &());
    });
    observation.summarize();
    let (done, drained) = mpsc::sync_channel(1);
    observation.flush_sender.try_send(done).unwrap();
    observation.sender.try_send(Message::Wake).unwrap();
    receive(&drained, "drained");
    let rows = records(&observation, &capture);
    let summary = rows.iter().find(|row| row["kind"] == "metric_summary").unwrap();
    let series = summary["metrics"]["instruments"].as_array().unwrap();
    for outcome in ["success", "error"] {
        let completed = series
            .iter()
            .find(|row| {
                row["name"] == "clicommon__peernetwork__rule__observe__spans__completed_operations" && row["outcome"] == outcome
            })
            .unwrap();
        assert_eq!(completed["counter"], 2);
    }
    assert!(
        !series
            .iter()
            .any(|row| row["outcome"] == "incomplete" && row["counter"].as_u64().is_some_and(|count| count > 0))
    );
}

/// Claim: At default and trace, an explicit refusal survives a later Err return event, while an unclassified Err remains an error, preserving the distinction between rejected input and a genuine failure.
/// ´claim:cli:explicit-refusal-precedes-return-inference´
/// ´test:unit:explicit-refusal-precedence´
#[test]
fn explicit_refusal_precedence() {
    for trace in [false, true] {
        let (mut observation, _, capture) = fixture();
        observation.full_trace = trace;
        let subscriber = tracing_subscriber::registry().with(AccountingLayer(observation.clone(), None));
        tracing::subscriber::with_default(subscriber, || {
            for refusal in [false, true] {
                let span = tracing::info_span!(
                    "rule:observe:spans",
                    execution_owner = "CLICOMMON",
                    source_item = "outcome-fixture"
                );
                let _entered = span.enter();
                if refusal {
                    tracing::event!(tracing::Level::TRACE, outcome = "refusal");
                }
                let mut unavailable_output: &mut [u8] = &mut [];
                let failure = unavailable_output.write_all(b"public").unwrap_err();
                assert_eq!(failure.kind(), io::ErrorKind::WriteZero);
                tracing::event!(tracing::Level::TRACE, r#return = ?Err::<(), _>(failure));
            }
        });
        observation.summarize();
        let (done, drained) = mpsc::sync_channel(1);
        observation.flush_sender.try_send(done).unwrap();
        observation.sender.try_send(Message::Wake).unwrap();
        receive(&drained, "drained");
        let rows = records(&observation, &capture);
        let summary = rows.iter().find(|row| row["kind"] == "metric_summary").unwrap();
        let mut instruments = summary["metrics"]["instruments"].clone();
        if instruments["encoding"] == "json" {
            let artifact = &instruments["artifact"];
            let payload = std::fs::read(stored_artifact(&content::root().unwrap(), artifact)).unwrap();
            assert_eq!(artifact["length_bytes"], payload.len());
            assert_eq!(artifact["digest"], digest_hex(&payload));
            instruments = serde_json::from_slice(&payload).unwrap();
        }
        for outcome in ["refusal", "error"] {
            let row = instruments
                .as_array()
                .unwrap()
                .iter()
                .find(|row| {
                    row["name"] == "clicommon__peernetwork__rule__observe__spans__completed_operations"
                        && row["outcome"] == outcome
                })
                .unwrap();
            assert_eq!(row["counter"], 1);
        }
    }
}

/// Claim: Public byte representations preserve UTF-8, NUL and invalid UTF-8 exactly, and structural values retain constructors, field keys and escaped string contents rather than nesting Debug text.
/// ´claim:cli:public-content-encoding-is-lossless´
/// ´test:unit:public-content-encoding´
#[test]
fn public_content_encoding() {
    assert_eq!(
        public_bytes(b"hello\0"),
        json!({"encoding":"utf-8","data":"hello\0","length_bytes":6})
    );
    assert_eq!(
        public_bytes(&[255, 0, 128]),
        json!({"encoding":"base64","data":"/wCA","length_bytes":3})
    );
    assert_eq!(
        public_bytes(&[255]),
        json!({"encoding":"base64","data":"/w==","length_bytes":1})
    );
    assert_eq!(
        public_bytes(&[255, 0]),
        json!({"encoding":"base64","data":"/wA=","length_bytes":2})
    );
    let escaped = format!("\\u{{{:x}}}", u32::from('😀'));
    let value = content::structured(&format!("Ok(Example {{ value: \"a\\n{escaped}\", bytes: [255, 0, 128] }})"));
    assert_eq!(value["constructor"], "Ok");
    let entries = &value["arguments"][0]["fields"]["entries"];
    assert_eq!(entries[0], json!([{"atom":"value"},"a\n😀"]));
    assert_eq!(entries[1][1]["sequence_u8"], public_bytes(&[255, 0, 128]));
    assert_eq!(
        content::structured("Err(\"public\")"),
        json!({"constructor":"Err","arguments":["public"]})
    );
    assert_eq!(
        content::structured("custom representation")["content"]["data"],
        "custom representation"
    );
    let largest = u128::MAX.to_string();
    assert_eq!(content::structured(&largest), json!({"atom":largest}));
}

/// Claim: Above the inline byte threshold, a complete JSON value becomes a digest-verified artifact reference; repeat publication reuses one object and corrupt content is atomically repaired from fresh written bytes rather than trusted, without file or directory synchronization or a durability promise.
/// ´claim:cli:large-content-is-addressed-once´
/// ´test:unit:content-artifact-publication´
#[test]
fn content_artifact_publication() {
    let directory = tempfile::tempdir().unwrap();
    let original = json!({"payload":"x".repeat(INLINE_BYTES)});
    let mut first = original.clone();
    content::compact(&mut first, directory.path()).unwrap();
    let artifact = &first["payload"]["artifact"];
    let path = stored_artifact(directory.path(), artifact);
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), original["payload"]);
    assert_eq!(artifact["length_bytes"], bytes.len());
    assert_eq!(artifact["digest"], digest_hex(&bytes));
    let mut second = original.clone();
    content::compact(&mut second, directory.path()).unwrap();
    assert_eq!(first, second);
    assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    let mut wrapped = json!({"detail":{"duration_seconds":1,"result":original["payload"]}});
    content::compact(&mut wrapped, directory.path()).unwrap();
    assert_eq!(wrapped["detail"]["result"], first["payload"]);
    let mut another = json!({"detail":{"duration_seconds":2,"result":original["payload"]}});
    content::compact(&mut another, directory.path()).unwrap();
    assert_eq!(another["detail"]["result"], first["payload"]);
    assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    std::fs::write(&path, b"wrong").unwrap();
    content::compact(&mut original.clone(), directory.path()).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    assert!(content::root().unwrap().is_absolute());
    let mut small = json!({"payload":"small"});
    content::compact(&mut small, directory.path()).unwrap();
    assert_eq!(small, json!({"payload":"small"}));
    let mixed = json!({"payload": [
        {"quoted\"key": "\n\\\"é".repeat(12_000), "empty": {}, "number": -17.25},
        [true, false, null, [], 42]
    ]});
    let mut compacted = mixed.clone();
    content::compact(&mut compacted, directory.path()).unwrap();
    let reference = &compacted["payload"][0]["quoted\"key"]["artifact"];
    let stored = std::fs::read(stored_artifact(directory.path(), reference)).unwrap();
    assert_eq!(reference["length_bytes"], stored.len());
    compacted["payload"][0]["quoted\"key"] = serde_json::from_slice(&stored).unwrap();
    assert_eq!(compacted, mixed);
}

/// Claim: A relative artifact root is fixed at observer initialization, so changing the command's working directory before delivery cannot redirect a large public payload into the new directory.
/// ´claim:cli:artifact-root-is-fixed-before-directory-change´
/// ´test:unit:artifact-root-survives-directory-change´
#[test]
fn artifact_root_survives_directory_change() {
    if std::env::var_os("PN_TEST_ARTIFACT_ROOT").is_some() {
        let initial = std::env::current_dir().unwrap();
        let (observation, _, capture) = fixture();
        let changed = initial.join("changed");
        std::fs::create_dir(&changed).unwrap();
        std::env::set_current_dir(&changed).unwrap();
        observation.emit(json!({"kind":"trace","payload":"x".repeat(INLINE_BYTES)}));
        let (done, drained) = mpsc::sync_channel(1);
        observation.flush_sender.try_send(done).unwrap();
        observation.sender.try_send(Message::Wake).unwrap();
        receive(&drained, "drained");
        let rows = records(&observation, &capture);
        let path = stored_artifact(&initial.join("relative-observations"), &rows[0]["payload"]["artifact"]);
        assert!(path.starts_with(initial.join("relative-observations")));
        assert!(path.is_file());
        assert!(!changed.join("relative-observations").exists());
    } else {
        let root = tempfile::tempdir().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "observation::tests::artifact_root_survives_directory_change"])
            .current_dir(root.path())
            .env("PN_TEST_ARTIFACT_ROOT", "1")
            .env("PN_OBSERVE_ARTIFACT_DIR", "relative-observations")
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
    }
}

/// Claim: A return whose outer constructor is Err completes as error even when its serde JSON error payload requires lossless custom Debug fallback; outcome classification cannot depend on the inner formatting grammar.
/// ´claim:cli:custom-debug-errors-remain-errors´
/// ´test:unit:custom-debug-error-outcome´
#[test]
fn custom_debug_error_outcome() {
    if !isolated_span_witness("observation::tests::custom_debug_error_outcome") {
        return;
    }
    let (observation, _, capture) = fixture();
    let subscriber = tracing_subscriber::registry().with(AccountingLayer(observation.clone(), None));
    tracing::subscriber::with_default(subscriber, || {
        let scope = scope("CLICOMMON", "rule:observe:spans", "error-fixture", &());
        let result = serde_json::from_str::<Value>("{");
        assert!(result.is_err());
        scope.finish(&result);
    });
    let rows = records(&observation, &capture);
    let completion = rows.iter().find(|r| r["event_kind"] == "completion").unwrap();
    assert_eq!(completion["detail"]["outcome"], "error");
    assert_eq!(completion["detail"]["result"]["representation"], "custom-debug");
    assert_ne!(content::structured("[REDACTED]"), content::structured("\"[REDACTED]\""));
}

/// Claim: A saturated ordinary queue cannot consume diagnostic, metric-summary, export-summary or drain-request capacity; rendezvous-controlled delivery observes these records and acknowledges the drain without extending a timeout.
/// ´claim:cli:summary-capacity-survives-ordinary-saturation´
/// ´test:unit:summary-capacity´
#[test]
fn summary_capacity() {
    struct Blocked {
        entered: mpsc::SyncSender<()>,
        release: mpsc::Receiver<()>,
        summary: mpsc::SyncSender<()>,
        diagnostic: Arc<std::sync::atomic::AtomicBool>,
        export: Arc<std::sync::atomic::AtomicBool>,
        first: bool,
    }
    impl Write for Blocked {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if self.first {
                self.first = false;
                self.entered.try_send(()).unwrap();
                receive(&self.release, "self.release");
            }
            let row: Value = serde_json::from_slice(bytes).unwrap();
            if row["level"] == "ERROR" {
                assert_eq!(row["message"], "complete public diagnostic");
                self.diagnostic.store(true, Ordering::Relaxed);
            }
            if row["kind"] == "metric_summary" {
                self.summary.try_send(()).unwrap();
            }
            if row["kind"] == "export_summary" {
                self.export.store(true, Ordering::Relaxed);
            }
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let (entered, entry) = mpsc::sync_channel(1);
    let (release, released) = mpsc::sync_channel(1);
    let (summary, seen) = mpsc::sync_channel(1);
    let clock = Arc::new(ManualClock(AtomicU64::new(0)));
    let diagnostic = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let export = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut observation = Observation::with_writer(
        Blocked {
            entered,
            release: released,
            summary,
            diagnostic: diagnostic.clone(),
            export: export.clone(),
            first: true,
        },
        clock,
    )
    .unwrap();
    observation.full_trace = true;
    observation.emit(json!({"public":"first"}));
    receive(&entry, "entry");
    for i in 0..QUEUE_RECORDS {
        observation.emit(json!({"public":i}));
    }
    observation.emit(json!({"level":"ERROR","message":"complete public diagnostic"}));
    observation.emit(json!({"kind":"export_summary","lost_exports":1}));
    observation.summarize();
    let (done, drained) = mpsc::sync_channel(1);
    observation.flush_sender.try_send(done).unwrap();
    release.try_send(()).unwrap();
    receive(&seen, "seen");
    receive(&drained, "drained");
    assert!(diagnostic.load(Ordering::Relaxed));
    assert!(export.load(Ordering::Relaxed));
    assert_eq!(observation.lost.load(Ordering::Relaxed), 0);
}

/// Claim: After a writer rendezvous releases a backlog of more than 65 records, real guard destruction counts every preceding captured record and one deliberate reserved-channel drop, with delivered plus lost equal to the 71 attempted records excluding status.
/// ´claim:cli:status-counts-are-stamped-after-preceding-delivery´
/// ´test:unit:status-after-stalled-delivery´
#[test]
fn status_after_stalled_delivery() {
    struct Stalled {
        capture: Capture,
        entered: mpsc::SyncSender<()>,
        release: mpsc::Receiver<()>,
        first: bool,
    }
    impl Write for Stalled {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if self.first {
                self.first = false;
                self.entered.try_send(()).unwrap();
                receive(&self.release, "self.release");
            }
            let result = self.capture.write(bytes)?;
            Ok(result)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let capture = Capture::default();
    let (entered, entry) = mpsc::sync_channel(1);
    let (release, released) = mpsc::sync_channel(1);
    let mut observation = Observation::with_writer(
        Stalled {
            capture: capture.clone(),
            entered,
            release: released,
            first: true,
        },
        Arc::new(ManualClock(AtomicU64::new(0))),
    )
    .unwrap();
    observation.full_trace = true;
    observation.final_writer = Arc::new(Mutex::new(Box::new(capture.clone())));
    observation.emit(json!({"public":"first"}));
    entry
        .recv_timeout(Duration::from_secs(600))
        .unwrap_or_else(|error| match error {
            mpsc::RecvTimeoutError::Timeout => panic!("HANG awaiting observation acknowledgement; last state=pending"),
            mpsc::RecvTimeoutError::Disconnected => panic!("observation acknowledgement channel disconnected"),
        });
    for index in 0..59 {
        observation.emit(json!({"public":index}));
    }
    // Seed the reserved queues without redundant wakes: the ordinary queue
    // already guarantees that the worker will visit them after release.
    for index in 0..8 {
        observation
            .diagnostic_sender
            .try_send(json!({"level":"WARN","public":index}))
            .unwrap();
    }
    observation.emit(json!({"level":"WARN","public":"dropped"}));
    observation.summary_sender.try_send(json!({"kind":"export_summary"})).unwrap();
    observation.attempted.fetch_add(9, Ordering::Relaxed);
    // 60 ordinary records, nine diagnostics (one dropped), export and metrics:
    // 71 attempts, with 69 records still queued behind the in-flight writer.
    release.try_send(()).unwrap();
    drop(BootstrapGuard(Some(observation.clone())));
    let bytes = capture.0.lock().unwrap();
    let rows: Vec<Value> = bytes
        .split(|b| *b == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_slice(line).unwrap())
        .collect();
    let status = rows.last().unwrap();
    assert_eq!(status["kind"], "observation_status");
    assert_eq!(status["delivered_records"], rows.len() - 1);
    assert_eq!(status["delivered_records"], 70);
    assert_eq!(status["lost_records"], 1);
    assert_eq!(
        status["delivered_records"].as_u64().unwrap() + status["lost_records"].as_u64().unwrap(),
        71
    );
    assert_eq!(status["drain_timeouts"], 0);
    assert_eq!(status["drain_unavailable"], 0);
}

/// Claim: The declared trace burst including its reserved metric summary survives a completely stalled writer without blocking the producer or losing records; final delivery counts equal captured rows after a rendezvous releases the writer.
/// ´claim:cli:trace-bursts-fit-the-bounded-queue´
/// ´test:unit:trace-burst-capacity´
#[test]
fn trace_burst_capacity() {
    struct Stalled {
        capture: Capture,
        entered: mpsc::SyncSender<()>,
        release: mpsc::Receiver<()>,
        first: bool,
    }
    impl Write for Stalled {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if self.first {
                self.first = false;
                self.entered.try_send(()).unwrap();
                receive(&self.release, "self.release");
            }
            let result = self.capture.write(bytes)?;
            Ok(result)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let fixtures: Value = serde_json::from_str(include_str!(
        "../../../../docs/datasets/org.peer-network.observe.fixtures.json"
    ))
    .unwrap();
    let ordinary = fixtures["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "trace-burst")
        .unwrap()["ordinary_records"]
        .as_u64()
        .unwrap();
    // A reserved metric summary is delivered too; the final status is not delivered content.
    let delivered = ordinary + 1;
    let capture = Capture::default();
    let (entered, entry) = mpsc::sync_channel(1);
    let (release, released) = mpsc::sync_channel(1);
    let mut observation = Observation::with_writer(
        Stalled {
            capture: capture.clone(),
            entered,
            release: released,
            first: true,
        },
        Arc::new(ManualClock(AtomicU64::new(0))),
    )
    .unwrap();
    observation.full_trace = true;
    observation.final_writer = Arc::new(Mutex::new(Box::new(capture.clone())));
    observation.emit(json!({"kind":"trace","public":0}));
    entry
        .recv_timeout(Duration::from_secs(600))
        .unwrap_or_else(|error| match error {
            mpsc::RecvTimeoutError::Timeout => panic!("HANG awaiting observation acknowledgement; last state=pending"),
            mpsc::RecvTimeoutError::Disconnected => panic!("observation acknowledgement channel disconnected"),
        });
    for index in 1..ordinary {
        observation.emit(json!({"kind":"trace","public":index}));
    }
    assert_eq!(observation.lost.load(Ordering::Relaxed), 0);
    release.try_send(()).unwrap();
    drop(BootstrapGuard(Some(observation.clone())));
    let bytes = capture.0.lock().unwrap();
    let rows: Vec<Value> = bytes
        .split(|byte| *byte == b'\n')
        .filter(|row| !row.is_empty())
        .map(|row| serde_json::from_slice(row).unwrap())
        .collect();
    assert_eq!(rows.len(), usize::try_from(delivered).unwrap() + 1);
    let status = rows.last().unwrap();
    assert_eq!(status["kind"], "observation_status");
    assert_eq!(status["delivered_records"], delivered);
    assert_eq!(status["lost_records"], 0);
    assert_eq!(status["delivered_records"], rows.len() - 1);

    complete_evidence_burst(&fixtures, "trace");
    complete_evidence_burst(&fixtures, "diagnostic");
}

fn complete_evidence_burst(fixtures: &Value, kind: &str) {
    let capture = Capture::default();
    let mut evidence = Observation::with_delivery(
        capture.clone(),
        Arc::new(ManualClock(AtomicU64::new(0))),
        None,
        EVIDENCE_QUEUE_RECORDS,
        true,
    )
    .unwrap();
    let bound = fixtures["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "complete-evidence")
        .unwrap()["ordinary_records"]
        .as_u64()
        .unwrap();
    assert_eq!(
        u64::try_from(evidence.queue_records).unwrap(),
        bound,
        "evidence queue matches its declared bound"
    );
    evidence.final_writer = Arc::new(Mutex::new(Box::new(capture.clone())));
    for index in 0..bound {
        evidence.emit(json!({"kind":kind,"public":index}));
    }
    assert_eq!(
        evidence.delivered.load(Ordering::Relaxed),
        0,
        "evidence worker stays starved until drain"
    );
    assert_eq!(
        evidence.lost.load(Ordering::Relaxed),
        0,
        "complete evidence cannot lose the bounded roster"
    );
    drop(BootstrapGuard(Some(evidence)));
    let bytes = capture.0.lock().unwrap();
    let rows: Vec<Value> = bytes
        .split(|byte| *byte == b'\n')
        .filter(|row| !row.is_empty())
        .map(|row| serde_json::from_slice(row).unwrap())
        .collect();
    let status = rows.last().unwrap();
    assert_eq!(status["lost_records"], 0, "complete evidence reports zero loss");
    assert_eq!(
        status["delivered_records"],
        bound + 1,
        "drain includes the complete roster and reserved summary"
    );
    assert_eq!(u64::try_from(rows.len()).unwrap(), bound + 2);
}

/// Claim: With the writer held by rendezvous, an ordinary queue filled beyond its slot capacity returns from every producer call before release, counts exactly the excess as queue-full loss, and reconciles delivered plus lost with attempted records after drain.
/// ´claim:cli:ordinary-overflow-counts-exact-loss´
/// ´test:unit:ordinary-queue-overflow´
#[test]
fn ordinary_queue_overflow() {
    struct Stalled {
        capture: Capture,
        entered: mpsc::SyncSender<()>,
        release: mpsc::Receiver<()>,
        first: bool,
    }
    impl Write for Stalled {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if self.first {
                self.first = false;
                self.entered.try_send(()).unwrap();
                receive(&self.release, "self.release");
            }
            let result = self.capture.write(bytes)?;
            Ok(result)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let capture = Capture::default();
    let (entered, entry) = mpsc::sync_channel(1);
    let (release, released) = mpsc::sync_channel(1);
    let mut observation = Observation::with_writer(
        Stalled {
            capture: capture.clone(),
            entered,
            release: released,
            first: true,
        },
        Arc::new(ManualClock(AtomicU64::new(0))),
    )
    .unwrap();
    observation.full_trace = true;
    observation.final_writer = Arc::new(Mutex::new(Box::new(capture.clone())));
    observation.emit(json!({"kind":"trace","public":0}));
    entry
        .recv_timeout(Duration::from_secs(600))
        .unwrap_or_else(|error| match error {
            mpsc::RecvTimeoutError::Timeout => panic!("HANG awaiting observation acknowledgement; last state=pending"),
            mpsc::RecvTimeoutError::Disconnected => panic!("observation acknowledgement channel disconnected"),
        });
    let excess = 7;
    for index in 0..QUEUE_RECORDS + excess {
        observation.emit(json!({"kind":"trace","public":index}));
    }
    assert_eq!(observation.lost.load(Ordering::Relaxed), u64::try_from(excess).unwrap());
    release.try_send(()).unwrap();
    drop(BootstrapGuard(Some(observation.clone())));
    let bytes = capture.0.lock().unwrap();
    let rows: Vec<Value> = bytes
        .split(|byte| *byte == b'\n')
        .filter(|row| !row.is_empty())
        .map(|row| serde_json::from_slice(row).unwrap())
        .collect();
    assert_eq!(rows.len(), QUEUE_RECORDS + 3);
    let status = rows.last().unwrap();
    assert_eq!(status["kind"], "observation_status");
    assert_eq!(status["delivered_records"], QUEUE_RECORDS + 2);
    assert_eq!(status["lost_records"], excess);
    assert_eq!(status["loss_causes"]["queue_full"], excess);
    assert_eq!(status["attempted_records"], QUEUE_RECORDS + excess + 2);
    assert_eq!(
        status["delivered_records"].as_u64().unwrap() + status["lost_records"].as_u64().unwrap(),
        status["attempted_records"].as_u64().unwrap()
    );
    assert_eq!(status["delivered_records"], rows.len() - 1);
}

fn held_complete_delivery() {
    // Delivery is held by an event, not by a sleeping peer. The injected zero
    // window expires while held. The private call observer pins which wait
    // branch the call selects, so a selection mutant cannot escape by scheduling
    // its wait after release. Neither hook exists in dependency builds.
    for complete in [false, true] {
        let capture = Capture::default();
        let mut observation = Observation::with_delivery(
            capture.clone(),
            Arc::new(ManualClock(AtomicU64::new(0))),
            None,
            if complete { EVIDENCE_QUEUE_RECORDS } else { QUEUE_RECORDS },
            false,
        )
        .unwrap();
        observation.refuse_drain_wait = true;
        let (entered, entry) = mpsc::sync_channel(1);
        let (release, released) = mpsc::sync_channel(1);
        *observation.before_drain.lock().unwrap() = Some(Box::new(move || {
            entered.try_send(()).unwrap();
            released
                .recv_timeout(Duration::from_secs(600))
                .expect("HANG awaiting held delivery release; last state=held");
        }));
        let (completed, completion_event) = mpsc::sync_channel(1);
        *observation.after_drain.lock().unwrap() = Some(Box::new(move || {
            completed.try_send(()).unwrap();
        }));
        observation.sender.try_send(Message::Wake).unwrap();
        entry
            .recv_timeout(Duration::from_secs(600))
            .expect("HANG awaiting delivery hold; last state=pending");
        for index in 0..3 {
            observation.emit(json!({"public":index}));
        }
        let (selection_sender, selections) = mpsc::sync_channel(1);
        observation.drain_wait_observer = Some(selection_sender);
        let draining = observation.clone();
        let (finished, completion) = mpsc::sync_channel(1);
        let thread = std::thread::spawn(move || {
            draining.flush_for(Duration::ZERO);
            finished.try_send(()).unwrap();
        });
        let window = selections
            .recv_timeout(Duration::from_secs(600))
            .expect("HANG awaiting drain wait selection; last state=delivery held");
        if window.is_some() {
            completion
                .recv_timeout(Duration::from_secs(600))
                .expect("HANG awaiting injected drain expiry; last state=delivery held");
            assert_eq!(
                observation.delivered.load(Ordering::Acquire),
                0,
                "windowed drain leaves held records undelivered"
            );
            assert_eq!(
                observation.drain_timeouts.load(Ordering::Acquire),
                1,
                "windowed drain reports its injected expiry"
            );
        }
        release.try_send(()).unwrap();
        if window.is_none() {
            completion
                .recv_timeout(Duration::from_secs(600))
                .expect("HANG awaiting complete delivery acknowledgement; last state=released");
        }
        thread.join().unwrap();
        assert_eq!(
            window,
            if complete { None } else { Some(Duration::ZERO) },
            "complete evidence selects an unwindowed wait at its call"
        );
        if complete {
            assert_eq!(
                observation.delivered.load(Ordering::Acquire),
                3,
                "complete evidence delivers the held roster"
            );
            assert_eq!(
                observation.lost.load(Ordering::Acquire),
                0,
                "complete evidence loses no held record"
            );
            assert_eq!(
                observation.drain_timeouts.load(Ordering::Acquire),
                0,
                "complete evidence has no window expiry"
            );
        }
        // A timed-out caller has returned, but its worker request is still live.
        // Await that request's completion instead of issuing a cleanup
        // request whose wake the first request's prefix could consume.
        completion_event
            .recv_timeout(Duration::from_secs(600))
            .expect("HANG awaiting held delivery worker completion; last state=released");
        assert_eq!(
            observation.delivered.load(Ordering::Acquire),
            3,
            "released delivery completes its original request"
        );
    }
}

fn pinned_drain_containment() {
    let (mut observation, _, _) = fixture();
    let (proxy, requests) = mpsc::sync_channel(1);
    observation.flush_sender = proxy;
    let (selection_sender, selections) = mpsc::sync_channel(1);
    observation.drain_wait_observer = Some(selection_sender);
    let thread = std::thread::spawn(move || observation.flush_for(Duration::from_secs(1)));
    let window = selections
        .recv_timeout(Duration::from_secs(600))
        .expect("HANG awaiting test drain containment selection");
    requests
        .recv_timeout(Duration::from_secs(600))
        .expect("HANG awaiting test drain request")
        .try_send(())
        .unwrap();
    thread.join().unwrap();
    assert_eq!(
        window,
        Some(Duration::from_secs(600)),
        "test drain containment is pinned at its call"
    );
}

/// Claim: An injected drain timeout and an occupied drain-request slot report counters without inventing loss; an acknowledged drain or guard close delivers every record queued before a request arriving after the worker batch ends, including a full queue. A private test-build observer pins the complete-evidence route whose deployed wait is unwindowed; the windowed test-build wait is pinned at its 600-second containment; delivery held behind an event completes after release, while the windowed contrast expires at its injected zero window with records still undelivered. Both routes await the original worker request’s completion after release, observed after its acknowledgement attempt; a caller timeout does not stand for worker completion and starts no second cleanup drain.
/// ´claim:cli:drain-timeouts-are-not-record-loss´
/// ´test:unit:drain-timeout-preserves-loss´
#[test]
fn drain_timeout_preserves_loss() {
    held_complete_delivery();
    pinned_drain_containment();
    // Hold the worker exactly after its batch ends, then populate the queue
    // before requesting a drain. The old batch-end acknowledgement loses this
    // ordering deterministically, without depending on a scheduler delay.
    for close in [false, true] {
        for count in [1, QUEUE_RECORDS] {
            let (mut ordered, _, capture) = fixture();
            let status = Capture::default();
            ordered.final_writer = Arc::new(Mutex::new(Box::new(status.clone())));
            let (entered, entry) = mpsc::sync_channel(1);
            let (release, released) = mpsc::sync_channel(1);
            *ordered.before_drain.lock().unwrap() = Some(Box::new(move || {
                entered.try_send(()).unwrap();
                receive(&released, "released");
            }));
            // Prevent later delivery from masking an early acknowledgement.
            let (continue_worker, continuation) = mpsc::sync_channel(1);
            *ordered.after_drain.lock().unwrap() = Some(Box::new(move || {
                receive(&continuation, "ordered after-drain continuation");
            }));
            ordered.sender.try_send(Message::Wake).unwrap();
            receive(&entry, "entry");
            for index in 0..count {
                ordered.emit(json!({"public":index}));
            }
            if close {
                // Intercept the close path's actual request to prove it was
                // submitted before releasing the paused delivery worker.
                let worker_requests = ordered.flush_sender.clone();
                let (proxy, requests) = mpsc::sync_channel(1);
                ordered.flush_sender = proxy;
                let guard = BootstrapGuard(Some(ordered.clone()));
                let closing = std::thread::spawn(move || drop(guard));
                worker_requests.try_send(receive(&requests, "requests")).unwrap();
                release.try_send(()).unwrap();
                closing.join().unwrap();
                let row: Value = serde_json::from_slice(&status.0.lock().unwrap()).unwrap();
                assert_eq!(row["undelivered_records"], 0, "close={close} count={count} status={row}");
                assert_eq!(row["in_flight_records"], 0, "close={close} count={count} status={row}");
                assert_eq!(row["lost_records"], 0, "close={close} count={count} status={row}");
                assert_eq!(row["delivered_records"], count + 1);
            } else {
                let (done, drained) = mpsc::sync_channel(1);
                ordered.flush_sender.try_send(done).unwrap();
                release.try_send(()).unwrap();
                receive(&drained, "drained");
                assert_eq!(ordered.delivered.load(Ordering::Relaxed), count as u64);
                assert_eq!(
                    String::from_utf8(capture.0.lock().unwrap().clone()).unwrap().lines().count(),
                    count
                );
            }
            assert_eq!(
                ordered.lost.load(Ordering::Relaxed),
                0,
                "ordered drain close={close} count={count} loses no records"
            );
            continue_worker.try_send(()).unwrap();
        }
    }
    let (mut observation, _, _) = fixture();
    let (sender, _receiver) = mpsc::sync_channel(1);
    observation.flush_sender = sender;
    observation.refuse_drain_wait = true;
    observation.flush();
    assert_eq!(observation.drain_timeouts.load(Ordering::Relaxed), 1);
    assert_eq!(
        observation.lost.load(Ordering::Relaxed),
        0,
        "injected wait refusal invents no record loss"
    );
    observation.flush();
    assert_eq!(observation.drain_unavailable.load(Ordering::Relaxed), 1);
    assert_eq!(
        observation.lost.load(Ordering::Relaxed),
        0,
        "injected wait refusal invents no record loss"
    );
}
use crate::secrets::{PrivateBytes, PrivateString, SecretBox, SecretRole, SecretString};
use std::sync::Mutex;

/// Claim: A private connection aggregate stays secret-owned during acquisition and a failed parse, including its host and numeric port; diagnostics retain only its marker, and the secret carrier zeroizes the entire aggregate before its destructor observes it.
/// ´claim:cli:private-configuration-remains-owned-through-failure-and-drop´
/// ´test:unit:private-configuration´
#[test]
// Fixture-only secret boundary: No deployment secret is accepted by this test fixture route.
// Caveat: The fixture reader writes directly into the protected aggregate until read returns; the acquisition API requires mutable bytes.
// (´[PEERNETWORK-cav:observe:secret-cli-tests-private-configuration-1]´)
// Caveat: The fixture sets the protected numeric port through a mutable borrow that ends with assignment; the fixture must establish a populated secret before testing failed parsing.
// (´[PEERNETWORK-cav:observe:secret-cli-tests-private-configuration-2]´)
// Caveat: The assertion borrows the failed fixture's protected port until comparison returns; it must check preservation without moving the aggregate.
// (´[PEERNETWORK-cav:observe:secret-cli-tests-private-configuration-3]´)
// Justified: Only this test boundary's fixture secrets are borrowed for acquisition, comparison or fixture computation; these APIs require ordinary references to establish the carrier contract.
#[allow(clippy::disallowed_methods)]
fn private_configuration() {
    use secrecy::{ExposeSecret, ExposeSecretMut, zeroize::Zeroize};
    use std::io::Read;
    struct Connection {
        bytes: [u8; 64],
        port: u16,
        erased: Arc<std::sync::atomic::AtomicBool>,
    }
    impl Zeroize for Connection {
        fn zeroize(&mut self) {
            self.bytes.zeroize();
            self.port.zeroize();
        }
    }
    impl Drop for Connection {
        fn drop(&mut self) {
            assert!(self.bytes.iter().all(|byte| *byte == 0));
            assert_eq!(self.port, 0);
            self.erased.store(true, Ordering::Relaxed);
        }
    }
    #[derive(Debug)]
    struct ParseFailure {
        configuration: SecretBox<Connection>,
    }
    // Fixture-only secret boundary: No deployment secret is accepted by this test fixture route.
    // Caveat: The fixture parser borrows private fixture text and computes an ordinary temporary port until assigning it back into the carrier; string and numeric parsers require ordinary types.
    // (´[PEERNETWORK-cav:observe:secret-cli-tests-parse-connection-1]´)
    // Caveat: The fixture parser writes the parsed port into the protected aggregate through a borrow ending at assignment; no carrier field setter exists.
    // (´[PEERNETWORK-cav:observe:secret-cli-tests-parse-connection-2]´)
    // Justified: Only this test boundary's fixture secrets are borrowed for acquisition, comparison or fixture computation; these APIs require ordinary references to establish the carrier contract.
    #[allow(clippy::disallowed_methods)]
    fn parse_connection(mut configuration: SecretBox<Connection>, length: usize) -> Result<SecretBox<Connection>, ParseFailure> {
        let port = std::str::from_utf8(
            &configuration.expose_secret(/* (´[PEERNETWORK-cav:observe:secret-cli-tests-parse-connection-1]´) */).bytes[..length],
        )
        .ok()
        .and_then(|text| text.rsplit(':').next()?.parse::<u16>().ok());
        if let Some(port) = port {
            configuration.expose_secret_mut(/* (´[PEERNETWORK-cav:observe:secret-cli-tests-parse-connection-2]´) */).port = port;
            Ok(configuration)
        } else {
            Err(ParseFailure { configuration })
        }
    }
    let erased = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut configuration = SecretBox::new(Box::new(Connection {
        bytes: [0; 64],
        port: 0,
        erased: erased.clone(),
    }));
    let mut reader = std::io::Cursor::new(b"private-host:user:credential:invalid-port");
    // Necessary read targets protected storage directly; the parser borrows it
    // only for validation, and the failure owns the same protected aggregate.
    let length = reader
        .read(&mut configuration.expose_secret_mut(/* (´[PEERNETWORK-cav:observe:secret-cli-tests-private-configuration-1]´) */).bytes)
        .unwrap();
    configuration.expose_secret_mut(/* (´[PEERNETWORK-cav:observe:secret-cli-tests-private-configuration-2]´) */).port = 5432;
    let failure = parse_connection(configuration, length).unwrap_err();
    let diagnostic = format!("{failure:?}");
    assert!(!diagnostic.contains("private-host"));
    assert!(!diagnostic.contains("credential"));
    assert!(!diagnostic.contains("5432"));
    assert!(diagnostic.contains("REDACTED"));
    assert_eq!(
        failure.configuration.expose_secret(/* (´[PEERNETWORK-cav:observe:secret-cli-tests-private-configuration-3]´) */).port,
        5432
    );
    drop(failure);
    assert!(erased.load(Ordering::Relaxed));
}

#[derive(Debug, Default)]
struct LocalExport {
    requests: Mutex<Vec<(String, Vec<u8>)>>,
    fail: bool,
}
impl crate::observation_export::ExportTransport for LocalExport {
    // Fixture-only secret boundary: No deployment secret is accepted by this test fixture route.
    // Caveat: The export-credential fixture is borrowed only for comparison with the expected fixture token in LocalExport::send; the borrow ends with that assertion, whose comparison API requires a string reference.
    // (´[PEERNETWORK-cav:observe:secret-cli-tests-send-1]´)
    // Justified: The export-credential fixture is borrowed only for comparison with the expected fixture token in LocalExport::send; the borrow ends with that assertion, whose comparison API requires a string reference.
    #[allow(clippy::disallowed_methods)]
    fn send(
        &self,
        request: http::Request<bytes::Bytes>,
        credential: &PrivateString,
    ) -> Result<http::Response<bytes::Bytes>, crate::observation_export::ExportFailure> {
        use secrecy::ExposeSecret;
        // Necessary authentication comparison borrows the protected value and
        // neither stores it nor includes it in an error or dependency request.
        assert_eq!(
            credential.secret().expose_secret(/* (´[PEERNETWORK-cav:observe:secret-cli-tests-send-1]´) */),
            "fixture-private-token"
        );
        assert!(!format!("{request:?}").contains("fixture-private-token"));
        self.requests
            .lock()
            .unwrap()
            .push((request.uri().path().to_owned(), request.body().to_vec()));
        if self.fail {
            Err(crate::observation_export::ExportFailure::Unavailable)
        } else {
            Ok(http::Response::new(bytes::Bytes::new()))
        }
    }
}

fn export_fixture(fail: bool) -> (Arc<crate::observation_export::Bridge>, Arc<LocalExport>) {
    let transport = Arc::new(LocalExport {
        fail,
        ..LocalExport::default()
    });
    let config = crate::observation_export::ExportConfig {
        transport: transport.clone(),
        credential: PrivateString::new(SecretRole::Authentication, SecretString::from("fixture-private-token")),
    };
    let mut bridge = crate::observation_export::Bridge::new(config).unwrap();
    bridge.collection_timeout = Duration::from_secs(600);
    (Arc::new(bridge), transport)
}

fn assert_exported_operations(batch: &opentelemetry_sdk::metrics::data::ResourceMetrics, summary: &Value, expected: u64) {
    use opentelemetry_sdk::metrics::data::{AggregatedMetrics, MetricData};
    for (measure, outcome) in [("started_operations", ""), ("completed_operations", "success")] {
        let name = format!("{}__{measure}", STEMS[0]);
        let exported_name = if outcome.is_empty() {
            name.clone()
        } else {
            format!("{name}__{outcome}")
        };
        let metric = batch
            .scope_metrics()
            .flat_map(opentelemetry_sdk::metrics::data::ScopeMetrics::metrics)
            .find(|metric| metric.name() == exported_name)
            .expect("production collection contains operation counters");
        let AggregatedMetrics::U64(MetricData::Sum(sum)) = metric.data() else {
            panic!("operation counter is a sum");
        };
        let values: Vec<_> = sum
            .data_points()
            .map(opentelemetry_sdk::metrics::data::SumDataPoint::value)
            .collect();
        assert_eq!(values, [expected]);
        let local = summary["metrics"]["instruments"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == name && row["outcome"] == outcome)
            .unwrap();
        assert_eq!(local["counter"], expected);
    }
}

/// Claim: Production summarize exports the same started and completed atomic totals as its JSON summary before any snapshot, including across repeated collections; the local OTLP transport receives metric and span payloads with no credential in the request, and controlled transport failure only increments export loss.
/// ´claim:cli:provider-bridge-preserves-counts-and-secret-boundary´
/// ´test:unit:provider-bridge´
#[test]
fn provider_bridge() {
    use opentelemetry_sdk::metrics::data::{AggregatedMetrics, MetricData};
    let (bridge, _) = export_fixture(false);
    let capture = Capture::default();
    let observation = Observation::with_writer_bridge(
        capture.clone(),
        Arc::new(ManualClock(AtomicU64::new(0))),
        Some(bridge.clone()),
    )
    .unwrap();
    for expected in [1, 2] {
        observation
            .operation(OperationKind::Command, Value::Null)
            .finish(Outcome::Success, Value::Null);
        observation.summarize();
        assert_eq!(
            bridge.lost.load(Ordering::Relaxed),
            0,
            "provider-bridge: 600 s hang bound for collection acknowledgement deadline"
        );
        let rows = records(&observation, &capture);
        let summary = rows.iter().rev().find(|row| row["kind"] == "metric_summary").unwrap();
        let batches = bridge.exported.lock().unwrap();
        let batch = batches.last().expect("summarize exports before taking its JSON snapshot");
        assert_exported_operations(batch, summary, expected);
    }
    drop(observation);
    let (bridge, transport) = export_fixture(false);
    let recorder = JsonRecorder::with_meter(Some(&bridge.meter()));
    metrics::with_local_recorder(&recorder, || {
        metrics::counter!(format!("{}__work_bytes", STEMS[0])).increment(7);
    });
    let measured = bridge.collected();
    let snapshot = recorder.snapshot(true);
    let metric = measured
        .scope_metrics()
        .flat_map(opentelemetry_sdk::metrics::data::ScopeMetrics::metrics)
        .find(|metric| metric.name() == format!("{}__work_bytes", STEMS[0]))
        .unwrap();
    let AggregatedMetrics::U64(MetricData::Sum(sum)) = metric.data() else {
        panic!("counter must retain its integer sum");
    };
    assert_eq!(
        sum.data_points()
            .map(opentelemetry_sdk::metrics::data::SumDataPoint::value)
            .collect::<Vec<_>>(),
        [7]
    );
    assert_eq!(
        snapshot["instruments"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == metric.name())
            .unwrap()["counter"],
        7
    );
    let subscriber = tracing_subscriber::registry().with(tracing_opentelemetry::layer().with_tracer(bridge.tracer()));
    tracing::subscriber::with_default(subscriber, || {
        let _span = tracing::info_span!("rule:observe:spans", public_payload = "unfiltered-public-value").entered();
        tracing::info!(public_result = 23);
    });
    bridge.flush();
    assert_eq!(
        bridge.lost.load(Ordering::Relaxed),
        0,
        "provider-bridge: 600 s hang bound for export acknowledgement deadline"
    );
    let requests = transport.requests.lock().unwrap();
    assert!(requests.iter().any(|(path, body)| {
        path == "/v1/traces"
            && body
                .windows(b"unfiltered-public-value".len())
                .any(|bytes| bytes == b"unfiltered-public-value")
    }));
    assert!(requests.iter().any(|(path, body)| path == "/v1/metrics" && !body.is_empty()));
    assert_eq!(bridge.lost.load(Ordering::Relaxed), 0);
    assert_export_loss();
}

fn assert_export_loss() {
    use opentelemetry_sdk::metrics::data::{AggregatedMetrics, MetricData};
    let (mut blocked, _) = export_fixture(false);
    Arc::get_mut(&mut blocked).unwrap().collection_timeout = Duration::ZERO;
    // Holding the sink prevents acknowledgement independently of worker scheduling.
    let held = blocked.exported.lock().unwrap();
    blocked.flush();
    assert_eq!(blocked.lost.load(Ordering::Relaxed), 1);
    drop(held);
    Arc::get_mut(&mut blocked).unwrap().collection_timeout = Duration::from_secs(600);
    blocked.flush();
    assert_eq!(
        blocked.lost.load(Ordering::Relaxed),
        1,
        "provider-bridge: 600 s hang bound for post-timeout acknowledgement deadline"
    );
    assert_eq!(blocked.exported.lock().unwrap().len(), 2);
    let (failed, _) = export_fixture(true);
    let recorder = JsonRecorder::with_meter(Some(&failed.meter()));
    metrics::with_local_recorder(&recorder, || {
        metrics::counter!(format!("{}__work_bytes", STEMS[0])).increment(11);
    });
    failed.flush();
    let failure_count = failed.failures.lock().unwrap().len();
    assert_eq!(
        failure_count, 1,
        "provider-bridge: 600 s hang bound for transport-failure acknowledgement deadline"
    );
    assert_eq!(failed.lost.load(Ordering::Relaxed), 1);
    assert!(
        failed
            .failures
            .lock()
            .unwrap()
            .iter()
            .all(|error| !error.contains("fixture-private-token"))
    );
    let measured = failed.collected();
    let metric = measured
        .scope_metrics()
        .flat_map(opentelemetry_sdk::metrics::data::ScopeMetrics::metrics)
        .find(|metric| metric.name() == format!("{}__work_bytes", STEMS[0]))
        .unwrap();
    let AggregatedMetrics::U64(MetricData::Sum(sum)) = metric.data() else {
        panic!("counter remains present after export failure");
    };
    assert_eq!(
        sum.data_points()
            .map(opentelemetry_sdk::metrics::data::SumDataPoint::value)
            .collect::<Vec<_>>(),
        [11]
    );
}

/// Claim: An instrumented future re-enters the same labelled parent only while polled, includes the injected suspension interval, and leaves the polling thread outside its span after both pending and ready polls.
/// ´claim:cli:async-context-follows-polls-not-thread-lifetime´
/// ´test:unit:async-context´
#[test]
fn async_context() {
    use std::future::Future;
    use std::task::{Context, Poll, Waker};
    use tracing::Instrument;
    let (observation, clock, capture) = fixture();
    let subscriber = tracing_subscriber::registry().with(AccountingLayer(observation.clone(), None));
    tracing::subscriber::with_default(subscriber, || {
        let span = tracing::info_span!(
            "rule:observe:spans",
            execution_owner = "CLICOMMON",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "async-fixture"
        );
        let mut pending = true;
        let mut future = std::pin::pin!(
            async {
                std::future::poll_fn(|_| {
                    assert_eq!(tracing::Span::current().metadata().unwrap().name(), "rule:observe:spans");
                    if std::mem::take(&mut pending) {
                        Poll::Pending
                    } else {
                        Poll::Ready(())
                    }
                })
                .await;
                tracing::info!("return" = 23);
                23
            }
            .instrument(span),
        );
        let mut context = Context::from_waker(Waker::noop());
        assert!(future.as_mut().poll(&mut context).is_pending());
        assert!(tracing::Span::current().is_none());
        clock.0.store(250, Ordering::Relaxed);
        assert_eq!(future.as_mut().poll(&mut context), Poll::Ready(23));
        assert!(tracing::Span::current().is_none());
    });
    let rows = records(&observation, &capture);
    let completion = rows.iter().find(|row| row["event_kind"] == "completion").unwrap();
    assert_eq!(completion["detail"]["duration_seconds"], 0.25);
    assert_eq!(completion["detail"]["outcome"], "success");
    assert_eq!(completion["detail"]["result"], 23);
}

/// Claim: A Debug implementation that attempts nested observation cannot recurse into the accounting layer; the outer public field remains complete and the bounded loss counter names the rejected recursive attempt.
/// ´claim:cli:recursive-observation-is-loss-not-recursion´
/// ´test:unit:recursive-observation´
#[test]
fn recursive_observation() {
    struct Recursive<'a>(&'a Observation);
    impl std::fmt::Debug for Recursive<'_> {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            tracing::info!(nested = "attempt");
            assert!(Observing::enter(self.0).is_none());
            f.write_str("complete-public-field")
        }
    }
    let (observation, _, capture) = fixture();
    let subscriber = tracing_subscriber::registry().with(AccountingLayer(observation.clone(), None));
    tracing::subscriber::with_default(subscriber, || tracing::info!(payload=?Recursive(&observation)));
    // This is a loss-accounting control, not a complete-content witness.
    let rows = drained_records_with_loss(&observation, &capture);
    assert!(observation.lost.load(Ordering::Relaxed) > 0);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["fields"]["payload"], json!({"atom":"complete-public-field"}));
}

/// Claim: Dropping a polled but unfinished asynchronous operation closes its metering as cancelled, while no completion result is fabricated from the clock.
/// ´claim:cli:dropped-futures-record-cancellation-without-a-result´
/// ´test:unit:async-cancellation´
#[test]
fn async_cancellation() {
    use std::future::Future;
    use std::task::{Context, Waker};
    use tracing::Instrument;
    let (observation, _, capture) = fixture();
    let subscriber = tracing_subscriber::registry().with(AccountingLayer(observation.clone(), None));
    tracing::subscriber::with_default(subscriber, || {
        let span = tracing::info_span!(
            "rule:observe:spans",
            execution_owner = "CLICOMMON",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "cancel-fixture",
            asynchronous = true
        );
        let mut future = std::pin::pin!(std::future::pending::<()>().instrument(span));
        assert!(future.as_mut().poll(&mut Context::from_waker(Waker::noop())).is_pending());
    });
    let rows = records(&observation, &capture);
    let completion = rows.iter().find(|row| row["event_kind"] == "completion").unwrap();
    assert_eq!(completion["detail"]["outcome"], "cancelled");
    assert!(completion["detail"]["result"].is_null());
}

pub(crate) struct ManualClock(pub(crate) AtomicU64);
impl Clock for ManualClock {
    fn elapsed(&self) -> Duration {
        Duration::from_millis(self.0.load(Ordering::Relaxed))
    }
    fn utc(&self) -> Option<UtcInstant> {
        UtcInstant::parse("2026-10-23T00:00:00Z").ok()
    }
}
#[derive(Clone, Default)]
pub(crate) struct Capture(pub(crate) Arc<Mutex<Vec<u8>>>);
impl Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
/// Claim: With a writer blocked inside write and a zero injected drain deadline, guard destruction returns before release and reports one in-flight record separately from the queued-undelivered tail, while the independently captured synchronous status reconciles every attempt.
/// ´claim:cli:exit-reports-the-undelivered-tail´
/// ´test:unit:exit-reports-pending-delivery´
#[test]
fn exit_reports_pending_delivery() {
    struct Blocked {
        entered: mpsc::SyncSender<()>,
        release: mpsc::Receiver<()>,
    }
    impl Write for Blocked {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.entered.try_send(()).unwrap();
            receive(&self.release, "self.release");
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let (entered, entry) = mpsc::sync_channel(1);
    let (release, released) = mpsc::sync_channel(1);
    let status = Capture::default();
    let mut observation = Observation::with_writer(
        Blocked {
            entered,
            release: released,
        },
        Arc::new(ManualClock(AtomicU64::new(0))),
    )
    .unwrap();
    observation.final_writer = Arc::new(Mutex::new(Box::new(status.clone())));
    observation.refuse_drain_wait = true;
    observation.emit(json!({"kind":"trace","index":0}));
    entry
        .recv_timeout(Duration::from_secs(600))
        .unwrap_or_else(|error| match error {
            mpsc::RecvTimeoutError::Timeout => panic!("HANG awaiting observation acknowledgement; last state=pending"),
            mpsc::RecvTimeoutError::Disconnected => panic!("observation acknowledgement channel disconnected"),
        });
    for index in 1..241 {
        observation.emit(json!({"kind":"trace","index":index}));
    }
    let (finished, completion) = mpsc::sync_channel(1);
    let guard = BootstrapGuard(Some(observation.clone()));
    let thread = std::thread::spawn(move || {
        drop(guard);
        finished.try_send(()).unwrap();
    });
    // The deadline is injected as zero. This watchdog only prevents a broken
    // implementation from wedging the harness; release happens after the check.
    let returned = completion.recv_timeout(Duration::from_secs(600));
    release.try_send(()).unwrap();
    thread.join().unwrap();
    returned.unwrap_or_else(|error| match error {
        mpsc::RecvTimeoutError::Timeout => panic!("HANG awaiting guard drop acknowledgement after its injected deadline"),
        mpsc::RecvTimeoutError::Disconnected => panic!("guard drop acknowledgement channel disconnected"),
    });
    let row: Value = serde_json::from_slice(&status.0.lock().unwrap()).unwrap();
    assert_eq!(row["attempted_records"], 242);
    assert_eq!(row["delivered_records"], 0);
    assert_eq!(row["lost_records"], 0);
    assert_eq!(row["undelivered_records"], 241);
    assert_eq!(row["in_flight_records"], 1);
    assert_eq!(row["drain_timeouts"], 1);
    assert!(observation.closing.load(Ordering::Acquire));
}

/// Claim: Deep structured public values cross delivery without a JSON reparse limit; compact objects preserve every nested array and leaf while each inline envelope remains parseable by the ordinary JSON reader.
/// ´claim:cli:deep-public-payloads-remain-lossless´
/// ´test:unit:deep-payload-delivery´
#[test]
fn deep_payload_delivery() {
    let (observation, _, capture) = fixture();
    let mut value = json!("public-leaf");
    for _ in 0..160 {
        value = Value::Array(vec![value]);
    }
    let old_wire = serde_json::to_vec(&value).unwrap();
    assert!(
        serde_json::from_slice::<Value>(&old_wire)
            .unwrap_err()
            .to_string()
            .contains("recursion limit exceeded")
    );
    let directory = tempfile::tempdir().unwrap();
    let mut compacted = json!({"kind":"trace","payload":value.clone()});
    let started = std::time::Instant::now();
    content::compact(&mut compacted, directory.path()).unwrap();
    let elapsed = started.elapsed().as_secs_f64();
    let artifacts = std::fs::read_dir(directory.path().join("objects/sha256")).unwrap().count();
    crate::write_json_line(
        &mut crate::LockedStderrWriter::locked_stderr(),
        &json!({"kind":"compaction_witness","shape":"deep-160","wall_seconds":elapsed,"artifacts":artifacts}),
    )
    .unwrap();
    observation.emit(json!({"kind":"trace","payload":value}));
    let (done, drained) = mpsc::sync_channel(1);
    observation.flush_sender.try_send(done).unwrap();
    observation.sender.try_send(Message::Wake).unwrap();
    drained
        .recv_timeout(Duration::from_secs(600))
        .unwrap_or_else(|error| match error {
            mpsc::RecvTimeoutError::Timeout => panic!("HANG awaiting observation acknowledgement; last state=pending"),
            mpsc::RecvTimeoutError::Disconnected => panic!("observation acknowledgement channel disconnected"),
        });
    assert_eq!(
        observation.lost.load(Ordering::Relaxed),
        0,
        "OBSERVATION-CAPTURE-INCOMPLETE: lost records"
    );
    let row: Value = serde_json::from_slice(&capture.0.lock().unwrap()).unwrap();
    let mut current = row["payload"].clone();
    let mut depth = 0;
    loop {
        if let Some(path) = current["artifact"]["path"].as_str() {
            current = serde_json::from_slice(&std::fs::read(content::root().unwrap().join(path)).unwrap()).unwrap();
        } else if let Some(values) = current.as_array() {
            assert_eq!(values.len(), 1);
            current = values[0].clone();
            depth += 1;
        } else {
            break;
        }
    }
    assert_eq!(depth, 160);
    assert_eq!(current, "public-leaf");
    assert_eq!(observation.lost.load(Ordering::Relaxed), 0);
    assert!(
        observation
            .loss_causes
            .0
            .iter()
            .all(|count| count.load(Ordering::Relaxed) == 0)
    );
}

pub(crate) fn fixture() -> (Observation, Arc<ManualClock>, Capture) {
    let clock = Arc::new(ManualClock(AtomicU64::new(0)));
    let capture = Capture::default();
    (
        {
            let mut observation = Observation::with_writer(capture.clone(), clock.clone()).unwrap();
            observation.final_writer = Arc::new(Mutex::new(Box::new(capture.clone())));
            observation.full_trace = true;
            observation
        },
        clock,
        capture,
    )
}
pub(crate) fn fixture_installation(arguments: Value) -> (OriginInstallation, Observation, Arc<ManualClock>, Capture) {
    let (observation, clock, capture) = fixture();
    let installation = OriginInstallation::from_guard(BootstrapGuard(Some(observation.clone())), arguments);
    (installation, observation, clock, capture)
}
pub(crate) fn with_fixture_subscriber<T>(observation: &Observation, run: impl FnOnce() -> T) -> T {
    let subscriber = tracing_subscriber::registry().with(AccountingLayer(observation.clone(), None));
    tracing::subscriber::with_default(subscriber, run)
}
pub(crate) fn existing_path_records() -> Vec<Value> {
    let (observation, clock, capture) = fixture();
    let root = observation.operation(OperationKind::Command, json!({"command":"fixture"}));
    clock.0.store(100, Ordering::Relaxed);
    let child = root.child(OperationKind::PublicCli, json!({"operation":"fixture-child"}));
    clock.0.store(250, Ordering::Relaxed);
    child.finish(Outcome::Success, json!({"child":"done"}));
    with_fixture_subscriber(&observation, || {
        clock.0.store(300, Ordering::Relaxed);
        let parent = tracing::info_span!(
            "rule:observe:spans",
            execution_owner = "CLICOMMON",
            source_item = "fixture-parent"
        );
        let parent_entered = parent.enter();
        clock.0.store(350, Ordering::Relaxed);
        let nested = tracing::info_span!(
            "rule:observe:spans",
            execution_owner = "CLICOMMON",
            source_item = "fixture-nested"
        );
        let nested_entered = nested.enter();
        clock.0.store(400, Ordering::Relaxed);
        drop(nested_entered);
        drop(nested);
        clock.0.store(450, Ordering::Relaxed);
        drop(parent_entered);
        drop(parent);
    });
    clock.0.store(500, Ordering::Relaxed);
    root.finish(Outcome::Success, json!({"root":"done"}));
    records(&observation, &capture)
        .into_iter()
        .filter(|row| row["kind"] == "metering")
        .collect()
}
pub(crate) fn records(observation: &Observation, capture: &Capture) -> Vec<Value> {
    if observation.closing.load(Ordering::Acquire) {
        // These callers have returned from guard destruction and its final status write.
        let rows = captured_records(capture);
        let statuses: Vec<_> = rows.iter().filter(|row| row["kind"] == "observation_status").collect();
        assert_eq!(statuses.len(), 1, "OBSERVATION-CAPTURE-INCOMPLETE: final status");
        for field in ["lost_records", "undelivered_records", "in_flight_records", "drain_timeouts"] {
            assert_eq!(
                statuses[0][field], 0,
                "OBSERVATION-CAPTURE-INCOMPLETE: {field}; status={}",
                statuses[0]
            );
        }
        assert_eq!(
            statuses[0]["attempted_records"], statuses[0]["delivered_records"],
            "OBSERVATION-CAPTURE-INCOMPLETE: accounting; status={}",
            statuses[0]
        );
        assert_eq!(
            statuses[0]["delivered_records"].as_u64().unwrap(),
            u64::try_from(rows.len() - 1).unwrap(),
            "OBSERVATION-CAPTURE-INCOMPLETE: captured records; status={}",
            statuses[0]
        );
        rows
    } else {
        drained_records(observation, capture)
    }
}
fn drained_records(observation: &Observation, capture: &Capture) -> Vec<Value> {
    let rows = drained_records_with_loss(observation, capture);
    assert_eq!(
        observation.lost.load(Ordering::Relaxed),
        0,
        "OBSERVATION-CAPTURE-INCOMPLETE: lost records"
    );
    assert_eq!(
        observation.attempted.load(Ordering::Relaxed),
        observation.delivered.load(Ordering::Relaxed),
        "OBSERVATION-CAPTURE-INCOMPLETE: accounting; captured={rows:?}"
    );
    rows
}
fn drained_records_with_loss(observation: &Observation, capture: &Capture) -> Vec<Value> {
    // Inspect only after the delivery thread acknowledges the requested drain.
    // The production flush deadline is not evidence that this buffer is ready.
    let (done, drained) = mpsc::sync_channel(1);
    observation.flush_sender.try_send(done).unwrap();
    observation.sender.try_send(Message::Wake).unwrap();
    drained
        .recv_timeout(Duration::from_secs(600))
        .expect("capture: 600 s drain acknowledgement hang bound");
    captured_records(capture)
}
fn captured_records(capture: &Capture) -> Vec<Value> {
    capture
        .0
        .lock()
        .unwrap()
        .split(|b| *b == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_slice(line).unwrap())
        .collect()
}

/// Claim: Injected entry and terminal instants include a wait and a nested child's interval in the parent, while each operation retains its own bytes and explicit resource accuracy.
/// ´claim:cli:metering-preserves-inclusive-time-and-owned-work´
/// ´test:unit:inclusive-metering´
#[test]
fn inclusive_metering() {
    let (observation, clock, capture) = fixture();
    let mut parent = observation.operation(OperationKind::Command, json!({"input":"public"}));
    parent.work_bytes(7);
    parent.resources(12, Accuracy::Exact, 12, Accuracy::Exact);
    clock.0.store(100, Ordering::Relaxed);
    let mut child = parent.child(OperationKind::Child, json!({"argv":["child"]}));
    child.work_bytes(3);
    child.resources(5, Accuracy::Estimated, 8, Accuracy::Exact);
    child.resources(2, Accuracy::Exact, 10, Accuracy::Estimated);
    clock.0.store(350, Ordering::Relaxed);
    child.finish(Outcome::Refusal, json!({"reason":"fixture"}));
    parent.resources(2, Accuracy::Exact, 20, Accuracy::Exact);
    clock.0.store(500, Ordering::Relaxed);
    parent.finish(Outcome::Success, json!("done"));
    let rows = drained_records(&observation, &capture);
    let completed: Vec<_> = rows.iter().filter(|r| r["event_kind"] == "completion").collect();
    assert_eq!(completed[0]["detail"]["duration_seconds"], 0.25);
    assert_eq!(completed[1]["detail"]["duration_seconds"], 0.5);
    assert_eq!(completed[0]["parent_id"], completed[1]["operation_id"]);
    assert_eq!(completed[0]["detail"]["work"]["value"], 3);
    assert_eq!(completed[1]["detail"]["work"]["value"], 7);
    assert_eq!(completed[1]["detail"]["resources"]["high_water"]["value"], 12);
    assert_eq!(completed[1]["detail"]["resources"]["current"]["value"], 2);
    assert_eq!(completed[1]["detail"]["resources"]["cumulative"]["value"], 20);
    assert_eq!(completed[0]["detail"]["resources"]["current"]["accuracy"], "exact");
    assert_eq!(completed[0]["detail"]["resources"]["high_water"]["accuracy"], "estimated");
    assert_eq!(completed[0]["detail"]["resources"]["cumulative"]["accuracy"], "estimated");
    assert!(completed[0]["detail"]["resources"]["cpu_seconds"]["value"].is_null());
    let mut overflow = observation.operation(OperationKind::Command, Value::Null);
    overflow.work_bytes(u64::MAX);
    overflow.work_bytes(1);
    overflow.finish(Outcome::Success, Value::Null);
    let rows = drained_records(&observation, &capture);
    let detail = &rows.last().unwrap()["detail"];
    assert!(detail["work"]["value"].is_null());
    assert_eq!(detail["work"]["accuracy"], "unavailable; counter overflow");
    assert_eq!(detail["outcome"], "success");
    let mut missing = observation.operation(OperationKind::Command, Value::Null);
    missing.resources(9, Accuracy::Exact, 12, Accuracy::Estimated);
    missing.resources(0, Accuracy::Unavailable, 15, Accuracy::Exact);
    missing.finish(Outcome::Success, Value::Null);
    let rows = drained_records(&observation, &capture);
    let resources = &rows.last().unwrap()["detail"]["resources"];
    assert!(resources["current"]["value"].is_null());
    assert_eq!(resources["current"]["accuracy"], "unavailable");
    assert_eq!(resources["high_water"]["value"], 9);
    assert_eq!(resources["high_water"]["accuracy"], "exact");
    assert_eq!(resources["cumulative"]["value"], 15);
    assert_eq!(resources["cumulative"]["accuracy"], "exact");
}

/// Claim: Explicit error and cancellation, ordinary drop and unwinding produce four distinct terminal classes, with unavailable resources remaining null and every active gauge returning to zero.
/// ´claim:cli:terminal-accounting-distinguishes-incomplete-work´
/// ´test:unit:terminal-accounting´
#[test]
fn terminal_accounting() {
    let (observation, _, capture) = fixture();
    for outcome in [Outcome::Error, Outcome::Cancelled] {
        observation
            .operation(OperationKind::Command, Value::Null)
            .finish(outcome, Value::Null);
    }
    drop(observation.operation(OperationKind::Command, Value::Null));
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _operation = observation.operation(OperationKind::Command, Value::Null);
        panic!("public panic");
    }));
    assert!(caught.is_err());
    let rows = records(&observation, &capture);
    let completed: Vec<_> = rows.iter().filter(|r| r["event_kind"] == "completion").collect();
    assert_eq!(
        completed
            .iter()
            .map(|r| r["detail"]["outcome"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["error", "cancelled", "incomplete", "unwinding"]
    );
    assert!(
        completed
            .iter()
            .all(|r| r["detail"]["resources"]["current"]["value"].is_null())
    );
    let snapshot = observation.recorder.snapshot(true);
    assert!(
        snapshot["instruments"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["name"].as_str().unwrap().ends_with("active_operations"))
            .all(|r| r["gauge"] == 0.0)
    );
}

/// Claim: A backward injected clock yields unavailable duration rather than a negative or invented elapsed value, without changing the explicit success outcome.
/// ´claim:cli:invalid-clock-cannot-change-outcome´
/// ´test:unit:backward-clock´
#[test]
fn backward_clock() {
    let (observation, clock, capture) = fixture();
    clock.0.store(100, Ordering::Relaxed);
    let operation = observation.operation(OperationKind::Command, Value::Null);
    clock.0.store(0, Ordering::Relaxed);
    operation.finish(Outcome::Success, Value::Null);
    let rows = records(&observation, &capture);
    let detail = &rows.last().unwrap()["detail"];
    assert!(detail["duration_seconds"].is_null());
    assert_eq!(detail["outcome"], "success");
}

/// Claim: UTC input must name Z and a valid calendar date; naive, offset, malformed fraction and impossible dates refuse by their own input class.
/// ´claim:cli:utc-input-never-infers-a-zone´
/// ´test:unit:explicit-utc´
#[test]
fn explicit_utc() {
    for valid in ["2024-02-29T23:59:59Z", "2026-10-23T00:00:00.123Z"] {
        assert!(UtcInstant::parse(valid).is_ok());
    }
    assert_eq!(UtcInstant::parse("2026-10-23T00:00:00").unwrap_err(), "naive instant refused");
    assert_eq!(
        UtcInstant::parse("2026-10-23T00:00:00+00:00").unwrap_err(),
        "offset instant refused"
    );
    for invalid in [
        "2025-02-29T00:00:00Z",
        "2026-10-23T24:00:00Z",
        "2026-10-23T00:00:00.Z",
        "2026-10-23T00:00:00.aZ",
    ] {
        assert_eq!(UtcInstant::parse(invalid).unwrap_err(), "malformed UTC instant");
    }
}

/// Claim: Secret string and byte carriers display only their finite role and marker through Debug, including a nested error chain; the sentinel never becomes ordinary error text.
/// ´claim:cli:secret-carriers-protect-nested-errors´
/// ´test:unit:secret-representations´
#[test]
fn secret_representations() {
    #[derive(Debug, thiserror::Error)]
    #[error("connection failed: {private:?}")]
    struct Inner {
        private: PrivateString,
    }
    #[derive(Debug, thiserror::Error)]
    #[error("request failed: {0}")]
    struct Outer(#[source] Inner);
    let secret = PrivateString::new(SecretRole::Authentication, SecretString::from("private-sentinel"));
    let bytes = PrivateBytes::new(SecretRole::SigningKey, SecretBox::new(Box::new(*b"private-sentinel")));
    assert_eq!(
        format!("{secret:?}"),
        "PrivateString { role: Authentication, value: [REDACTED] }"
    );
    assert_eq!(format!("{bytes:?}"), "PrivateBytes { role: SigningKey, value: [REDACTED] }");
    let error = Outer(Inner { private: secret });
    let observed = format!("{error}: {error:?}");
    assert!(!observed.contains("private-sentinel"));
    assert!(observed.contains("Authentication"));
    assert!(observed.contains("[REDACTED]"));
    assert!(format!("{:?}", bytes.secret()).contains("REDACTED"));
    let (observation, _, capture) = fixture();
    let subscriber = tracing_subscriber::registry().with(AccountingLayer(observation.clone(), None));
    tracing::subscriber::with_default(subscriber, || tracing::error!(error = ?error, "nested private field"));
    let emitted = serde_json::to_string(&drained_records(&observation, &capture)).unwrap();
    assert!(!emitted.contains("private-sentinel"));
    assert!(emitted.contains("Authentication"));
    assert!(emitted.contains("[REDACTED]"));
}

/// Claim: Unknown metric names, arbitrary attributes and wrong instrument kinds cannot allocate series; a declared counter is shared by handles and the snapshot and loss is explicit.
/// ´claim:cli:metric-series-are-declared-and-bounded´
/// ´test:unit:metric-registry´
#[test]
fn metric_registry() {
    let recorder = JsonRecorder::new();
    metrics::with_local_recorder(&recorder, || {
        metrics::counter!(format!("{}__work_bytes", STEMS[0])).increment(7);
        metrics::counter!("unknown").increment(9);
        metrics::counter!(format!("{}__work_bytes",STEMS[0]),"request"=>"unbounded").increment(11);
        metrics::gauge!(format!("{}__work_bytes", STEMS[0])).set(12.0);
    });
    metrics::with_local_recorder(&recorder, || {
        metrics::counter!("records__peernetwork__sig__design__records__started_operations", "operation" => "validate-record")
            .increment(1);
        metrics::counter!("records__peernetwork__sig__design__records__started_operations", "operation" => "unregistered")
            .increment(1);
    });
    let observed = recorder.snapshot(false);
    assert!(serde_json::to_vec(&observed).unwrap().len() < INLINE_BYTES);
    assert_eq!(observed["instruments"].as_array().unwrap().len(), 2);
    let snapshot = recorder.snapshot(true);
    let rows = snapshot["instruments"].as_array().unwrap();
    let records_series = 15 + 7 * crate::observation_metrics::RECORDS_OPERATIONS.len();
    let raw_bytes = serde_json::to_vec(&snapshot).unwrap().len();
    assert_eq!(rows.len(), (STEMS.len() - 1) * 14 + records_series + 13);
    assert_eq!(observed["declared_but_unobserved"], rows.len() - 2);
    let directory = tempfile::tempdir().unwrap();
    let mut encoded = snapshot.clone();
    content::compact(&mut encoded, directory.path()).unwrap();
    let compact_bytes = serde_json::to_vec(&encoded).unwrap().len();
    let artifacts = std::fs::read_dir(directory.path().join("objects/sha256")).map_or(0, Iterator::count);
    crate::emit(
        &json!({"kind":"metric_roster_measurement","raw_bytes":raw_bytes,"compact_bytes":compact_bytes,"artifacts":artifacts}),
    )
    .unwrap();
    assert!(serde_json::to_vec(&encoded).unwrap().len() < RECORD_LIMIT);
    if let Some(path) = encoded["instruments"]["artifact"]["path"].as_str() {
        let bytes = std::fs::read(directory.path().join(path)).unwrap();
        encoded["instruments"] = serde_json::from_slice(&bytes).unwrap();
    }
    assert_eq!(encoded, snapshot);
    assert!(!rows.iter().any(|row| row["operation"] == "unregistered"));
    assert_eq!(
        rows.iter()
            .find(
                |row| row["name"] == "records__peernetwork__sig__design__records__started_operations"
                    && row["operation"] == "validate-record"
            )
            .unwrap()["counter"],
        1
    );
    for stem in STEMS {
        let count = rows
            .iter()
            .filter(|row| row["name"].as_str().unwrap().starts_with(stem))
            .count();
        assert_eq!(
            count,
            if stem == "records__peernetwork__sig__design__records" {
                records_series
            } else if stem == "host__peernetwork__sig__design__storage" {
                27
            } else {
                14
            }
        );
    }
    assert_eq!(snapshot["lost_updates"], 4);
    assert_eq!(
        rows.iter()
            .find(|r| r["name"] == format!("{}__work_bytes", STEMS[0]))
            .unwrap()["counter"],
        7
    );
}

/// Claim: Trace filtering removes delivered events but cannot remove operation completions or their work; admitted trace events retain full public fields and nested span data.
/// ´claim:cli:accounting-survives-trace-filtering´
/// ´test:unit:filtered-accounting´
#[test]
fn filtered_accounting() {
    let (observation, _, capture) = fixture();
    let subscriber = tracing_subscriber::registry().with(AccountingLayer(
        observation.clone(),
        Some(tracing_subscriber::EnvFilter::new("off")),
    ));
    tracing::subscriber::with_default(subscriber, || {
        let mut operation = observation.operation(OperationKind::Command, json!({"argument":"public-token-value"}));
        tracing::info!(payload = "public-token-value", "filtered");
        operation.work_bytes(5);
        operation.finish(Outcome::Success, Value::Null);
    });
    let rows = records(&observation, &capture);
    assert!(!rows.iter().any(|r| r["kind"] == "trace"));
    assert_eq!(rows.last().unwrap()["detail"]["work"]["value"], 5);
    let subscriber = tracing_subscriber::registry().with(AccountingLayer(observation.clone(), None));
    tracing::subscriber::with_default(subscriber, || {
        let span = tracing::info_span!("rule:observe:metering", public = "whole value");
        let _entered = span.enter();
        tracing::info!(payload = "public-token-value", "delivered");
    });
    let rows = records(&observation, &capture);
    let trace = rows.iter().find(|r| r["kind"] == "trace").unwrap();
    assert_eq!(trace["fields"]["payload"], "public-token-value");
    assert_eq!(trace["spans"][0]["fields"]["public"], "whole value");
}

/// Claim: Exhausted byte capacity, full queues and disconnected sinks increment loss while terminal metrics still account success and zero active work; injected capacity proves refusal without large allocations or waits.
/// ´claim:cli:observation-loss-is-nonbinding´
/// ´test:unit:bounded-loss´
#[test]
fn bounded_loss() {
    let (observation, _, capture) = fixture();
    observation.queued_bytes.store(CAPTURE_LIMIT as u64, Ordering::Relaxed);
    observation.emit(json!({"payload":"public"}));
    assert_eq!(observation.lost.load(Ordering::Relaxed), 1);
    observation.queued_bytes.store(0, Ordering::Relaxed);
    let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| records(&observation, &capture)));
    let failure = refused.expect_err("lost record must refuse complete-content inspection");
    let diagnostic = failure.downcast_ref::<String>().unwrap();
    assert!(diagnostic.contains("OBSERVATION-CAPTURE-INCOMPLETE: lost records"));
    let (sender, receiver) = mpsc::sync_channel(1);
    let mut bounded = observation.clone();
    bounded.sender = sender;
    bounded.emit(json!({"one":1}));
    bounded.emit(json!({"two":2}));
    assert_eq!(bounded.lost.load(Ordering::Relaxed), 2);
    drop(receiver);
    bounded.emit(json!({"three":3}));
    assert_eq!(bounded.lost.load(Ordering::Relaxed), 3);
    bounded
        .operation(OperationKind::Command, Value::Null)
        .finish(Outcome::Success, json!(0));
    assert_eq!(bounded.lost.load(Ordering::Relaxed), 5);
    let snapshot = bounded.recorder.snapshot(true);
    let instruments = snapshot["instruments"].as_array().unwrap();
    assert_eq!(
        instruments
            .iter()
            .find(|r| r["name"] == format!("{}__completed_operations", STEMS[0]) && r["outcome"] == "success")
            .unwrap()["counter"],
        1
    );
    assert_eq!(
        instruments
            .iter()
            .find(|r| r["name"] == format!("{}__active_operations", STEMS[0]))
            .unwrap()["gauge"],
        0.0
    );
}

/// Claim: A 256-branch payload below the declared size and nesting limits stays inline; reaching the nesting limit creates exactly one shared subtree object, and both that object and its envelope parse with the default JSON reader without a timing verdict.
/// ´claim:cli:compaction-chunks-only-required-nesting´
/// ´test:unit:compaction-branching´
#[test]
fn compaction_branching() {
    let directory = tempfile::tempdir().unwrap();
    let payload = Value::Array((0..256).map(|i| json!({"public":i})).collect());
    let mut shallow = json!({"kind":"trace","payload":payload.clone()});
    content::compact(&mut shallow, directory.path()).unwrap();
    assert_eq!(shallow["payload"], payload);
    assert!(!directory.path().join("objects").exists());
    let mut deep = payload;
    for _ in 0..content::INLINE_NESTING - 3 {
        deep = Value::Array(vec![deep]);
    }
    let mut below = json!({"kind":"trace","payload":deep.clone()});
    content::compact(&mut below, directory.path()).unwrap();
    assert_eq!(below["payload"], deep);
    assert!(!directory.path().join("objects").exists());
    deep = Value::Array(vec![deep]);
    let mut record = json!({"kind":"trace","payload":deep});
    let started = std::time::Instant::now();
    content::compact(&mut record, directory.path()).unwrap();
    let elapsed = started.elapsed().as_secs_f64();
    let artifacts = std::fs::read_dir(directory.path().join("objects/sha256")).unwrap().count();
    crate::write_json_line(
        &mut crate::LockedStderrWriter::locked_stderr(),
        &json!({"kind":"compaction_witness","shape":"branches-256","wall_seconds":elapsed,"artifacts":artifacts}),
    )
    .unwrap();
    assert_eq!(artifacts, 1);
    let object = record["payload"]["artifact"]["path"].as_str().unwrap();
    let _object: Value = serde_json::from_slice(&std::fs::read(directory.path().join(object)).unwrap()).unwrap();
    let encoded = serde_json::to_vec(&record).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&encoded).unwrap(), record);
}

/// Claim: A record paused after compaction but before publication cannot reach the writer after guard drop closes the queue; its attempt remains queued-undelivered with no in-flight reservation.
/// ´claim:cli:cutoff-refuses-unstarted-publication´
/// ´test:unit:cutoff-before-publication´
#[test]
fn cutoff_before_publication() {
    let (mut observation, _, capture) = fixture();
    observation.refuse_drain_wait = true;
    let status = Capture::default();
    observation.final_writer = Arc::new(Mutex::new(Box::new(status.clone())));
    let (entered, entry) = mpsc::sync_channel(1);
    let (release, released) = mpsc::sync_channel(1);
    let (finished, completion) = mpsc::sync_channel(1);
    *observation.before_publication.lock().unwrap() = Some(Box::new(move || {
        entered.try_send(()).unwrap();
        receive(&released, "released");
        finished.try_send(()).unwrap();
    }));
    observation.emit(json!({"kind":"trace","public":"queued"}));
    entry
        .recv_timeout(Duration::from_secs(600))
        .unwrap_or_else(|error| match error {
            mpsc::RecvTimeoutError::Timeout => panic!("HANG awaiting observation acknowledgement; last state=pending"),
            mpsc::RecvTimeoutError::Disconnected => panic!("observation acknowledgement channel disconnected"),
        });
    drop(BootstrapGuard(Some(observation.clone())));
    release.try_send(()).unwrap();
    completion
        .recv_timeout(Duration::from_secs(600))
        .unwrap_or_else(|error| match error {
            mpsc::RecvTimeoutError::Timeout => panic!("HANG awaiting observation acknowledgement; last state=pending"),
            mpsc::RecvTimeoutError::Disconnected => panic!("observation acknowledgement channel disconnected"),
        });
    // A flush acknowledgement or disconnect follows the resumed delivery.
    observation.refuse_drain_wait = false;
    observation.flush_for(Duration::from_secs(30));
    let row: Value = serde_json::from_slice(&status.0.lock().unwrap()).unwrap();
    assert_eq!(row["attempted_records"], 2);
    assert_eq!(row["delivered_records"], 0);
    assert_eq!(row["in_flight_records"], 0);
    assert_eq!(row["undelivered_records"], 2);
    assert!(capture.0.lock().unwrap().is_empty());
}

/// Claim: With records and final status sharing a transport lock, a write already in flight at an injected cutoff precedes the status and reconciles exactly as one in-flight record, while the queued summary remains undelivered.
/// ´claim:cli:shared-transport-cutoff-reconciles-exactly´
/// ´test:unit:shared-transport-cutoff´
#[test]
fn shared_transport_cutoff() {
    struct RecordWriter {
        capture: Capture,
        entered: mpsc::SyncSender<()>,
        release: mpsc::Receiver<()>,
    }
    impl Write for RecordWriter {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let mut capture = self.capture.0.lock().unwrap();
            self.entered.try_send(()).unwrap();
            receive(&self.release, "self.release");
            capture.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    struct StatusWriter {
        capture: Capture,
        cutoff: Option<mpsc::SyncSender<()>>,
    }
    impl Write for StatusWriter {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if let Some(cutoff) = self.cutoff.take() {
                cutoff.try_send(()).unwrap();
            }
            self.capture.write(bytes)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let capture = Capture::default();
    let (entered, entry) = mpsc::sync_channel(1);
    let (release, released) = mpsc::sync_channel(1);
    let (cutoff, at_cutoff) = mpsc::sync_channel(1);
    let mut observation = Observation::with_writer(
        RecordWriter {
            capture: capture.clone(),
            entered,
            release: released,
        },
        Arc::new(ManualClock(AtomicU64::new(0))),
    )
    .unwrap();
    observation.refuse_drain_wait = true;
    observation.final_writer = Arc::new(Mutex::new(Box::new(StatusWriter {
        capture: capture.clone(),
        cutoff: Some(cutoff),
    })));
    observation.emit(json!({"kind":"trace"}));
    entry
        .recv_timeout(Duration::from_secs(600))
        .unwrap_or_else(|error| match error {
            mpsc::RecvTimeoutError::Timeout => panic!("HANG awaiting observation acknowledgement; last state=pending"),
            mpsc::RecvTimeoutError::Disconnected => panic!("observation acknowledgement channel disconnected"),
        });
    let guard = BootstrapGuard(Some(observation));
    let thread = std::thread::spawn(move || drop(guard));
    at_cutoff
        .recv_timeout(Duration::from_secs(600))
        .unwrap_or_else(|error| match error {
            mpsc::RecvTimeoutError::Timeout => panic!("HANG awaiting observation acknowledgement; last state=pending"),
            mpsc::RecvTimeoutError::Disconnected => panic!("observation acknowledgement channel disconnected"),
        });
    release.try_send(()).unwrap();
    thread.join().unwrap();
    let bytes = capture.0.lock().unwrap();
    let rows: Vec<Value> = bytes
        .split(|b| *b == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_slice(line).unwrap())
        .collect();
    let status = rows.last().unwrap();
    assert_eq!(status["kind"], "observation_status");
    assert_eq!(status["delivered_records"], 0);
    assert_eq!(status["in_flight_records"], 1);
    assert_eq!(status["lost_records"], 0);
    assert_eq!(status["undelivered_records"], 1);
    assert_eq!(status["attempted_records"], 2);
    assert_eq!(rows.len() - 1, 1);
}

/// Claim: Holding every totals mutex cannot lose or hide started and completed counter updates from eight concurrent writers; gauge and histogram contention remains reported separately, without blocking the writers.
/// ´claim:cli:operation-counters-survive-contention´
/// ´test:unit:counter-contention´
#[test]
fn counter_contention() {
    let recorder = JsonRecorder::new();
    recorder.with_locked_totals(|| {
        std::thread::scope(|scope| {
            for _ in 0..8 {
                let recorder = &recorder;
                scope.spawn(move || metrics::with_local_recorder(recorder, || {
                    let started = metrics::counter!(format!("{}__started_operations", STEMS[0]));
                    let completed = metrics::counter!(format!("{}__completed_operations", STEMS[0]), "outcome" => "success");
                    for _ in 0..1000 { started.increment(1); completed.increment(1); }
                }));
            }
        });
        let summary = recorder.snapshot(true);
        let count = |suffix: &str| summary["instruments"].as_array().unwrap().iter().filter(|r| r["name"] == format!("{}__{suffix}",STEMS[0])).filter_map(|r|r["counter"].as_u64()).sum::<u64>();
        crate::emit(&json!({"kind":"counter_contention","expected_each":8000,"started":count("started_operations"),"completed":count("completed_operations"),"lost_counter_updates":summary["lost_counter_updates"],"other_loss":summary["lost_updates"]})).unwrap();
        assert_eq!(count("started_operations"),8000);
        assert_eq!(count("completed_operations"),8000);
        assert_eq!(summary["counter_accuracy"],"exact");
        assert_eq!(summary["lost_counter_updates"],0);
        assert!(summary["lost_updates"].as_u64().unwrap()>0);
    });
}

/// Claim: A HOST-labelled store operation is counted and timed under its own registered stem at default and trace, and never charged to a different owner.
/// ´claim:cli:host-operations-retain-owner-accounting´
/// ´test:unit:host-owner-accounting´
#[test]
fn host_owner_accounting() {
    if !isolated_span_witness("observation::tests::host_owner_accounting") {
        return;
    }
    for trace in [false, true] {
        let (mut observation, clock, capture) = fixture();
        observation.full_trace = trace;
        let subscriber = tracing_subscriber::registry().with(AccountingLayer(observation.clone(), None));
        tracing::subscriber::with_default(subscriber, || {
            let operation = scope("HOST", "sig:design:storage", "store-link", &());
            clock.0.store(250, Ordering::Relaxed);
            operation.finish_with(Outcome::Success, &());
        });
        drop(BootstrapGuard(Some(observation.clone())));
        let rows = records(&observation, &capture);
        let mut instruments = rows.iter().find(|row| row["kind"] == "metric_summary").unwrap()["metrics"]["instruments"].clone();
        if let Some(path) = instruments["artifact"]["path"].as_str() {
            let bytes = std::fs::read(content::root().unwrap().join(path)).unwrap();
            assert_eq!(instruments["artifact"]["length_bytes"], bytes.len());
            assert_eq!(instruments["artifact"]["digest"], digest_hex(&bytes));
            instruments = serde_json::from_slice(&bytes).unwrap();
        }
        let series = instruments.as_array().unwrap();
        let started = series
            .iter()
            .find(|row| row["name"] == "host__peernetwork__sig__design__storage__started_operations")
            .unwrap();
        assert_eq!(started["counter"], 1);
        let elapsed = series
            .iter()
            .find(|row| row["name"] == "host__peernetwork__sig__design__storage__elapsed_seconds")
            .unwrap();
        assert_eq!(elapsed["count"], 1);
        assert_eq!(elapsed["sum"], 0.25);
        assert!(
            series
                .iter()
                .filter(|row| row["name"].as_str().unwrap().ends_with("started_operations")
                    && !row["name"].as_str().unwrap().starts_with("host__"))
                .all(|row| row["counter"] == 0)
        );
    }
}

/// Only the exact moved gross constructor keeps the existing RECORDS series.
/// Each near miss changes one of the three matching fields, in both modes.
/// ´test:unit:domain-gross-attribution´
#[test]
fn domain_gross_attribution() {
    if !isolated_span_witness("observation::tests::domain_gross_attribution") {
        return;
    }
    for trace in [false, true] {
        for (owner, operation, source_item, expected) in [
            ("DOMAIN", "gross-amount-from-be-bytes", "frame::GrossAmount::from_be_bytes", 1),
            (
                "DOMAIN",
                "gross-amount-from-be-bytes-other",
                "frame::GrossAmount::from_be_bytes",
                0,
            ),
            (
                "DOMAIN",
                "gross-amount-from-be-bytes",
                "frame::GrossAmount::from_be_bytes_other",
                0,
            ),
            (
                "ACTAUTH",
                "gross-amount-from-be-bytes",
                "frame::GrossAmount::from_be_bytes",
                0,
            ),
        ] {
            let (mut observation, _, capture) = fixture();
            observation.full_trace = trace;
            let subscriber = tracing_subscriber::registry().with(AccountingLayer(observation.clone(), None));
            tracing::subscriber::with_default(subscriber, || {
                let span = tracing::info_span!(
                    "amend:identity:frame-document-design",
                    execution_owner = owner,
                    claim_owner = "PEERNETWORK",
                    claim_label = "amend:identity:frame-document-design",
                    operation = operation,
                    source_item = source_item,
                );
                let _entered = span.enter();
            });
            drop(BootstrapGuard(Some(observation.clone())));
            let rows = records(&observation, &capture);
            let mut instruments =
                rows.iter().find(|row| row["kind"] == "metric_summary").expect("summary")["metrics"]["instruments"].clone();
            if let Some(path) = instruments["artifact"]["path"].as_str() {
                let bytes = std::fs::read(content::root().expect("root").join(path)).expect("artifact");
                instruments = serde_json::from_slice(&bytes).expect("instruments");
            }
            let count: u64 = instruments
                .as_array()
                .expect("series")
                .iter()
                .filter(|row| row["name"] == "records__peernetwork__sig__design__records__started_operations")
                .map(|row| row["counter"].as_u64().expect("counter"))
                .sum();
            assert_eq!(
                count, expected,
                "trace={trace}, owner={owner}, operation={operation}, item={source_item}"
            );
            let work_count: u64 = instruments
                .as_array()
                .expect("series")
                .iter()
                .filter(|row| row["name"] == "records__peernetwork__sig__design__records__work_operations")
                .map(|row| row["counter"].as_u64().expect("counter"))
                .sum();
            assert_eq!(
                work_count, expected,
                "unlabelled work: trace={trace}, owner={owner}, operation={operation}, item={source_item}"
            );
        }
    }
}

/// Claim: Storage commit, rollback and query measurements use only HOST's finite declared series; unrelated owners and an undeclared storage name cannot acquire a series.
/// ´claim:cli:storage-instruments-retain-bounded-owner-accounting´
/// ´test:unit:storage-instrument-accounting´
#[test]
fn storage_instrument_accounting() {
    let (observation, _, _) = fixture();
    metrics::with_local_recorder(&observation.recorder, || {
        metrics::counter!("host__peernetwork__sig__design__storage__queries").increment(3);
        metrics::counter!("host__peernetwork__sig__design__storage__commits").increment(1);
        metrics::counter!("host__peernetwork__sig__design__storage__rollbacks").increment(2);
        metrics::gauge!("host__peernetwork__sig__design__storage__active_transactions").set(0.0);
        metrics::histogram!("host__peernetwork__sig__design__storage__query_elapsed_seconds").record(0.25);
    });
    let summary = observation.recorder.snapshot(true);
    let rows = summary["instruments"].as_array().unwrap();
    for (name, expected) in [("queries", 3), ("commits", 1), ("rollbacks", 2)] {
        let suffix = format!("__{name}");
        let matches: Vec<_> = rows
            .iter()
            .filter(|r| r["name"].as_str().unwrap().ends_with(&suffix))
            .collect();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0]["name"], format!("host__peernetwork__sig__design__storage{suffix}"));
        assert_eq!(matches[0]["counter"], expected);
    }
    assert_eq!(summary["lost_updates"], 0);
    metrics::with_local_recorder(&observation.recorder, || {
        metrics::counter!("host__peernetwork__sig__design__storage__unregistered").increment(1);
        metrics::counter!("execwrap__peernetwork__rule__observe__privacy__commits").increment(1);
    });
    assert_eq!(observation.recorder.snapshot(true)["lost_updates"], 2);
}

fn digest_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write as _;
    let mut text = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        write!(&mut text, "{byte:02x}").unwrap();
    }
    text
}

/// Claim: A fixed public JSON payload retains the literal lowercase SHA-256 address captured on the prior implementing line, in both the artifact field and its objects/sha256 filename; the expected text is not formatted by the library under test.
/// ´claim:cli:artifact-address-retains-fixed-digest-text´
/// ´test:unit:artifact-digest-vector´
#[test]
fn artifact_digest_vector() {
    let vector: Value = serde_json::from_str(include_str!("artifact-digest-v1.json")).unwrap();
    assert_eq!(vector["recipe"], "json-string-utf8");
    let payload = vector["payload"]
        .as_str()
        .unwrap()
        .repeat(usize::try_from(vector["repeat"].as_u64().unwrap()).unwrap());
    let expected = vector["digest"].as_str().unwrap();
    assert_eq!(expected.len(), 64);
    assert!(
        expected
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    );
    let directory = tempfile::tempdir().unwrap();
    let mut value = json!({"payload":payload});
    let encoded = serde_json::to_vec(&value["payload"]).unwrap();
    content::compact(&mut value, directory.path()).unwrap();
    let artifact = &value["payload"]["artifact"];
    assert_eq!(artifact["digest"], expected);
    let path = stored_artifact(directory.path(), artifact);
    assert_eq!(path, directory.path().join("objects").join("sha256").join(expected));
    assert_eq!(std::fs::read(path).unwrap(), encoded);
}

/// Claim: A WALLET-labelled decoder operation is counted and timed under its own registered stem at default and trace, and never charged to a different owner.
/// ´claim:cli:wallet-operations-retain-owner-accounting´
/// ´test:unit:wallet-owner-accounting´
#[test]
fn wallet_owner_accounting() {
    if !isolated_span_witness("observation::tests::wallet_owner_accounting") {
        return;
    }
    for trace in [false, true] {
        let (mut observation, clock, capture) = fixture();
        observation.full_trace = trace;
        let subscriber = tracing_subscriber::registry().with(AccountingLayer(observation.clone(), None));
        tracing::subscriber::with_default(subscriber, || {
            let operation = scope("WALLET", "sig:design:devnet", "decode-transaction", &());
            clock.0.store(250, Ordering::Relaxed);
            operation.finish_with(Outcome::Success, &());
        });
        drop(BootstrapGuard(Some(observation.clone())));
        let rows = records(&observation, &capture);
        let mut instruments = rows.iter().find(|row| row["kind"] == "metric_summary").unwrap()["metrics"]["instruments"].clone();
        if let Some(path) = instruments["artifact"]["path"].as_str() {
            let bytes = std::fs::read(content::root().unwrap().join(path)).unwrap();
            assert_eq!(instruments["artifact"]["length_bytes"], bytes.len());
            assert_eq!(instruments["artifact"]["digest"], digest_hex(&bytes));
            instruments = serde_json::from_slice(&bytes).unwrap();
        }
        let series = instruments.as_array().unwrap();
        let started = series
            .iter()
            .find(|row| row["name"] == "wallet__peernetwork__sig__design__devnet__started_operations")
            .unwrap();
        assert_eq!(started["counter"], 1);
        let elapsed = series
            .iter()
            .find(|row| row["name"] == "wallet__peernetwork__sig__design__devnet__elapsed_seconds")
            .unwrap();
        assert_eq!(elapsed["count"], 1);
        assert_eq!(elapsed["sum"], 0.25);
        assert!(
            series
                .iter()
                .filter(|row| row["name"].as_str().unwrap().ends_with("started_operations")
                    && !row["name"].as_str().unwrap().starts_with("wallet__"))
                .all(|row| row["counter"] == 0)
        );
    }
}

/// Claim: A GRAPH-labelled partition operation is counted and timed under its own registered stem at default and trace, and never charged to a different owner.
/// ´claim:cli:graph-operations-retain-owner-accounting´
/// ´test:unit:graph-owner-accounting´
#[test]
fn graph_owner_accounting() {
    if !isolated_span_witness("observation::tests::graph_owner_accounting") {
        return;
    }
    for trace in [false, true] {
        let (mut observation, clock, capture) = fixture();
        observation.full_trace = trace;
        let subscriber = tracing_subscriber::registry().with(AccountingLayer(observation.clone(), None));
        tracing::subscriber::with_default(subscriber, || {
            let operation = scope("GRAPH", "sig:design:graph", "partition-dependencies", &());
            clock.0.store(250, Ordering::Relaxed);
            operation.finish_with(Outcome::Success, &());
        });
        drop(BootstrapGuard(Some(observation.clone())));
        let rows = records(&observation, &capture);
        let mut instruments = rows.iter().find(|row| row["kind"] == "metric_summary").unwrap()["metrics"]["instruments"].clone();
        if let Some(path) = instruments["artifact"]["path"].as_str() {
            let bytes = std::fs::read(content::root().unwrap().join(path)).unwrap();
            assert_eq!(instruments["artifact"]["length_bytes"], bytes.len());
            assert_eq!(instruments["artifact"]["digest"], digest_hex(&bytes));
            instruments = serde_json::from_slice(&bytes).unwrap();
        }
        let series = instruments.as_array().unwrap();
        let started = series
            .iter()
            .find(|row| row["name"] == "graph__peernetwork__sig__design__graph__started_operations")
            .unwrap();
        assert_eq!(started["counter"], 1);
        let elapsed = series
            .iter()
            .find(|row| row["name"] == "graph__peernetwork__sig__design__graph__elapsed_seconds")
            .unwrap();
        assert_eq!(elapsed["count"], 1);
        assert_eq!(elapsed["sum"], 0.25);
        assert!(
            series
                .iter()
                .filter(|row| row["name"].as_str().unwrap().ends_with("started_operations")
                    && !row["name"].as_str().unwrap().starts_with("graph__"))
                .all(|row| row["counter"] == 0)
        );
    }
}

/// Claim: A FIXTURES-labelled operation is counted and timed at default and trace under its own stem, an explicit refusal wins over return-error inference, and no other owner receives its invocation.
/// ´claim:cli:fixture-operations-retain-owner-accounting´
/// ´test:unit:fixture-owner-accounting´
#[test]
fn fixture_owner_accounting() {
    if !isolated_span_witness("observation::tests::fixture_owner_accounting") {
        return;
    }
    for trace in [false, true] {
        let (mut observation, clock, capture) = fixture();
        observation.full_trace = trace;
        let subscriber = tracing_subscriber::registry().with(AccountingLayer(observation.clone(), None));
        tracing::subscriber::with_default(subscriber, || {
            let operation = scope("FIXTURES", "amend:storage:fixture-replay-interface", "fixture-prepare", &());
            clock.0.store(250, Ordering::Relaxed);
            tracing::event!(tracing::Level::TRACE, outcome = "refusal");
            operation.finish(&Err::<(), _>("fixture-refusal"));
        });
        drop(BootstrapGuard(Some(observation.clone())));
        let rows = records(&observation, &capture);
        let mut instruments = rows.iter().find(|row| row["kind"] == "metric_summary").unwrap()["metrics"]["instruments"].clone();
        if let Some(path) = instruments["artifact"]["path"].as_str() {
            let bytes = std::fs::read(content::root().unwrap().join(path)).unwrap();
            assert_eq!(instruments["artifact"]["length_bytes"], bytes.len());
            assert_eq!(instruments["artifact"]["digest"], digest_hex(&bytes));
            instruments = serde_json::from_slice(&bytes).unwrap();
        }
        let series = instruments.as_array().unwrap();
        let stem = "fixtures__peernetwork__amend__storage__fixture_replay_interface__";
        let started = series
            .iter()
            .find(|row| row["name"] == format!("{stem}started_operations"))
            .unwrap();
        assert_eq!(started["counter"], 1);
        let completed = series
            .iter()
            .find(|row| row["name"] == format!("{stem}completed_operations") && row["outcome"] == "refusal")
            .unwrap();
        assert_eq!(completed["counter"], 1);
        let elapsed = series
            .iter()
            .find(|row| row["name"] == format!("{stem}elapsed_seconds"))
            .unwrap();
        assert_eq!(elapsed["count"], 1);
        assert_eq!(elapsed["sum"], 0.25);
        assert!(
            series
                .iter()
                .filter(|row| row["name"].as_str().unwrap().ends_with("started_operations")
                    && !row["name"].as_str().unwrap().starts_with(stem))
                .all(|row| row["counter"] == 0)
        );
    }
}

/// Claim: A EPOCH-labelled compiler operation is counted and timed under its own registered stem at default and trace, and never charged to a different owner.
/// ´claim:cli:epoch-operations-retain-owner-accounting´
/// ´test:unit:epoch-owner-accounting´
#[test]
fn epoch_owner_accounting() {
    if !isolated_span_witness("observation::tests::epoch_owner_accounting") {
        return;
    }
    for trace in [false, true] {
        let (mut observation, clock, capture) = fixture();
        observation.full_trace = trace;
        let subscriber = tracing_subscriber::registry().with(AccountingLayer(observation.clone(), None));
        tracing::subscriber::with_default(subscriber, || {
            let operation = scope("EPOCH", "sig:design:epoch", "bind-inputs", &());
            clock.0.store(250, Ordering::Relaxed);
            operation.finish_with(Outcome::Success, &());
        });
        drop(BootstrapGuard(Some(observation.clone())));
        let rows = records(&observation, &capture);
        let mut instruments = rows.iter().find(|row| row["kind"] == "metric_summary").unwrap()["metrics"]["instruments"].clone();
        if let Some(path) = instruments["artifact"]["path"].as_str() {
            let bytes = std::fs::read(content::root().unwrap().join(path)).unwrap();
            assert_eq!(instruments["artifact"]["length_bytes"], bytes.len());
            assert_eq!(instruments["artifact"]["digest"], digest_hex(&bytes));
            instruments = serde_json::from_slice(&bytes).unwrap();
        }
        let series = instruments.as_array().unwrap();
        let started = series
            .iter()
            .find(|row| row["name"] == "epoch__peernetwork__sig__design__epoch__started_operations")
            .unwrap();
        assert_eq!(started["counter"], 1);
        let elapsed = series
            .iter()
            .find(|row| row["name"] == "epoch__peernetwork__sig__design__epoch__elapsed_seconds")
            .unwrap();
        assert_eq!(elapsed["count"], 1);
        assert_eq!(elapsed["sum"], 0.25);
        assert!(
            series
                .iter()
                .filter(|row| row["name"].as_str().unwrap().ends_with("started_operations")
                    && !row["name"].as_str().unwrap().starts_with("epoch__"))
                .all(|row| row["counter"] == 0)
        );
    }
}

/// Claim: A disconnected fixture-event wait names its invoking file and line in its hang-containment message. The position is obtained at runtime and selects no file; this control does not witness the timeout duration or acknowledgement-route containment.
/// ´claim:cli:event-wait-names-caller´
/// ´test:unit:event-wait-caller´
#[test]
fn event_wait_caller() {
    let (sender, disconnected) = mpsc::sync_channel::<()>(1);
    drop(sender);
    let position = std::panic::Location::caller();
    let refused = std::panic::catch_unwind(|| receive(&disconnected, "caller control")).unwrap_err();
    let message = refused.downcast_ref::<String>().unwrap();
    assert!(
        message.contains(&format!("caller={}:{}:", position.file(), position.line() + 1)),
        "event containment names its invoking caller"
    );
}

/// Claim: A request accepted while an earlier request drains its FIFO prefix is acknowledged before the worker parks, even when that prefix consumes the later request's wake. The control orders both requests and publication by events and observes the acknowledgement at a pre-park hold, without a duration verdict.
/// ´claim:cli:overlapping-drains-acknowledged´
/// ´test:unit:overlapping-drains´
#[test]
fn overlapping_drains() {
    let (observation, _, _) = fixture();
    let (entered, entry) = mpsc::sync_channel(1);
    let (release, released) = mpsc::sync_channel(1);
    *observation.before_drain.lock().unwrap() = Some(Box::new(move || {
        entered.try_send(()).unwrap();
        receive(&released, "first batch release");
    }));
    let (publishing, publication) = mpsc::sync_channel(1);
    let (publish, published) = mpsc::sync_channel(1);
    *observation.before_publication.lock().unwrap() = Some(Box::new(move || {
        publishing.try_send(()).unwrap();
        receive(&published, "first prefix publication release");
    }));
    let (parking, parked) = mpsc::sync_channel(1);
    let (resume, resumed) = mpsc::sync_channel(1);
    *observation.before_park.lock().unwrap() = Some(Box::new(move || {
        parking.try_send(()).unwrap();
        receive(&resumed, "pre-park release");
    }));
    observation.sender.try_send(Message::Wake).unwrap();
    receive(&entry, "first batch hold");
    observation.emit(json!({"public":"first-prefix"}));
    let (first, first_ack) = mpsc::sync_channel(1);
    observation.flush_sender.try_send(first).unwrap();
    release.try_send(()).unwrap();
    receive(&publication, "first prefix publication hold");
    let (second, second_ack) = mpsc::sync_channel(1);
    observation.flush_sender.try_send(second).unwrap();
    observation.sender.try_send(Message::Wake).unwrap();
    publish.try_send(()).unwrap();
    receive(&first_ack, "first drain acknowledgement");
    receive(&parked, "worker pre-park hold");
    let acknowledgement = second_ack.try_recv();
    resume.try_send(()).unwrap();
    assert_eq!(acknowledgement, Ok(()), "second drain acknowledged before worker parks");
    assert_eq!(observation.delivered.load(Ordering::Acquire), 1);
    assert_eq!(observation.lost.load(Ordering::Relaxed), 0);
}
