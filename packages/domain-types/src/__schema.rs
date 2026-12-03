//! Debug-only checked schemas and the held act/witness assignment.

use pn_cddl_serde::syntax::{
    Assign, Group, GroupChoice, GroupEntry, GroupEntryKind, MemberKey, MemberKeyKind, Name, Operation, Operator, Rule, RuleBody,
    Type, Type1, Type2, Type2Kind, Value, ValueKind,
};
use pn_cddl_serde::{
    Comment, CommentPosition, CommentValue, Schema, SchemaBuildError, SchemaBuilder, SchemaLimits, Span, write_schema,
};
use pn_envelope::{AssignmentEvidenceError, Coordinate, NamespaceLabel, Registry, Theory};
use std::sync::OnceLock;

const HERE: Span = Span {
    start: 0,
    end: 0,
    line: 1,
    column: 1,
};
const LIMITS: SchemaLimits = SchemaLimits {
    source_bytes: 4096,
    output_bytes: 4096,
    allocation_bytes: 67_108_864,
    work: 1_048_576,
    depth: 32,
};

fn name(text: &str) -> Name {
    Name {
        text: text.to_owned(),
        span: HERE,
    }
}
fn number(text: &str) -> Value {
    Value {
        kind: ValueKind::Number(pn_cddl_serde::lex::NumberToken {
            text: text.to_owned(),
            is_float: false,
        }),
        span: HERE,
    }
}
fn value(kind: ValueKind) -> Type2Kind {
    Type2Kind::Value(Value { kind, span: HERE })
}
fn atom(kind: Type2Kind) -> Type1 {
    Type1 {
        target: Type2 { kind, span: HERE },
        operation: None,
        span: HERE,
    }
}
fn ty(kind: Type2Kind) -> Type {
    Type {
        choices: vec![atom(kind)],
        span: HERE,
    }
}
fn literal_number(text: &str) -> Type {
    ty(Type2Kind::Value(number(text)))
}
fn typename(text: &str) -> Type {
    ty(Type2Kind::Typename {
        name: name(text),
        args: None,
    })
}
fn member(key: Option<&str>, value: Type) -> GroupEntry {
    let key = key.map(|text| MemberKey {
        kind: MemberKeyKind::Type {
            key: Box::new(atom(Type2Kind::Value(number(text)))),
            cut: false,
        },
        span: HERE,
    });
    GroupEntry {
        occur: None,
        kind: GroupEntryKind::Member { key, value },
        span: HERE,
    }
}
fn group(entries: Vec<GroupEntry>) -> Group {
    Group {
        choices: vec![GroupChoice { entries, span: HERE }],
        span: HERE,
    }
}
fn rule(text: &str, body: Type) -> Rule {
    Rule {
        name: name(text),
        params: None,
        assign: Assign::Plain,
        body: RuleBody::Type(body),
        span: HERE,
    }
}
fn word() -> Type {
    Type {
        choices: vec![Type1 {
            target: Type2 {
                kind: Type2Kind::Typename {
                    name: name("bstr"),
                    args: None,
                },
                span: HERE,
            },
            operation: Some(Operation {
                operator: Operator::Control(name("size")),
                operand: Type2 {
                    kind: Type2Kind::Value(number("32")),
                    span: HERE,
                },
                span: HERE,
            }),
            span: HERE,
        }],
        span: HERE,
    }
}
fn patch() -> Type {
    Type {
        choices: vec![Type1 {
            target: Type2 {
                kind: Type2Kind::Value(number("0")),
                span: HERE,
            },
            operation: Some(Operation {
                operator: Operator::RangeInclusive,
                operand: Type2 {
                    kind: Type2Kind::Value(number("18446744073709551615")),
                    span: HERE,
                },
                span: HERE,
            }),
            span: HERE,
        }],
        span: HERE,
    }
}

