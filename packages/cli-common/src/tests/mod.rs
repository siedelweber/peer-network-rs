//! # CLI-common tests
//!
//! | Test                                  | What it covers                                   |
//! |---------------------------------------|--------------------------------------------------|
//! | `emit_writes_one_json_line`           | `emit` produces compact JSON + trailing newline. |
//! | `emit_propagates_serialisation_error` | A non-`Serialize`-friendly value surfaces `Err`. |
//! | `emit_propagates_writer_error`        | A failing writer surfaces `Err` (broken pipe).   |
//! | `partial_stdout_write_during_emit_is_not_reverted` | A mid-write pipe break leaves a partial prefix. |
//! | `emit_to_real_stdout_succeeds`        | `emit` itself writes to the captured stdout.     |
//! | `base_args_parses_default`            | `BaseArgs::debug` defaults to `false`.           |
//! | `base_args_parses_long_flag`          | `--debug` flips `BaseArgs::debug` to `true`.     |
//! | `command_exit_codes_match_contract`   | Baseline process statuses are fixed.             |
//! | `control_record_serialises_shape`      | Shared stderr record shape is stable.            |
//! | `json_line_writer_appends_newline`      | JSON record helper writes one complete line.     |
//! | `usage_error_record_carries_fields`    | Usage records include exit code and clap kind.   |
//! | `tty_refusal_record_carries_fields`    | TTY refusal records identify stdout and code 2.  |
//! | `panic_record_omits_unavailable_payload` | An unavailable non-string payload is not invented. |
//! | `panic_record_carries_public_payload`    | Panic records can expose string payloads.        |
//! | `panic_payload_message_extracts_string_payloads` | String panic payloads are downcast.     |
//! | `parse_args_from_returns_help_record`  | Clap help becomes JSON stderr control data.      |
//! | `parse_args_from_returns_version_record` | Clap version becomes JSON stderr control data. |
//! | `sole_version_carries_caller_metadata` | Sole version uses entrypoint and manifest identity. |
//! | `sole_version_carries_compiled_commit` | A supplied commit is included. |
//! | `sole_version_leaves_other_arguments_alone` | Only the exact sole argument matches. |
//! | `sole_version_handles_non_utf8_arguments` | OS arguments need no Unicode conversion. |
//! | `parse_args_from_returns_usage_record` | Clap argv errors become JSON usage records.      |
//! | `tracing_filter_prefers_rust_log`      | `RUST_LOG` wins over `--debug`.                  |
//! | `tracing_filter_uses_debug_flag`       | `--debug` selects debug without `RUST_LOG`.      |
//! | `tracing_filter_uses_default_level`    | Default level is used last.                      |
//!
//! `refuse_if_stdout_is_tty` and `init_json_tracing` mutate
//! global process state (the `process::exit` path and the
//! installed tracing subscriber) and are deliberately
//! exercised only by the per-binary integration tests of the
//! helper binaries — invoking them here would either abort
//! the test process or install a global subscriber that
//! interferes with the rest of the test binary's output.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::io::{self, Write};

use clap::Parser;
use serde::Serialize;
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::sync::atomic::Ordering;

use crate::{
    BaseArgs, CONTROL_PLANE_SCHEMA, CommandExit, ControlPlaneFields, ControlPlaneRecord, ControlPlaneRecordKind, StandardStream,
    TracingFilterSource, panic_payload_message_from_payload, parse_args_from, tracing_filter_from_rust_log, write_json_line,
};

/// A denied host I/O projection withholds its operand and retains the fixed failure coordinates.
/// ´test:crate:host-result-io-projection´
#[test]
fn host_result_io_projection() {
    let error = io::Error::other("host-io-sentinel");
    let denied = crate::observation::EnvironmentSelection::denied().value(crate::IoDisplay(&error));
    let allowed = crate::observation::EnvironmentSelection::allowed_for_test().value(crate::IoDisplay(&error));
    assert_eq!(format!("{denied:?}"), crate::observation::ENVIRONMENT_WITHHELD);
    assert_eq!(format!("{allowed:?}"), "host-io-sentinel");
    assert_eq!(
        crate::io_completion(&Err(error), "result_write"),
        Some(crate::IoFailureCoordinates {
            form: "environment",
            kind: "io_error",
            place: "result_write",
        })
    );
}

/// A failed host result write records one guarded error and a text-free root outcome.
/// ´test:crate:host-result-io-reaches-one-error-and-root´
#[test]
fn host_result_io_reaches_one_error_and_root() {
    use crate::observation::tests::{fixture_installation, records, with_fixture_subscriber};
    let (installed, observation, _clock, capture) = fixture_installation(json!({"command":"fixture"}));
    let exit = with_fixture_subscriber(&observation, || {
        crate::run_stdout_json_command_from_origin_inner(
            "fixture",
            || {},
            || crate::OriginPreparation::Continue {
                context: (),
                arguments: json!({"command":"fixture"}),
            },
            || None,
            |_| Ok(Some(installed)),
            || {},
            |_| panic!("unexpected control record"),
            |_: &u8| Err(io::Error::other("host-io-sentinel")),
            |()| Ok::<u8, &str>(1),
            crate::ResultIoRoute::Host,
        )
    });
    assert_eq!(exit, CommandExit::Failure.exit_code());
    let rows = records(&observation, &capture);
    let root = rows
        .iter()
        .find(|row| row["operation"] == "Command" && row["event_kind"] == "completion")
        .unwrap();
    assert_eq!(root["detail"]["outcome"], "error");
    assert_eq!(root["detail"]["result"]["failure_place"], "result_write");
    assert!(!root.to_string().contains("host-io-sentinel"));
    let errors: Vec<_> = rows.iter().filter(|row| row["level"] == "ERROR").collect();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0]["origin_name"], "dec:output:policy");
    assert_eq!(errors[0]["fields"]["failure_form"], "environment");
    assert_eq!(errors[0]["fields"]["failure_kind"], "io_error");
    assert_eq!(errors[0]["fields"]["failure_place"], "result_write");
    assert!(errors[0].to_string().contains(crate::observation::ENVIRONMENT_WITHHELD));
    assert!(!errors[0].to_string().contains("host-io-sentinel"));
}

/// A failed host control delivery is observed even when terminal refusal ignores delivery failure.
/// ´test:crate:host-control-io-failure´
#[test]
fn host_control_io_failure() {
    use crate::observation::tests::{fixture_installation, records, with_fixture_subscriber};
    let (installed, observation, _clock, capture) = fixture_installation(json!({"command":"fixture"}));
    let exit = with_fixture_subscriber(&observation, || {
        crate::run_stdout_json_command_from_origin_inner(
            "fixture",
            || {},
            || crate::OriginPreparation::Continue {
                context: (),
                arguments: json!({"command":"fixture"}),
            },
            || None,
            |_| Ok(Some(installed)),
            || {},
            |record| crate::emit_host_control_record_with(record, |_| Err(io::Error::other("control-io-sentinel"))),
            |_: &u8| panic!("refusal emitted a result"),
            |()| -> crate::OriginCallbackOutcome<u8, &str> {
                crate::OriginCallbackOutcome::TerminalRefusal(ControlPlaneRecord::usage_error("fixture", "refused"))
            },
            crate::ResultIoRoute::Host,
        )
    });
    assert_eq!(exit, CommandExit::Usage.exit_code());
    let rows = records(&observation, &capture);
    let root = rows
        .iter()
        .find(|row| row["operation"] == "Command" && row["event_kind"] == "completion")
        .unwrap();
    assert_eq!(root["detail"]["outcome"], "refusal");
    assert!(!root.to_string().contains("control-io-sentinel"));
    let warnings: Vec<_> = rows.iter().filter(|row| row["level"] == "WARN").collect();
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0]["origin_name"], "dec:output:policy");
    assert_eq!(warnings[0]["fields"]["failure_place"], "control_write");
    assert_eq!(warnings[0]["fields"]["outcome"], "refusal");
    assert!(warnings[0].to_string().contains(crate::observation::ENVIRONMENT_WITHHELD));
    assert!(!warnings[0].to_string().contains("control-io-sentinel"));
}

/// A failed help result names the stdout result writer rather than the enclosing control helper.
/// ´test:crate:host-help-io-failure´
#[test]
fn host_help_io_failure() {
    use crate::observation::tests::{fixture_installation, records, with_fixture_subscriber};
    let (installed, observation, _clock, capture) = fixture_installation(json!({"command":"fixture"}));
    let exit = with_fixture_subscriber(&observation, || {
        crate::run_stdout_json_command_from_origin_inner(
            "fixture",
            || {},
            || crate::OriginPreparation::Terminal {
                exit: crate::CliExit::new(ControlPlaneRecord::help("fixture", "help"), CommandExit::Success),
                arguments: json!({"command":"fixture"}),
            },
            || None,
            |_| Ok(Some(installed)),
            || {},
            |record| crate::emit_host_control_record_with(record, |_| Err(io::Error::other("help-io-sentinel"))),
            |_: &u8| panic!("terminal emitted an output"),
            |()| -> Result<u8, &str> { panic!("terminal ran the callback") },
            crate::ResultIoRoute::Host,
        )
    });
    assert_eq!(exit, CommandExit::Failure.exit_code());
    let rows = records(&observation, &capture);
    let root = rows
        .iter()
        .find(|row| row["operation"] == "Command" && row["event_kind"] == "completion")
        .unwrap();
    assert_eq!(root["detail"]["result"]["failure_place"], "result_write");
    let errors: Vec<_> = rows.iter().filter(|row| row["level"] == "ERROR").collect();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0]["origin_name"], "dec:output:policy");
    assert_eq!(errors[0]["fields"]["failure_place"], "result_write");
    assert!(errors[0].to_string().contains(crate::observation::ENVIRONMENT_WITHHELD));
    assert!(!errors[0].to_string().contains("help-io-sentinel"));
}

