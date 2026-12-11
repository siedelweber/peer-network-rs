//! Regenerate or compare the single admitted control schema artifact.
//! (´[PEERNETWORK-dec:api:schema]´)

use std::path::PathBuf;

/// Publish or compare the artifact using the supplied runtime arguments.
/// (´[PEERNETWORK-dec:api:schema]´)
///
/// # Errors
/// Refuses missing, extra or invalid arguments, unreadable input, failed publication
/// and an artifact that differs from its source projection.
pub(crate) fn run(mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let root = PathBuf::from(args.next().ok_or("expected explicit workspace root")?);
    let mode = args.next().ok_or("expected write or check")?;
    if args.next().is_some() || (mode != "write" && mode != "check") {
        return Err("expected workspace root and write or check".into());
    }
    let source = std::fs::read_to_string(root.join("packages/node/schema/control.graphql"))?;
    let bytes = pn::control_schema::encode(&source)?;
    let path = root.join("packages/node/schema/control.cbor");
    if mode == "write" {
        cli_common::publish_batch(&[cli_common::PublicationAsset {
            role: "control schema",
            path: &path,
            bytes: &bytes,
        }])?;
    } else if std::fs::read(&path)? != bytes {
        return Err("control schema artifact differs from its source projection".into());
    }
    Ok(serde_json::json!({"artifact":"control schema","bytes":bytes.len(),"mode":mode.to_string_lossy()}))
}

#[cfg(not(test))]
fn main() -> std::process::ExitCode {
    cli_common::run_stdout_json_command("control-schema", false, tracing::Level::INFO, CONTROL_PROFILE, || {
        run(std::env::args_os().skip(1))
    })
}

#[cfg(not(test))]
#[path = "../../../ci/generated/records_operations.rs"]
mod compiled_records_operations;
#[cfg(not(test))]
const CONTROL_PROFILE: &cli_common::observation::ObservationProfile = &compiled_records_operations::PROFILE;