fn build(namespace: &str, root: &str, fields: &[&str]) -> Result<Schema, SchemaBuildError> {
    let body = ty(Type2Kind::Array(group(
        fields.iter().map(|field| member(None, typename(field))).collect(),
    )));
    let version = ty(Type2Kind::Array(group(vec![
        member(None, literal_number("0")),
        member(None, literal_number("0")),
        member(None, typename("uint")),
    ])));
    let namespace_type = ty(value(ValueKind::Text(namespace.to_owned())));
    let root_type = ty(Type2Kind::Map(group(vec![
        member(Some("0"), namespace_type),
        member(Some("1"), version),
        member(Some("2"), body),
    ])));
    let mut builder = SchemaBuilder::new(LIMITS);
    builder.rule(rule(root, root_type))?;
    for field in fields {
        builder.rule(rule(field, typename("word")))?;
    }
    builder.rule(rule("patch", patch()))?;
    builder.rule(rule("word", word()))?;
    for (directive, arguments) in [
        ("@pn-envelope", vec!["1".to_owned()]),
        ("@pn-namespace", vec![format!("\"{namespace}\"")]),
        ("@pn-version", vec!["0".to_owned(), "0".to_owned(), "0".to_owned()]),
    ] {
        builder.comment(Comment {
            position: CommentPosition::BeforeRule(0),
            value: CommentValue::Directive {
                name: directive.to_owned(),
                arguments,
            },
        })?;
    }
    builder.finish()
}

fn act_result() -> Result<Schema, SchemaBuildError> {
    build(
        "org.peer-network.test.act",
        "act-document",
        &[
            "author",
            "sequence",
            "act-type",
            "typed-document",
            "parents-document",
            "content-document",
            "dependency-document",
        ],
    )
}
fn witness_result() -> Result<Schema, SchemaBuildError> {
    build(
        "org.peer-network.test.act.witness",
        "witnessed-act-document",
        &["act-hash", "verification-key", "signature-first", "signature-second"],
    )
}
fn key_result() -> Result<Schema, SchemaBuildError> {
    build("org.peer-network.test.key", "key-document", &["base-key", "blinder"])
}

/// Borrow the first family's checked act schema, after its fixed construction.
///
/// # Errors
/// Returns `Provider` when the fixed schema cannot be built.
pub fn act_schema() -> Result<&'static Schema, pn_document::__private::SchemaEvidenceError> {
    static CELL: OnceLock<Result<Schema, SchemaBuildError>> = OnceLock::new();
    CELL.get_or_init(act_result).as_ref().map_err(|error| {
        tracing::debug!(error = %error, "fixed act schema refused");
        pn_document::__private::SchemaEvidenceError::Provider
    })
}

/// Borrow the first family's checked witness schema, after its fixed construction.
///
/// # Errors
/// Returns `Provider` when the fixed schema cannot be built.
pub fn witness_schema() -> Result<&'static Schema, pn_document::__private::SchemaEvidenceError> {
    static CELL: OnceLock<Result<Schema, SchemaBuildError>> = OnceLock::new();
    CELL.get_or_init(witness_result).as_ref().map_err(|error| {
        tracing::debug!(error = %error, "fixed witness schema refused");
        pn_document::__private::SchemaEvidenceError::Provider
    })
}

/// Borrow the first family's checked key schema, after its fixed construction.
/// # Errors
/// Returns `Provider` when the fixed schema cannot be built.
pub fn key_schema() -> Result<&'static Schema, pn_document::__private::SchemaEvidenceError> {
    static CELL: OnceLock<Result<Schema, SchemaBuildError>> = OnceLock::new();
    CELL.get_or_init(key_result).as_ref().map_err(|error| {
        tracing::debug!(error = %error, "fixed key schema refused");
        pn_document::__private::SchemaEvidenceError::Provider
    })
}

fn schema_text(schema: &Schema) -> Result<String, AssignmentEvidenceError> {
    let mut text = String::new();
    write_schema(schema, &mut text, LIMITS).map_err(|_| AssignmentEvidenceError::Unavailable)?;
    Ok(text)
}

pub(crate) fn held_assignment() -> Result<&'static Registry, AssignmentEvidenceError> {
    static CELL: OnceLock<Result<Registry, AssignmentEvidenceError>> = OnceLock::new();
    CELL.get_or_init(|| {
        let mut registry = Registry::new();
        for (namespace, schema) in [
            ("org.peer-network.test.act", act_schema()),
            ("org.peer-network.test.act.witness", witness_schema()),
            ("org.peer-network.test.key", key_schema()),
        ] {
            let schema = schema.map_err(|_| AssignmentEvidenceError::Unavailable)?;
            let source = schema_text(schema)?;
            let label = NamespaceLabel::parse(namespace).map_err(|_| AssignmentEvidenceError::Unavailable)?;
            let theory = Theory::parse(&source).map_err(|_| AssignmentEvidenceError::Unavailable)?;
            registry
                .acquire(Coordinate::new(label, 0, 0), theory)
                .map_err(|_| AssignmentEvidenceError::Unavailable)?;
        }
        Ok(registry)
    })
    .as_ref()
    .map_err(|error| *error)
}