/// Claim: Preparation selects the path before installation, the load callback runs once after installation and before a terminal result or command work, continuation children adopt the sole root, and terminal paths skip command work.
/// ´claim:cli:entry-origin-runner-order´
/// ´test:crate:entry-origin-runner-order´
#[test]
fn entry_origin_runner_order() {
    use crate::observation::{
        Outcome,
        tests::{fixture_installation, records, with_fixture_subscriber},
    };
    if !crate::observation::tests::isolated_span_witness("tests::entry_origin_runner_order") {
        return;
    }
    let (installed, observation, clock, capture) = fixture_installation(json!({"command":"fixture"}));
    let events = RefCell::new(Vec::new());
    let emitted = Cell::new(false);
    let exit = with_fixture_subscriber(&observation, || {
        crate::run_stdout_json_command_from_origin_inner(
            "fixture",
            || events.borrow_mut().push("hook"),
            || {
                events.borrow_mut().push("prepare");
                crate::OriginPreparation::Continue {
                    context: 7_u8,
                    arguments: json!({"command":"fixture"}),
                }
            },
            || {
                events.borrow_mut().push("tty");
                None
            },
            |_| {
                events.borrow_mut().push("install");
                Ok(Some(installed))
            },
            || events.borrow_mut().push("load"),
            |_| panic!("continuation emitted control record"),
            |_| {
                emitted.set(true);
                Ok(())
            },
            |context| -> Result<u8, &str> {
                events.borrow_mut().push("command");
                assert_eq!(context, 7);
                clock.0.store(200, Ordering::Relaxed);
                let child = crate::observation::scope("CLICOMMON", "rule:observe:spans", "fixture_child", &context);
                clock.0.store(350, Ordering::Relaxed);
                child.finish_with(Outcome::Success, &context);
                clock.0.store(700, Ordering::Relaxed);
                Ok(9)
            },
            crate::ResultIoRoute::Tool,
        )
    });
    assert_eq!(exit, std::process::ExitCode::SUCCESS);
    assert!(emitted.get());
    assert_eq!(*events.borrow(), ["hook", "prepare", "tty", "install", "load", "command"]);
    let rows = records(&observation, &capture);
    let root = rows
        .iter()
        .find(|row| row["operation"] == "Command" && row["event_kind"] == "completion")
        .unwrap();
    let child = rows
        .iter()
        .find(|row| {
            row["operation"] == "PublicCli" && row["event_kind"] == "completion" && row["parent_id"] == root["operation_id"]
        })
        .unwrap();
    assert_eq!(root["detail"]["duration_seconds"], 0.7);
    assert_eq!(child["detail"]["duration_seconds"], 0.15);
    assert_eq!(
        rows.iter()
            .filter(|row| row["operation"] == "Command" && row["event_kind"] == "completion")
            .count(),
        1
    );
    assert_origin_terminal_cases();
}

/// Claim: The compiled statement formatter distinguishes exact tag, untagged description, and absent description.
/// ´claim:cli:build-statement-forms´
/// ´test:crate:build-statement-forms´
#[test]
fn build_statement_forms() {
    let revision: &'static str = "a".repeat(40).leak();
    assert_eq!(
        crate::BuildStatement::new("pn", Some(revision), Some("release-example")).version(),
        format!("pn release-example (commit {revision})")
    );
    assert_eq!(
        crate::BuildStatement::new("pn", Some(revision), None).version(),
        format!("pn untagged (commit {revision})")
    );
    assert_eq!(crate::BuildStatement::new("pn", None, None).version(), "pn undescribed");
}

/// Claim: The compiled statement constructor refuses every invalid revision and tag form before formatting.
/// ´claim:cli:build-statement-refusals´
/// ´test:crate:build-statement-refusals´
#[test]
fn build_statement_refusals() {
    let revision: &'static str = "a".repeat(40).leak();
    let short: &'static str = "a".repeat(39).leak();
    let long: &'static str = "a".repeat(41).leak();
    let upper: &'static str = format!("{}A", "a".repeat(39)).leak();
    let non_hex: &'static str = format!("{}g", "a".repeat(39)).leak();
    assert!(std::panic::catch_unwind(|| crate::BuildStatement::new("pn", Some(revision), Some("release-example"))).is_ok());
    for (revision, tag) in [
        (None, Some("release-example")),
        (Some(short), None),
        (Some(long), None),
        (Some(upper), None),
        (Some(non_hex), None),
        (Some(revision), Some("")),
        (Some(revision), Some("untagged")),
        (Some(revision), Some("undescribed")),
        (Some(revision), Some("bad tag")),
        (Some(revision), Some("bad\n tag")),
        (Some(revision), Some("bad\u{7f}tag")),
    ] {
        assert!(std::panic::catch_unwind(|| crate::BuildStatement::new("pn", revision, tag)).is_err());
    }
}

/// Claim: A failed terminal result write selects failure and an ERROR before the origin root completes.
/// ´claim:cli:entry-origin-failed-result´
/// ´test:crate:entry-origin-failed-result´
#[test]
fn entry_origin_failed_result() {
    use crate::observation::tests::{fixture_installation, records, with_fixture_subscriber};
    let (installed, observation, _clock, capture) = fixture_installation(json!({"command":"fixture"}));
    let exit = with_fixture_subscriber(&observation, || {
        crate::run_stdout_json_command_from_origin_inner(
            "fixture",
            || {},
            || crate::OriginPreparation::Terminal {
                exit: crate::CliExit::new(ControlPlaneRecord::help("fixture", "help"), CommandExit::Success),
                arguments: json!({"command":"fixture"}),
            },
            || None,
            |_| Ok(Some(installed)),
            || {},
            |_| Err(io::Error::other("injected stdout failure")),
            |_: &u8| panic!("terminal emitted stdout"),
            |()| -> Result<u8, &str> { panic!("terminal ran command") },
            crate::ResultIoRoute::Tool,
        )
    });
    assert_eq!(exit, CommandExit::Failure.exit_code());
    let rows = records(&observation, &capture);
    let completion = rows
        .iter()
        .find(|row| row["operation"] == "Command" && row["event_kind"] == "completion")
        .unwrap();
    assert_eq!(completion["detail"]["outcome"], "error");
    assert!(rows.iter().any(|row| row["level"] == "ERROR"));
}

/// Claim: An explicit callback refusal emits its control record after dispatch and completes the sole origin root as refusal with status two, even when diagnostic delivery fails.
/// ´claim:cli:callback-terminal-refusal´
/// ´test:crate:callback-terminal-refusal´
#[test]
fn callback_terminal_refusal() {
    use crate::observation::tests::{fixture_installation, records, with_fixture_subscriber};
    let expected = ControlPlaneRecord::usage_error("fixture", "target_not_empty");
    for delivery_fails in [false, true] {
        let (installed, observation, _clock, capture) = fixture_installation(json!({"command":"fixture"}));
        let controls = RefCell::new(Vec::new());
        let output_called = Cell::new(false);
        let exit = with_fixture_subscriber(&observation, || {
            crate::run_stdout_json_command_from_origin_inner(
                "fixture",
                || {},
                || crate::OriginPreparation::Continue {
                    context: (),
                    arguments: json!({"command":"fixture"}),
                },
                || None,
                |_| Ok(Some(installed)),
                || {},
                |record| {
                    controls.borrow_mut().push(record.clone());
                    if delivery_fails {
                        Err(io::Error::other("diagnostic delivery failed"))
                    } else {
                        Ok(())
                    }
                },
                |_: &u8| {
                    output_called.set(true);
                    Ok(())
                },
                |()| -> crate::OriginCallbackOutcome<u8, &str> {
                    crate::OriginCallbackOutcome::TerminalRefusal(expected.clone())
                },
                crate::ResultIoRoute::Tool,
            )
        });
        assert_eq!(exit, CommandExit::Usage.exit_code());
        assert!(!output_called.get());
        assert_eq!(controls.borrow().as_slice(), std::slice::from_ref(&expected));
        let rows = records(&observation, &capture);
        let completions: Vec<_> = rows
            .iter()
            .filter(|row| row["operation"] == "Command" && row["event_kind"] == "completion")
            .collect();
        assert_eq!(completions.len(), 1);
        assert_eq!(completions[0]["detail"]["outcome"], "refusal");
        assert_eq!(completions[0]["detail"]["result"]["record"]["message"], expected.message);
    }
    assert_callback_outcome_neighbours();
    let controls = RefCell::new(Vec::new());
    let exit = crate::run_stdout_json_command_from_origin_inner(
        "fixture",
        || {},
        || crate::OriginPreparation::Continue {
            context: (),
            arguments: json!({"command":"fixture"}),
        },
        || None,
        |_| {
            Err(crate::observation::BootstrapError::Unavailable(
                crate::observation::ObserverUnavailable::ObservationAlreadyInitialized,
            ))
        },
        || {},
        |record| {
            controls.borrow_mut().push(record.clone());
            Ok(())
        },
        |_: &u8| panic!("unavailable installation emitted a result"),
        |()| -> crate::OriginCallbackOutcome<u8, &str> { crate::OriginCallbackOutcome::TerminalRefusal(expected.clone()) },
        crate::ResultIoRoute::Tool,
    );
    assert_eq!(exit, CommandExit::Usage.exit_code());
    assert_eq!(*controls.borrow(), [expected]);
    let (installed, observation, _clock, capture) = fixture_installation(json!({"command":"fixture"}));
    let exit = with_fixture_subscriber(&observation, || {
        crate::run_stdout_json_command_from_origin_inner(
            "fixture",
            || {},
            || crate::OriginPreparation::Continue {
                context: (),
                arguments: json!({"command":"fixture"}),
            },
            || None,
            |_| Ok(Some(installed)),
            || {},
            |_| panic!("help was emitted as a refusal"),
            |_: &u8| panic!("help emitted a result"),
            |()| -> crate::OriginCallbackOutcome<u8, &str> {
                crate::OriginCallbackOutcome::TerminalRefusal(ControlPlaneRecord::help("fixture", "help"))
            },
            crate::ResultIoRoute::Tool,
        )
    });
    assert_eq!(exit, CommandExit::Failure.exit_code());
    let rows = records(&observation, &capture);
    let completion = rows
        .iter()
        .find(|row| row["operation"] == "Command" && row["event_kind"] == "completion")
        .unwrap();
    assert_eq!(completion["detail"]["outcome"], "error");
}

fn assert_callback_outcome_neighbours() {
    use crate::observation::tests::{fixture_installation, records, with_fixture_subscriber};
    for (outcome, expected_exit, expected_outcome, expected_output) in [
        (
            crate::OriginCallbackOutcome::Success(7_u8),
            CommandExit::Success,
            "success",
            true,
        ),
        (
            crate::OriginCallbackOutcome::RuntimeFailure("ordinary error"),
            CommandExit::Failure,
            "error",
            false,
        ),
    ] {
        let (installed, observation, _clock, capture) = fixture_installation(json!({"command":"fixture"}));
        let output_called = Cell::new(false);
        let exit = with_fixture_subscriber(&observation, || {
            crate::run_stdout_json_command_from_origin_inner(
                "fixture",
                || {},
                || crate::OriginPreparation::Continue {
                    context: (),
                    arguments: json!({"command":"fixture"}),
                },
                || None,
                |_| Ok(Some(installed)),
                || {},
                |_| panic!("ordinary callback outcome emitted a control record"),
                |value: &u8| {
                    assert_eq!(*value, 7);
                    output_called.set(true);
                    Ok(())
                },
                |()| outcome,
                crate::ResultIoRoute::Tool,
            )
        });
        assert_eq!(exit, expected_exit.exit_code());
        assert_eq!(output_called.get(), expected_output);
        let rows = records(&observation, &capture);
        let completions: Vec<_> = rows
            .iter()
            .filter(|row| row["operation"] == "Command" && row["event_kind"] == "completion")
            .collect();
        assert_eq!(completions.len(), 1);
        assert_eq!(completions[0]["detail"]["outcome"], expected_outcome);
    }
}

