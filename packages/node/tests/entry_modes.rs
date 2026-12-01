//! External command results in the node feature selections exercised by the entry.

use std::process::Command;

/// A failed host help result on a full stdout device leaves one guarded terminal error and one root completion.
/// ´test:integration:node-host-help-full-device´
#[test]
fn node_host_help_full_device() {
    let device = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .expect("full output device is required");
    let binary = std::env::var_os("CARGO_BIN_EXE_pn").expect("Cargo supplies the tested binary path");
    let output = Command::new(binary)
        .arg("--help")
        .env(
            "PN_EDITION",
            "schema=org.peer-network.test.api-control-schema@1.0.0;register=org.peer-network.test.api-control-register@1.0.0",
        )
        .env_remove("PN_EDITION_FILE")
        .env_remove("PN_OBSERVE_DISABLE")
        .env_remove("PN_OBSERVE_LEVEL")
        .stdout(std::process::Stdio::from(device))
        .output()
        .expect("node help request runs");
    assert_eq!(output.status.code(), Some(1));
    let records: Vec<serde_json::Value> = output
        .stderr
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_slice(line).expect("bounded JSON observation"))
        .collect();
    let errors: Vec<_> = records.iter().filter(|row| row["level"] == "ERROR").collect();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0]["origin_name"], "dec:output:policy");
    assert_eq!(errors[0]["fields"]["failure_place"], "result_write");
    assert!(errors[0].to_string().contains("[environment withheld]"));
    let roots: Vec<_> = records
        .iter()
        .filter(|row| row["operation"] == "Command" && row["event_kind"] == "completion")
        .collect();
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0]["detail"]["outcome"], "error");
    assert_eq!(roots[0]["detail"]["outcome"], "error");
}

/// Version, help and usage results retain their public status and output across the compiled observation selections.
/// ´test:integration:node-entry-results´
#[test]
fn node_entry_results() {
    const EDITION: &str =
        "schema=org.peer-network.test.api-control-schema@1.0.0;register=org.peer-network.test.api-control-register@1.0.0";
    let binary = std::env::var_os("CARGO_BIN_EXE_pn").expect("Cargo supplies the tested binary path");
    let cases: [(&[&str], i32, &str); 4] = [
        (&["--version"], 0, "version"),
        (&["--help"], 0, "help"),
        (&["edition"], 0, "edition"),
        (&["--unknown"], 2, "usage_error"),
    ];
    for (arguments, code, kind) in cases {
        let mut baseline = None;
        for mode in ["disabled", "default", "trace"] {
            let mut command = Command::new(&binary);
            command
                .args(arguments)
                .env("PN_EDITION", EDITION)
                .env_remove("PN_EDITION_FILE")
                .env_remove("PN_OBSERVE_DISABLE")
                .env_remove("PN_OBSERVE_LEVEL");
            if mode == "disabled" {
                command.env("PN_OBSERVE_DISABLE", "1");
            } else {
                command.env("PN_OBSERVE_LEVEL", mode);
            }
            let output = command.output().expect("node command runs");
            if cfg!(feature = "debug-observation") && mode == "disabled" {
                assert_eq!(output.status.code(), Some(2), "debug builds refuse disabled observation");
                assert_eq!(output.stdout, [] as [u8; 0]);
                let result: serde_json::Value = serde_json::from_slice(&output.stderr).expect("public selection refusal");
                assert_eq!(result["kind"], "usage_error");
                continue;
            }
            assert_eq!(output.status.code(), Some(code), "{arguments:?} {mode}");
            if code != 0 {
                assert!(output.stdout.is_empty(), "usage refusal writes no public result");
                if mode != "disabled" {
                    let found = output
                        .stderr
                        .split(|byte| *byte == b'\n')
                        .filter(|line| !line.is_empty())
                        .any(|line| {
                            let result: serde_json::Value = serde_json::from_slice(line).expect("bounded JSON diagnostic");
                            result["kind"] == kind
                        });
                    assert!(found, "{arguments:?} {mode} must report the usage refusal");
                }
            } else if output.stdout.is_empty() {
                assert_eq!(kind, "help", "{arguments:?} {mode} returned no public result");
            } else {
                let result: serde_json::Value = serde_json::from_slice(&output.stdout).expect("public JSON result");
                if kind == "edition" {
                    assert_eq!(result["edition"], EDITION, "{arguments:?} {mode}");
                    assert_eq!(result["source"], "environment");
                } else {
                    assert_eq!(result["kind"], kind, "{arguments:?} {mode}");
                }
                if kind == "version" {
                    let build_kind = if cfg!(feature = "debug-observation") {
                        "debug"
                    } else {
                        "release"
                    };
                    assert_eq!(result["fields"]["build_kind"], build_kind);
                }
            }
            if mode == "disabled" {
                assert!(output.stderr.is_empty(), "disabled observation writes no diagnostic");
            }
            let public = (output.status.code(), output.stdout);
            if code == 0 || mode != "disabled" {
                if let Some(expected) = &baseline {
                    assert_eq!(&public, expected, "public result changed with observation mode");
                } else {
                    baseline = Some(public);
                }
            }
        }
    }
    if cfg!(feature = "debug-observation") {
        debug_switch_warning(&binary, EDITION);
    }
}

fn debug_switch_warning(binary: &std::ffi::OsStr, edition: &str) {
    for (switch, expected) in [(None, "on"), (Some("1"), "switched_off")] {
        for (level, warning) in [("default", true), ("error", false)] {
            let mut command = Command::new(binary);
            command
                .args(["--version"])
                .env("PN_EDITION", edition)
                .env("PN_OBSERVE_LEVEL", level);
            command.env_remove("PN_OBSERVE_DISABLE");
            if let Some(value) = switch {
                command.env("PN_DEBUG_VERSION_DISABLE", value);
            } else {
                command.env_remove("PN_DEBUG_VERSION_DISABLE");
            }
            let output = command.output().expect("node version command runs");
            assert!(output.status.success(), "{level} {switch:?}");
            let records: Vec<serde_json::Value> = output
                .stderr
                .split(|byte| *byte == b'\n')
                .filter(|line| !line.is_empty())
                .map(|line| serde_json::from_slice(line).expect("observation record"))
                .collect();
            let warnings: Vec<_> = records
                .iter()
                .filter(|row| row.to_string().contains("debug_build_load"))
                .collect();
            assert_eq!(warnings.len(), usize::from(warning), "{level} {switch:?}");
            if warning {
                assert!(warnings[0].to_string().contains(expected), "switch value is recorded");
            }
        }
    }
}
