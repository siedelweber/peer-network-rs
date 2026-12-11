//! Regenerate or compare the admitted control register artifact.
//! (´[PEERNETWORK-dec:api:schema]´)

use std::{fmt::Write as _, path::PathBuf};

fn rust_integer(value: u64) -> String {
    let digits = value.to_string();
    let mut grouped = String::new();
    for (index, digit) in digits.chars().rev().enumerate() {
        if index != 0 && index % 3 == 0 {
            grouped.push('_');
        }
        grouped.push(digit);
    }
    grouped.chars().rev().collect()
}

const CAPACITIES: [(&str, &str); 23] = [
    ("schema_source", "utf8-bytes"),
    ("register_source", "utf8-bytes"),
    ("graphql_source", "utf8-bytes"),
    ("transport", "bytes"),
    ("decoded_bytes", "bytes"),
    ("decoded_items", "items"),
    ("cbor_nesting", "levels"),
    ("input_nesting", "levels"),
    ("decoding_work", "decode-work"),
    ("lexical_tokens", "tokens"),
    ("source_nesting", "levels"),
    ("selection_depth", "levels"),
    ("root_selections", "selections"),
    ("fields", "selections"),
    ("aliases", "aliases"),
    ("fragment_work", "occurrences"),
    ("resolver_work", "work"),
    ("response", "bytes"),
    ("concurrency", "executions"),
    ("execution", "nanoseconds"),
    ("cancellation_drain", "nanoseconds"),
    ("shell_start", "nanoseconds"),
    ("shell_stop", "nanoseconds"),
];

fn projection(source: &str, bytes: &[u8], schema_bytes: &[u8]) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let table = source.parse::<toml::Table>()?;
    let ceilings = table
        .get("ceilings")
        .and_then(toml::Value::as_table)
        .ok_or("missing ceilings")?;
    let operation = table
        .get("operations")
        .and_then(toml::Value::as_array)
        .and_then(|rows| rows.first())
        .and_then(toml::Value::as_table)
        .ok_or("missing operation")?;
    let mut output = String::from("// @generated from packages/node/schema/control-register.toml by control_register.\n");
    output.push_str("// Check with: cargo run -p pn --example control_register --offline --locked --profile gate -- . check\n");
    output.push_str("#[derive(Clone, Copy, Debug, PartialEq, Eq)]\n");
    output.push_str("pub(crate) struct Admitted {\n");
    for (name, unit) in CAPACITIES {
        let ty = if unit == "nanoseconds" { "u64" } else { "usize" };
        writeln!(output, "    pub(crate) {name}: {ty},")?;
    }
    output.push_str("    pub(crate) start_weight: usize,\n");
    output.push_str("}\n\npub(super) const ADMITTED: Admitted = Admitted {\n");
    for (name, unit) in CAPACITIES {
        let value = ceilings
            .get(name)
            .and_then(toml::Value::as_table)
            .filter(|row| row.get("status").and_then(toml::Value::as_str) == Some("admitted"))
            .filter(|row| row.get("unit").and_then(toml::Value::as_str) == Some(unit))
            .and_then(|row| row.get("value"))
            .and_then(toml::Value::as_integer)
            .ok_or("missing admitted capacity")?;
        if value <= 0 {
            return Err("non-positive admitted capacity".into());
        }
        let value = u64::try_from(value)?;
        writeln!(output, "    {name}: {},", rust_integer(value))?;
    }
    let weight = operation
        .get("work_weights")
        .and_then(toml::Value::as_table)
        .filter(|row| row.get("status").and_then(toml::Value::as_str) == Some("admitted"))
        .filter(|row| row.get("unit").and_then(toml::Value::as_str) == Some("work-per-start"))
        .and_then(|row| row.get("value"))
        .and_then(toml::Value::as_integer)
        .ok_or("missing start weight")?;
    if weight <= 0 {
        return Err("non-positive start weight".into());
    }
    let weight = u64::try_from(weight)?;
    writeln!(output, "    start_weight: {},\n}};", rust_integer(weight))?;
    let schema = table
        .get("schema_namespace")
        .and_then(toml::Value::as_str)
        .ok_or("missing schema namespace")?;
    let coordinate = |encoded: &[u8]| -> Result<String, Box<dyn std::error::Error>> {
        let document = pn_interchange::Document::from_canonical_bytes(encoded)?;
        let envelope = document.envelope();
        let version = envelope.version();
        Ok(format!(
            "{}@{}.{}.{}",
            envelope.label().as_str(),
            version.major(),
            version.minor(),
            version.patch()
        ))
    };
    let version = table
        .get("schema_version")
        .and_then(toml::Value::as_str)
        .ok_or("missing schema version")?;
    let schema_coordinate = coordinate(schema_bytes)?;
    let register_coordinate = coordinate(bytes)?;
    if schema_coordinate != format!("{schema}@{version}")
        || register_coordinate != format!("{}@{version}", pn::control_register::NAMESPACE)
    {
        return Err("artifact coordinate differs from source".into());
    }
    write!(
        output,
        "\n#[cfg(debug_assertions)]\npub(super) const SCHEMA_COORDINATE: &str = {schema_coordinate:?};\n"
    )?;
    writeln!(
        output,
        "#[cfg(debug_assertions)]\npub(super) const REGISTER_COORDINATE: &str = {register_coordinate:?};"
    )?;
    writeln!(
        output,
        "pub(super) const EDITION: &str =\n    {:?};",
        format!("schema={schema_coordinate};register={register_coordinate}")
    )?;
    for name in ["execution", "cancellation_drain", "shell_start", "shell_stop"] {
        writeln!(
            output,
            "pub(super) const {}: std::time::Duration = std::time::Duration::from_nanos(ADMITTED.{name});",
            name.to_ascii_uppercase()
        )?;
    }
    Ok(output.into_bytes())
}