fn assert_origin_terminal_cases() {
    use crate::observation::tests::{fixture_installation, records, with_fixture_subscriber};
    for (record, expected) in [
        (ControlPlaneRecord::help("fixture", "help"), CommandExit::Success),
        (ControlPlaneRecord::version("fixture", "1"), CommandExit::Success),
        (ControlPlaneRecord::usage_error("fixture", "bad"), CommandExit::Usage),
    ] {
        let (installed, observation, _clock, capture) = fixture_installation(json!({"command":"fixture"}));
        let tty_called = Cell::new(false);
        let command_called = Cell::new(false);
        let selected = RefCell::new(Vec::new());
        let events = RefCell::new(Vec::new());
        let exit = with_fixture_subscriber(&observation, || {
            crate::run_stdout_json_command_from_origin_inner(
                "fixture",
                || events.borrow_mut().push("hook"),
                || {
                    events.borrow_mut().push("prepare");
                    crate::OriginPreparation::Terminal {
                        exit: crate::CliExit::new(record.clone(), expected),
                        arguments: json!({"command":"fixture"}),
                    }
                },
                || {
                    tty_called.set(true);
                    None
                },
                |_| {
                    events.borrow_mut().push("install");
                    Ok(Some(installed))
                },
                || events.borrow_mut().push("load"),
                |record| {
                    events.borrow_mut().push("emit");
                    selected.borrow_mut().push(record.clone());
                    Ok(())
                },
                |_: &u8| panic!("terminal emitted stdout"),
                |()| -> Result<u8, &str> {
                    command_called.set(true);
                    Ok(0)
                },
                crate::ResultIoRoute::Tool,
            )
        });
        assert_eq!(exit, expected.exit_code());
        assert!(!tty_called.get());
        assert!(!command_called.get());
        assert_eq!(*selected.borrow(), [record]);
        assert_eq!(*events.borrow(), ["hook", "prepare", "install", "load", "emit"]);
        let rows = records(&observation, &capture);
        assert_eq!(
            rows.iter()
                .filter(|row| row["operation"] == "Command" && row["event_kind"] == "completion")
                .count(),
            1
        );
    }

    let (installed, observation, _clock, capture) = fixture_installation(json!({"command":"fixture"}));
    let selected = RefCell::new(Vec::new());
    let exit = with_fixture_subscriber(&observation, || {
        crate::run_stdout_json_command_from_origin_inner(
            "fixture",
            || {},
            || crate::OriginPreparation::Continue {
                context: (),
                arguments: json!({"command":"fixture"}),
            },
            || Some(ControlPlaneRecord::tty_refusal("fixture")),
            |_| Ok(Some(installed)),
            || {},
            |record| {
                selected.borrow_mut().push(record.clone());
                Ok(())
            },
            |_: &u8| panic!("TTY emitted stdout"),
            |()| -> Result<u8, &str> { panic!("TTY ran command") },
            crate::ResultIoRoute::Tool,
        )
    });
    assert_eq!(exit, CommandExit::Usage.exit_code());
    assert_eq!(*selected.borrow(), [ControlPlaneRecord::tty_refusal("fixture")]);
    let rows = records(&observation, &capture);
    assert_eq!(
        rows.iter()
            .filter(|row| row["operation"] == "Command" && row["event_kind"] == "completion")
            .count(),
        1
    );
}

/// Claim: Configuration failure replaces a selected terminal with usage; unavailability retains the selected path without an origin root.
/// ´claim:cli:entry-origin-installation-failure´
/// ´test:crate:entry-origin-installation-failure´
#[test]
fn entry_origin_installation_failure() {
    use crate::observation::{BootstrapError, EmissionConfigurationError, ObserverUnavailable};
    for pending in [
        ControlPlaneRecord::help("fixture", "help"),
        ControlPlaneRecord::version("fixture", "1"),
        ControlPlaneRecord::usage_error("fixture", "bad"),
    ] {
        let emitted = RefCell::new(Vec::new());
        let exit = crate::run_stdout_json_command_from_origin_inner(
            "fixture",
            || {},
            || crate::OriginPreparation::Terminal {
                exit: crate::CliExit::new(pending.clone(), CommandExit::Success),
                arguments: json!({"command":"fixture"}),
            },
            || panic!("terminal checked TTY"),
            |_| Err(BootstrapError::Configuration(EmissionConfigurationError::UnknownLevel)),
            || panic!("configuration attempted load"),
            |record| {
                emitted.borrow_mut().push(record.clone());
                Ok(())
            },
            |_: &u8| panic!("configuration emitted stdout"),
            |()| -> Result<u8, &str> { panic!("configuration ran command") },
            crate::ResultIoRoute::Tool,
        );
        assert_eq!(exit, CommandExit::Usage.exit_code());
        assert_eq!(emitted.borrow().len(), 1);
        assert_eq!(emitted.borrow()[0].kind, ControlPlaneRecordKind::UsageError);
        assert_ne!(emitted.borrow()[0], pending);
    }
    let emitted = RefCell::new(Vec::new());
    let help = ControlPlaneRecord::help("fixture", "help");
    let exit = crate::run_stdout_json_command_from_origin_inner(
        "fixture",
        || {},
        || crate::OriginPreparation::Terminal {
            exit: crate::CliExit::new(help.clone(), CommandExit::Success),
            arguments: json!({"command":"fixture"}),
        },
        || panic!("terminal checked TTY"),
        |_| {
            Err(BootstrapError::Unavailable(
                ObserverUnavailable::ObservationAlreadyInitialized,
            ))
        },
        || {},
        |record| {
            emitted.borrow_mut().push(record.clone());
            Ok(())
        },
        |_: &u8| panic!("terminal emitted stdout"),
        |()| -> Result<u8, &str> { panic!("terminal ran command") },
        crate::ResultIoRoute::Tool,
    );
    assert_eq!(exit, CommandExit::Success.exit_code());
    assert_eq!(*emitted.borrow(), [help]);
}

/// Claim: Existing private operation and ordinary parent/child span accounting without an origin emits fixed expected records under a controlled clock and identifiers.
/// ´claim:cli:entry-origin-existing-paths´
/// ´test:crate:entry-origin-existing-paths´
#[test]
fn entry_origin_existing_paths() {
    let actual = crate::observation::tests::existing_path_records();
    let timestamp = "2026-10-23T00:00:00Z";
    let process_id = crate::observation::ENVIRONMENT_WITHHELD;
    let unavailable = json!({"value":null,"accuracy":"unavailable","unit":"bytes"});
    let completion = |duration: f64, result: serde_json::Value, outcome: &str| {
        json!({
            "duration_seconds":duration,"duration_accuracy":"monotonic","outcome":outcome,
            "work":{"value":1,"accuracy":"exact","unit":"operations","aggregation":"one invoked operation; child invocations separate"},
            "resources":{"current":unavailable,"high_water":unavailable,"cumulative":unavailable,
                "cpu_seconds":{"value":null,"accuracy":"unavailable","unit":"seconds"},
                "allocation_bytes":{"value":null,"accuracy":"unavailable","unit":"bytes"}},
            "duration_aggregation":"inclusive; do not sum parent and child","result":result
        })
    };
    let record = |operation: &str, operation_id: u64, parent_id: Option<u64>, event_kind: &str, detail: serde_json::Value| {
        let name = if operation == "Command" {
            "rule:observe:metering"
        } else {
            "rule:observe:spans"
        };
        json!({"kind":"metering","name":name,"claim_owner":"PEERNETWORK","claim_label":name,"execution_owner":"CLICOMMON",
            "operation":operation,"operation_id":operation_id,"parent_id":parent_id,"event_kind":event_kind,"detail":detail,
            "process_id":process_id,"timestamp":timestamp,"timestamp_accuracy":"wall_clock","lost_records":0})
    };
    let expected = vec![
        record("Command", 1, None, "start", json!({"arguments":{"command":"fixture"}})),
        record(
            "PublicCli",
            2,
            Some(1),
            "start",
            json!({"arguments":{"operation":"fixture-child"}}),
        ),
        record(
            "PublicCli",
            2,
            Some(1),
            "completion",
            completion(0.15, json!({"child":"done"}), "success"),
        ),
        record(
            "PublicCli",
            3,
            None,
            "start",
            json!({"arguments":{"execution_owner":"CLICOMMON","source_item":"fixture-parent"}}),
        ),
        record(
            "PublicCli",
            4,
            Some(3),
            "start",
            json!({"arguments":{"execution_owner":"CLICOMMON","source_item":"fixture-nested"}}),
        ),
        record(
            "PublicCli",
            4,
            Some(3),
            "completion",
            completion(0.05, serde_json::Value::Null, "incomplete"),
        ),
        record(
            "PublicCli",
            3,
            None,
            "completion",
            completion(0.15, serde_json::Value::Null, "incomplete"),
        ),
        record(
            "Command",
            1,
            None,
            "completion",
            completion(0.5, json!({"root":"done"}), "success"),
        ),
    ];
    assert_eq!(actual, expected);
}

/// A `Write` that fails every call with `BrokenPipe`.
///
/// Used to cover the `emit` error branch without actually
/// closing stdout.
struct FailingWriter;

impl Write for FailingWriter {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(io::ErrorKind::BrokenPipe, "test: pipe closed"))
    }

    fn flush(&mut self) -> io::Result<()> {
        Err(io::Error::new(io::ErrorKind::BrokenPipe, "test: pipe closed"))
    }
}

/// A `Write` that accepts a bounded prefix of bytes and then fails —
/// modeling a stdout pipe that breaks partway through result emission.
struct PrefixThenFailWriter {
    written: Vec<u8>,
    limit: usize,
}

impl Write for PrefixThenFailWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.written.len() >= self.limit {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "test: pipe closed mid-write"));
        }
        let take = buf.len().min(self.limit - self.written.len());
        self.written.extend_from_slice(&buf[..take]);
        Ok(take)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Parser)]
#[command(name = "fixture-helper", version = "1.2.3", about = "Fixture helper")]
struct FixtureCli {
    #[arg(long)]
    name: Option<String>,

    #[command(flatten)]
    base: BaseArgs,
}

/// Pure helper that mirrors `emit` but writes to an arbitrary
/// `Write`. Lets us assert the on-the-wire bytes without
/// touching the real `stdout()` lock (which would interleave
/// with cargo's own captured-output machinery).
fn emit_to<W: Write, T: Serialize>(mut w: W, value: &T) -> io::Result<()> {
    let json = serde_json::to_string(value)?;
    w.write_all(json.as_bytes())?;
    w.write_all(b"\n")?;
    w.flush()
}

