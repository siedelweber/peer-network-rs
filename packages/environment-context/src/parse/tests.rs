use std::ffi::OsString;

use clap::Parser;

use crate::{ENVIRONMENT_WITHHELD, EnvironmentSelection, process_environment_selection};

use super::{EnvironmentArgs, EnvironmentOption, parse_from};

#[derive(Parser)]
#[command(version)]
struct Command {
    #[command(flatten)]
    environment: EnvironmentArgs,
}

impl EnvironmentOption for Command {
    fn environment_args(&self) -> &EnvironmentArgs {
        &self.environment
    }
}

fn parse(arguments: &[&str]) -> Result<EnvironmentSelection, clap::Error> {
    let args: Vec<OsString> = arguments.iter().map(OsString::from).collect();
    parse_from::<Command>(
        EnvironmentSelection::denied().value(args.clone()),
        &EnvironmentSelection::denied().value(args),
    )
    .map(|(_, selection, _)| selection)
}

fn in_child(name: &str, mode: &str) -> bool {
    if std::env::var_os("PN_ENVIRONMENT_CONTEXT_CHILD").is_some() {
        return true;
    }
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env("PN_ENVIRONMENT_CONTEXT_CHILD", mode)
        .output()
        .unwrap();
    assert!(child.status.success(), "{child:?}");
    assert!(String::from_utf8_lossy(&child.stdout).contains("running 1 test"), "{child:?}");
    false
}

/// A local test witness cannot fix the process selection.
/// ´test:unit:allowed-for-test-does-not-complete-process´
#[test]
fn allowed_for_test_does_not_complete_process() {
    if !in_child("parse::tests::allowed_for_test_does_not_complete_process", "allowed-test") {
        return;
    }
    assert_eq!(
        format!("{:?}", EnvironmentSelection::allowed_for_test().value("planted")),
        "\"planted\""
    );
    assert_eq!(
        format!("{:?}", process_environment_selection().value("planted")),
        ENVIRONMENT_WITHHELD
    );
    let selected = parse(&["command"]).unwrap();
    assert_eq!(format!("{:?}", selected.value("planted")), ENVIRONMENT_WITHHELD);
    assert_eq!(
        format!(
            "{:?}",
            parse(&["command", "--log-environment-context"]).unwrap().value("planted")
        ),
        ENVIRONMENT_WITHHELD
    );
}

/// Help, version and usage failures leave the first real completion available.
/// ´test:unit:failed-parse-never-completes´
#[test]
fn failed_parse_never_completes() {
    if !in_child("parse::tests::failed_parse_never_completes", "failed") {
        return;
    }
    for args in [
        vec!["command", "--bad"],
        vec!["command", "--help"],
        vec!["command", "--version"],
        vec!["command", "--log-environment-context", "--bad"],
    ] {
        assert!(parse(&args).is_err());
    }
    assert_eq!(
        format!("{:?}", process_environment_selection().value("planted")),
        ENVIRONMENT_WITHHELD
    );
    let selected = parse(&["command", "--log-environment-context"]).unwrap();
    assert_eq!(format!("{:?}", selected.value("planted")), "\"planted\"");
}

/// The first successful command parse fixes the decision for later parses.
/// ´test:unit:first-success-is-fixed´
#[test]
fn first_success_is_fixed() {
    if std::env::var_os("PN_ENVIRONMENT_CONTEXT_CHILD").is_none() {
        for mode in ["allowed-first", "denied-first"] {
            in_child("parse::tests::first_success_is_fixed", mode);
        }
        return;
    }
    let allowed_first = std::env::var_os("PN_ENVIRONMENT_CONTEXT_CHILD").unwrap() == "allowed-first";
    let first = if allowed_first {
        vec!["command", "--log-environment-context"]
    } else {
        vec!["command"]
    };
    let second = if allowed_first {
        vec!["command"]
    } else {
        vec!["command", "--log-environment-context"]
    };
    let first_selected = parse(&first).unwrap();
    let second_selected = parse(&second).unwrap();
    let expected = if allowed_first { "\"planted\"" } else { ENVIRONMENT_WITHHELD };
    assert_eq!(format!("{:?}", first_selected.value("planted")), expected);
    assert_eq!(format!("{:?}", second_selected.value("planted")), expected);
}