/// Publish or compare the artifact using an explicit workspace root and mode.
///
/// # Errors
/// Refuses missing arguments, unreadable source, failed publication, or a different artifact.
pub(crate) fn run(mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let root = PathBuf::from(args.next().ok_or("expected explicit workspace root")?);
    let mode = args.next().ok_or("expected write or check")?;
    if args.next().is_some() || (mode != "write" && mode != "check") {
        return Err("expected workspace root and write or check".into());
    }
    let source = std::fs::read_to_string(root.join("packages/node/schema/control-register.toml"))?;
    let bytes = pn::control_register::encode(&source)?;
    let path = root.join("packages/node/schema/control-register.cbor");
    let schema_bytes = std::fs::read(root.join("packages/node/schema/control.cbor"))?;
    let rust = projection(&source, &bytes, &schema_bytes)?;
    let rust_path = root.join("packages/node/src/admission/generated_control.rs");
    if mode == "write" {
        cli_common::publish_batch(&[
            cli_common::PublicationAsset {
                role: "control register",
                path: &path,
                bytes: &bytes,
            },
            cli_common::PublicationAsset {
                role: "compiled control register",
                path: &rust_path,
                bytes: &rust,
            },
        ])?;
    } else if std::fs::read(&path)? != bytes || std::fs::read(&rust_path)? != rust {
        return Err("control register artifacts differ from their source projections".into());
    }
    Ok(
        serde_json::json!({"artifact":"control register","bytes":bytes.len(),"rust_bytes":rust.len(),"mode":mode.to_string_lossy()}),
    )
}

#[cfg(not(test))]
fn main() -> std::process::ExitCode {
    cli_common::run_stdout_json_command("control-register", false, tracing::Level::INFO, CONTROL_PROFILE, || {
        run(std::env::args_os().skip(1))
    })
}

#[cfg(not(test))]
#[path = "../../../ci/generated/records_operations.rs"]
mod compiled_records_operations;
#[cfg(not(test))]
const CONTROL_PROFILE: &cli_common::observation::ObservationProfile = &compiled_records_operations::PROFILE;

#[cfg(test)]
mod tests {
    use super::projection;

    #[test]
    fn projection_rejects_pending_and_non_positive_rows() {
        assert!(super::run(Vec::<std::ffi::OsString>::new().into_iter()).is_err());
        let source = include_str!("../schema/control-register.toml");
        let bytes = include_bytes!("../schema/control-register.cbor");
        let schema = include_bytes!("../schema/control.cbor");
        assert!(projection(source, bytes, schema).is_ok());
        let pending = source.replace(
            "status = \"admitted\", value = 8, unit = \"aliases\"",
            "status = \"not-yet-admitted\", value = 8, unit = \"aliases\"",
        );
        assert!(projection(&pending, bytes, schema).is_err());
        let zero = source.replace(
            "status = \"admitted\", value = 8, unit = \"aliases\"",
            "status = \"admitted\", value = 0, unit = \"aliases\"",
        );
        assert!(projection(&zero, bytes, schema).is_err());
        let alias_row = "status = \"admitted\", value = 8, unit = \"aliases\"";
        assert_eq!(source.matches(alias_row).count(), 1);
        let wrong_unit = source.replace(alias_row, "status = \"admitted\", value = 8, unit = \"bytes\"");
        assert_eq!(
            projection(&wrong_unit, bytes, schema).unwrap_err().to_string(),
            "missing admitted capacity"
        );
        assert_eq!(source.matches("schema_version = \"1.0.0\"").count(), 1);
        let wrong_coordinate = source.replace("schema_version = \"1.0.0\"", "schema_version = \"1.0.1\"");
        assert_eq!(
            projection(&wrong_coordinate, bytes, schema).unwrap_err().to_string(),
            "artifact coordinate differs from source"
        );
    }
}