/// Claim: Given an ordered two-field payload, emission writes exactly one JSON object and a trailing newline, preserving record framing for consumers.
/// ´claim:cli:emit-writes-one-json-line´
/// ´test:crate:emit-writes-one-json-line´
#[test]
fn emit_writes_one_json_line() {
    // BTreeMap to fix key order so the assertion is stable.
    let mut value: BTreeMap<&str, u32> = BTreeMap::new();
    value.insert("a", 1);
    value.insert("b", 2);

    let mut buf = Vec::new();
    emit_to(&mut buf, &value).expect("emit must succeed for a writable buffer");

    assert_eq!(buf, b"{\"a\":1,\"b\":2}\n");
}

/// Claim: A writer refusing all bytes returns `BrokenPipe` to the caller, so failed delivery cannot be reported as successful emission.
/// ´claim:cli:emit-propagates-writer-error´
/// ´test:crate:emit-propagates-writer-error´
#[test]
fn emit_propagates_writer_error() {
    let value = serde_json::json!({"k": "v"});
    let err = emit_to(FailingWriter, &value).expect_err("emit must surface writer errors");
    assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);
}

/// Claim: When the sink fails after eight bytes, emission returns `BrokenPipe` and leaves that prefix visible, exposing the limit of stream rollback.
/// ´claim:cli:partial-stdout-write-during-emit-is-not-reverted´
/// ´test:crate:partial-stdout-write-during-emit-is-not-reverted´
#[test]
fn partial_stdout_write_during_emit_is_not_reverted() {
    // A pipe that breaks partway through result emission: `emit` surfaces
    // the error, but the prefix it already wrote cannot be un-written.
    // The command-line output contract (´[PEERNETWORK-rec:output:decision]´) therefore promises empty stdout only *before* result
    // publication begins, never during it (´guide:clicommon:cli-common´).
    let value = serde_json::json!({
        "key": "a moderately long value that exceeds the prefix limit"
    });

    let mut writer = PrefixThenFailWriter {
        written: Vec::new(),
        limit: 8,
    };
    let err = emit_to(&mut writer, &value).expect_err("a mid-write pipe break surfaces an error");

    assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);
    assert_eq!(
        writer.written.len(),
        8,
        "the partial prefix was already published to stdout and cannot be reverted",
    );
}

/// Claim: A payload whose serializer refuses returns an error before writing any bytes, preventing a partial record from serialization failure.
/// ´claim:cli:emit-propagates-serialisation-error´
/// ´test:crate:emit-propagates-serialisation-error´
#[test]
fn emit_propagates_serialisation_error() {
    // `serde_json::Map` keys must be strings; a map keyed by a
    // non-string serialises to an `io::Error` wrapped serde
    // failure when bridged through `serde_json::to_string`.
    //
    // Easier route: a custom `Serialize` impl that always errors.
    use serde::Serializer;

    struct AlwaysFails;
    impl Serialize for AlwaysFails {
        fn serialize<S: Serializer>(&self, _s: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("test: forced failure"))
        }
    }

    let mut buf = Vec::new();
    let err = emit_to(&mut buf, &AlwaysFails).expect_err("must surface ser error");
    // `serde_json::Error` converts to `io::Error` via `From`,
    // which preserves a non-Other kind only for IO sources;
    // for ser errors the kind is `InvalidData` or `Other`
    // depending on serde-json version. Don't pin the kind —
    // the contract is "an error is returned and nothing is
    // written".
    assert!(buf.is_empty(), "no bytes should be written on ser failure");
    drop(err); // kind not asserted, see comment above.
}

/// Claim: With stdout captured by the test harness, the public emitter accepts the fixture payload without an error, checking the live sink path.
/// ´claim:cli:emit-to-real-stdout-succeeds´
/// ´test:crate:emit-to-real-stdout-succeeds´
#[test]
fn emit_to_real_stdout_succeeds() {
    // Cover the real `emit` (which writes to `io::stdout`)
    // — under cargo test, stdout is captured and a write is
    // always allowed, so this just exercises the happy path.
    crate::emit(&serde_json::json!({"k": "v"})).expect("emit must succeed under captured stdout");
}

/// Claim: Flattening the shared arguments into the fixture parser leaves debug disabled when no flags are supplied, preserving the quiet default.
/// ´claim:cli:base-args-parses-default´
/// ´test:crate:base-args-parses-default´
#[test]
fn base_args_parses_default() {
    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        base: BaseArgs,
    }

    let parsed = Cli::try_parse_from(["prog"]).expect("no args is valid");
    assert!(!parsed.base.debug);
}

/// Claim: The fixture parser accepts --debug and sets the shared debug field, making the documented opt-in available to callers.
/// ´claim:cli:base-args-parses-long-flag´
/// ´test:crate:base-args-parses-long-flag´
#[test]
fn base_args_parses_long_flag() {
    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        base: BaseArgs,
    }

    let parsed = Cli::try_parse_from(["prog", "--debug"]).expect("--debug is valid");
    assert!(parsed.base.debug);
}

/// Claim: Success, failure and usage map bidirectionally to 0, 1 and 2 while 3 has no wrapper class, preserving exit classification.
/// ´claim:cli:command-exit-codes-match-contract´
/// ´test:crate:command-exit-codes-match-contract´
#[test]
fn command_exit_codes_match_contract() {
    assert_eq!(CommandExit::Success.code(), 0);
    assert_eq!(CommandExit::Failure.code(), 1);
    assert_eq!(CommandExit::Usage.code(), 2);

    assert_eq!(CommandExit::from_code(0), Some(CommandExit::Success));
    assert_eq!(CommandExit::from_code(1), Some(CommandExit::Failure));
    assert_eq!(CommandExit::from_code(2), Some(CommandExit::Usage));
    assert_eq!(CommandExit::from_code(3), None);
}

/// Claim: A status record carries the declared schema, command and status kind and omits absent fields, preserving the control-record envelope.
/// ´claim:cli:control-record-serialises-shape´
/// ´test:crate:control-record-serialises-shape´
#[test]
fn control_record_serialises_shape() {
    let record = ControlPlaneRecord::new("fixture", ControlPlaneRecordKind::Status, "ready", None);
    let value = serde_json::to_value(record).unwrap();

    assert_eq!(value["schema"], json!(CONTROL_PLANE_SCHEMA));
    assert_eq!(value["command"], json!("fixture"));
    assert_eq!(value["kind"], json!("status"));
    assert_eq!(value["message"], json!("ready"));
    assert!(value.get("fields").is_none());
}

/// Claim: Writing a status record produces newline-terminated parseable JSON with the declared schema and status kind, preserving machine-readable framing.
/// ´claim:cli:json-line-writer-appends-newline´
/// ´test:crate:json-line-writer-appends-newline´
#[test]
fn json_line_writer_appends_newline() {
    let record = ControlPlaneRecord::status("fixture", "ready");
    let mut buf = Vec::new();

    write_json_line(&mut buf, &record).expect("record should serialize");

    assert!(buf.ends_with(b"\n"));
    let line = std::str::from_utf8(&buf).expect("JSON must be UTF-8");
    let value: serde_json::Value = serde_json::from_str(line).expect("record must be a JSON object");
    assert_eq!(value["schema"], json!(CONTROL_PLANE_SCHEMA));
    assert_eq!(value["kind"], json!("status"));
}

/// Claim: A usage record serializes its `usage_error` discriminator and exit code 2, allowing consumers to distinguish argument failures.
/// ´claim:cli:usage-error-record-carries-fields´
/// ´test:crate:usage-error-record-carries-fields´
#[test]
fn usage_error_record_carries_fields() {
    let record = ControlPlaneRecord::usage_error("fixture", "unknown_argument");

    assert_eq!(record.kind, ControlPlaneRecordKind::UsageError);
    assert_eq!(
        record.fields,
        Some(ControlPlaneFields::UsageError {
            exit_code: CommandExit::Usage.code(),
            clap_error_kind: "unknown_argument".to_string(),
        })
    );

    let value = serde_json::to_value(record).unwrap();
    assert_eq!(value["fields"]["type"], json!("usage_error"));
    assert_eq!(value["fields"]["exit_code"], json!(2));
}

/// Claim: A stdout TTY refusal retains its refusal kind, usage exit and stream identity, allowing callers to diagnose the blocked destination.
/// ´claim:cli:tty-refusal-record-carries-fields´
/// ´test:crate:tty-refusal-record-carries-fields´
#[test]
fn tty_refusal_record_carries_fields() {
    let record = ControlPlaneRecord::tty_refusal("fixture");

    assert_eq!(record.kind, ControlPlaneRecordKind::TtyRefusal);
    assert_eq!(
        record.fields,
        Some(ControlPlaneFields::TtyRefusal {
            exit_code: CommandExit::Usage.code(),
            stream: StandardStream::Stdout,
        })
    );
}

/// Claim: Constructing a panic record without a payload omits that field while retaining exit 1 and thread identity, preventing absent details from becoming data.
/// ´claim:cli:panic-record-omits-unavailable-payload´
/// ´test:crate:panic-record-omits-unavailable-payload´
#[test]
fn panic_record_omits_unavailable_payload() {
    let record = ControlPlaneRecord::panic("fixture", Some("main"), Some("src/main.rs:12:34"), None);
    let value = serde_json::to_value(record).unwrap();

    assert_eq!(value["kind"], json!("panic"));
    assert_eq!(value["fields"]["type"], json!("panic"));
    assert_eq!(value["fields"]["exit_code"], json!(1));
    assert_eq!(value["fields"]["thread"], json!("main"));
    assert!(value["fields"].get("payload").is_none());
}

