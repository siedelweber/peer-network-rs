// Build-owned schema and register admission for the checked construction route.
// (´verif:node:admission´)

#[cfg(any(test, debug_assertions))]
use async_graphql_parser::{
    parse_schema,
    types::{TypeKind, TypeSystemDefinition},
};
#[cfg(any(test, debug_assertions))]
use std::collections::{BTreeMap, BTreeSet};
#[cfg(any(test, debug_assertions))]
use toml::Value;

#[cfg(any(test, debug_assertions))]
const ARTIFACT: &[u8] = include_bytes!("../../interchange/schema/control.cbor");
#[cfg(any(test, debug_assertions))]
const SOURCE: &str = include_str!("../../interchange/schema/control.graphql");
#[cfg(any(test, debug_assertions))]
const REGISTER_SOURCE: &str = include_str!("../schema/control-register.toml");
#[cfg(any(test, debug_assertions))]
const REGISTER_ARTIFACT: &[u8] = include_bytes!("../../interchange/schema/control-register.cbor");
#[cfg(test)]
const DRAFT: &str = include_str!("../schema/control-register-draft.toml");

#[cfg(any(test, debug_assertions))]
#[derive(Debug, PartialEq, Eq)]
enum Refusal {
    #[cfg(test)]
    Envelope,
    #[cfg(test)]
    Embedding,
    SchemaSyntax,
    SchemaShape,
    RegisterSyntax,
    UnknownKey,
    RegisterShape,
    Agreement,
    Capacity,
    #[cfg(test)]
    Pending,
    #[cfg(test)]
    Unserved,
}

#[cfg(any(test, debug_assertions))]
#[derive(Debug, PartialEq, Eq)]
struct Shape {
    query: String,
    mutation: String,
    objects: BTreeMap<String, Vec<String>>,
}

#[cfg(any(test, debug_assertions))]
fn schema(source: &str) -> Result<Shape, Refusal> {
    let parsed = parse_schema(source).map_err(|_| Refusal::SchemaSyntax)?;
    let mut roots = None;
    let mut objects = BTreeMap::new();
    for definition in parsed.definitions {
        match definition {
            TypeSystemDefinition::Schema(definition) => {
                let d = definition.node;
                if roots.is_some() || d.extend || !d.directives.is_empty() || d.subscription.is_some() {
                    return Err(Refusal::SchemaShape);
                }
                roots = Some((
                    d.query.ok_or(Refusal::SchemaShape)?.node.to_string(),
                    d.mutation.ok_or(Refusal::SchemaShape)?.node.to_string(),
                ));
            }
            TypeSystemDefinition::Type(definition) => {
                let d = definition.node;
                if d.extend || !d.directives.is_empty() {
                    return Err(Refusal::SchemaShape);
                }
                let TypeKind::Object(object) = d.kind else {
                    return Err(Refusal::SchemaShape);
                };
                if !object.implements.is_empty() {
                    return Err(Refusal::SchemaShape);
                }
                let mut names = BTreeSet::new();
                let mut fields = Vec::new();
                for f in object.fields {
                    let f = f.node;
                    if !names.insert(f.name.node.to_string()) || !f.arguments.is_empty() || !f.directives.is_empty() {
                        return Err(Refusal::SchemaShape);
                    }
                    fields.push(format!("{}:{}", f.name.node, f.ty.node));
                }
                if objects.insert(d.name.node.to_string(), fields).is_some() {
                    return Err(Refusal::SchemaShape);
                }
            }
            TypeSystemDefinition::Directive(_) => return Err(Refusal::SchemaShape),
        }
    }
    let (query, mutation) = roots.ok_or(Refusal::SchemaShape)?;
    Ok(Shape {
        query,
        mutation,
        objects,
    })
}

#[cfg(any(test, debug_assertions))]
fn keys(table: &toml::Table, expected: &[&str]) -> Result<(), Refusal> {
    if table.keys().any(|key| !expected.contains(&key.as_str())) {
        return Err(Refusal::UnknownKey);
    }
    if expected.iter().any(|key| !table.contains_key(*key)) {
        return Err(Refusal::RegisterShape);
    }
    Ok(())
}

#[cfg(any(test, debug_assertions))]
fn text<'a>(table: &'a toml::Table, name: &str) -> Result<&'a str, Refusal> {
    table.get(name).and_then(Value::as_str).ok_or(Refusal::RegisterShape)
}

#[cfg(any(test, debug_assertions))]
fn strings(table: &toml::Table, name: &str) -> Result<Vec<String>, Refusal> {
    table
        .get(name)
        .and_then(Value::as_array)
        .ok_or(Refusal::RegisterShape)?
        .iter()
        .map(|value| value.as_str().map(str::to_owned).ok_or(Refusal::RegisterShape))
        .collect()
}

