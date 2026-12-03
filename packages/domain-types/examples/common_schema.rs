//! Publish the fixed debug schema values as CDDL text for review and tests.

#[cfg(debug_assertions)]
fn run() -> Result<(), Box<dyn std::error::Error>> {
    use pn_cddl_serde::{Schema, SchemaLimits, write_schema};
    type Provider = fn() -> Result<&'static Schema, pn_document::__private::SchemaEvidenceError>;
    const LIMITS: SchemaLimits = SchemaLimits {
        source_bytes: 4096,
        output_bytes: 4096,
        allocation_bytes: 8_388_608,
        work: 1_048_576,
        depth: 32,
    };
    let mode = std::env::args().nth(1);
    let rows: [(&str, Provider); 6] = [
        (
            "packages/domain-types/schema/common-act.cddl",
            pn_domain_types::__schema::act_schema,
        ),
        (
            "packages/domain-types/schema/common-witnessed-act.cddl",
            pn_domain_types::__schema::witness_schema,
        ),
        ("packages/domain-types/schema/key.cddl", pn_domain_types::__schema::key_schema),
        (
            "packages/domain-types/schema/common-acts.cddl",
            pn_domain_types::__schema::acts_schema,
        ),
        (
            "packages/domain-types/schema/frame.cddl",
            pn_domain_types::__schema::frame_schema,
        ),
        (
            "packages/domain-types/schema/common-epoch.cddl",
            pn_domain_types::__schema::epoch_schema,
        ),
    ];
    for (path, provider) in rows {
        let schema = provider()?;
        let mut output = String::new();
        write_schema(schema, &mut output, LIMITS)?;
        match mode.as_deref() {
            Some("--write") => std::fs::write(path, output)?,
            Some("--check") => {
                if std::fs::read_to_string(path)? != output {
                    return Err(format!("schema publication differs: {path}").into());
                }
            }
            _ => return Err("use --write or --check".into()),
        }
    }
    Ok(())
}

#[cfg(not(debug_assertions))]
fn run() -> Result<(), Box<dyn std::error::Error>> {
    Err("fixed schema publication is available only in debug and test builds".into())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    run()
}