/// Claim: An explicitly supplied panic payload round-trips through JSON with quotes escaped, preserving diagnostic content without breaking framing.
/// ´claim:cli:panic-record-carries-public-payload´
/// ´test:crate:panic-record-carries-public-payload´
#[test]
fn panic_record_carries_public_payload() {
    let record = ControlPlaneRecord::panic(
        "fixture",
        Some("main"),
        Some("src/main.rs:12:34"),
        Some("panic with \"quoted\" detail"),
    );
    let line = serde_json::to_string(&record).unwrap();

    assert!(line.contains(r#""payload":"panic with \"quoted\" detail""#));

    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["fields"]["payload"], json!("panic with \"quoted\" detail"));
}

/// Claim: Borrowed and owned string panic payloads yield their text while a numeric payload yields none, bounding the supported diagnostic conversion.
/// ´claim:cli:panic-payload-message-extracts-string-payloads´
/// ´test:crate:panic-payload-message-extracts-string-payloads´
#[test]
fn panic_payload_message_extracts_string_payloads() {
    let borrowed_payload: &(dyn std::any::Any + Send) = &"borrowed panic";
    let owned_payload: &(dyn std::any::Any + Send) = &String::from("owned panic");
    let numeric_payload: &(dyn std::any::Any + Send) = &1_u8;

    assert_eq!(panic_payload_message_from_payload(borrowed_payload), Some("borrowed panic"));
    assert_eq!(panic_payload_message_from_payload(owned_payload), Some("owned panic"));
    assert_eq!(panic_payload_message_from_payload(numeric_payload), None);
}

/// Claim: The help flag stops parsing with success and a help record naming the command and its debug option, preserving control-plane help delivery.
/// ´claim:cli:parse-args-from-returns-help-record´
/// ´test:crate:parse-args-from-returns-help-record´
#[test]
fn parse_args_from_returns_help_record() {
    let parsed = FixtureCli::try_parse_from(["fixture-helper", "--debug", "--name", "sample"]).expect("fields parse");
    assert!(parsed.base.debug);
    assert_eq!(parsed.name.as_deref(), Some("sample"));
    let Err(exit) = parse_args_from::<FixtureCli, _, _>(["fixture-helper", "--help"]) else {
        panic!("help should stop parsing");
    };

    assert_eq!(exit.exit, CommandExit::Success);
    assert_eq!(exit.record.command, "fixture-helper");
    assert_eq!(exit.record.kind, ControlPlaneRecordKind::Help);

    let Some(ControlPlaneFields::Help { text }) = exit.record.fields else {
        panic!("help record should carry help text");
    };
    assert!(text.contains("Fixture helper"));
    assert!(text.contains("--debug"));
}

/// Claim: A sole --version argument produces the exact success record with caller command, package, version and compiled build kind.
/// ´claim:cli:sole-version-carries-caller-metadata´
/// ´test:crate:sole-version-carries-caller-metadata´
#[test]
fn sole_version_carries_caller_metadata() {
    let exit = crate::version_exit_from(["--version"], "entry", "package", "1.2.3", None).expect("sole version matches");
    let build_kind = crate::observation::BuildKind::compiled().name();
    assert_eq!(exit.exit, CommandExit::Success);
    assert_eq!(
        serde_json::to_value(exit.record).unwrap(),
        json!({
            "schema": 1,
            "command": "entry",
            "kind": "version",
            "message": "version requested",
            "fields": {"type": "version", "version": "package 1.2.3", "build_kind": build_kind}
        })
    );
}

/// Claim: When build identity is supplied, the sole-version record includes it in the package version text, preserving the caller's compiled provenance.
/// ´claim:cli:sole-version-carries-compiled-commit´
/// ´test:crate:sole-version-carries-compiled-commit´
#[test]
fn sole_version_carries_compiled_commit() {
    let exit =
        crate::version_exit_from(["--version"], "entry", "package", "1.2.3", Some("abc123")).expect("sole version matches");
    assert_eq!(
        exit.record,
        ControlPlaneRecord::version("entry", "package 1.2.3 (commit abc123)")
    );
}

/// Claim: Only the sole long version flag takes the early exit; abbreviations, separators, extra arguments and repeats remain for normal parsing.
/// ´claim:cli:sole-version-leaves-other-arguments-alone´
/// ´test:crate:sole-version-leaves-other-arguments-alone´
#[test]
fn sole_version_leaves_other_arguments_alone() {
    for args in [
        vec![],
        vec!["-V"],
        vec!["--vers"],
        vec!["--version=1"],
        vec!["--version-extra"],
        vec!["version"],
        vec!["--", "--version"],
        vec!["--version", "--"],
        vec!["extra", "--version"],
        vec!["--version", "extra"],
        vec!["--version", "--version"],
    ] {
        assert!(crate::version_exit_from(args, "entry", "package", "1.2.3", None).is_none());
    }
}

/// Claim: Invalid UTF-8 arguments alone or beside --version do not trigger the early version exit, preserving the original argument-validation path.
/// ´claim:cli:sole-version-handles-non-utf8-arguments´
/// ´test:crate:sole-version-handles-non-utf8-arguments´
#[cfg(unix)]
#[test]
fn sole_version_handles_non_utf8_arguments() {
    use std::os::unix::ffi::OsStrExt as _;

    let invalid = OsStr::from_bytes(b"\xff");
    let version = OsStr::new("--version");
    for args in [vec![invalid], vec![invalid, version], vec![version, invalid]] {
        assert!(crate::version_exit_from(args, "entry", "package", "1.2.3", None).is_none());
    }
}

/// Claim: The parser's version request returns success and the fixture command's exact version text, keeping metadata on the control-plane path.
/// ´claim:cli:parse-args-from-returns-version-record´
/// ´test:crate:parse-args-from-returns-version-record´
#[test]
fn parse_args_from_returns_version_record() {
    let Err(exit) = parse_args_from::<FixtureCli, _, _>(["fixture-helper", "--version"]) else {
        panic!("version should stop parsing");
    };

    assert_eq!(exit.exit, CommandExit::Success);
    assert_eq!(exit.record.command, "fixture-helper");
    assert_eq!(exit.record.kind, ControlPlaneRecordKind::Version);

    let Some(ControlPlaneFields::Version { version, build_kind }) = exit.record.fields else {
        panic!("version record should carry version text");
    };
    assert_eq!(version, "fixture-helper 1.2.3");
    assert_eq!(build_kind, crate::observation::BuildKind::compiled().name());
}

/// Claim: An unknown flag returns usage exit 2 and the `unknown_argument` field with the command identity, making parse failure classifiable.
/// ´claim:cli:parse-args-from-returns-usage-record´
/// ´test:crate:parse-args-from-returns-usage-record´
#[test]
fn parse_args_from_returns_usage_record() {
    let Err(exit) = parse_args_from::<FixtureCli, _, _>(["fixture-helper", "--no-such-flag"]) else {
        panic!("unknown flags should stop parsing");
    };

    assert_eq!(exit.exit, CommandExit::Usage);
    assert_eq!(exit.record.command, "fixture-helper");
    assert_eq!(exit.record.kind, ControlPlaneRecordKind::UsageError);
    assert_eq!(exit.record.message, "invalid command-line arguments");
    assert!(exit.record.arguments.is_none());

    let Some(ControlPlaneFields::UsageError {
        exit_code,
        clap_error_kind,
    }) = exit.record.fields
    else {
        panic!("usage record should carry usage fields");
    };
    assert_eq!(exit_code, CommandExit::Usage.code());
    assert_eq!(clap_error_kind, "unknown_argument");
}

/// Claim: A nonempty environment filter wins over the debug flag and retains its provenance, preserving explicit operator filter selection.
/// ´claim:cli:tracing-filter-prefers-rust-log´
/// ´test:crate:tracing-filter-prefers-rust-log´
#[test]
fn tracing_filter_prefers_rust_log() {
    let filter = tracing_filter_from_rust_log(Some(OsStr::new("warn,tower_http=debug")), true, tracing::Level::INFO);

    assert_eq!(filter.directive, "warn,tower_http=debug");
    assert_eq!(filter.source, TracingFilterSource::RustLog);
}

/// Claim: With only whitespace in the environment filter, debug selects the debug directive and `DebugFlag` source, preserving the fallback order.
/// ´claim:cli:tracing-filter-uses-debug-flag´
/// ´test:crate:tracing-filter-uses-debug-flag´
#[test]
fn tracing_filter_uses_debug_flag() {
    let filter = tracing_filter_from_rust_log(Some(OsStr::new("   ")), true, tracing::Level::INFO);

    assert_eq!(filter.directive, "debug");
    assert_eq!(filter.source, TracingFilterSource::DebugFlag);
}

/// Claim: Without an environment filter or debug flag, the supplied WARN default becomes the warn directive and `DefaultLevel` source.
/// ´claim:cli:tracing-filter-uses-default-level´
/// ´test:crate:tracing-filter-uses-default-level´
#[test]
fn tracing_filter_uses_default_level() {
    let filter = tracing_filter_from_rust_log(None, false, tracing::Level::WARN);

    assert_eq!(filter.directive, "warn");
    assert_eq!(filter.source, TracingFilterSource::DefaultLevel);
}

/// Claim: URL-shaped, credential-named and malformed public error text survives the JSON diagnostic round trip byte for byte, so content is not selected by a heuristic filter.
/// ´claim:cli:public-error-content-is-complete´
/// ´test:crate:public-error-content-is-complete´
#[test]
fn public_error_content_is_complete() {
    for text in [
        "tracker.token=public-value smtp_password=public-fixture",
        "mysql://user:pass@example.test/db?token=abc&password=def",
        "https://user:password@example.test/path?api_key=fixture&page=2",
        "rpc://alice:fixture@node.test:7041/",
        "error: --api-token=PUBLIC endpoint https://user:pw@example.test/ retried",
        "request failed: endpoint=https://user:pw@example.test/ (attempt 2 of 3)",
        "https://example.test/cb#access_token=abc&state=xyz",
        "connect to ://user:pw@ failed",
        "https://",
        "--retries=5 mode=fast",
        "command failed: error connecting to https://svc:fixture@api.example.test/v1: timeout",
    ] {
        let value = serde_json::to_value(ControlPlaneRecord::diagnostic("fixture", text)).unwrap();
        assert_eq!(value["message"], text);
    }
}

/// Claim: A refused argument retains the closed usage class and exit while withholding the supplied argument and its value.
/// ´claim:cli:usage-errors-withhold-arguments´
/// ´test:crate:usage-errors-withhold-arguments´
#[test]
fn usage_errors_withhold_arguments() {
    let Err(exit) = parse_args_from::<FixtureCli, _, _>(["fixture-helper", "--public-value=OBSERVED"]) else {
        panic!("unknown argument must fail parsing");
    };
    assert_eq!(exit.exit, CommandExit::Usage);
    assert_eq!(exit.record.message, "invalid command-line arguments");
    assert!(exit.record.arguments.is_none());
    let Err(missing) = parse_args_from::<FixtureCli, _, _>(["fixture-helper", "--name"]) else {
        panic!("a missing option value must be refused");
    };
    assert_eq!(missing.record.message, "invalid --name option");
    assert!(missing.record.arguments.is_none());
    let Err(unrelated) = parse_args_from::<FixtureCli, _, _>(["fixture-helper", "--name=valid", "--bogus=OBSERVED"]) else {
        panic!("an unknown option must be refused");
    };
    assert_eq!(unrelated.record.message, "invalid command-line arguments");
    assert!(unrelated.record.arguments.is_none());
}

/// Claim: Creating and then touching an empty success stamp preserves zero length and advances its modification time, making renewed success observable.
/// ´claim:cli:touch-stamp-creates-empty-and-redates-an-empty-stamp´
/// ´test:crate:touch-stamp-creates-empty-and-redates-an-empty-stamp´
#[test]
fn touch_stamp_creates_empty_and_redates_an_empty_stamp() {
    let dir = tempfile::tempdir().expect("tempdir");
    let stamp = dir.path().join("suite.ok");

    crate::touch_stamp(&stamp).expect("first touch creates");
    let created = std::fs::metadata(&stamp).expect("stamp exists");
    assert_eq!(created.len(), 0, "a stamp is empty by contract");

    let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1);
    std::fs::File::options()
        .write(true)
        .open(&stamp)
        .unwrap()
        .set_modified(old)
        .unwrap();
    let before = std::fs::metadata(&stamp).unwrap().modified().expect("mtime");

    crate::touch_stamp(&stamp).expect("second touch re-dates an empty stamp");
    let metadata = std::fs::metadata(&stamp).expect("metadata");
    assert_eq!(metadata.len(), 0);
    assert!(metadata.modified().expect("mtime") > before);
}