#[cfg(any(test, debug_assertions))]
fn fixed(table: &toml::Table, name: &str, value: &str) -> Result<(), Refusal> {
    if text(table, name)? != value {
        return Err(Refusal::RegisterShape);
    }
    Ok(())
}

#[cfg(any(test, debug_assertions))]
fn limit(value: &Value, unit: &str) -> Result<bool, Refusal> {
    let table = value.as_table().ok_or(Refusal::RegisterShape)?;
    fixed(table, "unit", unit)?;
    match text(table, "status")? {
        "not-yet-admitted" => {
            if table.contains_key("value") {
                return Err(Refusal::RegisterShape);
            }
            keys(table, &["status", "unit"])?;
            Ok(true)
        }
        "admitted" => {
            keys(table, &["status", "value", "unit"])?;
            if table.get("value").and_then(Value::as_integer).is_none_or(|v| v <= 0) {
                return Err(Refusal::RegisterShape);
            }
            Ok(false)
        }
        _ => Err(Refusal::RegisterShape),
    }
}

#[cfg(any(test, debug_assertions))]
fn operation_metadata(operation: &toml::Table) -> Result<(), Refusal> {
    keys(
        operation,
        &[
            "name",
            "kind",
            "arguments",
            "defaults",
            "result",
            "fields",
            "success",
            "refusal",
            "failures",
            "authorization",
            "bootstrap",
            "pagination",
            "cancellation",
            "argument_nullability",
            "work_weights",
        ],
    )?;
    for (name, value) in [
        ("name", "start"),
        ("kind", "mutation"),
        ("success", "ready=true; failure=null"),
        ("refusal", "ready=false; failure=one-closed-name"),
        ("authorization", "in-process-entry; no-channel; no-control-credential"),
        ("bootstrap", "embedding-public-context; no-message-arguments"),
        ("pagination", "not-applicable:no-list-result"),
        ("cancellation", "before-ready; first-terminal-cause; absolute-deadline"),
        ("argument_nullability", "not-applicable:no-arguments"),
    ] {
        fixed(operation, name, value)?;
    }
    if !strings(operation, "arguments")?.is_empty() || !strings(operation, "defaults")?.is_empty() {
        return Err(Refusal::RegisterShape);
    }
    Ok(())
}

#[cfg(any(test, debug_assertions))]
fn failure_metadata(operation: &toml::Table, conditions: &toml::Table) -> Result<(), Refusal> {
    let failures = [
        ("BootstrapInvalid", "public-bootstrap-validation"),
        ("EditionUnsupported", "unsupported-lifecycle-edition"),
        ("ResourceLimit", "resource-or-execution-deadline-exhausted"),
        ("Cancelled", "cancellation-before-readiness"),
        ("StartFailed", "remaining-checked-shell-startup-failure"),
    ];
    if strings(operation, "failures")? != failures.iter().map(|(name, _)| (*name).to_owned()).collect::<Vec<_>>() {
        return Err(Refusal::RegisterShape);
    }
    keys(conditions, &failures.iter().map(|(name, _)| *name).collect::<Vec<_>>())?;
    for (name, value) in failures {
        fixed(conditions, name, value)?;
    }
    Ok(())
}