/// Claim: A nonempty stamp returns `InvalidData` with the empty-stamp contract and retains its bytes and modification time, preserving foreign evidence.
/// ´claim:cli:touch-stamp-refuses-a-nonempty-stamp-without-destroying-it´
/// ´test:crate:touch-stamp-refuses-a-nonempty-stamp-without-destroying-it´
#[test]
fn touch_stamp_refuses_a_nonempty_stamp_without_destroying_it() {
    // bytes in a stamp mean something other than a first-party
    // command wrote it. The touch refuses (no fresh success fact, the
    // target stays dirty) and preserves the foreign bytes for
    // inspection rather than truncating them.
    let dir = tempfile::tempdir().expect("tempdir");
    let stamp = dir.path().join("suite.ok");
    std::fs::write(&stamp, b"foreign").expect("seed stamp");
    let before = std::fs::metadata(&stamp).expect("metadata").modified().expect("mtime");

    let error = crate::touch_stamp(&stamp).expect_err("a nonempty stamp is refused");
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    assert!(error.to_string().contains("empty by contract"), "{error}");
    assert_eq!(std::fs::read(&stamp).expect("read"), b"foreign");
    assert_eq!(
        std::fs::metadata(&stamp).expect("metadata").modified().expect("mtime"),
        before,
    );
}

/// Claim: Successful build-mode completion leaves the exact JSON report and a success stamp, exposing both publication outputs to the build caller.
/// ´claim:cli:build-mode-writes-report-then-touches-stamp´
/// ´test:crate:build-mode-writes-report-then-touches-stamp´
#[test]
fn build_mode_writes_report_then_touches_stamp() {
    let dir = tempfile::tempdir().expect("tempdir");
    let report = dir.path().join("out/report.json");
    let stamp = dir.path().join("suite.ok");
    let output = crate::CheckOutputArgs {
        report: Some(report.clone()),
        stamp: Some(stamp.clone()),
    };

    crate::finish_check_command("demo", &output, &serde_json::json!({"valid": true})).expect("build-mode publish");

    assert_eq!(std::fs::read(&report).expect("report exists"), b"{\"valid\":true}\n",);
    assert!(stamp.exists(), "the success stamp is touched");
}

/// Claim: Repeating an identical report preserves its pinned modification time, avoiding spurious downstream rebuilds.
/// ´claim:cli:build-mode-leaves-an-unchanged-report-untouched-on-rerun´
/// ´test:crate:build-mode-leaves-an-unchanged-report-untouched-on-rerun´
#[test]
fn build_mode_leaves_an_unchanged_report_untouched_on_rerun() {
    let dir = tempfile::tempdir().expect("tempdir");
    let report = dir.path().join("report.json");
    let output = crate::CheckOutputArgs {
        report: Some(report.clone()),
        stamp: Some(dir.path().join("suite.ok")),
    };
    let value = serde_json::json!({"valid": true});

    crate::finish_check_command("demo", &output, &value).expect("first publish");

    let old = std::time::SystemTime::UNIX_EPOCH;
    std::fs::File::options()
        .write(true)
        .open(&report)
        .expect("open report")
        .set_times(std::fs::FileTimes::new().set_modified(old))
        .expect("pin mtime");

    crate::finish_check_command("demo", &output, &value).expect("second publish");

    let mtime = std::fs::metadata(&report).expect("metadata").modified().expect("mtime");
    assert_eq!(mtime, old, "an unchanged report must not be rewritten");
}

// The staged report is owner-only until publication sets the
// intended mode, so a check report must arrive publicly readable and
// stay that way across an unchanged rerun.
/// Claim: New, changed and unchanged build reports all have mode 0644, preserving their readability across publication states.
/// ´claim:cli:build-mode-publishes-a-publicly-readable-report´
/// ´test:crate:build-mode-publishes-a-publicly-readable-report´
#[cfg(unix)]
#[test]
fn build_mode_publishes_a_publicly_readable_report() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().expect("tempdir");
    let report = dir.path().join("report.json");
    let output = crate::CheckOutputArgs {
        report: Some(report.clone()),
        stamp: Some(dir.path().join("suite.ok")),
    };
    let mode = |path: &std::path::Path| std::fs::metadata(path).expect("metadata").permissions().mode() & 0o777;

    crate::finish_check_command("demo", &output, &serde_json::json!({"valid": true})).expect("absent destination");
    assert_eq!(mode(&report), 0o644, "a new report must be public");

    crate::finish_check_command("demo", &output, &serde_json::json!({"valid": false})).expect("changed destination");
    assert_eq!(mode(&report), 0o644, "a rewritten report stays public");

    crate::finish_check_command("demo", &output, &serde_json::json!({"valid": false})).expect("unchanged destination");
    assert_eq!(mode(&report), 0o644, "an unchanged report stays public");
}

/// Claim: Supplying a report without a stamp returns `InvalidMode`, refusing an incomplete build-output contract.
/// ´claim:cli:a-half-specified-output-mode-is-invalid´
/// ´test:crate:a-half-specified-output-mode-is-invalid´
#[test]
fn a_half_specified_output_mode_is_invalid() {
    let dir = tempfile::tempdir().expect("tempdir");
    let output = crate::CheckOutputArgs {
        report: Some(dir.path().join("report.json")),
        stamp: None,
    };
    assert!(matches!(
        crate::finish_check_command("demo", &output, &serde_json::json!({})),
        Err(crate::CheckResultError::InvalidMode),
    ));
}

/// Claim: A regular file blocking the report parent causes an I/O error and no success stamp, preventing failed publication from certifying success.
/// ´claim:cli:a-failed-report-write-leaves-the-stamp-untouched´
/// ´test:crate:a-failed-report-write-leaves-the-stamp-untouched´
#[test]
fn a_failed_report_write_leaves_the_stamp_untouched() {
    // Point the report at a path whose parent is a regular file, so
    // directory creation fails and the report is never published. The
    // stamp must not appear: it is the success fact.
    let dir = tempfile::tempdir().expect("tempdir");
    let blocker = dir.path().join("blocker");
    std::fs::write(&blocker, b"not a directory").expect("seed blocker");
    let report = blocker.join("nested/report.json");
    let stamp = dir.path().join("suite.ok");
    let output = crate::CheckOutputArgs {
        report: Some(report),
        stamp: Some(stamp.clone()),
    };

    assert!(matches!(
        crate::finish_check_command("demo", &output, &serde_json::json!({})),
        Err(crate::CheckResultError::Io(_)),
    ));
    assert!(!stamp.exists(), "a failed report write leaves no success stamp");
}

// output-role uniqueness: a multi-output command must never exit
// success with one role's bytes overwriting another's, however the two
// destinations are spelled.

/// Claim: Two roles naming the same destination are rejected with both role names, preventing conflicting output ownership.
/// ´claim:cli:identical-output-paths-are-aliased´
/// ´test:crate:identical-output-paths-are-aliased´
#[test]
fn identical_output_paths_are_aliased() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = dir.path().join("out");

    let error = crate::ensure_distinct_outputs(&[("first", &out), ("second", &out)]).expect_err("identical destinations");
    assert_eq!(error.first, "first");
    assert_eq!(error.second, "second");
}

/// Claim: A destination and its sub/../ spelling are rejected as the same two roles, preventing lexical aliases from bypassing output separation.
/// ´claim:cli:lexical-alias-spellings-are-aliased´
/// ´test:crate:lexical-alias-spellings-are-aliased´
#[test]
fn lexical_alias_spellings_are_aliased() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir(dir.path().join("sub")).expect("mkdir");
    let plain = dir.path().join("out");
    let dotted = dir.path().join("sub/../out");

    let error = crate::ensure_distinct_outputs(&[("first", &plain), ("second", &dotted)]).expect_err("lexical alias");
    assert_eq!((error.first.as_str(), error.second.as_str()), ("first", "second"));
}

/// Claim: A relative destination and its working-directory absolute spelling collide, preserving output separation across path forms.
/// ´claim:cli:relative-and-absolute-spellings-of-one-destination-are-aliased´
/// ´test:crate:relative-and-absolute-spellings-of-one-destination-are-aliased´
#[test]
fn relative_and_absolute_spellings_of_one_destination_are_aliased() {
    // A relative role path resolves against the process working
    // directory, its documented base, so the two spellings collide.
    let cwd = std::env::current_dir().expect("working directory");
    let relative = std::path::Path::new("./out");

    crate::ensure_distinct_outputs(&[("first", relative), ("second", &cwd.join("out"))])
        .expect_err("one destination named two ways");
}

// Output-role uniqueness is lexical. Host-level aliasing is not
// detected, because detecting some aliases while a host may replace or
// remount a path at any moment establishes no boundary. These two
// cases record that as the decided behaviour rather than an oversight.

/// Claim: Distinct lexical destinations pass even when hard-linked, pinning that output-role validation leaves filesystem alias responsibility to its caller.
/// ´claim:cli:hard-linked-destinations-are-not-treated-as-one-role´
/// ´test:crate:hard-linked-destinations-are-not-treated-as-one-role´
#[cfg(unix)]
#[test]
fn hard_linked_destinations_are_not_treated_as_one_role() {
    let dir = tempfile::tempdir().expect("tempdir");
    let first = dir.path().join("first-name");
    std::fs::write(&first, b"content").expect("write");
    let second = dir.path().join("second-name");
    std::fs::hard_link(&first, &second).expect("hard link");

    // A hard link is not semantic identity; first-party outputs are
    // identified by role, path, schema, and bytes. Callers must not
    // alias distinct roles this way.
    crate::ensure_distinct_outputs(&[("first", &first), ("second", &second)])
        .expect("lexically distinct paths pass; the caller owns hard-link aliasing");
}