#[cfg(any(test, debug_assertions))]
fn ceiling_metadata(ceilings: &toml::Table) -> Result<bool, Refusal> {
    let units = [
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
    let mut ceiling_keys = units.iter().map(|(name, _)| *name).collect::<Vec<_>>();
    ceiling_keys.extend(["list_size", "page_size", "http_body"]);
    keys(ceilings, &ceiling_keys)?;
    for (name, value) in [
        ("list_size", "not-applicable:no-list-type"),
        ("page_size", "not-applicable:no-pagination"),
        ("http_body", "not-applicable:no-http-listener"),
    ] {
        fixed(ceilings, name, value)?;
    }
    let mut pending = false;
    for (name, unit) in units {
        pending |= limit(&ceilings[name], unit)?;
    }
    Ok(pending)
}

#[cfg(any(test, debug_assertions))]
fn register(source: &str) -> Result<(Shape, bool), Refusal> {
    let table = source.parse::<toml::Table>().map_err(|_| Refusal::RegisterSyntax)?;
    keys(
        &table,
        &[
            "role",
            "schema_namespace",
            "schema_version",
            "query_root",
            "query_fields",
            "mutation_root",
            "query_admission",
            "introspection",
            "operations",
            "failure_conditions",
            "ceilings",
        ],
    )?;
    for (name, value) in [
        ("role", "control"),
        ("schema_namespace", "org.peer-network.test.api-control-schema"),
        ("schema_version", "1.0.0"),
        ("query_admission", "refuse-before-resolver"),
        ("introspection", "isolated-conformance-only"),
    ] {
        fixed(&table, name, value)?;
    }
    let operations = table["operations"].as_array().ok_or(Refusal::RegisterShape)?;
    if operations.len() != 1 {
        return Err(Refusal::RegisterShape);
    }
    let operation = operations[0].as_table().ok_or(Refusal::RegisterShape)?;
    operation_metadata(operation)?;
    failure_metadata(
        operation,
        table["failure_conditions"].as_table().ok_or(Refusal::RegisterShape)?,
    )?;
    let pending = limit(&operation["work_weights"], "work-per-start")?
        | ceiling_metadata(table["ceilings"].as_table().ok_or(Refusal::RegisterShape)?)?;
    let query = text(&table, "query_root")?.to_owned();
    let mutation = text(&table, "mutation_root")?.to_owned();
    let result = text(operation, "result")?;
    let result_name = result.strip_suffix('!').ok_or(Refusal::RegisterShape)?;
    let mut objects = BTreeMap::new();
    for (name, fields) in [
        (query.clone(), strings(&table, "query_fields")?),
        (mutation.clone(), vec![format!("start:{result}")]),
        (result_name.to_owned(), strings(operation, "fields")?),
    ] {
        if objects.insert(name, fields).is_some() {
            return Err(Refusal::RegisterShape);
        }
    }
    Ok((
        Shape {
            query,
            mutation,
            objects,
        },
        pending,
    ))
}

#[cfg(any(test, debug_assertions))]
fn agree(source: &str, draft: &str) -> Result<bool, Refusal> {
    let schema = schema(source)?;
    let (register, pending) = register(draft)?;
    if schema != register {
        return Err(Refusal::Agreement);
    }
    Ok(pending)
}

mod generated_control;
use generated_control::ADMITTED;
pub(crate) use generated_control::Admitted;
#[cfg(debug_assertions)]
use generated_control::{REGISTER_COORDINATE, SCHEMA_COORDINATE};
#[cfg(debug_assertions)]
static FIRST_USE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

#[cfg(test)]
impl Admitted {
    pub(super) fn value(&self, name: &str) -> Option<usize> {
        Some(match name {
            "schema_source" => self.schema_source,
            "register_source" => self.register_source,
            "graphql_source" => self.graphql_source,
            "transport" => self.transport,
            "decoded_bytes" => self.decoded_bytes,
            "decoded_items" => self.decoded_items,
            "cbor_nesting" => self.cbor_nesting,
            "input_nesting" => self.input_nesting,
            "decoding_work" => self.decoding_work,
            "lexical_tokens" => self.lexical_tokens,
            "source_nesting" => self.source_nesting,
            "selection_depth" => self.selection_depth,
            "root_selections" => self.root_selections,
            "fields" => self.fields,
            "aliases" => self.aliases,
            "fragment_work" => self.fragment_work,
            "resolver_work" => self.resolver_work,
            "response" => self.response,
            "concurrency" => self.concurrency,
            "execution" => usize::try_from(self.execution).ok()?,
            "cancellation_drain" => usize::try_from(self.cancellation_drain).ok()?,
            "shell_start" => usize::try_from(self.shell_start).ok()?,
            "shell_stop" => usize::try_from(self.shell_stop).ok()?,
            _ => return None,
        })
    }

    pub(super) fn start_weight(&self) -> usize {
        self.start_weight
    }
}

#[cfg(any(test, debug_assertions))]
fn capacities(source: &str) -> Result<Admitted, Refusal> {
    if agree(SOURCE, source)? {
        return Err(Refusal::Capacity);
    }
    let table = source.parse::<toml::Table>().map_err(|_| Refusal::RegisterSyntax)?;
    let ceilings = table["ceilings"].as_table().ok_or(Refusal::RegisterShape)?;
    let operation = table["operations"]
        .as_array()
        .and_then(|v| v.first())
        .and_then(Value::as_table)
        .ok_or(Refusal::RegisterShape)?;
    let read = |row: &toml::Table| -> Result<usize, Refusal> {
        let signed = row.get("value").and_then(Value::as_integer).ok_or(Refusal::Capacity)?;
        usize::try_from(signed).map_err(|_| Refusal::Capacity)
    };
    let get = |name: &str| -> Result<usize, Refusal> {
        let row = ceilings.get(name).and_then(Value::as_table).ok_or(Refusal::Capacity)?;
        read(row)
    };
    let get_duration = |name: &str| -> Result<u64, Refusal> {
        let row = ceilings.get(name).and_then(Value::as_table).ok_or(Refusal::Capacity)?;
        let signed = row.get("value").and_then(Value::as_integer).ok_or(Refusal::Capacity)?;
        u64::try_from(signed).map_err(|_| Refusal::Capacity)
    };
    let admitted = Admitted {
        schema_source: get("schema_source")?,
        register_source: get("register_source")?,
        graphql_source: get("graphql_source")?,
        transport: get("transport")?,
        decoded_bytes: get("decoded_bytes")?,
        decoded_items: get("decoded_items")?,
        input_nesting: get("input_nesting")?,
        cbor_nesting: get("cbor_nesting")?,
        decoding_work: get("decoding_work")?,
        lexical_tokens: get("lexical_tokens")?,
        source_nesting: get("source_nesting")?,
        selection_depth: get("selection_depth")?,
        root_selections: get("root_selections")?,
        fields: get("fields")?,
        aliases: get("aliases")?,
        fragment_work: get("fragment_work")?,
        resolver_work: get("resolver_work")?,
        response: get("response")?,
        concurrency: get("concurrency")?,
        execution: get_duration("execution")?,
        cancellation_drain: get_duration("cancellation_drain")?,
        shell_start: get_duration("shell_start")?,
        shell_stop: get_duration("shell_stop")?,
        start_weight: read(operation["work_weights"].as_table().ok_or(Refusal::Capacity)?)?,
    };
    if admitted.decoded_bytes != admitted.transport.checked_mul(16).ok_or(Refusal::Capacity)?
        || admitted.response != admitted.transport
        || admitted.resolver_work < admitted.start_weight
        || admitted.execution > admitted.shell_start
        || admitted.cancellation_drain > admitted.shell_stop
        || admitted.resolver_work
            < admitted
                .start_weight
                .checked_mul(admitted.root_selections)
                .ok_or(Refusal::Capacity)?
    {
        return Err(Refusal::Capacity);
    }
    Ok(admitted)
}

#[cfg(debug_assertions)]
#[derive(Clone, Copy)]
struct AgreementSources<'a> {
    schema_source: &'a str,
    register_source: &'a str,
    schema_artifact: &'a [u8],
    register_artifact: &'a [u8],
}

#[cfg(debug_assertions)]
const EMBEDDED_SOURCES: AgreementSources<'static> = AgreementSources {
    schema_source: SOURCE,
    register_source: REGISTER_SOURCE,
    schema_artifact: ARTIFACT,
    register_artifact: REGISTER_ARTIFACT,
};

#[cfg(debug_assertions)]
fn compiled_agreement(
    compiled: Admitted,
    schema_coordinate: &str,
    register_coordinate: &str,
    sources: AgreementSources<'_>,
) -> bool {
    let Ok(schema) = pn_interchange::control_schema::decode(sources.schema_artifact) else {
        return false;
    };
    let Ok(source) = pn_interchange::control_register::decode(sources.register_artifact) else {
        return false;
    };
    let Ok(reencoded) = pn_interchange::control_register::encode(&source) else {
        return false;
    };
    let Ok(admitted) = capacities(&source) else {
        return false;
    };
    let Ok(schema_document) = pn_interchange::Document::from_canonical_bytes(sources.schema_artifact) else {
        return false;
    };
    let Ok(register_document) = pn_interchange::Document::from_canonical_bytes(sources.register_artifact) else {
        return false;
    };
    let coordinate = |document: &pn_interchange::Document| {
        let envelope = document.envelope();
        let version = envelope.version();
        format!(
            "{}@{}.{}.{}",
            envelope.label().as_str(),
            version.major(),
            version.minor(),
            version.patch()
        )
    };
    schema == sources.schema_source
        && source == sources.register_source
        && reencoded == sources.register_artifact
        && admitted == compiled
        && admitted.schema_source == sources.schema_source.len()
        && admitted.register_source == sources.register_source.len()
        && admitted.root_selections == 1
        && admitted.concurrency == 1
        && admitted.start_weight == 1
        && admitted.resolver_work == admitted.start_weight
        && coordinate(&schema_document) == schema_coordinate
        && coordinate(&register_document) == register_coordinate
}