/// Claim: Paths through real and symlinked parents pass lexical role validation, pinning its boundary without claiming filesystem identity checks.
/// ´claim:cli:symlinked-parent-directories-are-not-resolved´
/// ´test:crate:symlinked-parent-directories-are-not-resolved´
#[cfg(unix)]
#[test]
fn symlinked_parent_directories_are_not_resolved() {
    let dir = tempfile::tempdir().expect("tempdir");
    let real = dir.path().join("real");
    std::fs::create_dir(&real).expect("mkdir");
    let linked = dir.path().join("linked");
    std::os::unix::fs::symlink(&real, &linked).expect("symlink");

    crate::ensure_distinct_outputs(&[("first", &real.join("out")), ("second", &linked.join("out"))])
        .expect("no symlink resolution; the host owns what these paths resolve to");
}

/// Claim: Two different destination names under one temporary root pass role validation, allowing independent outputs to be published.
/// ´claim:cli:distinct-destinations-validate´
/// ´test:crate:distinct-destinations-validate´
#[test]
fn distinct_destinations_validate() {
    let dir = tempfile::tempdir().expect("tempdir");

    crate::ensure_distinct_outputs(&[("first", &dir.path().join("one")), ("second", &dir.path().join("two"))])
        .expect("distinct destinations are valid");
}

/// Claim: Report and stamp paths that normalize to one destination return `AliasedOutputs` before creating it, protecting the success fact from report bytes.
/// ´claim:cli:build-mode-rejects-aliased-report-and-stamp´
/// ´test:crate:build-mode-rejects-aliased-report-and-stamp´
#[test]
fn build_mode_rejects_aliased_report_and_stamp() {
    let dir = tempfile::tempdir().expect("tempdir");
    let shared = dir.path().join("shared");
    let output = crate::CheckOutputArgs {
        report: Some(shared.clone()),
        stamp: Some(dir.path().join("sub/../shared")),
    };
    std::fs::create_dir(dir.path().join("sub")).expect("mkdir");

    let error =
        crate::finish_check_command("demo", &output, &serde_json::json!({"valid": true})).expect_err("aliased report/stamp");

    // The failure precedes publication: no report bytes, no stamp.
    assert!(matches!(error, crate::CheckResultError::AliasedOutputs(_)));
    assert!(!shared.exists(), "nothing may be published on alias failure");
}

// --- batch-staged publication ---

mod publication {
    use std::path::Path;

    use crate::{BatchPublicationError, PublicationAsset, publish_batch};

    fn asset<'a>(role: &'a str, path: &'a Path, bytes: &'a [u8]) -> PublicationAsset<'a> {
        PublicationAsset { role, path, bytes }
    }

    /// Write a destination already carrying the public publication
    /// mode, so a byte-equality test is not perturbed by the umask
    /// (freshness is bytes and mode together).
    fn write_public(path: &Path, bytes: &[u8]) {
        std::fs::write(path, bytes).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
    }

    fn staged_leftovers(directory: &Path) -> Vec<String> {
        std::fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(".publication-staged-"))
            .collect()
    }

    /// Claim: A batch assigning two roles to one path fails with `AliasedOutputs` and leaves neither destination nor staging files, preventing partial publication.
    /// ´claim:cli:aliased-outputs-fail-before-any-write´
    /// ´test:crate:aliased-outputs-fail-before-any-write´
    #[test]
    fn aliased_outputs_fail_before_any_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.txt");

        let error = publish_batch(&[asset("first", &path, b"a"), asset("second", &path, b"b")]).unwrap_err();

        assert!(matches!(error, BatchPublicationError::AliasedOutputs(_)));
        assert!(!path.exists());
        assert_eq!(staged_leftovers(dir.path()), [] as [std::string::String; 0]);
    }

    /// Claim: A batch matching both existing public files reports every member unchanged and preserves their modification times, avoiding unnecessary rebuilds.
    /// ´claim:cli:unchanged-destinations-keep-bytes-and-mtimes´
    /// ´test:crate:unchanged-destinations-keep-bytes-and-mtimes´
    #[test]
    fn unchanged_destinations_keep_bytes_and_mtimes() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first.txt");
        let second = dir.path().join("second.txt");
        write_public(&first, b"one");
        write_public(&second, b"two");
        let first_mtime = std::fs::metadata(&first).unwrap().modified().unwrap();
        let second_mtime = std::fs::metadata(&second).unwrap().modified().unwrap();

        let results = publish_batch(&[asset("first", &first, b"one"), asset("second", &second, b"two")]).unwrap();

        assert!(results.iter().all(|result| result.change.unchanged()));
        assert_eq!(std::fs::metadata(&first).unwrap().modified().unwrap(), first_mtime);
        assert_eq!(std::fs::metadata(&second).unwrap().modified().unwrap(), second_mtime);
    }

    /// Claim: In a mixed current/stale batch, only the stale member reports changed bytes and receives new content while the current member retains its timestamp.
    /// ´claim:cli:only-the-changed-member-is-rewritten´
    /// ´test:crate:only-the-changed-member-is-rewritten´
    #[test]
    fn only_the_changed_member_is_rewritten() {
        let dir = tempfile::tempdir().unwrap();
        let current = dir.path().join("current.txt");
        let stale = dir.path().join("stale.txt");
        write_public(&current, b"kept");
        write_public(&stale, b"old");
        let kept_mtime = std::fs::metadata(&current).unwrap().modified().unwrap();

        let results = publish_batch(&[asset("current", &current, b"kept"), asset("stale", &stale, b"new")]).unwrap();

        assert_eq!(
            results.iter().map(|result| result.change.bytes_changed).collect::<Vec<_>>(),
            [false, true]
        );
        assert_eq!(std::fs::read(&stale).unwrap(), b"new");
        assert_eq!(std::fs::metadata(&current).unwrap().modified().unwrap(), kept_mtime);
    }

    /// Claim: When a later member cannot be staged below a regular file, the error names that role, earlier bytes survive and staging files are removed.
    /// ´claim:cli:a-staging-failure-changes-no-final-destination´
    /// ´test:crate:a-staging-failure-changes-no-final-destination´
    #[test]
    fn a_staging_failure_changes_no_final_destination() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first.txt");
        write_public(&first, b"old");
        // The second output's parent is a regular file, so directory
        // creation (and therefore staging) must fail.
        let blocker = dir.path().join("blocker");
        std::fs::write(&blocker, b"file").unwrap();
        let second = blocker.join("second.txt");

        let error = publish_batch(&[asset("first", &first, b"new"), asset("second", &second, b"payload")]).unwrap_err();

        assert!(matches!(
            error,
            BatchPublicationError::Stage { ref role, .. } if role == "second"
        ));
        assert_eq!(std::fs::read(&first).unwrap(), b"old");
        assert_eq!(staged_leftovers(dir.path()), [] as [std::string::String; 0]);
    }

    /// Claim: A directory blocking the second rename exposes the first publication and names the failed role; removing it lets a rerun repair the remainder without staging leftovers.
    /// ´claim:cli:a-late-publish-failure-is-reported-and-repairable´
    /// ´test:crate:a-late-publish-failure-is-reported-and-repairable´
    #[test]
    fn a_late_publish_failure_is_reported_and_repairable() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first.txt");
        // A directory occupying the second destination defeats the
        // final rename only — staging succeeds, so the first member is
        // already published: exactly the documented residual window.
        let second = dir.path().join("second.txt");
        std::fs::create_dir(&second).unwrap();

        let error = publish_batch(&[asset("first", &first, b"one"), asset("second", &second, b"two")]).unwrap_err();

        assert!(matches!(
            error,
            BatchPublicationError::Publish { ref role, .. } if role == "second"
        ));
        assert_eq!(std::fs::read(&first).unwrap(), b"one");

        // A subsequent successful run repairs the complete set.
        std::fs::remove_dir(&second).unwrap();
        let results = publish_batch(&[asset("first", &first, b"one"), asset("second", &second, b"two")]).unwrap();

        assert_eq!(
            results.iter().map(|result| result.change.bytes_changed).collect::<Vec<_>>(),
            [false, true]
        );
        assert_eq!(std::fs::read(&second).unwrap(), b"two");
        assert_eq!(staged_leftovers(dir.path()), [] as [std::string::String; 0]);
    }

    /// Claim: Given one current and one old generation, publication marks only the old member changed and brings its bytes to the requested generation.
    /// ´claim:cli:a-prior-mixed-generation-is-repaired´
    /// ´test:crate:a-prior-mixed-generation-is-repaired´
    #[test]
    fn a_prior_mixed_generation_is_repaired() {
        let dir = tempfile::tempdir().unwrap();
        let fresh = dir.path().join("fresh.txt");
        let stale = dir.path().join("stale.txt");
        write_public(&fresh, b"generation-2");
        write_public(&stale, b"generation-1");

        let results = publish_batch(&[
            asset("fresh", &fresh, b"generation-2"),
            asset("stale", &stale, b"generation-2"),
        ])
        .unwrap();

        assert_eq!(
            results.iter().map(|result| result.change.bytes_changed).collect::<Vec<_>>(),
            [false, true]
        );
        assert_eq!(std::fs::read(&stale).unwrap(), b"generation-2");
    }

    // --- published files carry the intended mode ---
    //
    // Staging creates an owner-only temporary, so without an explicit
    // mode the renamed publication would become 0o600. Git records only
    // the executable bit, so nothing downstream would notice.

    #[cfg(unix)]
    fn mode_of(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    /// Claim: Public and executable publication modes map to 0644 and 0755, pinning the permission contract used by publication callers.
    /// ´claim:cli:publication-modes-name-their-octal-contract´
    /// ´test:crate:publication-modes-name-their-octal-contract´
    #[cfg(unix)]
    #[test]
    fn publication_modes_name_their_octal_contract() {
        use crate::PublicationMode;

        assert_eq!(PublicationMode::Public.octal(), 0o644);
        assert_eq!(PublicationMode::Executable.octal(), 0o755);
    }

    /// Claim: Publishing a missing destination reports changed bytes and sets mode 0644, making the new output publicly readable.
    /// ´claim:cli:an-absent-destination-is-published-publicly-readable´
    /// ´test:crate:an-absent-destination-is-published-publicly-readable´
    #[cfg(unix)]
    #[test]
    fn an_absent_destination_is_published_publicly_readable() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out.txt");

        let results = publish_batch(&[asset("out", &out, b"data")]).unwrap();

        assert!(results[0].change.bytes_changed);
        assert_eq!(mode_of(&out), 0o644, "a new publication must be public");
    }

    /// Claim: Replacing an existing 0644 file changes its bytes to the requested content and retains 0644, preserving readability on update.
    /// ´claim:cli:a-changed-public-destination-stays-publicly-readable´
    /// ´test:crate:a-changed-public-destination-stays-publicly-readable´
    #[cfg(unix)]
    #[test]
    fn a_changed_public_destination_stays_publicly_readable() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out.txt");
        std::fs::write(&out, b"old").unwrap();
        std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o644)).unwrap();

        let results = publish_batch(&[asset("out", &out, b"new")]).unwrap();

        assert!(results[0].change.bytes_changed);
        assert_eq!(std::fs::read(&out).unwrap(), b"new");
        assert_eq!(
            mode_of(&out),
            0o644,
            "republishing must not narrow an existing public destination"
        );
    }

    /// Claim: Publishing identical bytes to a 0644 destination reports no change and retains its mode, preserving an already current output.
    /// ´claim:cli:an-unchanged-public-destination-keeps-its-mode´
    /// ´test:crate:an-unchanged-public-destination-keeps-its-mode´
    #[cfg(unix)]
    #[test]
    fn an_unchanged_public_destination_keeps_its_mode() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out.txt");
        std::fs::write(&out, b"same").unwrap();
        std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o644)).unwrap();

        let results = publish_batch(&[asset("out", &out, b"same")]).unwrap();

        assert!(results[0].change.unchanged());
        assert_eq!(mode_of(&out), 0o644);
    }

    /// Claim: Applying executable mode to an open staged file yields 0755, ensuring the staged artifact can carry executable permissions.
    /// ´claim:cli:an-executable-publication-mode-is-applied-to-a-staged-file´
    /// ´test:crate:an-executable-publication-mode-is-applied-to-a-staged-file´
    #[cfg(unix)]
    #[test]
    fn an_executable_publication_mode_is_applied_to_a_staged_file() {
        use crate::{PublicationMode, set_publication_mode};

        let dir = tempfile::tempdir().unwrap();
        let staged = dir.path().join("tool");
        let file = std::fs::File::create(&staged).unwrap();

        set_publication_mode(&file, PublicationMode::Executable).unwrap();
        drop(file);

        assert_eq!(mode_of(&staged), 0o755);
    }

    /// Claim: Publishing below a missing parent creates the path and requested bytes and reports a byte change, supporting first-run output creation.
    /// ´claim:cli:missing-destinations-and-parents-are-created´
    /// ´test:crate:missing-destinations-and-parents-are-created´
    #[test]
    fn missing_destinations_and_parents_are_created() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("deep").join("out.txt");

        let results = publish_batch(&[asset("out", &nested, b"data")]).unwrap();

        assert!(results[0].change.bytes_changed);
        assert_eq!(std::fs::read(&nested).unwrap(), b"data");
    }

    // --- publication mode is part of compare-if-changed
    // freshness ---
    //
    // Byte equality alone left a destination stuck at a wrong mode
    // forever: every run saw equal bytes and skipped the repair. The
    // rows below are the review's freshness matrix.

    /// Claim: `Current` bytes at mode 0600 are repaired to 0644 with only `mode_changed` set and their bytes and timestamp preserved, exposing permission-only repair accurately.
    /// ´claim:cli:an-owner-only-destination-with-current-bytes-is-mode-repaired´
    /// ´test:crate:an-owner-only-destination-with-current-bytes-is-mode-repaired´
    #[cfg(unix)]
    #[test]
    fn an_owner_only_destination_with_current_bytes_is_mode_repaired() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out.txt");
        std::fs::write(&out, b"same").unwrap();
        std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o600)).unwrap();
        let mtime = std::fs::metadata(&out).unwrap().modified().unwrap();

        let results = publish_batch(&[asset("out", &out, b"same")]).unwrap();

        assert!(!results[0].change.bytes_changed, "a mode repair must not rewrite content");
        assert!(results[0].change.mode_changed, "the repair must be visible");
        assert_eq!(mode_of(&out), 0o644);
        assert_eq!(std::fs::read(&out).unwrap(), b"same");
        assert_eq!(
            std::fs::metadata(&out).unwrap().modified().unwrap(),
            mtime,
            "a mode-only repair must leave the bytes' mtime alone"
        );
    }

    /// Claim: After repairing a 0600 destination, an identical rerun reports unchanged at 0644 and leaves no staging files, establishing repair idempotence.
    /// ´claim:cli:a-run-after-a-mode-repair-is-a-no-op´
    /// ´test:crate:a-run-after-a-mode-repair-is-a-no-op´
    #[cfg(unix)]
    #[test]
    fn a_run_after_a_mode_repair_is_a_no_op() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out.txt");
        std::fs::write(&out, b"same").unwrap();
        std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o600)).unwrap();

        let repaired = publish_batch(&[asset("out", &out, b"same")]).unwrap();
        assert!(repaired[0].change.mode_changed);

        let again = publish_batch(&[asset("out", &out, b"same")]).unwrap();

        assert!(
            again[0].change.unchanged(),
            "a repaired destination is current in both components"
        );
        assert_eq!(mode_of(&out), 0o644);
        assert_eq!(staged_leftovers(dir.path()), [] as [std::string::String; 0]);
    }

    /// Claim: A stale public destination reports `bytes_changed` without `mode_changed` and ends at 0644, distinguishing replacement from permission-only repair.
    /// ´claim:cli:stale-bytes-are-republished-rather-than-mode-repaired´
    /// ´test:crate:stale-bytes-are-republished-rather-than-mode-repaired´
    #[cfg(unix)]
    #[test]
    fn stale_bytes_are_republished_rather_than_mode_repaired() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out.txt");
        write_public(&out, b"old");

        let results = publish_batch(&[asset("out", &out, b"new")]).unwrap();

        assert!(results[0].change.bytes_changed);
        assert!(
            !results[0].change.mode_changed,
            "a republished member carries its mode from staging, not from a repair"
        );
        assert_eq!(mode_of(&out), 0o644);
    }

    /// Claim: Matching executable bytes at 0644 classify as `ModeOnly`; repair preserves bytes, sets 0755 and makes the destination `Current`.
    /// ´claim:cli:an-executable-destination-missing-its-x-bit-is-not-current´
    /// ´test:crate:an-executable-destination-missing-its-x-bit-is-not-current´
    #[cfg(unix)]
    #[test]
    fn an_executable_destination_missing_its_x_bit_is_not_current() {
        use std::os::unix::fs::PermissionsExt as _;

        use crate::PublicationMode;
        use crate::publication::{DestinationState, inspect_destination, repair_publication_mode};

        let dir = tempfile::tempdir().unwrap();
        let tool = dir.path().join("tool");
        std::fs::write(&tool, b"binary").unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o644)).unwrap();

        assert_eq!(
            inspect_destination(&tool, b"binary", PublicationMode::Executable),
            DestinationState::ModeOnly,
            "equal bytes without the executable bit are not a current publication"
        );

        repair_publication_mode(&tool, PublicationMode::Executable).unwrap();

        assert_eq!(mode_of(&tool), 0o755);
        assert_eq!(std::fs::read(&tool).unwrap(), b"binary");
        assert_eq!(
            inspect_destination(&tool, b"binary", PublicationMode::Executable),
            DestinationState::Current
        );
    }

    /// Claim: A missing path classifies as `StaleBytes` for both public and executable modes, preventing absent outputs from being treated as current.
    /// ´claim:cli:an-absent-destination-is-stale-in-every-publication-class´
    /// ´test:crate:an-absent-destination-is-stale-in-every-publication-class´
    #[cfg(unix)]
    #[test]
    fn an_absent_destination_is_stale_in_every_publication_class() {
        use crate::PublicationMode;
        use crate::publication::{DestinationState, inspect_destination};

        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing");

        for mode in [PublicationMode::Public, PublicationMode::Executable] {
            assert_eq!(inspect_destination(&missing, b"bytes", mode), DestinationState::StaleBytes);
        }
    }

    // --- the JSON checker report shares the freshness rule ---

    #[cfg(unix)]
    mod report {
        use std::os::unix::fs::PermissionsExt as _;

        use super::mode_of;
        use crate::write_json_report_if_changed;

        fn value() -> serde_json::Value {
            serde_json::json!({"ok": true})
        }

        /// Claim: Creating a JSON report reports `bytes_changed` without `mode_changed` and sets 0644, preserving the report publication classification.
        /// ´claim:cli:an-absent-report-is-published-publicly-readable´
        /// ´test:crate:an-absent-report-is-published-publicly-readable´
        #[test]
        fn an_absent_report_is_published_publicly_readable() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("report.json");

            let change = write_json_report_if_changed(&path, &value()).unwrap();

            assert!(change.bytes_changed);
            assert!(!change.mode_changed);
            assert_eq!(mode_of(&path), 0o644);
        }

        /// Claim: An identical JSON report rerun reports unchanged and retains its modification time, avoiding publication churn.
        /// ´claim:cli:a-current-report-with-a-correct-mode-is-untouched´
        /// ´test:crate:a-current-report-with-a-correct-mode-is-untouched´
        #[test]
        fn a_current_report_with_a_correct_mode_is_untouched() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("report.json");
            write_json_report_if_changed(&path, &value()).unwrap();
            let mtime = std::fs::metadata(&path).unwrap().modified().unwrap();

            let change = write_json_report_if_changed(&path, &value()).unwrap();

            assert!(change.unchanged());
            assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), mtime);
        }

        /// Claim: A false-valued report is replaced by the exact true-valued JSON line, with `bytes_changed` alone set, exposing stale-content repair.
        /// ´claim:cli:a-stale-report-is-rewritten´
        /// ´test:crate:a-stale-report-is-rewritten´
        #[test]
        fn a_stale_report_is_rewritten() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("report.json");
            std::fs::write(&path, b"{\"ok\":false}\n").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();

            let change = write_json_report_if_changed(&path, &value()).unwrap();

            assert!(change.bytes_changed);
            assert!(!change.mode_changed);
            assert_eq!(std::fs::read(&path).unwrap(), b"{\"ok\":true}\n");
        }

        /// Claim: A current 0600 report becomes 0644 without changing bytes or timestamp, reports only `mode_changed`, and is unchanged on the next run.
        /// ´claim:cli:an-owner-only-current-report-is-mode-repaired-without-rewriting´
        /// ´test:crate:an-owner-only-current-report-is-mode-repaired-without-rewriting´
        #[test]
        fn an_owner_only_current_report_is_mode_repaired_without_rewriting() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("report.json");
            write_json_report_if_changed(&path, &value()).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
            let mtime = std::fs::metadata(&path).unwrap().modified().unwrap();

            let change = write_json_report_if_changed(&path, &value()).unwrap();

            assert!(!change.bytes_changed);
            assert!(change.mode_changed);
            assert_eq!(mode_of(&path), 0o644);
            assert_eq!(std::fs::read(&path).unwrap(), b"{\"ok\":true}\n");
            assert_eq!(
                std::fs::metadata(&path).unwrap().modified().unwrap(),
                mtime,
                "a mode-only report repair must not rewrite the report"
            );

            let again = write_json_report_if_changed(&path, &value()).unwrap();
            assert!(again.unchanged(), "the run after a repair is a no-op");
        }
    }
}