#[cfg(debug_assertions)]
fn check_compiled_once(
    latch: &std::sync::OnceLock<bool>,
    compiled: Admitted,
    schema_coordinate: &str,
    register_coordinate: &str,
    sources: AgreementSources<'_>,
) {
    // (´[PEERNETWORK-inv:api:compiled-control-agreement]´)
    let agrees = latch.get_or_init(|| compiled_agreement(compiled, schema_coordinate, register_coordinate, sources));
    debug_assert!(*agrees, "inv:api:compiled-control-agreement");
}

pub(super) fn embedded_limits() -> Result<Admitted, ()> {
    #[cfg(debug_assertions)]
    {
        check_compiled_once(&FIRST_USE, ADMITTED, SCHEMA_COORDINATE, REGISTER_COORDINATE, EMBEDDED_SOURCES);
    }
    for duration in [
        generated_control::EXECUTION,
        generated_control::CANCELLATION_DRAIN,
        generated_control::SHELL_START,
        generated_control::SHELL_STOP,
    ] {
        std::time::Instant::now().checked_add(duration).ok_or(())?;
    }
    Ok(ADMITTED)
}

pub(super) fn embedded_edition() -> String {
    #[cfg(debug_assertions)]
    check_compiled_once(&FIRST_USE, ADMITTED, SCHEMA_COORDINATE, REGISTER_COORDINATE, EMBEDDED_SOURCES);
    generated_control::EDITION.to_owned()
}

#[cfg(test)]
fn embedding(bytes: &[u8], draft: &str) -> Result<bool, Refusal> {
    let source = pn_interchange::control_schema::decode(bytes).map_err(|_| Refusal::Envelope)?;
    if bytes != ARTIFACT || draft.as_bytes() != DRAFT.as_bytes() {
        return Err(Refusal::Embedding);
    }
    agree(&source, draft)
}

#[cfg(test)]
pub(super) fn synthetic_pending(draft: &str) -> Result<bool, ()> {
    agree(SOURCE, draft).map_err(|_| ())
}

#[cfg(test)]
fn served(pending: bool) -> Result<(), Refusal> {
    if pending {
        Err(Refusal::Pending)
    } else {
        Err(Refusal::Unserved)
    }
}

/// Claim: Conformance parses the exact carried schema and independent draft into agreeing roots, fields and nullability, with closed metadata and pending ceilings; no execution occurs.
/// ´claim:admission:control-schema-register-agree´
/// ´test:unit:agreement´
#[test]
fn agreement() {
    assert_eq!(agree(SOURCE, DRAFT), Ok(true), "independent register comparison");
    assert_eq!(embedding(ARTIFACT, DRAFT), Ok(true), "reviewed embedding agrees");
    assert_eq!(
        agree(&SOURCE.replace("ready: Boolean!", "ready: Boolean"), DRAFT),
        Err(Refusal::Agreement),
        "nullability disagreement"
    );
    assert_eq!(
        agree(SOURCE, &DRAFT.replace("ready:Boolean!", "ready:String!")),
        Err(Refusal::Agreement),
        "register type disagreement"
    );
    assert_eq!(
        agree(
            &SOURCE.replace(
                "  ready: Boolean!\n  edition: String!",
                "  edition: String!\n  ready: Boolean!"
            ),
            DRAFT
        ),
        Err(Refusal::Agreement),
        "semantic row order disagreement"
    );
}

/// Claim: Robustness refuses malformed schema source at parsing and duplicate or additional definitions, directives and arguments at the closed shape check before agreement.
/// ´claim:admission:schema-reader-refuses-invalid-shapes´
/// ´test:unit:schema-refusals´
#[test]
fn schema_refusals() {
    assert_eq!(
        schema("schema {"),
        Err(Refusal::SchemaSyntax),
        "malformed SDL reaches parser refusal"
    );
    for bad in [
        format!("{SOURCE}\ntype ControlQuery {{ other: Boolean }}\n"),
        SOURCE.replace("unavailable: Boolean", "unavailable: Boolean\n  unavailable: Boolean"),
        SOURCE.replace("start:", "start(input: String):"),
        format!("{SOURCE}\ndirective @extra on FIELD\n"),
        format!("{SOURCE}\nscalar Extra\n"),
    ] {
        assert_eq!(schema(&bad), Err(Refusal::SchemaShape), "closed schema shape refusal");
    }
}

/// Claim: Robustness pins quoted-key acceptance and datetime/numeric type acceptance at the reader boundary, and refuses malformed TOML and duplicate keys or tables with only a constant first-party refusal class retained.
/// ´claim:admission:register-syntax-refuses´
/// ´test:unit:register-syntax´
#[test]
fn register_syntax() {
    assert_eq!(
        register(&DRAFT.replace("role =", "\"role\" =")),
        register(DRAFT),
        "quoted key retains register acceptance"
    );
    for value in ["1979-05-27T07:32Z", "1979-05-27T07:32:00Z", "0b1", "1_000"] {
        assert_eq!(
            register(&DRAFT.replace("role = \"control\"", &format!("role = {value}"))),
            Err(Refusal::RegisterShape),
            "accepted TOML value reaches first-party type refusal"
        );
    }
    for bad in [
        "role = [".to_owned(),
        "value = 0b_1".to_owned(),
        "private-diagnostic-probe?key = 1".to_owned(),
        format!("role = \"private-diagnostic-probe\"\n{DRAFT}"),
        format!("{DRAFT}\n[failure_conditions]\n"),
        format!("{DRAFT}\n[ceilings]\n"),
    ] {
        assert_eq!(
            register(&bad),
            Err(Refusal::RegisterSyntax),
            "malformed or duplicate register input refuses"
        );
        assert!(
            !format!("{:?}", register(&bad)).contains("private-diagnostic-probe"),
            "no dependency input diagnostic escapes"
        );
    }
}

/// Claim: Robustness refuses unknown keys at the root, operation, failure, ceiling and bound levels, before structural agreement.
/// ´claim:admission:register-unknown-keys-refuse´
/// ´test:unit:register-unknown-keys´
#[test]
fn register_unknown_keys() {
    for bad in [
        format!("extra = true\n{DRAFT}"),
        DRAFT.replace("name = \"start\"", "extra = true\nname = \"start\""),
        DRAFT.replace("[failure_conditions]", "[failure_conditions]\nextra = \"value\""),
        DRAFT.replace("[ceilings]", "[ceilings]\nextra = 1"),
        DRAFT.replacen("unit = \"work-per-start\"", "unit = \"work-per-start\", extra = 1", 1),
    ] {
        assert_eq!(
            register(&bad),
            Err(Refusal::UnknownKey),
            "unknown register key reaches its own refusal"
        );
    }
}

/// Claim: Robustness refuses missing members, wrong types, reordered failure rows and invalid status, unit, applicability or value combinations without treating pending as unlimited.
/// ´claim:admission:register-metadata-is-closed´
/// ´test:unit:register-metadata´
#[test]
fn register_metadata() {
    for bad in [
        DRAFT.replace("role = \"control\"\n", ""),
        DRAFT.replace(
            "decoding_work = { status = \"not-yet-admitted\", unit = \"decode-work\" }\n",
            "",
        ),
        DRAFT.replace("decode-work", "work"),
        DRAFT.replace("role = \"control\"", "role = true"),
        DRAFT.replace(
            "\"BootstrapInvalid\", \"EditionUnsupported\"",
            "\"EditionUnsupported\", \"BootstrapInvalid\"",
        ),
        DRAFT.replace("not-yet-admitted", "unbounded"),
        DRAFT.replace("work-per-start", "seconds"),
        DRAFT.replace("not-applicable:no-list-type", "not-yet-admitted"),
        DRAFT.replacen("status = \"not-yet-admitted\"", "status = \"not-yet-admitted\", value = 1", 1),
        DRAFT.replacen("status = \"not-yet-admitted\"", "status = \"admitted\", value = 0", 1),
        DRAFT.replace("arguments = []", "arguments = [\"input:String\"]"),
        DRAFT.replace("remaining-checked-shell-startup-failure", "private-error-text"),
    ] {
        assert_eq!(
            register(&bad),
            Err(Refusal::RegisterShape),
            "closed register metadata refusal"
        );
    }
}

/// Claim: Conformance refuses served construction while any register value is pending; even a fully admitted synthetic fixture cannot construct a served operation in this test-only harness.
/// ´claim:admission:pending-register-cannot-serve´
/// ´test:unit:pending-refusal´
#[test]
fn pending_refusal() {
    let pending = agree(SOURCE, DRAFT).expect("unserved draft agreement");
    assert_eq!(
        served(pending),
        Err(Refusal::Pending),
        "pending measurement refuses served construction"
    );
    let complete = DRAFT.replace("status = \"not-yet-admitted\"", "status = \"admitted\", value = 1");
    assert!(!register(&complete).expect("synthetic positive units only").1);
    assert_eq!(served(false), Err(Refusal::Unserved), "admission harness never serves");
}

/// Claim: Conformance compares embedded bytes with the committed inputs and the record's exact draft, refuses a decodable alternate patch or changed draft, and observes no disk-policy read after substituting runtime files.
/// ´claim:admission:embedding-is-build-owned´
/// ´test:unit:embedding-owned´
#[test]
fn embedding_owned() {
    assert_eq!(
        pn_interchange::control_schema::encode(SOURCE).expect("source encode"),
        ARTIFACT,
        "embedded source bytes"
    );
    for record in [
        include_str!("../../../docs/templates/adr/018-public-api.md.j2"),
        include_str!("../../../adr/018-public-api.md"),
    ] {
        let draft = record
            .split_once("```toml\n")
            .expect("draft fence")
            .1
            .split_once("```")
            .expect("closed draft")
            .0;
        assert_eq!(
            draft.as_bytes(),
            DRAFT.as_bytes(),
            "draft record and embedded input agree byte for byte"
        );
    }
    let mut alternate = ARTIFACT.to_vec();
    let offset = alternate
        .windows(4)
        .position(|w| w == [0x83, 1, 0, 0])
        .expect("version tuple");
    alternate[offset + 3] = 1;
    assert!(
        pn_interchange::control_schema::decode(&alternate).is_ok(),
        "alternate patch reaches embedding check"
    );
    assert_eq!(
        embedding(&alternate, DRAFT),
        Err(Refusal::Embedding),
        "alternate patch is not the embedded artifact"
    );
    assert_eq!(
        embedding(ARTIFACT, &(DRAFT.to_owned() + "\n")),
        Err(Refusal::Embedding),
        "changed draft bytes refuse"
    );
    assert_eq!(
        embedding(b"invalid envelope", DRAFT),
        Err(Refusal::Envelope),
        "carriage validation precedes use"
    );
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let directory = std::env::temp_dir().join(format!("pn-admission-{}-{nonce}", std::process::id()));
    std::fs::create_dir(&directory).expect("runtime fixture directory");
    std::fs::write(directory.join("control.cbor"), b"substituted").expect("substitute artifact");
    std::fs::write(directory.join("control-register-draft.toml"), b"substituted").expect("substitute register");
    let child = std::process::Command::new(std::env::current_exe().expect("current test executable"))
        .args(["--exact", "admission::embedded_child", "--nocapture"])
        .current_dir(&directory)
        .output()
        .expect("embedded reader child");
    assert!(
        child.status.success(),
        "disk substitutions cannot change the embedded result: {}",
        String::from_utf8_lossy(&child.stdout)
    );
    std::fs::remove_dir_all(directory).expect("remove fixtures");
}

/// Claim: Conformance uses the build-owned artifact and draft without a runtime path, including when invoked from a directory containing substituted files.
/// ´claim:admission:embedded-child-has-no-policy-path´
/// ´test:unit:embedded-child´
#[test]
fn embedded_child() {
    assert_eq!(
        embedding(ARTIFACT, DRAFT),
        Ok(true),
        "disk substitutes are never inputs to embedded readers"
    );
}

/// Claim: Self-inclusive register sizing reaches the least positive fitting value across decimal-width boundaries.
/// ´claim:admission:register-source-least-bound´
/// ´test:unit:register-source-least-bound´
#[test]
fn register_source_least_bound() {
    fn serialize(candidate: usize) -> String {
        REGISTER_SOURCE.replace(
            "register_source = { status = \"admitted\", value = 3107, unit = \"utf8-bytes\" }",
            &format!("register_source = {{ status = \"admitted\", value = {candidate}, unit = \"utf8-bytes\" }}"),
        )
    }
    let mut candidate = 1;
    let mut sequence = vec![candidate];
    loop {
        let next = candidate.max(serialize(candidate).len());
        sequence.push(next);
        if next == candidate {
            break;
        }
        candidate = next;
    }
    assert_eq!(sequence, [1, 3104, 3107, 3107]);
    assert_eq!(REGISTER_SOURCE.len(), 3107);
    for smaller in [1, 9, 10, 99, 100, 999, 1000, 3106] {
        assert!(serialize(smaller).len() > smaller, "{smaller} cannot fit its own source");
    }
}

/// Claim: A completed register refuses below the one-start work charge and admits equal or greater synthetic capacity with other fields valid.
/// ´claim:admission:register-start-cost-agreement´
/// ´test:unit:register-start-cost-agreement´
#[test]
fn register_start_cost_agreement() {
    let weight_two = REGISTER_SOURCE.replace(
        "work_weights = { status = \"admitted\", value = 1, unit = \"work-per-start\" }",
        "work_weights = { status = \"admitted\", value = 2, unit = \"work-per-start\" }",
    );
    assert!(matches!(capacities(&weight_two), Err(Refusal::Capacity)));
    let equal = weight_two.replace(
        "resolver_work = { status = \"admitted\", value = 1, unit = \"work\" }",
        "resolver_work = { status = \"admitted\", value = 2, unit = \"work\" }",
    );
    assert!(capacities(&equal).is_ok(), "equal charge is sufficient");
    let above = equal.replace(
        "resolver_work = { status = \"admitted\", value = 2, unit = \"work\" }",
        "resolver_work = { status = \"admitted\", value = 3, unit = \"work\" }",
    );
    assert!(capacities(&above).is_ok(), "greater capacity is sufficient");
}

/// Claim: Generation carries exact completed source while a pending or synthetic admitted draft cannot select the embedded production register.
/// ´claim:admission:register-generation-requires-complete-source´
/// ´test:unit:register-generation-requires-complete-source´
#[test]
fn register_generation_requires_complete_source() {
    assert!(capacities(DRAFT).is_err(), "pending source is incomplete");
    let synthetic = DRAFT.replace("status = \"not-yet-admitted\"", "status = \"admitted\", value = 1");
    assert!(capacities(&synthetic).is_err(), "positive statuses alone cannot agree");
    assert!(embedded_limits().is_ok(), "only the completed embedded source selects limits");
    assert_eq!(
        pn_interchange::control_register::decode(REGISTER_ARTIFACT).expect("closed theory"),
        REGISTER_SOURCE
    );
    assert_eq!(
        pn_interchange::control_register::encode(REGISTER_SOURCE).expect("canonical carriage"),
        REGISTER_ARTIFACT
    );
    assert_ne!(synthetic.as_bytes(), REGISTER_SOURCE.as_bytes());
}

/// The agreeing and changed projections reach the first-use predicate.
/// ´test:unit:compiled-control-agreement´
#[cfg(debug_assertions)]
#[test]
fn compiled_control_agreement() {
    check_compiled_once(
        &std::sync::OnceLock::new(),
        ADMITTED,
        SCHEMA_COORDINATE,
        REGISTER_COORDINATE,
        EMBEDDED_SOURCES,
    );
    assert!(embedded_limits().is_ok());
}

#[cfg(debug_assertions)]
/// A changed capacity must reach the first-use agreement invariant.
/// ´test:unit:changed-capacity-reaches-first-use´
#[test]
#[should_panic(expected = "inv:api:compiled-control-agreement")]
fn changed_capacity_reaches_first_use() {
    check_compiled_once(
        &std::sync::OnceLock::new(),
        Admitted { aliases: 9, ..ADMITTED },
        SCHEMA_COORDINATE,
        REGISTER_COORDINATE,
        EMBEDDED_SOURCES,
    );
}

#[cfg(debug_assertions)]
/// A changed coordinate must reach the first-use agreement invariant.
/// ´test:unit:changed-coordinate-reaches-first-use´
#[test]
#[should_panic(expected = "inv:api:compiled-control-agreement")]
fn changed_coordinate_reaches_first_use() {
    check_compiled_once(
        &std::sync::OnceLock::new(),
        ADMITTED,
        "other@1.0.0",
        REGISTER_COORDINATE,
        EMBEDDED_SOURCES,
    );
}

#[cfg(debug_assertions)]
/// A changed weight must reach the first-use agreement invariant.
/// ´test:unit:changed-weight-reaches-first-use´
#[test]
#[should_panic(expected = "inv:api:compiled-control-agreement")]
fn changed_weight_reaches_first_use() {
    let source = REGISTER_SOURCE
        .replacen(
            "work_weights = { status = \"admitted\", value = 1",
            "work_weights = { status = \"admitted\", value = 2",
            1,
        )
        .replacen(
            "resolver_work = { status = \"admitted\", value = 1",
            "resolver_work = { status = \"admitted\", value = 2",
            1,
        );
    let artifact = pn_interchange::control_register::encode(&source).unwrap();
    let sources = AgreementSources {
        register_source: &source,
        register_artifact: &artifact,
        ..EMBEDDED_SOURCES
    };
    check_compiled_once(
        &std::sync::OnceLock::new(),
        Admitted {
            start_weight: 2,
            resolver_work: 2,
            ..ADMITTED
        },
        SCHEMA_COORDINATE,
        REGISTER_COORDINATE,
        sources,
    );
}

#[cfg(debug_assertions)]
/// A changed register coordinate must reach the first-use agreement invariant.
/// ´test:unit:changed-register-coordinate-reaches-first-use´
#[test]
#[should_panic(expected = "inv:api:compiled-control-agreement")]
fn changed_register_coordinate_reaches_first_use() {
    check_compiled_once(
        &std::sync::OnceLock::new(),
        ADMITTED,
        SCHEMA_COORDINATE,
        "other@1.0.0",
        EMBEDDED_SOURCES,
    );
}
