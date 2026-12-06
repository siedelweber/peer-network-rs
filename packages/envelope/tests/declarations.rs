#![cfg(feature = "derive")]

#[cfg(debug_assertions)]
use pn_cddl_serde::{Schema, SchemaLimits, parse_schema};
use pn_document::{InstanceLimits, PredicateFailure, PredicateWork, ResourceFailure, Rows};
use pn_envelope::{CaseSpec, Namespace, NamespaceLiteral, Operation, Version, envelope};
#[cfg(debug_assertions)]
use pn_envelope::{Coordinate, NamespaceLabel, Registry, Theory};
#[cfg(feature = "naming")]
use pn_hash::{Blake3Hasher, Hasher};
#[cfg(debug_assertions)]
use std::sync::OnceLock;
#[cfg(debug_assertions)]
use std::sync::{Arc, Mutex};
#[cfg(debug_assertions)]
use tracing::field::{Field, Visit};
#[cfg(debug_assertions)]
use tracing::span::{Attributes, Id, Record};
#[cfg(debug_assertions)]
use tracing::subscriber::Interest;
#[cfg(debug_assertions)]
use tracing::{Event, Metadata, Subscriber};

#[cfg(debug_assertions)]
#[derive(Clone)]
struct MembershipCapture(Arc<Mutex<Vec<std::collections::BTreeMap<String, String>>>>);

#[cfg(debug_assertions)]
struct MembershipFields(std::collections::BTreeMap<String, String>);

#[cfg(debug_assertions)]
impl Visit for MembershipFields {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field.name().to_owned(), value.to_owned());
    }
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.record_str(field, format!("{value:?}").trim_matches('"'));
    }
}

#[cfg(debug_assertions)]
impl Subscriber for MembershipCapture {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        *metadata.level() <= tracing::Level::DEBUG
    }
    fn register_callsite(&self, _: &'static Metadata<'static>) -> Interest {
        Interest::always()
    }
    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }
    fn record(&self, _: &Id, _: &Record<'_>) {}
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn enter(&self, _: &Id) {}
    fn exit(&self, _: &Id) {}
    fn event(&self, event: &Event<'_>) {
        let mut fields = MembershipFields(std::collections::BTreeMap::new());
        event.record(&mut fields);
        if fields
            .0
            .get("source_item")
            .is_some_and(|item| item == "assert_envelope_membership")
        {
            self.0.lock().expect("membership capture").push(fields.0);
        }
    }
}

#[cfg(debug_assertions)]
struct SequenceSpanCapture(Arc<Mutex<Vec<Vec<String>>>>);

#[cfg(debug_assertions)]
impl Subscriber for SequenceSpanCapture {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        *metadata.level() <= tracing::Level::DEBUG
    }
    fn register_callsite(&self, _: &'static Metadata<'static>) -> Interest {
        Interest::always()
    }
    fn new_span(&self, attributes: &Attributes<'_>) -> Id {
        let names: Vec<_> = attributes
            .metadata()
            .fields()
            .iter()
            .map(|field| field.name().to_owned())
            .collect();
        if names.iter().any(|name| name == "words" || name == "bytes") {
            self.0.lock().expect("sequence span capture").push(names);
        }
        Id::from_u64(1)
    }
    fn record(&self, _: &Id, _: &Record<'_>) {}
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn enter(&self, _: &Id) {}
    fn exit(&self, _: &Id) {}
    fn event(&self, _: &Event<'_>) {}
}

#[cfg(debug_assertions)]
fn assert_sequence_span_parameter_names() {
    let spans = Arc::new(Mutex::new(Vec::new()));
    tracing::subscriber::with_default(SequenceSpanCapture(spans.clone()), || {
        let doc = PlainSequenceDoc::try_new(ExampleCase::Base, sequence_words(2), byte_map_limits()).expect("span constructor");
        PlainSequenceDoc::read(doc.bytes().as_ref(), byte_map_limits()).expect("span reader");
    });
    let spans = spans.lock().expect("sequence span names");
    assert!(spans.iter().any(|names| {
        ["case", "words", "limits"]
            .iter()
            .all(|name| names.contains(&(*name).to_owned()))
    }));
    assert!(
        spans
            .iter()
            .any(|names| ["bytes", "limits"].iter().all(|name| names.contains(&(*name).to_owned())))
    );
    assert!(spans.iter().all(|names| !names.iter().any(|name| name.starts_with("__"))));
}

struct ExampleNamespace;
impl Namespace for ExampleNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example");
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExampleCase {
    Base,
    Other,
}
const CASES: &[CaseSpec<ExampleCase>] = &[CaseSpec {
    case: ExampleCase::Base,
    stamp: Version::new(0, 0, 0),
}];
struct ExampleOperation;
impl Operation<ExampleCase> for ExampleOperation {
    fn read_cases(&self) -> &[ExampleCase] {
        &[ExampleCase::Base]
    }
    fn write_cases(&self) -> &[ExampleCase] {
        &[ExampleCase::Base]
    }
}

#[cfg(debug_assertions)]
fn schema() -> Result<&'static Schema, pn_document::__private::SchemaEvidenceError> {
    static SCHEMA: OnceLock<Schema> = OnceLock::new();
    let _ = SCHEMA.get_or_init(|| {
        let limits = SchemaLimits { source_bytes: 4096, output_bytes: 4096, allocation_bytes: 4 * 1024 * 1024, work: 4096, depth: 16 };
        parse_schema("; @pn-envelope 1\n; @pn-namespace \"com.example\"\n; @pn-version 0 0 0\nroot = {0 => \"com.example\", 1 => [0, 0, uint], 2 => [bool]}", limits)
            .expect("fixed schema parses")
            .into_builder(limits).expect("fixed schema builder")
            .finish().expect("fixed schema resolves")
    });
    SCHEMA.get().ok_or(pn_document::__private::SchemaEvidenceError::Provider)
}

#[cfg(debug_assertions)]
fn assignment() -> Result<&'static Registry, pn_envelope::AssignmentEvidenceError> {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    let _ = REGISTRY.get_or_init(|| {
        let mut registry = Registry::new();
        let label = NamespaceLabel::parse("com.example").expect("fixed label");
        let coordinate = Coordinate::new(label, 0, 0);
        let theory = Theory::parse("root = {0 => \"com.example\", 1 => [0, 0, uint], 2 => [bool]}").expect("fixed theory");
        registry.acquire(coordinate, theory).expect("fixed assignment");
        registry
    });
    REGISTRY.get().ok_or(pn_envelope::AssignmentEvidenceError::Unavailable)
}

#[cfg(debug_assertions)]
const SCHEMAS: &[pn_envelope::CaseEvidence<ExampleCase>] = &[pn_envelope::CaseEvidence {
    case: ExampleCase::Base,
    schema,
}];

#[cfg(debug_assertions)]
const EVIDENCE: pn_document::internal::limits::ReadLimits = pn_document::internal::limits::ReadLimits {
    input_bytes: 4096,
    canonical_allocation_bytes: 4096,
    evaluation: pn_document::internal::limits::EvalLimits {
        scratch_bytes: 4096,
        work: 4096,
    },
    typed_allocation_bytes: 4096,
    output_bytes: 4096,
    schema: pn_document::internal::limits::SchemaLimits {
        source_bytes: 4096,
        output_bytes: 4096,
        allocation_bytes: 4 * 1024 * 1024,
        evaluation: pn_document::internal::limits::EvalLimits {
            scratch_bytes: 4096,
            work: 4096,
        },
    },
};

#[envelope(owner = "ENVELOPE", namespace = ExampleNamespace, major = 0, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = CASES, schemas = SCHEMAS, case_type = ExampleCase, operation = ExampleOperation, assignment = assignment, evidence = EVIDENCE)]
struct ExampleDoc {
    #[field(body = 0)]
    active: bool,
}

struct CollisionNamespace;
impl Namespace for CollisionNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example");
}

#[envelope(owner = "ENVELOPE", namespace = CollisionNamespace, major = 0, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = CASES, schemas = SCHEMAS, case_type = ExampleCase, operation = ExampleOperation, assignment = assignment, evidence = EVIDENCE)]
struct CollisionEnvelope {
    #[field(body = 0)]
    __item: bool,
}

#[envelope(owner = "ENVELOPE", namespace = ExampleNamespace, major = 1, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = CASES, schemas = SCHEMAS, case_type = ExampleCase, operation = ExampleOperation, assignment = assignment, evidence = EVIDENCE)]
struct NominalMajorOne {
    #[field(body = 0)]
    active: bool,
}

struct WordsNamespace;
impl Namespace for WordsNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example.words");
}
#[cfg(debug_assertions)]
fn words_schema() -> Result<&'static Schema, pn_document::__private::SchemaEvidenceError> {
    static CELL: OnceLock<Schema> = OnceLock::new();
    let _ = CELL.get_or_init(|| {
        let limits = SchemaLimits { source_bytes: 4096, output_bytes: 4096, allocation_bytes: 4 * 1024 * 1024, work: 4096, depth: 16 };
        parse_schema("; @pn-envelope 1\n; @pn-namespace \"com.example.words\"\n; @pn-version 0 0 0\nroot = {0 => \"com.example.words\", 1 => [0, 0, uint], 2 => [bstr .size 32]}", limits)
            .expect("word schema parses")
            .into_builder(limits).expect("word schema builder")
            .finish().expect("word schema resolves")
    });
    CELL.get().ok_or(pn_document::__private::SchemaEvidenceError::Provider)
}
#[cfg(debug_assertions)]
fn words_assignment() -> Result<&'static Registry, pn_envelope::AssignmentEvidenceError> {
    static CELL: OnceLock<Registry> = OnceLock::new();
    let _ = CELL.get_or_init(|| {
        let mut registry = Registry::new();
        let label = NamespaceLabel::parse("com.example.words").expect("word label");
        let coordinate = Coordinate::new(label, 0, 0);
        let theory =
            Theory::parse("root = {0 => \"com.example.words\", 1 => [0, 0, uint], 2 => [bstr .size 32]}").expect("word theory");
        registry.acquire(coordinate, theory).expect("word assignment");
        registry
    });
    CELL.get().ok_or(pn_envelope::AssignmentEvidenceError::Unavailable)
}
#[cfg(debug_assertions)]
const WORDS_SCHEMAS: &[pn_envelope::CaseEvidence<ExampleCase>] = &[pn_envelope::CaseEvidence {
    case: ExampleCase::Base,
    schema: words_schema,
}];

#[envelope(owner = "ENVELOPE", namespace = WordsNamespace, major = 0, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = CASES, schemas = WORDS_SCHEMAS, case_type = ExampleCase, operation = ExampleOperation, assignment = words_assignment, evidence = EVIDENCE)]
struct WordsDoc {
    #[field(body = 0, reference)]
    child: [u8; 32],
}

struct RowsNamespace;
impl Namespace for RowsNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example.rows");
}
#[cfg(debug_assertions)]
fn rows_schema() -> Result<&'static Schema, pn_document::__private::SchemaEvidenceError> {
    static CELL: OnceLock<Schema> = OnceLock::new();
    let _ = CELL.get_or_init(|| {
        let limits = SchemaLimits { source_bytes: 4096, output_bytes: 4096, allocation_bytes: 4 * 1024 * 1024, work: 4096, depth: 16 };
        parse_schema(
            "; @pn-envelope 1\n; @pn-namespace \"com.example.rows\"\n; @pn-version 0 0 0\n; @pn-instance-rule rule:identity:common-document-reading\nroot = {0 => \"com.example.rows\", 1 => [0, 0, uint], 2 => [* [first, second]]}\nfirst = bstr .size 32\nsecond = bstr .size 32\n",
            limits,
        )
        .expect("rows schema parses")
        .into_builder(limits).expect("rows schema builder")
        .finish().expect("rows schema resolves")
    });
    CELL.get().ok_or(pn_document::__private::SchemaEvidenceError::Provider)
}
#[cfg(debug_assertions)]
fn rows_assignment() -> Result<&'static Registry, pn_envelope::AssignmentEvidenceError> {
    static CELL: OnceLock<Registry> = OnceLock::new();
    let _ = CELL.get_or_init(|| {
        let mut registry = Registry::new();
        let label = NamespaceLabel::parse("com.example.rows").expect("rows label");
        let theory = Theory::parse("root = {0 => \"com.example.rows\", 1 => [0, 0, uint], 2 => [* [first, second]]}\nfirst = bstr .size 32\nsecond = bstr .size 32").expect("rows theory");
        registry.acquire(Coordinate::new(label, 0, 0), theory).expect("rows assignment");
        registry
    });
    CELL.get().ok_or(pn_envelope::AssignmentEvidenceError::Unavailable)
}
#[cfg(debug_assertions)]
const ROWS_SCHEMAS: &[pn_envelope::CaseEvidence<ExampleCase>] = &[pn_envelope::CaseEvidence {
    case: ExampleCase::Base,
    schema: rows_schema,
}];

fn distinct_first(rows: Rows<'_>, work: &mut PredicateWork) -> Result<bool, PredicateFailure> {
    work.charge(1)?;
    rows.unique_first_references(work)
}

#[envelope(owner = "ENVELOPE", namespace = RowsNamespace, major = 0, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = CASES, schemas = ROWS_SCHEMAS, case_type = ExampleCase, operation = ExampleOperation, assignment = rows_assignment, evidence = EVIDENCE)]
#[body_rule(label = "rule:identity:common-document-reading", fields(pairs), check = distinct_first)]
struct RowsDoc {
    #[field(body, rows(arrays, cells(reference, reference)))]
    pairs: Vec<([u8; 32], [u8; 32])>,
}

struct ByteMapNamespace;
impl Namespace for ByteMapNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example.byte-map");
}
const BYTE_MAP_CASES: &[CaseSpec<ExampleCase>] = CASES;

#[cfg(debug_assertions)]
fn byte_map_schema() -> Result<&'static Schema, pn_document::__private::SchemaEvidenceError> {
    static CELL: OnceLock<Schema> = OnceLock::new();
    let _ = CELL.get_or_init(build_byte_map_schema);
    CELL.get().ok_or(pn_document::__private::SchemaEvidenceError::Provider)
}

#[cfg(debug_assertions)]
mod byte_map_ast {
    use pn_cddl_serde::Span;
    use pn_cddl_serde::syntax::{
        Assign, Group, GroupChoice, GroupEntry, GroupEntryKind, MemberKey, MemberKeyKind, Name, Occur, OccurKind,
        Operation as SyntaxOperation, Operator, Rule, RuleBody, Type, Type1, Type2, Type2Kind, Value, ValueKind,
    };
    pub(super) const HERE: Span = Span {
        start: 0,
        end: 0,
        line: 1,
        column: 1,
    };
    pub(super) fn name(text: &str) -> Name {
        Name {
            text: text.to_owned(),
            span: HERE,
        }
    }
    pub(super) fn number(text: &str) -> Type2Kind {
        Type2Kind::Value(Value {
            kind: ValueKind::Number(pn_cddl_serde::lex::NumberToken {
                text: text.to_owned(),
                is_float: false,
            }),
            span: HERE,
        })
    }
    pub(super) fn atom(kind: Type2Kind) -> Type1 {
        Type1 {
            target: Type2 { kind, span: HERE },
            operation: None,
            span: HERE,
        }
    }
    pub(super) fn ty(kind: Type2Kind) -> Type {
        Type {
            choices: vec![atom(kind)],
            span: HERE,
        }
    }
    pub(super) fn typename(text: &str) -> Type {
        ty(Type2Kind::Typename {
            name: name(text),
            args: None,
        })
    }
    pub(super) fn member(key: Option<Type1>, value: Type, repeated: bool) -> GroupEntry {
        GroupEntry {
            occur: repeated.then_some(Occur {
                kind: OccurKind::Bounded { min: None, max: None },
                span: HERE,
            }),
            kind: GroupEntryKind::Member {
                key: key.map(|key| MemberKey {
                    kind: MemberKeyKind::Type {
                        key: Box::new(key),
                        cut: false,
                    },
                    span: HERE,
                }),
                value,
            },
            span: HERE,
        }
    }
    pub(super) fn group(entries: Vec<GroupEntry>) -> Group {
        Group {
            choices: vec![GroupChoice { entries, span: HERE }],
            span: HERE,
        }
    }
    pub(super) fn rule(text: &str, body: Type) -> Rule {
        Rule {
            name: name(text),
            params: None,
            assign: Assign::Plain,
            body: RuleBody::Type(body),
            span: HERE,
        }
    }
    pub(super) fn key(number_text: &str) -> Type1 {
        atom(number(number_text))
    }
    pub(super) fn byte_rule(width: &str) -> Type {
        Type {
            choices: vec![Type1 {
                target: Type2 {
                    kind: Type2Kind::Typename {
                        name: name("bstr"),
                        args: None,
                    },
                    span: HERE,
                },
                operation: Some(SyntaxOperation {
                    operator: Operator::Control(name("size")),
                    operand: Type2 {
                        kind: number(width),
                        span: HERE,
                    },
                    span: HERE,
                }),
                span: HERE,
            }],
            span: HERE,
        }
    }
}

#[cfg(debug_assertions)]
fn build_byte_map_schema() -> Schema {
    use byte_map_ast::{HERE, atom, byte_rule, group, key, member, name, number, rule, ty, typename};
    use pn_cddl_serde::syntax::{Type2Kind, Value, ValueKind};
    use pn_cddl_serde::{Comment, CommentPosition, CommentValue, SchemaBuilder};
    {
        let limits = SchemaLimits {
            source_bytes: 4096,
            output_bytes: 4096,
            allocation_bytes: 4 * 1024 * 1024,
            work: 4096,
            depth: 16,
        };
        let version = ty(Type2Kind::Array(group(vec![
            member(None, ty(number("0")), false),
            member(None, ty(number("0")), false),
            member(None, typename("uint"), false),
        ])));
        let body = ty(Type2Kind::Map(group(vec![member(
            Some(atom(Type2Kind::Typename {
                name: name("key-cell"),
                args: None,
            })),
            typename("value-cell"),
            true,
        )])));
        let root = ty(Type2Kind::Map(group(vec![
            member(
                Some(key("0")),
                ty(Type2Kind::Value(Value {
                    kind: ValueKind::Text("com.example.byte-map".to_owned()),
                    span: HERE,
                })),
                false,
            ),
            member(Some(key("1")), version, false),
            member(Some(key("2")), body, false),
        ])));
        let mut builder = SchemaBuilder::new(limits);
        builder.rule(rule("root", root)).expect("map root rule");
        builder.rule(rule("key-cell", byte_rule("32"))).expect("map key rule");
        builder.rule(rule("value-cell", byte_rule("32"))).expect("map value rule");
        for (directive, arguments) in [
            ("@pn-envelope", vec!["1".to_owned()]),
            ("@pn-namespace", vec!["\"com.example.byte-map\"".to_owned()]),
            ("@pn-version", vec!["0".to_owned(), "0".to_owned(), "0".to_owned()]),
        ] {
            builder
                .comment(Comment {
                    position: CommentPosition::BeforeRule(0),
                    value: CommentValue::Directive {
                        name: directive.to_owned(),
                        arguments,
                    },
                })
                .expect("map directive");
        }
        builder.finish().expect("map schema resolves")
    }
}

#[cfg(debug_assertions)]
fn variant_byte_map_schema(namespace: &str, alias_body: bool, key_width: usize, value_width: usize) -> Schema {
    use pn_cddl_serde::syntax::{GroupEntryKind, Name, RuleBody, Type2Kind, ValueKind};
    use pn_cddl_serde::{Comment, CommentPosition, CommentValue, SchemaBuilder};
    let limits = SchemaLimits {
        source_bytes: 4096,
        output_bytes: 4096,
        allocation_bytes: 4 * 1024 * 1024,
        work: 4096,
        depth: 16,
    };
    let mut rules = byte_map_schema().expect("base map schema").shape().ast().rules.clone();
    let original_body = {
        let RuleBody::Type(root) = &mut rules[0].body else {
            unreachable!("map root type")
        };
        let Type2Kind::Map(root_map) = &mut root.choices[0].target.kind else {
            unreachable!("map root")
        };
        let root_entries = &mut root_map.choices[0].entries;
        let GroupEntryKind::Member {
            value: namespace_value, ..
        } = &mut root_entries[0].kind
        else {
            unreachable!("namespace entry")
        };
        let Type2Kind::Value(value) = &mut namespace_value.choices[0].target.kind else {
            unreachable!("namespace literal")
        };
        value.kind = ValueKind::Text(namespace.to_owned());
        if alias_body {
            let GroupEntryKind::Member { value: body, .. } = &mut root_entries[2].kind else {
                unreachable!("body entry")
            };
            let original = body.clone();
            body.choices[0].target.kind = Type2Kind::Typename {
                name: Name {
                    text: "body-map".to_owned(),
                    span: body.span,
                },
                args: None,
            };
            Some(original)
        } else {
            None
        }
    };
    for (index, width) in [(1, key_width), (2, value_width)] {
        let RuleBody::Type(cell) = &mut rules[index].body else {
            unreachable!("byte cell rule")
        };
        let operation = cell.choices[0].operation.as_mut().expect("byte width operation");
        let Type2Kind::Value(value) = &mut operation.operand.kind else {
            unreachable!("byte width value")
        };
        let ValueKind::Number(number) = &mut value.kind else {
            unreachable!("byte width number")
        };
        number.text = width.to_string();
    }
    if let Some(original) = original_body {
        let mut body_rule = rules[1].clone();
        "body-map".clone_into(&mut body_rule.name.text);
        body_rule.body = RuleBody::Type(original);
        rules.push(body_rule);
        for (index, alias) in [(1, "key-bytes"), (2, "value-bytes")] {
            let mut underlying = rules[index].clone();
            alias.clone_into(&mut underlying.name.text);
            let RuleBody::Type(cell) = &mut rules[index].body else {
                unreachable!("cell rule")
            };
            cell.choices[0].target.kind = Type2Kind::Typename {
                name: Name {
                    text: alias.to_owned(),
                    span: cell.span,
                },
                args: None,
            };
            cell.choices[0].operation = None;
            rules.push(underlying);
        }
    }
    let mut builder = SchemaBuilder::new(limits);
    for rule in rules {
        builder.rule(rule).expect("variant map rule");
    }
    for (directive, arguments) in [
        ("@pn-envelope", vec!["1".to_owned()]),
        ("@pn-namespace", vec![format!("\"{namespace}\"")]),
        ("@pn-version", vec!["0".to_owned(), "0".to_owned(), "0".to_owned()]),
    ] {
        builder
            .comment(Comment {
                position: CommentPosition::BeforeRule(0),
                value: CommentValue::Directive {
                    name: directive.to_owned(),
                    arguments,
                },
            })
            .expect("variant map directive");
    }
    builder.finish().expect("variant map schema resolves")
}

#[cfg(debug_assertions)]
fn byte_map_assignment() -> Result<&'static Registry, pn_envelope::AssignmentEvidenceError> {
    static CELL: OnceLock<Registry> = OnceLock::new();
    let _ = CELL.get_or_init(|| {
        let mut source = String::new();
        let limits = SchemaLimits {
            source_bytes: 4096,
            output_bytes: 4096,
            allocation_bytes: 4 * 1024 * 1024,
            work: 4096,
            depth: 16,
        };
        pn_cddl_serde::write_schema(byte_map_schema().expect("map schema"), &mut source, limits).expect("map printed schema");
        let mut registry = Registry::new();
        registry
            .acquire(
                Coordinate::new(NamespaceLabel::parse("com.example.byte-map").expect("map label"), 0, 0),
                Theory::parse(&source).expect("map theory"),
            )
            .expect("map assignment");
        registry
    });
    CELL.get().ok_or(pn_envelope::AssignmentEvidenceError::Unavailable)
}

#[cfg(debug_assertions)]
const BYTE_MAP_SCHEMAS: &[pn_envelope::CaseEvidence<ExampleCase>] = &[pn_envelope::CaseEvidence {
    case: ExampleCase::Base,
    schema: byte_map_schema,
}];

#[envelope(owner = "ENVELOPE", namespace = ByteMapNamespace, major = 0, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = BYTE_MAP_CASES, schemas = BYTE_MAP_SCHEMAS, case_type = ExampleCase, operation = ExampleOperation, assignment = byte_map_assignment, evidence = EVIDENCE)]
struct ByteMapDoc {
    #[field(body, rows(maps, cells(bytes(width = 32), bytes(width = 32))))]
    entries: Vec<([u8; 32], [u8; 32])>,
}

struct SequenceNamespace;
impl Namespace for SequenceNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example.sequence");
}
struct ReferenceSequenceNamespace;
impl Namespace for ReferenceSequenceNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> =
        NamespaceLiteral::checked("com.example.reference-sequence");
}

#[cfg(debug_assertions)]
const PLAIN_SEQUENCE_THEORY: &str =
    "root = {0 => \"com.example.sequence\", 1 => [0, 0, uint], 2 => [+ word]}\nword = bstr .size 32\n";
#[cfg(debug_assertions)]
const REFERENCE_SEQUENCE_THEORY: &str =
    "root = {0 => \"com.example.reference-sequence\", 1 => [0, 0, uint], 2 => [* word]}\nword = bstr .size 32\n";

#[cfg(debug_assertions)]
fn sequence_schema(source: &str) -> Schema {
    let limits = SchemaLimits {
        source_bytes: 4096,
        output_bytes: 4096,
        allocation_bytes: 4 * 1024 * 1024,
        work: 4096,
        depth: 16,
    };
    parse_schema(source, limits)
        .expect("sequence schema parses")
        .into_builder(limits)
        .expect("sequence schema builder")
        .finish()
        .expect("sequence schema resolves")
}
#[cfg(debug_assertions)]
fn plain_sequence_schema() -> Result<&'static Schema, pn_document::__private::SchemaEvidenceError> {
    static CELL: OnceLock<Schema> = OnceLock::new();
    let _ = CELL.get_or_init(|| sequence_schema(
        "; @pn-envelope 1\n; @pn-namespace \"com.example.sequence\"\n; @pn-version 0 0 0\n; @pn-instance-rule rule:xchg:document-sequences\nroot = {0 => \"com.example.sequence\", 1 => [0, 0, uint], 2 => [+ word]}\nword = bstr .size 32\n"
    ));
    CELL.get().ok_or(pn_document::__private::SchemaEvidenceError::Provider)
}
#[cfg(debug_assertions)]
fn reference_sequence_schema() -> Result<&'static Schema, pn_document::__private::SchemaEvidenceError> {
    static CELL: OnceLock<Schema> = OnceLock::new();
    let _ = CELL.get_or_init(|| sequence_schema(
        "; @pn-envelope 1\n; @pn-namespace \"com.example.reference-sequence\"\n; @pn-version 0 0 0\n; @pn-instance-rule rule:xchg:document-sequences\nroot = {0 => \"com.example.reference-sequence\", 1 => [0, 0, uint], 2 => [* word]}\nword = bstr .size 32\n"
    ));
    CELL.get().ok_or(pn_document::__private::SchemaEvidenceError::Provider)
}
#[cfg(debug_assertions)]
fn sequence_assignment(source: &str, namespace: &str) -> Registry {
    let mut registry = Registry::new();
    registry
        .acquire(
            Coordinate::new(NamespaceLabel::parse(namespace).expect("sequence label"), 0, 0),
            Theory::parse(source).expect("sequence theory"),
        )
        .expect("sequence assignment");
    registry
}
#[cfg(debug_assertions)]
fn plain_sequence_assignment() -> Result<&'static Registry, pn_envelope::AssignmentEvidenceError> {
    static CELL: OnceLock<Registry> = OnceLock::new();
    let _ = CELL.get_or_init(|| sequence_assignment(PLAIN_SEQUENCE_THEORY, "com.example.sequence"));
    CELL.get().ok_or(pn_envelope::AssignmentEvidenceError::Unavailable)
}
#[cfg(debug_assertions)]
fn reference_sequence_assignment() -> Result<&'static Registry, pn_envelope::AssignmentEvidenceError> {
    static CELL: OnceLock<Registry> = OnceLock::new();
    let _ = CELL.get_or_init(|| sequence_assignment(REFERENCE_SEQUENCE_THEORY, "com.example.reference-sequence"));
    CELL.get().ok_or(pn_envelope::AssignmentEvidenceError::Unavailable)
}
#[cfg(debug_assertions)]
const PLAIN_SEQUENCE_SCHEMAS: &[pn_envelope::CaseEvidence<ExampleCase>] = &[pn_envelope::CaseEvidence {
    case: ExampleCase::Base,
    schema: plain_sequence_schema,
}];
#[cfg(debug_assertions)]
const REFERENCE_SEQUENCE_SCHEMAS: &[pn_envelope::CaseEvidence<ExampleCase>] = &[pn_envelope::CaseEvidence {
    case: ExampleCase::Base,
    schema: reference_sequence_schema,
}];

#[envelope(owner = "ENVELOPE", namespace = SequenceNamespace, major = 0, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = CASES, schemas = PLAIN_SEQUENCE_SCHEMAS, case_type = ExampleCase, operation = ExampleOperation, assignment = plain_sequence_assignment, evidence = EVIDENCE)]
struct PlainSequenceDoc {
    #[field(body, sequence(cell = bytes(width = 32), order = ascending_bytes, distinct = true, nonempty = true, rule = "rule:xchg:document-sequences"))]
    words: Vec<[u8; 32]>,
}
#[cfg(feature = "naming")]
struct SequenceNameRole;
#[cfg(feature = "naming")]
impl pn_envelope::NameRole for SequenceNameRole {}
#[cfg(feature = "naming")]
impl pn_envelope::DeclaredNameRole for SequenceNameRole {
    type Recipe = SequenceRecipe;
}

#[cfg(feature = "naming")]
/// The fixture delegates chunking and finish to the hash protocol (´[HASH-test:integration:chunks-and-finish]´).
struct TestBlakeState {
    backend: Blake3Hasher,
    flip_first_bit: bool,
}
#[cfg(feature = "naming")]
impl Hasher for TestBlakeState {
    fn write(&mut self, bytes: &[u8]) {
        for slice in bytes.chunks(64) {
            self.backend.write(slice);
        }
    }
    fn finish(&self) -> [u8; 32] {
        let mut word = self.backend.finish();
        if self.flip_first_bit {
            word[0] ^= 1;
        }
        word
    }
}
#[cfg(feature = "naming")]
struct SequenceRecipe;
#[cfg(feature = "naming")]
impl pn_document::NameRecipe for SequenceRecipe {
    type State = TestBlakeState;
    const ID: &'static str = "test:envelope:sequence/v0";
    const WORK_PER_BYTE: usize = 3;
    const FIXED_WORK: usize = 5;
    const AUXILIARY_BYTES: usize = 4096;
    fn start() -> Self::State {
        TestBlakeState {
            backend: Blake3Hasher::new(),
            flip_first_bit: true,
        }
    }
}
#[cfg(feature = "naming")]
struct ZeroWorkSequenceRole;
#[cfg(feature = "naming")]
impl pn_envelope::NameRole for ZeroWorkSequenceRole {}
#[cfg(feature = "naming")]
impl pn_envelope::DeclaredNameRole for ZeroWorkSequenceRole {
    type Recipe = ZeroWorkSequenceRecipe;
}
#[cfg(feature = "naming")]
struct ZeroWorkSequenceRecipe;
#[cfg(feature = "naming")]
static ZERO_WORK_WRITES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
#[cfg(feature = "naming")]
struct ZeroWorkState(Blake3Hasher);
#[cfg(feature = "naming")]
impl Hasher for ZeroWorkState {
    fn write(&mut self, bytes: &[u8]) {
        ZERO_WORK_WRITES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.0.write(bytes);
    }
    fn finish(&self) -> [u8; 32] {
        self.0.finish()
    }
}
#[cfg(feature = "naming")]
impl pn_document::NameRecipe for ZeroWorkSequenceRecipe {
    type State = ZeroWorkState;
    const ID: &'static str = "test:envelope:zero-work-sequence/v0";
    const WORK_PER_BYTE: usize = 0;
    const FIXED_WORK: usize = 5;
    const AUXILIARY_BYTES: usize = 4096;
    fn start() -> Self::State {
        ZeroWorkState(Blake3Hasher::new())
    }
}
#[cfg(feature = "naming")]
struct NamedSequenceNamespace;
#[cfg(feature = "naming")]
impl Namespace for NamedSequenceNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example.sequence");
}
#[cfg(feature = "naming")]
#[envelope(owner = "ENVELOPE", namespace = NamedSequenceNamespace, major = 0, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = CASES, schemas = PLAIN_SEQUENCE_SCHEMAS, case_type = ExampleCase, operation = ExampleOperation, assignment = plain_sequence_assignment, evidence = EVIDENCE, name_role = SequenceNameRole)]
struct NamedSequenceDoc {
    #[field(body, sequence(cell = bytes(width = 32), order = ascending_bytes, distinct = true, nonempty = true, rule = "rule:xchg:document-sequences"))]
    words: Vec<[u8; 32]>,
}
#[cfg(feature = "naming")]
struct ZeroWorkSequenceNamespace;
#[cfg(feature = "naming")]
impl Namespace for ZeroWorkSequenceNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example.sequence");
}
#[cfg(feature = "naming")]
#[envelope(owner = "ENVELOPE", namespace = ZeroWorkSequenceNamespace, major = 0, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = CASES, schemas = PLAIN_SEQUENCE_SCHEMAS, case_type = ExampleCase, operation = ExampleOperation, assignment = plain_sequence_assignment, evidence = EVIDENCE, name_role = ZeroWorkSequenceRole)]
struct ZeroWorkSequenceDoc {
    #[field(body, sequence(cell = bytes(width = 32), order = ascending_bytes, distinct = true, nonempty = true, rule = "rule:xchg:document-sequences"))]
    words: Vec<[u8; 32]>,
}

#[cfg(feature = "naming")]
mod sequence_seal_controls {
    use super::*;
    #[cfg(debug_assertions)]
    use pn_document::StorageReservation;
    use pn_document::{
        Cancellation, FieldError, IoCost, RowCause, SealCause, SealPhase, SealStore, SealTransaction, SealedStorage,
        SequenceSource, ShapeKind, SourceClaim, SourcePermit, StorageAdmission, StorageQuote, StorageRequest, StreamLimits,
    };
    use std::sync::Arc;
    #[cfg(debug_assertions)]
    use std::sync::atomic::AtomicU64;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Fault {
        None,
        Changed,
        Truncated,
        ZeroEarly,
        OverReported,
        CancelAfterRead,
        FailAppend,
        FailAppendAndAbort,
        CancelInAppend,
        FailFreeze,
        FailRead,
    }

    #[derive(Debug, Default)]
    struct Calls {
        begin: AtomicUsize,
        append: AtomicUsize,
        abort: AtomicUsize,
        read: AtomicUsize,
        cancelled: AtomicBool,
        frozen_bytes: std::sync::Mutex<Vec<u8>>,
    }

    #[derive(Debug)]
    struct Store {
        fault: Fault,
        calls: Arc<Calls>,
    }

    #[derive(Debug)]
    struct Transaction {
        bytes: Vec<u8>,
        fault: Fault,
        calls: Arc<Calls>,
    }

    #[derive(Debug)]
    struct Snapshot {
        bytes: Vec<u8>,
        fault: Fault,
        calls: Arc<Calls>,
    }

    #[derive(Debug)]
    struct Cancel(Arc<Calls>);

    impl Cancellation for Cancel {
        fn is_cancelled(&self) -> bool {
            self.0.cancelled.load(Ordering::SeqCst)
        }
    }

    impl SealStore for Store {
        const QUOTE_WORK: usize = 1;
        type Error = &'static str;
        type Transaction = Transaction;

        fn quote(&self, request: StorageRequest) -> StorageQuote {
            StorageQuote {
                retained_handle_bytes: core::mem::size_of::<Snapshot>(),
                peak_workspace_bytes: 0,
                retained_capacity_bytes: request.max_extent * 2,
                append: IoCost {
                    fixed_work: 1,
                    per_call_work: 1,
                    per_byte_work: 1,
                },
                read: IoCost {
                    fixed_work: 1,
                    per_call_work: 1,
                    per_byte_work: 1,
                },
                begin_work: 1,
                freeze_work: 1,
                abort_work: 1,
            }
        }

        fn begin(&mut self, admission: StorageAdmission) -> Result<Self::Transaction, Self::Error> {
            self.calls.begin.fetch_add(1, Ordering::SeqCst);
            Ok(Transaction {
                bytes: Vec::with_capacity(admission.request().max_extent),
                fault: self.fault,
                calls: Arc::clone(&self.calls),
            })
        }
    }

    impl SealTransaction for Transaction {
        type Error = &'static str;
        type Snapshot = Snapshot;

        fn append_all(&mut self, bytes: &[u8]) -> Result<(), Self::Error> {
            let call = self.calls.append.fetch_add(1, Ordering::SeqCst);
            if matches!(self.fault, Fault::FailAppend | Fault::FailAppendAndAbort) && call > 0 {
                if self.fault == Fault::FailAppendAndAbort {
                    self.calls.cancelled.store(true, Ordering::SeqCst);
                }
                return Err("append");
            }
            self.bytes.extend_from_slice(bytes);
            if self.fault == Fault::CancelInAppend {
                self.calls.cancelled.store(true, Ordering::SeqCst);
            }
            Ok(())
        }

        fn freeze(self) -> Result<Self::Snapshot, Self::Error> {
            if self.fault == Fault::FailFreeze {
                return Err("freeze");
            }
            let mut bytes = self.bytes;
            if self.fault == Fault::Changed {
                bytes[0] ^= 1;
            }
            self.calls.frozen_bytes.lock().expect("frozen fixture").clone_from(&bytes);
            Ok(Snapshot {
                bytes,
                fault: self.fault,
                calls: self.calls,
            })
        }

        fn abort(self) -> Result<(), Self::Error> {
            self.calls.abort.fetch_add(1, Ordering::SeqCst);
            if self.fault == Fault::FailAppendAndAbort {
                return Err("abort");
            }
            Ok(())
        }
    }

    impl SealedStorage for Snapshot {
        type Error = &'static str;

        fn len(&self) -> u64 {
            let length = self.bytes.len();
            u64::try_from(if self.fault == Fault::Truncated { length - 1 } else { length }).expect("fixture extent")
        }

        fn read_at(&self, offset: u64, out: &mut [u8]) -> Result<usize, Self::Error> {
            self.calls.read.fetch_add(1, Ordering::SeqCst);
            if self.fault == Fault::FailRead {
                return Err("read");
            }
            if self.fault == Fault::ZeroEarly {
                return Ok(0);
            }
            if self.fault == Fault::OverReported {
                return Ok(out.len() + 1);
            }
            let start = usize::try_from(offset).expect("fixture offset");
            let count = out.len().min(self.bytes.len() - start);
            out[..count].copy_from_slice(&self.bytes[start..start + count]);
            if self.fault == Fault::CancelAfterRead {
                self.calls.cancelled.store(true, Ordering::SeqCst);
            }
            Ok(count)
        }
    }

    #[derive(Debug)]
    struct Source {
        words: Vec<[u8; 32]>,
        position: usize,
    }

    impl SequenceSource<32> for Source {
        type Error = &'static str;

        fn next(&mut self, _permit: &mut SourcePermit<'_>) -> Result<Option<[u8; 32]>, Self::Error> {
            let word = self.words.get(self.position).copied();
            self.position += 1;
            Ok(word)
        }
    }

    fn limits() -> StreamLimits {
        StreamLimits {
            instance: byte_map_limits(),
            producer_work: 1_000_000,
            hash_work: 1_000_000,
            storage_work: 1_000_000,
            io_bytes: 2_000_000,
            retained_storage_bytes: 2_000_000,
        }
    }

    fn claim(source: &Source) -> SourceClaim {
        SourceClaim {
            retained_bytes: core::mem::size_of::<Source>() + source.words.capacity() * 32,
            call_work: 1,
            peak_workspace_bytes: 0,
        }
    }

    type SealAttempt = (
        Result<pn_envelope::StoredDoc<NamedSequenceDoc, Snapshot>, pn_envelope::SealError<&'static str, &'static str>>,
        Arc<Calls>,
    );
    type LimitCheck = (fn(&mut StreamLimits, usize), usize);

    fn attempt_limited_at_buffer(fault: Fault, limits: StreamLimits, buffer: usize) -> SealAttempt {
        let calls = Arc::new(Calls::default());
        let mut store = Store {
            fault,
            calls: Arc::clone(&calls),
        };
        let mut source = Source {
            words: sequence_words(2),
            position: 0,
        };
        let claim = claim(&source);
        let result = NamedSequenceDoc::seal_to(&mut source, 2, claim, buffer, &mut store, limits, &Cancel(Arc::clone(&calls)));
        (result, calls)
    }

    fn attempt_limited(fault: Fault, limits: StreamLimits) -> SealAttempt {
        attempt_limited_at_buffer(fault, limits, 7)
    }

    fn attempt(fault: Fault) -> SealAttempt {
        attempt_limited(fault, limits())
    }

    /// ´test:integration:flat-sequence-stored-seal-success´
    #[test]
    fn flat_sequence_stored_seal_success() {
        let (result, calls) = attempt(Fault::None);
        let doc = result.expect("complete frozen seal");
        let expected = sequence_wire("com.example.sequence", &sequence_words(2));
        assert_eq!(doc.len(), u64::try_from(expected.len()).expect("fixture length"));
        assert_eq!(*calls.frozen_bytes.lock().expect("frozen fixture"), expected);
        assert!(!doc.is_empty());
        let resident =
            NamedSequenceDoc::try_new(ExampleCase::Base, sequence_words(2), byte_map_limits()).expect("resident control");
        assert_eq!(doc.name().as_bytes(), resident.name().as_bytes());
        let mut literal = Blake3Hasher::new();
        literal.write(&expected);
        let mut expected_word = literal.finish();
        expected_word[0] ^= 1;
        assert_eq!(*doc.name().as_bytes(), expected_word, "declared recipe changes the word");
        let (again, _) = attempt(Fault::None);
        assert_eq!(*again.expect("independent stream start").name().as_bytes(), expected_word);
        assert_eq!(doc.case(), ExampleCase::Base);
        assert_eq!(doc.stamp(), Version::new(0, 0, 0));
        let lease = doc.bytes();
        drop(doc);
        assert_eq!(lease.len(), u64::try_from(expected.len()).expect("fixture length"));
        assert!(!lease.is_empty());
        assert_eq!(calls.abort.load(Ordering::SeqCst), 0);
        assert!(calls.read.load(Ordering::SeqCst) > 0);
    }

    /// ´test:integration:flat-sequence-frozen-correspondence´
    #[test]
    fn flat_sequence_frozen_correspondence() {
        for fault in [
            Fault::Changed,
            Fault::Truncated,
            Fault::ZeroEarly,
            Fault::OverReported,
            Fault::CancelAfterRead,
            Fault::FailRead,
        ] {
            let (result, calls) = attempt(fault);
            let error = result.expect_err("changed or unreadable snapshot has no name");
            assert_eq!(error.phase, SealPhase::ReadBack);
            assert_eq!(calls.abort.load(Ordering::SeqCst), 0, "freeze consumed staging");
            assert!(match fault {
                Fault::Changed => matches!(error.cause, SealCause::NameMismatch { .. }),
                Fault::Truncated | Fault::ZeroEarly => matches!(error.cause, SealCause::Extent { .. }),
                Fault::OverReported => matches!(error.cause, SealCause::Protocol),
                Fault::CancelAfterRead => matches!(error.cause, SealCause::Cancelled),
                Fault::FailRead => matches!(error.cause, SealCause::Store("read")),
                _ => false,
            });
        }
    }

    /// ´test:integration:flat-sequence-stored-delivery-refusal´
    #[test]
    fn flat_sequence_stored_delivery_refusal() {
        let (result, calls) = attempt(Fault::FailAppend);
        let error = result.expect_err("failed append has no name");
        assert_eq!(error.phase, SealPhase::Emission);
        assert!(matches!(error.cause, SealCause::Store("append")));
        assert_eq!(calls.abort.load(Ordering::SeqCst), 1);
        let (result, calls) = attempt(Fault::FailAppendAndAbort);
        let error = result.expect_err("failed append and cleanup accept no name");
        assert_eq!(error.phase, SealPhase::Emission);
        assert!(matches!(error.cause, SealCause::Store("append")));
        assert_eq!(error.cleanup, Some("abort"));
        assert!(
            calls.cancelled.load(Ordering::SeqCst),
            "append set cancellation before refusing"
        );
        assert_eq!(calls.abort.load(Ordering::SeqCst), 1);
        let (result, calls) = attempt(Fault::FailFreeze);
        let error = result.expect_err("failed freeze has no name");
        assert_eq!(error.phase, SealPhase::Freeze);
        assert!(matches!(error.cause, SealCause::Store("freeze")));
        assert_eq!(calls.abort.load(Ordering::SeqCst), 0);
    }

    /// ´test:integration:flat-sequence-stored-admission-thresholds´
    #[test]
    fn flat_sequence_stored_admission_thresholds() {
        let (baseline, calls) = attempt(Fault::None);
        let extent = usize::try_from(baseline.expect("baseline").len()).expect("fixture extent");
        let append_calls = calls.append.load(Ordering::SeqCst);
        let read_calls = extent.div_ceil(7);
        let storage_work = 6 + append_calls + extent + read_calls + extent;
        let (small_result, small_calls) = attempt_limited_at_buffer(Fault::None, limits(), 1);
        let small_doc = small_result.expect("two words seal with one-byte transfers");
        assert_eq!(small_doc.len(), u64::try_from(extent).expect("fixture extent"));
        assert_eq!(
            *small_calls.frozen_bytes.lock().expect("frozen fixture"),
            sequence_wire("com.example.sequence", &sequence_words(2))
        );
        let resident = NamedSequenceDoc::try_new(ExampleCase::Base, sequence_words(2), byte_map_limits())
            .expect("resident one-byte transfer control");
        assert_eq!(small_doc.name().as_bytes(), resident.name().as_bytes());
        let small_appends = small_calls.append.load(Ordering::SeqCst);
        assert_eq!(small_appends, extent, "each encoded byte is one storage append");
        let small_storage_work = 6 + small_appends + extent + extent + extent;
        let mut small_exact = limits();
        small_exact.storage_work = small_storage_work;
        assert!(attempt_limited_at_buffer(Fault::None, small_exact, 1).0.is_ok());
        small_exact.storage_work -= 1;
        let (small_refusal, small_calls) = attempt_limited_at_buffer(Fault::None, small_exact, 1);
        let small_error = small_refusal.expect_err("one below one-byte storage plan");
        assert_eq!(small_error.phase, SealPhase::Admission);
        assert!(matches!(small_error.cause, SealCause::Resource(ResourceFailure::Limit)));
        assert_eq!(small_calls.begin.load(Ordering::SeqCst), 0);
        let checks: [LimitCheck; 11] = [
            (|limits, value| limits.instance.output_bytes = value, extent),
            (|limits, value| limits.instance.codec.bytes = value, extent),
            (|limits, value| limits.instance.codec.items = value, 12),
            (|limits, value| limits.instance.depth = value, 3),
            (|limits, value| limits.instance.codec.depth = value, 3),
            (|limits, value| limits.instance.codec.scratch = value, 3),
            (|limits, value| limits.instance.codec.work = value, extent + 12 + 14),
            (|limits, value| limits.instance.validation_work = value, 99),
            (|limits, value| limits.hash_work = value, 2 * (3 * extent + 5)),
            (|limits, value| limits.producer_work = value, 3),
            (|limits, value| limits.storage_work = value, storage_work),
        ];
        for (set, exact) in checks {
            let mut allowed = limits();
            set(&mut allowed, exact);
            assert!(attempt_limited(Fault::None, allowed).0.is_ok(), "exact threshold {exact}");
            set(&mut allowed, exact - 1);
            let (result, calls) = attempt_limited(Fault::None, allowed);
            let error = result.expect_err("one below must refuse");
            assert_eq!(error.phase, SealPhase::Admission);
            assert!(matches!(error.cause, SealCause::Resource(ResourceFailure::Limit)));
            assert_eq!(calls.begin.load(Ordering::SeqCst), 0, "admission precedes begin");
        }
        let extra: [LimitCheck; 2] = [
            (|limits: &mut StreamLimits, value| limits.io_bytes = value, 2 * extent),
            (
                |limits: &mut StreamLimits, value| limits.retained_storage_bytes = value,
                2 * extent,
            ),
        ];
        for (set, exact) in extra {
            let mut allowed = limits();
            set(&mut allowed, exact);
            assert!(attempt_limited(Fault::None, allowed).0.is_ok());
            set(&mut allowed, exact - 1);
            let (result, calls) = attempt_limited(Fault::None, allowed);
            assert!(matches!(
                result.expect_err("one below").cause,
                SealCause::Resource(ResourceFailure::Limit)
            ));
            assert_eq!(calls.begin.load(Ordering::SeqCst), 0);
        }
        for set in [
            (|limits: &mut StreamLimits, value| limits.instance.typed_bytes = value) as fn(&mut StreamLimits, usize),
            (|limits: &mut StreamLimits, value| limits.instance.scratch_bytes = value) as fn(&mut StreamLimits, usize),
        ] {
            let mut low = 0;
            let mut high = 8_388_608;
            while low < high {
                let middle = low + (high - low) / 2;
                let mut candidate = limits();
                set(&mut candidate, middle);
                if attempt_limited(Fault::None, candidate).0.is_ok() {
                    high = middle;
                } else {
                    low = middle + 1;
                }
            }
            assert!(low > 0);
            let mut exact = limits();
            set(&mut exact, low);
            assert!(
                attempt_limited(Fault::None, exact).0.is_ok(),
                "minimum retained or scratch ceiling"
            );
            set(&mut exact, low - 1);
            let (result, calls) = attempt_limited(Fault::None, exact);
            assert_eq!(result.expect_err("one below memory threshold").phase, SealPhase::Admission);
            assert_eq!(calls.begin.load(Ordering::SeqCst), 0);
        }
    }

    /// ´test:integration:flat-sequence-stored-empty-and-small-buffer´
    #[test]
    fn flat_sequence_stored_empty_and_small_buffer() {
        for buffer in [1, 7] {
            let calls = Arc::new(Calls::default());
            let mut store = Store {
                fault: Fault::None,
                calls: Arc::clone(&calls),
            };
            let mut source = Source {
                words: Vec::new(),
                position: 0,
            };
            let source_claim = claim(&source);
            let doc = NamedReferenceSequenceDoc::seal_to(
                &mut source,
                0,
                source_claim,
                buffer,
                &mut store,
                limits(),
                &Cancel(Arc::clone(&calls)),
            )
            .expect("empty allowed sequence needs one end probe");
            let resident =
                NamedReferenceSequenceDoc::try_new(ExampleCase::Base, vec![], byte_map_limits()).expect("resident empty");
            assert_eq!(doc.name().as_bytes(), resident.name().as_bytes());
            assert_eq!(
                doc.len(),
                u64::try_from(resident.bytes().as_ref().len()).expect("fixture extent")
            );
            assert_eq!(source.position, 1);
            assert_eq!(calls.abort.load(Ordering::SeqCst), 0);
        }
        let calls = Arc::new(Calls::default());
        let mut store = Store {
            fault: Fault::None,
            calls: Arc::clone(&calls),
        };
        let mut source = Source {
            words: sequence_words(1),
            position: 0,
        };
        let source_claim = self::claim(&source);
        let error = NamedSequenceDoc::seal_to(
            &mut source,
            0,
            source_claim,
            7,
            &mut store,
            limits(),
            &Cancel(Arc::clone(&calls)),
        )
        .expect_err("nonempty zero count refuses before begin");
        assert_eq!(error.phase, SealPhase::Admission);
        assert!(matches!(
            error.cause,
            SealCause::Shape(FieldError::Rows(RowCause {
                field: 0,
                row: 0,
                cell: None,
                offset: None,
                kind: ShapeKind::Empty,
            }))
        ));
        assert_eq!(source.position, 0);
        assert_eq!(calls.begin.load(Ordering::SeqCst), 0);
    }

    #[derive(Debug)]
    struct CancelAfterFirst {
        calls: Arc<Calls>,
        pulls: usize,
    }

    impl SequenceSource<32> for CancelAfterFirst {
        type Error = &'static str;

        fn next(&mut self, _permit: &mut SourcePermit<'_>) -> Result<Option<[u8; 32]>, Self::Error> {
            self.pulls += 1;
            self.calls.cancelled.store(true, Ordering::SeqCst);
            Ok(Some([1; 32]))
        }
    }

    /// ´test:integration:flat-sequence-stored-cancellation´
    #[test]
    fn flat_sequence_stored_cancellation() {
        let calls = Arc::new(Calls::default());
        calls.cancelled.store(true, Ordering::SeqCst);
        let mut store = Store {
            fault: Fault::None,
            calls: Arc::clone(&calls),
        };
        let mut source = CancelAfterFirst {
            calls: Arc::clone(&calls),
            pulls: 0,
        };
        let claim = SourceClaim {
            retained_bytes: core::mem::size_of::<CancelAfterFirst>(),
            call_work: 1,
            peak_workspace_bytes: 0,
        };
        let error = NamedSequenceDoc::seal_to(&mut source, 1, claim, 7, &mut store, limits(), &Cancel(Arc::clone(&calls)))
            .expect_err("early cancellation");
        assert_eq!(error.phase, SealPhase::Admission);
        assert!(matches!(error.cause, SealCause::Cancelled));
        assert_eq!(calls.begin.load(Ordering::SeqCst), 0);
        assert_eq!(source.pulls, 0);
        calls.cancelled.store(false, Ordering::SeqCst);
        let error = NamedSequenceDoc::seal_to(&mut source, 1, claim, 7, &mut store, limits(), &Cancel(Arc::clone(&calls)))
            .expect_err("cancel during source call");
        assert_eq!(error.phase, SealPhase::Pull { index: 0 });
        assert!(matches!(error.cause, SealCause::Cancelled));
        assert_eq!(calls.abort.load(Ordering::SeqCst), 1);
        assert_eq!(source.pulls, 1);
        ZERO_WORK_WRITES.store(0, Ordering::SeqCst);
        let calls = Arc::new(Calls::default());
        let mut store = Store {
            fault: Fault::CancelInAppend,
            calls: Arc::clone(&calls),
        };
        let mut source = Source {
            words: sequence_words(1),
            position: 0,
        };
        let source_claim = self::claim(&source);
        let error = ZeroWorkSequenceDoc::seal_to(
            &mut source,
            1,
            source_claim,
            7,
            &mut store,
            limits(),
            &Cancel(Arc::clone(&calls)),
        )
        .expect_err("zero-work append cancellation has no name");
        assert_eq!(error.phase, SealPhase::Emission);
        assert!(matches!(error.cause, SealCause::Cancelled));
        assert_eq!(calls.abort.load(Ordering::SeqCst), 1);
        assert!(calls.frozen_bytes.lock().expect("frozen fixture").is_empty());
        assert_eq!(
            ZERO_WORK_WRITES.load(Ordering::SeqCst),
            0,
            "cancellation precedes the zero-work hash write"
        );
    }

    #[cfg(debug_assertions)]
    struct SpanCapture(
        Arc<std::sync::Mutex<Vec<String>>>,
        AtomicU64,
        std::sync::Mutex<std::collections::BTreeMap<u64, String>>,
        std::sync::Mutex<Vec<String>>,
    );

    #[cfg(debug_assertions)]
    struct SpanFields(Vec<String>);

    #[cfg(debug_assertions)]
    impl tracing::field::Visit for SpanFields {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            self.0.push(format!("{}={value:?}", field.name()));
        }

        fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
            self.0.push(format!("{}={value}", field.name()));
        }
    }

    #[cfg(debug_assertions)]
    impl tracing::Subscriber for SpanCapture {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }

        fn register_callsite(&self, _: &'static tracing::Metadata<'static>) -> tracing::subscriber::Interest {
            tracing::subscriber::Interest::always()
        }

        fn new_span(&self, attrs: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            let mut fields = SpanFields(Vec::new());
            attrs.record(&mut fields);
            let id = self.1.fetch_add(1, Ordering::SeqCst) + 1;
            if let Some(item) = fields.0.iter().find_map(|field| field.strip_prefix("source_item=")) {
                self.2.lock().expect("span items").insert(id, item.to_owned());
            }
            self.0
                .lock()
                .expect("span capture")
                .push(format!("span {}", fields.0.join(" ")));
            tracing::span::Id::from_u64(id)
        }

        fn record(&self, id: &tracing::span::Id, values: &tracing::span::Record<'_>) {
            let mut fields = SpanFields(Vec::new());
            values.record(&mut fields);
            let item = self
                .2
                .lock()
                .expect("span items")
                .get(&id.into_u64())
                .cloned()
                .unwrap_or_default();
            self.0
                .lock()
                .expect("record capture")
                .push(format!("record {item} {}", fields.0.join(" ")));
        }
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn enter(&self, id: &tracing::span::Id) {
            if let Some(item) = self.2.lock().expect("span items").get(&id.into_u64()).cloned() {
                self.3.lock().expect("active spans").push(item);
            }
        }
        fn exit(&self, _: &tracing::span::Id) {
            self.3.lock().expect("active spans").pop();
        }

        fn event(&self, event: &tracing::Event<'_>) {
            let mut fields = SpanFields(Vec::new());
            event.record(&mut fields);
            let item = self.3.lock().expect("active spans").last().cloned().unwrap_or_default();
            self.0
                .lock()
                .expect("event capture")
                .push(format!("event {item} {}", fields.0.join(" ")));
        }
    }

    /// ´test:integration:flat-sequence-stored-observation´
    #[cfg(debug_assertions)]
    #[test]
    fn flat_sequence_stored_observation() {
        if std::env::var_os("PN_SEQUENCE_SEAL_OBSERVATION_CHILD").is_none() {
            let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
                .args([
                    "--exact",
                    "sequence_seal_controls::flat_sequence_stored_observation",
                    "--nocapture",
                ])
                .env("PN_SEQUENCE_SEAL_OBSERVATION_CHILD", "1")
                .output()
                .expect("isolated seal observation child");
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
            return;
        }
        let captured = Arc::new(std::sync::Mutex::new(Vec::new()));
        tracing::subscriber::with_default(
            SpanCapture(
                Arc::clone(&captured),
                AtomicU64::new(0),
                std::sync::Mutex::new(std::collections::BTreeMap::new()),
                std::sync::Mutex::new(Vec::new()),
            ),
            || {
                let (result, calls) = attempt(Fault::None);
                let doc = result.expect("observed seal");
                let reads = calls.read.load(Ordering::SeqCst);
                let _ = doc.name();
                let _ = doc.case();
                let _ = doc.stamp();
                let lease = doc.bytes();
                let _ = lease.len();
                let _ = lease.is_empty();
                assert_eq!(
                    calls.read.load(Ordering::SeqCst),
                    reads,
                    "observation and metadata do no storage I/O"
                );
                let _ = attempt(Fault::FailAppend).0.expect_err("observed store refusal");
                let resident = NamedSequenceDoc::try_new(ExampleCase::Base, sequence_words(2), byte_map_limits())
                    .expect("observed resident document");
                drop(resident.bytes());
                let first = resident.name().as_bytes();
                assert_eq!(resident.name().as_bytes(), first, "repeat demand retains the name");
                let calls = Arc::new(Calls::default());
                let mut store = Store {
                    fault: Fault::None,
                    calls: Arc::clone(&calls),
                };
                let request = StorageRequest {
                    max_extent: 8,
                    transfer_buffer_bytes: 2,
                };
                let reservation = StorageReservation::prepare(&store, request, &limits()).expect("observed quote");
                let _ = reservation.request();
                let _ = reservation.quote();
                let cancel = Cancel(calls);
                let mut stage = reservation.admit(&mut store, &cancel).expect("observed admission");
                stage.append_all(&[1, 2]).expect("observed append");
                stage.abort().expect("observed abort");
            },
        );
        let records = captured.lock().expect("captured records").join("\n");
        assert_seal_span_records(&records);
    }

    #[cfg(debug_assertions)]
    fn assert_seal_span_records(records: &str) {
        let span_has = |item: &str, field: &str| {
            records.lines().any(|line| {
                line.starts_with("span ")
                    && line.split_whitespace().any(|part| part == format!("source_item={item}"))
                    && line.contains(field)
            })
        };
        assert!(span_has("NamedSequenceDoc::seal_to", "source=Source"));
        assert!(span_has("NamedSequenceDoc::seal_to", "claim=SourceClaim"));
        assert!(span_has("NamedSequenceDoc::seal_to", "store=Store"));
        assert!(span_has("NamedSequenceDoc::seal_to", "cancel=Cancel"));
        assert!(span_has("StorageReservation::prepare", "request=StorageRequest"));
        assert!(span_has("StorageReservation::prepare", "limits="));
        assert!(records.contains("event StorageReservation::prepare return=StorageReservation"));
        assert!(span_has("StorageAdmission::request", "self=StorageAdmission"));
        assert!(records.contains("event StorageAdmission::request return=StorageRequest"));
        assert!(span_has("StorageReservation::request", "self=StorageReservation"));
        assert!(records.contains("event StorageReservation::request return=StorageRequest"));
        assert!(span_has("StorageReservation::quote", "self=StorageReservation"));
        assert!(records.contains("event StorageReservation::quote return=StorageQuote"));
        assert!(span_has("StorageReservation::admit", "self=StorageReservation"));
        assert!(span_has("StorageReservation::admit", "cancel=Cancel"));
        assert!(span_has("StorageReservation::admit", "store_role=transaction_adapter"));
        assert!(records.contains("event StorageReservation::admit return=PrivateStage"));
        assert!(span_has("PrivateStage::append_all", "self=PrivateStage"));
        assert!(span_has("PrivateStage::append_all", "bytes="));
        assert!(records.contains("event PrivateStage::append_all return=()"));
        assert!(span_has("PrivateStage::abort", "self=PrivateStage"));
        assert!(records.contains("event PrivateStage::abort return=()"));
        assert!(span_has("NamedSequenceDoc::bytes", "self=NamedSequenceDoc"));
        assert!(records.contains("event NamedSequenceDoc::bytes return=ByteLease"));
        assert_eq!(
            records
                .lines()
                .filter(|line| line.starts_with("span ") && line.contains("source_item=NameCell::get_or_init"))
                .count(),
            2,
            "both resident name demands are observed"
        );
        assert_eq!(
            records
                .lines()
                .filter(|line| line.starts_with("span ") && line.contains("source_item=NamedSequenceDoc::bytes"))
                .count(),
            2,
            "repeat name demand performs no additional byte publication"
        );
        assert!(
            span_has("NamedSequenceDoc::name", "self=NamedSequenceDoc")
                && records.contains("event NamedSequenceDoc::name return=Name")
        );
        assert!(
            records.contains("error=SealError") && records.contains("append"),
            "concrete store refusal recorded: {records}"
        );
    }
}
#[envelope(owner = "ENVELOPE", namespace = ReferenceSequenceNamespace, major = 0, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = CASES, schemas = REFERENCE_SEQUENCE_SCHEMAS, case_type = ExampleCase, operation = ExampleOperation, assignment = reference_sequence_assignment, evidence = EVIDENCE)]
struct ReferenceSequenceDoc {
    #[field(body, sequence(cell = reference, order = ascending_bytes, distinct = true, nonempty = false, rule = "rule:xchg:document-sequences"))]
    words: Vec<[u8; 32]>,
}
#[cfg(feature = "naming")]
struct NamedReferenceSequenceNamespace;
#[cfg(feature = "naming")]
impl Namespace for NamedReferenceSequenceNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> =
        NamespaceLiteral::checked("com.example.reference-sequence");
}
#[cfg(feature = "naming")]
struct ReferenceSequenceNameRole;
#[cfg(feature = "naming")]
impl pn_envelope::NameRole for ReferenceSequenceNameRole {}
#[cfg(feature = "naming")]
impl pn_envelope::DeclaredNameRole for ReferenceSequenceNameRole {
    type Recipe = ReferenceSequenceRecipe;
}
#[cfg(feature = "naming")]
struct ReferenceSequenceRecipe;
#[cfg(feature = "naming")]
impl pn_document::NameRecipe for ReferenceSequenceRecipe {
    type State = TestBlakeState;
    const ID: &'static str = "test:envelope:reference-sequence/v0";
    const WORK_PER_BYTE: usize = 2;
    const FIXED_WORK: usize = 1;
    const AUXILIARY_BYTES: usize = 4096;
    fn start() -> Self::State {
        TestBlakeState {
            backend: Blake3Hasher::new(),
            flip_first_bit: false,
        }
    }
}
#[cfg(feature = "naming")]
#[envelope(owner = "ENVELOPE", namespace = NamedReferenceSequenceNamespace, major = 0, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = CASES, schemas = REFERENCE_SEQUENCE_SCHEMAS, case_type = ExampleCase, operation = ExampleOperation, assignment = reference_sequence_assignment, evidence = EVIDENCE, name_role = ReferenceSequenceNameRole)]
struct NamedReferenceSequenceDoc {
    #[field(body, sequence(cell = reference, order = ascending_bytes, distinct = true, nonempty = false, rule = "rule:xchg:document-sequences"))]
    words: Vec<[u8; 32]>,
}

fn sequence_words(count: usize) -> Vec<[u8; 32]> {
    (0..count)
        .map(|index| {
            let mut word = [0; 32];
            word[28..].copy_from_slice(&u32::try_from(index).expect("fixture index").to_be_bytes());
            word
        })
        .collect()
}

fn sequence_wire(namespace: &str, words: &[[u8; 32]]) -> Vec<u8> {
    let mut bytes = vec![0xa3, 0x00];
    if namespace.len() < 24 {
        bytes.push(0x60 + u8::try_from(namespace.len()).expect("short namespace"));
    } else {
        bytes.extend_from_slice(&[0x78, u8::try_from(namespace.len()).expect("one-byte namespace")]);
    }
    bytes.extend_from_slice(namespace.as_bytes());
    bytes.extend_from_slice(&[0x01, 0x83, 0x00, 0x00, 0x00, 0x02]);
    match words.len() {
        count @ 0..=23 => bytes.push(0x80 + u8::try_from(count).expect("short count")),
        count @ 24..=255 => bytes.extend_from_slice(&[0x98, u8::try_from(count).expect("one-byte count")]),
        count => {
            bytes.push(0x99);
            bytes.extend_from_slice(&u16::try_from(count).expect("two-byte count").to_be_bytes());
        }
    }
    for word in words {
        bytes.extend_from_slice(&[0x58, 0x20]);
        bytes.extend_from_slice(word);
    }
    bytes
}

/// ´test:integration:flat-sequence-resident-vectors´
#[test]
fn flat_sequence_resident_vectors() {
    std::hint::black_box(ExampleOperation);
    for (count, length) in [(1, 64), (23, 812), (24, 847), (255, 8701), (256, 8736), (1024, 34848)] {
        let words = sequence_words(count);
        let doc = PlainSequenceDoc::try_new(ExampleCase::Base, words.clone(), byte_map_limits()).expect("plain sequence");
        let expected = sequence_wire("com.example.sequence", &words);
        assert_eq!(expected.len(), length);
        assert_eq!(doc.bytes().as_ref(), expected);
        let read = PlainSequenceDoc::read(&expected, byte_map_limits()).expect("read plain sequence");
        assert_eq!(read.words(), &words);
        assert_eq!(read.bytes().as_ref(), expected);
    }
    let empty = ReferenceSequenceDoc::try_new(ExampleCase::Base, vec![], byte_map_limits()).expect("empty reference sequence");
    let expected = sequence_wire("com.example.reference-sequence", &[]);
    assert_eq!(empty.bytes().as_ref(), expected);
    assert_eq!(
        ReferenceSequenceDoc::read(&expected, byte_map_limits())
            .expect("read empty references")
            .words(),
        &[] as &[[u8; 32]]
    );
    let words = sequence_words(2);
    let references =
        ReferenceSequenceDoc::try_new(ExampleCase::Base, words.clone(), byte_map_limits()).expect("reference sequence");
    let expected = sequence_wire("com.example.reference-sequence", &words);
    assert_eq!(references.bytes().as_ref(), expected);
    assert_eq!(
        ReferenceSequenceDoc::read(&expected, byte_map_limits())
            .expect("read references")
            .words(),
        &words
    );
}

/// ´test:integration:flat-sequence-order-refusals´
#[test]
fn flat_sequence_order_refusals() {
    use pn_document::{FieldError, ShapeKind};
    assert!(
        matches!(PlainSequenceDoc::try_new(ExampleCase::Base, vec![], byte_map_limits()),
        Err(pn_envelope::DeclaredConstructError::Fields(FieldError::Rows(cause))) if cause.kind == ShapeKind::Empty)
    );
    for (words, row) in [
        (vec![[1; 32], [1; 32]], 1),
        (vec![[2; 32], [1; 32]], 1),
        (vec![[1; 32], [3; 32], [2; 32]], 2),
        (vec![[1; 32], [2; 32], [2; 32]], 2),
    ] {
        assert!(
            matches!(PlainSequenceDoc::try_new(ExampleCase::Base, words.clone(), byte_map_limits()),
            Err(pn_envelope::DeclaredConstructError::Fields(FieldError::Rows(cause)))
                if (cause.row, cause.cell, cause.kind) == (row, Some(0), ShapeKind::Order))
        );
        let bytes = sequence_wire("com.example.sequence", &words);
        assert!(matches!(PlainSequenceDoc::read(&bytes, byte_map_limits()),
            Err(pn_envelope::DeclaredReadError::Fields(FieldError::Rows(cause)))
                if (cause.row, cause.cell, cause.kind) == (row, Some(0), ShapeKind::Order)));
        assert!(
            matches!(ReferenceSequenceDoc::try_new(ExampleCase::Base, words.clone(), byte_map_limits()),
            Err(pn_envelope::DeclaredConstructError::Fields(FieldError::Rows(cause)))
                if (cause.row, cause.cell, cause.kind) == (row, Some(0), ShapeKind::Order))
        );
        let bytes = sequence_wire("com.example.reference-sequence", &words);
        assert!(matches!(ReferenceSequenceDoc::read(&bytes, byte_map_limits()),
            Err(pn_envelope::DeclaredReadError::Fields(FieldError::Rows(cause)))
                if (cause.row, cause.cell, cause.kind) == (row, Some(0), ShapeKind::Order)));
    }
    let empty = sequence_wire("com.example.sequence", &[]);
    assert!(matches!(PlainSequenceDoc::read(&empty, byte_map_limits()),
        Err(pn_envelope::DeclaredReadError::Fields(FieldError::Rows(cause))) if cause.kind == ShapeKind::Empty));
}

/// ´test:integration:flat-sequence-canonical-shape-and-patch´
#[test]
fn flat_sequence_canonical_shape_and_patch() {
    use pn_document::{FieldError, ShapeKind};
    let words = sequence_words(1);
    let valid = sequence_wire("com.example.sequence", &words);
    let head = valid.len() - 35;
    let mut type_fault = valid.clone();
    type_fault[head + 1] = 0x78;
    assert!(matches!(PlainSequenceDoc::read(&type_fault, byte_map_limits()),
        Err(pn_envelope::DeclaredReadError::Fields(FieldError::Rows(cause)))
            if (cause.row, cause.cell, cause.kind) == (0, Some(0), ShapeKind::Type)));
    let mut width_fault = valid.clone();
    width_fault[head + 2] = 31;
    width_fault.pop();
    assert!(matches!(PlainSequenceDoc::read(&width_fault, byte_map_limits()),
        Err(pn_envelope::DeclaredReadError::Fields(FieldError::Rows(cause)))
            if (cause.row, cause.cell, cause.kind) == (0, Some(0), ShapeKind::ByteWidth)));
    let words = sequence_words(3);
    let mut last_width_fault = sequence_wire("com.example.sequence", &words);
    let last = last_width_fault.len() - 34;
    last_width_fault[last + 1] = 31;
    last_width_fault.pop();
    assert!(matches!(PlainSequenceDoc::read(&last_width_fault, byte_map_limits()),
        Err(pn_envelope::DeclaredReadError::Fields(FieldError::Rows(cause)))
            if (cause.row, cause.cell, cause.kind) == (2, Some(0), ShapeKind::ByteWidth)));
    let mut patch_and_width = width_fault.clone();
    patch_and_width[head - 2] = 1;
    assert!(matches!(PlainSequenceDoc::read(&patch_and_width, byte_map_limits()),
        Err(pn_envelope::DeclaredReadError::Fields(FieldError::Rows(cause))) if cause.kind == ShapeKind::ByteWidth));
    let mut overlong = valid.clone();
    overlong.splice(head..=head, [0x98, 1]);
    assert!(matches!(
        PlainSequenceDoc::read(&overlong, byte_map_limits()),
        Err(pn_envelope::DeclaredReadError::Canonical(_))
    ));
    let mut trailing = valid.clone();
    trailing.push(0);
    assert!(matches!(
        PlainSequenceDoc::read(&trailing, byte_map_limits()),
        Err(pn_envelope::DeclaredReadError::Canonical(_))
    ));
}

/// ´test:integration:flat-sequence-resident-budgets´
#[test]
fn flat_sequence_resident_budgets() {
    let words = sequence_words(1);
    let mut at = byte_map_limits();
    at.validation_work = 1;
    assert!(PlainSequenceDoc::try_new(ExampleCase::Base, words.clone(), at).is_ok());
    at.validation_work = 0;
    assert!(matches!(
        PlainSequenceDoc::try_new(ExampleCase::Base, words.clone(), at),
        Err(pn_envelope::DeclaredConstructError::Resource(ResourceFailure::Limit))
    ));
    let bytes = sequence_wire("com.example.sequence", &words);
    let mut at = byte_map_limits();
    at.validation_work = 236;
    assert!(PlainSequenceDoc::read(&bytes, at).is_ok());
    at.validation_work = 235;
    assert!(matches!(
        PlainSequenceDoc::read(&bytes, at),
        Err(pn_envelope::DeclaredReadError::Resource(ResourceFailure::Limit))
    ));
    let make_spare = || {
        let mut spare = Vec::with_capacity(8);
        spare.extend_from_slice(&words);
        spare
    };
    let retained = make_spare().capacity() * 32;
    let mut at = byte_map_limits();
    at.typed_bytes =
        std::mem::size_of::<__plain_sequence_doc_accounting_layout>() + pn_document::__private::shared_owner_size() + retained;
    assert!(PlainSequenceDoc::try_new(ExampleCase::Base, make_spare(), at).is_ok());
    at.typed_bytes -= 1;
    assert!(matches!(
        PlainSequenceDoc::try_new(ExampleCase::Base, make_spare(), at),
        Err(pn_envelope::DeclaredConstructError::Resource(ResourceFailure::Limit))
    ));
}

/// ´test:integration:flat-sequence-fixed-evidence´
#[cfg(debug_assertions)]
#[test]
fn flat_sequence_fixed_evidence() {
    use pn_document::__private::{BindingSpec, FieldKind, FieldPlace, FieldSpec, SequenceSpec};
    static MISMATCHED_KIND: SequenceSpec = SequenceSpec {
        cell: FieldKind::Reference,
        wire_cell: __plain_sequence_doc_wire::WIRE_CELL,
        ascending: true,
        distinct: true,
        nonempty: true,
        rule: "rule:xchg:document-sequences",
    };
    static KIND_FIELDS: [FieldSpec; 1] = [FieldSpec {
        place: FieldPlace::WholeBody,
        kind: FieldKind::Sequence(&MISMATCHED_KIND),
    }];
    static BAD_PLACE: SequenceSpec = SequenceSpec {
        cell: FieldKind::Bytes { width: 32 },
        wire_cell: FieldKind::Bytes { width: 32 },
        ascending: true,
        distinct: true,
        nonempty: true,
        rule: "rule:xchg:document-sequences",
    };
    static PLACE_FIELDS: [FieldSpec; 1] = [FieldSpec {
        place: FieldPlace::Body(0),
        kind: FieldKind::Sequence(&BAD_PLACE),
    }];
    static BAD_RULE: SequenceSpec = SequenceSpec {
        cell: FieldKind::Bytes { width: 32 },
        wire_cell: FieldKind::Bytes { width: 32 },
        ascending: true,
        distinct: true,
        nonempty: true,
        rule: "rule:xchg:wrong-sequence-rule",
    };
    static RULE_FIELDS: [FieldSpec; 1] = [FieldSpec {
        place: FieldPlace::WholeBody,
        kind: FieldKind::Sequence(&BAD_RULE),
    }];
    if std::env::var_os("PN_SEQUENCE_EVIDENCE_CHILD").is_none() {
        let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
            .args(["--exact", "flat_sequence_fixed_evidence", "--nocapture"])
            .env("PN_SEQUENCE_EVIDENCE_CHILD", "1")
            .output()
            .expect("isolated sequence evidence child");
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        return;
    }
    let binding = &__plain_sequence_doc_wire::BINDING;
    let profile = <__plain_sequence_doc_wire::Body<'static> as pn_cbor_serde::CodecProfile>::PROFILE;
    let schema = plain_sequence_schema().expect("plain schema");
    let inspect = |spec: &BindingSpec, provider: &Schema| {
        pn_document::__private::inspect_envelope_binding(spec, &profile, provider, &EVIDENCE, "com.example.sequence", 0, 0)
    };
    assert!(inspect(binding, schema).is_ok());
    for fields in [&KIND_FIELDS[..], &PLACE_FIELDS[..], &RULE_FIELDS[..]] {
        let changed = BindingSpec {
            fields,
            rules: binding.rules,
            repr: binding.repr,
        };
        assert!(inspect(&changed, schema).is_err());
    }
    let source = "; @pn-envelope 1\n; @pn-namespace \"com.example.sequence\"\n; @pn-version 0 0 0\n; @pn-instance-rule rule:xchg:document-sequences\nroot = {0 => \"com.example.sequence\", 1 => [0, 0, uint], 2 => [+ word]}\nword = bstr .size 32\n";
    let occurrence = sequence_schema(&source.replace("[+ word]", "[* word]"));
    assert!(inspect(binding, &occurrence).is_err());
    let width = sequence_schema(&source.replace(".size 32", ".size 31"));
    assert!(inspect(binding, &width).is_err());
    let captured = MembershipCapture(Arc::new(Mutex::new(Vec::new())));
    let observed = captured.0.clone();
    tracing::subscriber::with_default(captured, || {
        let words = sequence_words(2);
        let doc = PlainSequenceDoc::try_new(ExampleCase::Base, words, byte_map_limits()).expect("construct with evidence");
        PlainSequenceDoc::read(doc.bytes().as_ref(), byte_map_limits()).expect("read with evidence");
    });
    let events = observed.lock().expect("sequence membership capture");
    assert_eq!(events.len(), 2);
    assert!(
        events
            .iter()
            .all(|fields| fields.get("outcome").is_some_and(|outcome| outcome == "accepted"))
    );
    assert_sequence_span_parameter_names();
}

/// ´test:integration:flat-sequence-descriptor-kind-assertion-mutant´
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "inv:xchg:schema-description")]
fn flat_sequence_descriptor_kind_assertion_mutant() {
    use pn_document::__private::{BindingSpec, FieldKind, FieldPlace, FieldSpec, SequenceSpec};
    static MISMATCHED: SequenceSpec = SequenceSpec {
        cell: FieldKind::Reference,
        wire_cell: __plain_sequence_doc_wire::WIRE_CELL,
        ascending: true,
        distinct: true,
        nonempty: true,
        rule: "rule:xchg:document-sequences",
    };
    static FIELDS: [FieldSpec; 1] = [FieldSpec {
        place: FieldPlace::WholeBody,
        kind: FieldKind::Sequence(&MISMATCHED),
    }];
    let original = &__plain_sequence_doc_wire::BINDING;
    let binding = BindingSpec {
        fields: &FIELDS,
        rules: original.rules,
        repr: original.repr,
    };
    let operation = ExampleOperation;
    let spec = pn_envelope::__private::EnvelopeEvidenceSpec {
        binding: &binding,
        profile: <__plain_sequence_doc_wire::Body<'static> as pn_cbor_serde::CodecProfile>::PROFILE,
        namespace: SequenceNamespace::LABEL.expect("namespace"),
        major: 0,
        stamp_relation: pn_envelope::StampRelation::InitialReleasePair,
        case: &CASES[0],
        operation: &operation,
        schemas: PLAIN_SEQUENCE_SCHEMAS,
        assignment: plain_sequence_assignment,
        limits: &EVIDENCE,
    };
    let cell = pn_envelope::__private::EnvelopeEvidenceCell::new();
    pn_envelope::__private::assert_envelope_evidence(&cell, &spec);
}

#[cfg(feature = "naming")]
struct NativeReferenceRole;
#[cfg(feature = "naming")]
impl pn_document::NameRole for NativeReferenceRole {}

/// ´test:integration:flat-sequence-native-name-reference-word´
#[cfg(feature = "naming")]
#[test]
fn flat_sequence_native_name_reference_word() {
    // The native cross-check computes this word from its retained preimage.
    let decode = |hex: &str| {
        assert_eq!(hex.len() % 2, 0);
        hex.as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).expect("hex pair"), 16).expect("hex byte"))
            .collect::<Vec<_>>()
    };
    let mut fields = include_str!("../../document/tests/native-reference-word.hex")
        .lines()
        .filter(|line| !line.starts_with('#'));
    let preimage = decode(fields.next().expect("preimage hex"));
    let word: [u8; 32] = decode(fields.next().expect("name hex")).try_into().expect("32-byte word");
    assert!(fields.next().is_none());
    assert_eq!(preimage, [0x43]);
    let subject_name = pn_document::Name::<NativeReferenceRole>::from_bytes(word);
    assert_eq!(subject_name.as_bytes(), &word);
    let doc = ReferenceSequenceDoc::try_new(ExampleCase::Base, vec![word], byte_map_limits()).expect("name reference");
    let expected = sequence_wire("com.example.reference-sequence", &[word]);
    assert_eq!(doc.bytes().as_ref(), expected);
    assert_eq!(
        ReferenceSequenceDoc::read(&expected, byte_map_limits())
            .expect("read name reference")
            .words(),
        &vec![word]
    );
}

struct AliasedByteMapNamespace;
impl Namespace for AliasedByteMapNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example.byte-map.alias");
}
#[cfg(feature = "naming")]
struct NamedByteMapNamespace;
#[cfg(feature = "naming")]
impl Namespace for NamedByteMapNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example.byte-map.named");
}

#[cfg(debug_assertions)]
fn aliased_byte_map_schema() -> Result<&'static Schema, pn_document::__private::SchemaEvidenceError> {
    static CELL: OnceLock<Schema> = OnceLock::new();
    let _ = CELL.get_or_init(|| variant_byte_map_schema("com.example.byte-map.alias", true, 32, 32));
    CELL.get().ok_or(pn_document::__private::SchemaEvidenceError::Provider)
}
#[cfg(all(debug_assertions, feature = "naming"))]
fn named_byte_map_schema() -> Result<&'static Schema, pn_document::__private::SchemaEvidenceError> {
    static CELL: OnceLock<Schema> = OnceLock::new();
    let _ = CELL.get_or_init(|| variant_byte_map_schema("com.example.byte-map.named", false, 32, 32));
    CELL.get().ok_or(pn_document::__private::SchemaEvidenceError::Provider)
}
#[cfg(debug_assertions)]
fn variant_byte_map_assignment(namespace: &str, schema: &Schema) -> Registry {
    let limits = SchemaLimits {
        source_bytes: 4096,
        output_bytes: 4096,
        allocation_bytes: 4 * 1024 * 1024,
        work: 4096,
        depth: 16,
    };
    let mut source = String::new();
    pn_cddl_serde::write_schema(schema, &mut source, limits).expect("variant printed schema");
    let mut registry = Registry::new();
    registry
        .acquire(
            Coordinate::new(NamespaceLabel::parse(namespace).expect("variant label"), 0, 0),
            Theory::parse(&source).expect("variant theory"),
        )
        .expect("variant assignment");
    registry
}
#[cfg(debug_assertions)]
fn aliased_byte_map_assignment() -> Result<&'static Registry, pn_envelope::AssignmentEvidenceError> {
    static CELL: OnceLock<Registry> = OnceLock::new();
    let _ = CELL.get_or_init(|| {
        variant_byte_map_assignment("com.example.byte-map.alias", aliased_byte_map_schema().expect("alias schema"))
    });
    CELL.get().ok_or(pn_envelope::AssignmentEvidenceError::Unavailable)
}
#[cfg(all(debug_assertions, feature = "naming"))]
fn named_byte_map_assignment() -> Result<&'static Registry, pn_envelope::AssignmentEvidenceError> {
    static CELL: OnceLock<Registry> = OnceLock::new();
    let _ = CELL.get_or_init(|| {
        variant_byte_map_assignment("com.example.byte-map.named", named_byte_map_schema().expect("named schema"))
    });
    CELL.get().ok_or(pn_envelope::AssignmentEvidenceError::Unavailable)
}
#[cfg(debug_assertions)]
const ALIASED_BYTE_MAP_SCHEMAS: &[pn_envelope::CaseEvidence<ExampleCase>] = &[pn_envelope::CaseEvidence {
    case: ExampleCase::Base,
    schema: aliased_byte_map_schema,
}];
#[cfg(all(debug_assertions, feature = "naming"))]
const NAMED_BYTE_MAP_SCHEMAS: &[pn_envelope::CaseEvidence<ExampleCase>] = &[pn_envelope::CaseEvidence {
    case: ExampleCase::Base,
    schema: named_byte_map_schema,
}];

#[envelope(owner = "ENVELOPE", namespace = AliasedByteMapNamespace, major = 0, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = CASES, schemas = ALIASED_BYTE_MAP_SCHEMAS, case_type = ExampleCase, operation = ExampleOperation, assignment = aliased_byte_map_assignment, evidence = EVIDENCE)]
struct AliasedByteMapDoc {
    #[field(body, rows(maps, cells(bytes(width = 32), bytes(width = 32))))]
    entries: Vec<([u8; 32], [u8; 32])>,
}

#[cfg(feature = "naming")]
struct ByteMapNameRole;
#[cfg(feature = "naming")]
impl pn_envelope::NameRole for ByteMapNameRole {}
#[cfg(feature = "naming")]
impl pn_envelope::DeclaredNameRole for ByteMapNameRole {
    type Recipe = ByteMapRecipe;
}
#[cfg(feature = "naming")]
struct ByteMapRecipe;
#[cfg(feature = "naming")]
impl pn_document::NameRecipe for ByteMapRecipe {
    type State = TestBlakeState;
    const ID: &'static str = "test:envelope:byte-map/v0";
    const WORK_PER_BYTE: usize = 2;
    const FIXED_WORK: usize = 1;
    const AUXILIARY_BYTES: usize = 4096;
    fn start() -> Self::State {
        TestBlakeState {
            backend: Blake3Hasher::new(),
            flip_first_bit: false,
        }
    }
}
#[cfg(feature = "naming")]
#[envelope(owner = "ENVELOPE", namespace = NamedByteMapNamespace, major = 0, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = CASES, schemas = NAMED_BYTE_MAP_SCHEMAS, case_type = ExampleCase, operation = ExampleOperation, assignment = named_byte_map_assignment, evidence = EVIDENCE, name_role = ByteMapNameRole)]
struct NamedByteMapDoc {
    #[field(body, rows(maps, cells(bytes(width = 32), bytes(width = 32))))]
    entries: Vec<([u8; 32], [u8; 32])>,
}

macro_rules! width_map_fixture {
    ($module:ident, $namespace:literal, $key:literal, $value:literal) => {
        mod $module {
            use super::*;
            struct Ns;
            impl Namespace for Ns {
                const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked($namespace);
            }
            #[cfg(debug_assertions)]
            fn schema() -> Result<&'static Schema, pn_document::__private::SchemaEvidenceError> {
                static CELL: OnceLock<Schema> = OnceLock::new();
                Ok(CELL.get_or_init(|| variant_byte_map_schema($namespace, false, $key, $value)))
            }
            #[cfg(debug_assertions)]
            fn assignment() -> Result<&'static Registry, pn_envelope::AssignmentEvidenceError> {
                static CELL: OnceLock<Registry> = OnceLock::new();
                Ok(CELL.get_or_init(|| variant_byte_map_assignment($namespace, schema().expect("width schema"))))
            }
            #[cfg(debug_assertions)]
            const SCHEMAS: &[pn_envelope::CaseEvidence<ExampleCase>] = &[pn_envelope::CaseEvidence { case: ExampleCase::Base, schema }];
            #[envelope(owner = "ENVELOPE", namespace = Ns, major = 0, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = CASES, schemas = SCHEMAS, case_type = ExampleCase, operation = ExampleOperation, assignment = assignment, evidence = EVIDENCE)]
            struct Doc {
                #[field(body, rows(maps, cells(bytes(width = $key), bytes(width = $value))))]
                entries: Vec<([u8; $key], [u8; $value])>,
            }
            pub(super) fn check(entries: Vec<([u8; $key], [u8; $value])>) {
                let expected = 8 + if $namespace.len() < 24 { 1 } else { 2 } + $namespace.len()
                    + if entries.len() < 24 { 1 } else { 2 }
                    + entries.len() * ((if $key < 24 { 1 } else if $key < 256 { 2 } else { 3 }) + $key
                        + (if $value < 24 { 1 } else if $value < 256 { 2 } else { 3 }) + $value);
                let limits = byte_map_limits();
                let doc = Doc::try_new(ExampleCase::Base, entries.clone(), limits).expect("width map");
                let bytes = doc.bytes();
                assert_eq!(bytes.as_ref().len(), expected);
                let read = Doc::read(bytes.as_ref(), limits).expect("width map read");
                assert_eq!(read.entries(), &entries);
            }
            pub(super) fn reject_duplicates() {
                let entries = vec![([0; $key], [0; $value]), ([0; $key], [0; $value])];
                let Err(pn_envelope::DeclaredConstructError::Fields(pn_document::FieldError::Rows(cause))) =
                    Doc::try_new(ExampleCase::Base, entries, byte_map_limits()) else { panic!("duplicate key") };
                assert_eq!(cause.kind, pn_document::ShapeKind::Order);
            }
            pub(super) fn typed_storage_boundary() {
                let doc = Doc::try_new(ExampleCase::Base, vec![([0; $key], [0; $value])], byte_map_limits())
                    .expect("one zero-sized pair");
                let bytes = doc.bytes();
                let mut low = 0;
                let mut high = byte_map_limits().typed_bytes;
                while low < high {
                    let middle = low + (high - low) / 2;
                    let mut limits = byte_map_limits();
                    limits.typed_bytes = middle;
                    if Doc::read(bytes.as_ref(), limits).is_ok() { high = middle; } else { low = middle + 1; }
                }
                assert!(low > 0);
                let mut limits = byte_map_limits();
                limits.typed_bytes = low;
                assert!(Doc::read(bytes.as_ref(), limits).is_ok(), "typed storage admitted");
                limits.typed_bytes = low - 1;
                assert!(matches!(Doc::read(bytes.as_ref(), limits), Err(pn_envelope::DeclaredReadError::Resource(ResourceFailure::Limit))));
            }
        }
    };
}
width_map_fixture!(width_1_2, "com.example.byte-map.w12", 1, 2);
width_map_fixture!(width_23_24, "com.example.byte-map.w2324", 23, 24);
width_map_fixture!(width_255_256, "com.example.byte-map.w255256", 255, 256);
width_map_fixture!(width_0_1, "com.example.byte-map.w01", 0, 1);
width_map_fixture!(width_0_0, "com.example.byte-map.w00", 0, 0);

macro_rules! map_local_hygiene_fixture {
    ($module:ident, $namespace:literal, $field:ident) => {
        mod $module {
            use super::*;
            struct Ns;
            impl Namespace for Ns {
                const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked($namespace);
            }
            #[cfg(debug_assertions)]
            fn schema() -> Result<&'static Schema, pn_document::__private::SchemaEvidenceError> {
                static CELL: OnceLock<Schema> = OnceLock::new();
                Ok(CELL.get_or_init(|| variant_byte_map_schema($namespace, false, 32, 32)))
            }
            #[cfg(debug_assertions)]
            fn assignment() -> Result<&'static Registry, pn_envelope::AssignmentEvidenceError> {
                static CELL: OnceLock<Registry> = OnceLock::new();
                Ok(CELL.get_or_init(|| variant_byte_map_assignment($namespace, schema().expect("hygiene schema"))))
            }
            #[cfg(debug_assertions)]
            const SCHEMAS: &[pn_envelope::CaseEvidence<ExampleCase>] = &[pn_envelope::CaseEvidence { case: ExampleCase::Base, schema }];
            #[envelope(owner = "ENVELOPE", namespace = Ns, major = 0, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = CASES, schemas = SCHEMAS, case_type = ExampleCase, operation = ExampleOperation, assignment = assignment, evidence = EVIDENCE)]
            struct Doc {
                #[field(body, rows(maps, cells(bytes(width = 32), bytes(width = 32))))]
                $field: Vec<([u8; 32], [u8; 32])>,
            }
            pub(super) fn check() {
                let entries = byte_map_entries(1);
                let doc = Doc::try_new(ExampleCase::Base, entries.clone(), byte_map_limits()).expect("hygienic map construct");
                let read = Doc::read(doc.bytes().as_ref(), byte_map_limits()).expect("hygienic map read");
                assert_eq!(read.$field(), &entries);
            }
        }
    };
}
map_local_hygiene_fixture!(map_header, "com.example.byte-map.header", header);
map_local_hygiene_fixture!(map_stage, "com.example.byte-map.stage", stage);
map_local_hygiene_fixture!(map_publication, "com.example.byte-map.publication", publication);

/// ´test:integration:byte-map-generated-local-hygiene´
#[test]
fn byte_map_generated_local_hygiene() {
    map_header::check();
    map_stage::check();
    map_publication::check();
}

/// ´test:integration:byte-map-independent-widths´
#[test]
fn byte_map_independent_widths() {
    width_1_2::check(vec![([0; 1], [1; 2]), ([1; 1], [1; 2])]);
    width_23_24::check(vec![([0; 23], [1; 24]), ([1; 23], [1; 24])]);
    width_255_256::check(vec![([0; 255], [1; 256]), ([1; 255], [1; 256])]);
    width_0_1::check(vec![([0; 0], [1; 1])]);
    width_0_0::check(vec![]);
    width_0_0::check(vec![([0; 0], [0; 0])]);
    width_1_2::reject_duplicates();
    width_23_24::reject_duplicates();
    width_255_256::reject_duplicates();
    width_0_1::reject_duplicates();
    width_0_0::reject_duplicates();
    width_1_2::typed_storage_boundary();
    width_23_24::typed_storage_boundary();
    width_255_256::typed_storage_boundary();
    width_0_1::typed_storage_boundary();
    width_0_0::typed_storage_boundary();
}

/// ´test:integration:byte-map-aliased-body-correspondence´
#[test]
fn byte_map_aliased_body_correspondence() {
    #[cfg(debug_assertions)]
    if std::env::var_os("PN_ALIASED_MAP_CHILD").is_none() {
        let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
            .args(["--exact", "byte_map_aliased_body_correspondence", "--nocapture"])
            .env("PN_ALIASED_MAP_CHILD", "1")
            .output()
            .expect("isolated aliased map child");
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        return;
    }
    let entries = byte_map_entries(2);
    let limits = byte_map_limits();
    #[cfg(debug_assertions)]
    let captured = MembershipCapture(Arc::new(Mutex::new(Vec::new())));
    #[cfg(debug_assertions)]
    let observed = captured.0.clone();
    let run = || {
        let doc = AliasedByteMapDoc::try_new(ExampleCase::Base, entries.clone(), limits).expect("aliased map");
        let bytes = doc.bytes();
        let read = AliasedByteMapDoc::read(bytes.as_ref(), limits).expect("aliased map read");
        assert_eq!(read.entries(), &entries);
        #[cfg(debug_assertions)]
        {
            let source = aliased_byte_map_schema().expect("aliased schema").shape().rules_text();
            let syntax = pn_cddl_serde::parse::parse(source).expect("aliased syntax");
            let resolved = pn_cddl_serde::resolve::resolve(syntax).expect("aliased resolution");
            let prepared = pn_document::evaluation::prepare_syntax(resolved).expect("aliased prepared theory");
            let value = pn_cbor_serde::Value::from_canonical_bytes(bytes.as_ref()).expect("aliased canonical value");
            assert!(matches!(
                pn_document::evaluation::judge_map(&value, &prepared),
                pn_document::evaluation::Evaluation::Holds
            ));
        }
    };
    #[cfg(debug_assertions)]
    tracing::subscriber::with_default(captured, run);
    #[cfg(not(debug_assertions))]
    run();
    #[cfg(debug_assertions)]
    {
        let events = observed.lock().expect("aliased membership capture");
        assert_eq!(events.len(), 2);
        assert!(
            events
                .iter()
                .all(|fields| fields.get("outcome").is_some_and(|outcome| outcome == "accepted"))
        );
    }
}

/// ´test:integration:byte-map-naming-order´
#[cfg(feature = "naming")]
#[test]
fn byte_map_naming_order() {
    let limits = byte_map_limits();
    let entries = byte_map_entries(2);
    let first = NamedByteMapDoc::try_new(ExampleCase::Base, entries.clone(), limits).expect("named map");
    let before = *first.name().as_bytes();
    assert_eq!(first.name().as_bytes(), &before);
    let bytes = first.bytes();
    let second = NamedByteMapDoc::try_new(ExampleCase::Base, entries.clone(), limits).expect("second named map");
    let second_bytes = second.bytes();
    assert_eq!(second_bytes.as_ref(), bytes.as_ref());
    assert_eq!(second.name().as_bytes(), &before);
    let read = NamedByteMapDoc::read(bytes.as_ref(), limits).expect("named read");
    assert_eq!(read.name().as_bytes(), &before);
    let mut changed = entries;
    changed[1].1[31] = 1;
    let changed = NamedByteMapDoc::try_new(ExampleCase::Base, changed, limits).expect("changed named map");
    assert_ne!(changed.name().as_bytes(), &before);
}

/// ´test:integration:byte-map-direct-body´
#[test]
fn byte_map_direct_body() {
    for (entries, size) in [(vec![], 30), (vec![([1; 32], [2; 32])], 98)] {
        let doc = ByteMapDoc::try_new(ExampleCase::Base, entries.clone(), limits()).expect("typed map");
        let bytes = doc.bytes();
        assert_eq!(bytes.as_ref().len(), size);
        let read = ByteMapDoc::read(bytes.as_ref(), limits()).expect("borrowed map");
        assert_eq!(read.entries(), &entries);
        assert_eq!(read.bytes().as_ref(), bytes.as_ref());
    }
}

fn byte_map_limits() -> InstanceLimits {
    InstanceLimits::new(
        1_048_576,
        8_388_608,
        8_388_608,
        1_048_576,
        8_388_608,
        2_000_000,
        32,
        pn_cbor_serde::Limits {
            bytes: 1_048_576,
            items: 16_384,
            depth: 32,
            scratch: 128,
            work: 2_000_000,
        },
    )
}

fn byte_map_entries(count: usize) -> Vec<([u8; 32], [u8; 32])> {
    (0..count)
        .map(|index| {
            let mut key = [0; 32];
            key[28..].copy_from_slice(&u32::try_from(index).expect("test ordinal").to_be_bytes());
            (key, [0; 32])
        })
        .collect()
}

fn byte_map_prefix() -> Vec<u8> {
    let doc = ByteMapDoc::try_new(ExampleCase::Base, vec![], byte_map_limits()).expect("empty map");
    let mut prefix = doc.bytes().as_ref().to_vec();
    assert_eq!(prefix.pop(), Some(0xa0));
    prefix
}

fn byte_map_body(entries: &[(&[u8], &[u8])]) -> Vec<u8> {
    let mut body = vec![u8::try_from(0xa0 + entries.len()).expect("small fixture map")];
    for (key, value) in entries {
        body.push(0x58);
        body.push(u8::try_from(key.len()).expect("fixture key width"));
        body.extend_from_slice(key);
        body.push(0x58);
        body.push(u8::try_from(value.len()).expect("fixture value width"));
        body.extend_from_slice(value);
    }
    body
}

fn with_byte_map_body(body: &[u8]) -> Vec<u8> {
    let mut bytes = byte_map_prefix();
    bytes.extend_from_slice(body);
    bytes
}

fn nonpreferred_byte_map_cell(key: &[u8; 32], value: &[u8; 32]) -> Vec<u8> {
    let mut body = vec![0xa1, 0x59, 0, 32];
    body.extend_from_slice(key);
    body.extend_from_slice(&[0x58, 0x20]);
    body.extend_from_slice(value);
    body
}

/// ´test:integration:byte-map-heads-and-holds´
#[test]
fn byte_map_heads_and_holds() {
    #[cfg(debug_assertions)]
    if std::env::var_os("PN_BYTE_MAP_HOLDS_CHILD").is_none() {
        let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
            .args(["--exact", "byte_map_heads_and_holds", "--nocapture"])
            .env("PN_BYTE_MAP_HOLDS_CHILD", "1")
            .output()
            .expect("isolated map Holds child");
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        return;
    }
    for (count, size) in [
        (0, 30),
        (1, 98),
        (23, 1594),
        (24, 1663),
        (255, 17371),
        (256, 17440),
        (1024, 69664),
    ] {
        let entries = byte_map_entries(count);
        let mut limits = byte_map_limits();
        limits.validation_work = match count {
            256 => 250_000,
            1024 => 1_000_000,
            _ => limits.validation_work,
        };
        #[cfg(debug_assertions)]
        let captured = MembershipCapture(Arc::new(Mutex::new(Vec::new())));
        #[cfg(debug_assertions)]
        let observed = captured.0.clone();
        let run = || {
            let doc = ByteMapDoc::try_new(ExampleCase::Base, entries.clone(), limits).expect("typed map");
            let bytes = doc.bytes();
            assert_eq!(bytes.as_ref().len(), size);
            let read = ByteMapDoc::read(bytes.as_ref(), limits).expect("borrowed map");
            assert_eq!(read.entries(), &entries);
            assert_eq!(read.bytes().as_ref(), bytes.as_ref());
        };
        #[cfg(debug_assertions)]
        tracing::subscriber::with_default(captured, run);
        #[cfg(not(debug_assertions))]
        run();
        #[cfg(debug_assertions)]
        {
            let events = observed.lock().expect("map membership capture");
            assert_eq!(events.len(), 2, "count {count}");
            for fields in events.iter() {
                assert_eq!(fields.get("outcome").map(String::as_str), Some("accepted"), "count {count}");
                let values = ["evaluation_work", "evaluation_scratch_bytes", "evaluation_allocation_calls"].map(|name| {
                    fields
                        .get(name)
                        .expect("numeric map usage")
                        .parse::<usize>()
                        .expect("map usage integer")
                });
                assert!(values.iter().all(|value| *value > 0), "count {count}");
            }
        }
    }
}

/// ´test:integration:byte-map-order-and-values´
#[test]
fn byte_map_order_and_values() {
    use pn_document::{FieldError, ShapeKind};
    for entries in [
        vec![([1; 32], [0; 32]), ([1; 32], [1; 32])],
        vec![([2; 32], [0; 32]), ([1; 32], [1; 32])],
    ] {
        let Err(pn_envelope::DeclaredConstructError::Fields(FieldError::Rows(cause))) =
            ByteMapDoc::try_new(ExampleCase::Base, entries, byte_map_limits())
        else {
            panic!("typed order refusal")
        };
        assert_eq!((cause.row, cause.cell, cause.kind), (1, Some(0), ShapeKind::Order));
    }
    let mut entries = byte_map_entries(2);
    entries[0].1 = [0; 32];
    entries[1].1 = [0; 32];
    let doc = ByteMapDoc::try_new(ExampleCase::Base, entries, byte_map_limits()).expect("values may repeat");
    assert_eq!(doc.entries().len(), 2);
}

/// ´test:integration:byte-map-canonical-and-shape-precedence´
#[test]
fn byte_map_canonical_and_shape_precedence() {
    use pn_document::{FieldError, ShapeKind};
    let k1 = [1; 32];
    let k2 = [2; 32];
    let value = [0; 32];
    for entries in [
        [(&k1[..], &value[..]), (&k1[..], &value[..])],
        [(&k2[..], &value[..]), (&k1[..], &value[..])],
    ] {
        let bytes = with_byte_map_body(&byte_map_body(&entries));
        assert!(matches!(
            ByteMapDoc::read(&bytes, byte_map_limits()),
            Err(pn_envelope::DeclaredReadError::Canonical(_))
        ));
    }
    for body in [vec![0xb8, 1], vec![0xbf, 0xff], vec![0xa0, 0xf4], vec![0xa1, 0x59, 0, 32]] {
        let bytes = with_byte_map_body(&body);
        assert!(matches!(
            ByteMapDoc::read(&bytes, byte_map_limits()),
            Err(pn_envelope::DeclaredReadError::Canonical(_))
        ));
    }
    let nonpreferred_cell = nonpreferred_byte_map_cell(&k1, &value);
    assert!(matches!(
        ByteMapDoc::read(&with_byte_map_body(&nonpreferred_cell), byte_map_limits()),
        Err(pn_envelope::DeclaredReadError::Canonical(_))
    ));
    let mut short_key = [0; 31];
    short_key[30] = 1;
    let long_key = [1; 33];
    let short_value = [0; 31];
    let long_value = [0; 33];
    for (key, val, cell) in [
        (&short_key[..], &value[..], 0),
        (&long_key[..], &value[..], 0),
        (&k1[..], &short_value[..], 1),
        (&k1[..], &long_value[..], 1),
    ] {
        let bytes = with_byte_map_body(&byte_map_body(&[(key, val)]));
        let Err(pn_envelope::DeclaredReadError::Fields(FieldError::Rows(cause))) = ByteMapDoc::read(&bytes, byte_map_limits())
        else {
            panic!("byte width refusal")
        };
        assert_eq!((cause.row, cause.cell, cause.kind), (0, Some(cell), ShapeKind::ByteWidth));
    }
    let mut wrong_key = vec![0xa1, 0xf4];
    wrong_key.extend(byte_map_body(&[(&k1, &value)]).into_iter().skip(35));
    let Err(pn_envelope::DeclaredReadError::Fields(FieldError::Rows(cause))) =
        ByteMapDoc::read(&with_byte_map_body(&wrong_key), byte_map_limits())
    else {
        panic!("key type refusal")
    };
    assert_eq!((cause.row, cause.cell, cause.kind), (0, Some(0), ShapeKind::Type));
    let mut wrong_value = vec![0xa1, 0x58, 0x20];
    wrong_value.extend_from_slice(&k1);
    wrong_value.push(0xf4);
    let Err(pn_envelope::DeclaredReadError::Fields(FieldError::Rows(cause))) =
        ByteMapDoc::read(&with_byte_map_body(&wrong_value), byte_map_limits())
    else {
        panic!("value type refusal")
    };
    assert_eq!((cause.row, cause.cell, cause.kind), (0, Some(1), ShapeKind::Type));
    let mut bytes = with_byte_map_body(&byte_map_body(&[(&k1, &short_value)]));
    let patch = byte_map_prefix().len() - 2;
    bytes[patch] = 1;
    let mut short_storage = byte_map_limits();
    short_storage.typed_bytes = 0;
    let Err(pn_envelope::DeclaredReadError::Fields(FieldError::Rows(cause))) = ByteMapDoc::read(&bytes, short_storage) else {
        panic!("shape precedes patch and storage")
    };
    assert_eq!((cause.row, cause.cell, cause.kind), (0, Some(1), ShapeKind::ByteWidth));
    let mut bytes = with_byte_map_body(&byte_map_body(&[(&k1, &value)]));
    bytes[patch] = 1;
    assert!(matches!(
        ByteMapDoc::read(&bytes, short_storage),
        Err(pn_envelope::DeclaredReadError::Patch(_))
    ));
    bytes[patch] = 0;
    assert!(matches!(
        ByteMapDoc::read(&bytes, short_storage),
        Err(pn_envelope::DeclaredReadError::Resource(ResourceFailure::Limit))
    ));
    let mut wrong_namespace = with_byte_map_body(&byte_map_body(&[(&k1, &short_value)]));
    wrong_namespace[3] = b'd';
    assert!(matches!(
        ByteMapDoc::read(&wrong_namespace, byte_map_limits()),
        Err(pn_envelope::DeclaredReadError::Pair(_))
    ));
    let mut wrong_minor = with_byte_map_body(&byte_map_body(&[(&k1, &short_value)]));
    wrong_minor[patch - 1] = 1;
    assert!(matches!(
        ByteMapDoc::read(&wrong_minor, byte_map_limits()),
        Err(pn_envelope::DeclaredReadError::Pair(_))
    ));
    let mut duplicate_and_width = with_byte_map_body(&byte_map_body(&[(&k1, &value), (&k1, &short_value)]));
    duplicate_and_width[patch] = 1;
    assert!(matches!(
        ByteMapDoc::read(&duplicate_and_width, byte_map_limits()),
        Err(pn_envelope::DeclaredReadError::Canonical(_))
    ));
}

/// ´test:integration:byte-map-work-boundaries´
#[test]
fn byte_map_work_boundaries() {
    let entries = byte_map_entries(1);
    let mut at = byte_map_limits();
    at.validation_work = 2;
    let doc = ByteMapDoc::try_new(ExampleCase::Base, entries.clone(), at).expect("C(1) admitted");
    let mut below = at;
    below.validation_work = 1;
    assert!(matches!(
        ByteMapDoc::try_new(ExampleCase::Base, entries.clone(), below),
        Err(pn_envelope::DeclaredConstructError::Resource(ResourceFailure::Limit))
    ));
    let bytes = doc.bytes();
    let mut at = byte_map_limits();
    at.validation_work = 406;
    assert!(ByteMapDoc::read(bytes.as_ref(), at).is_ok(), "R(1) admitted");
    let mut below = at;
    below.validation_work = 405;
    assert!(matches!(
        ByteMapDoc::read(bytes.as_ref(), below),
        Err(pn_envelope::DeclaredReadError::Resource(ResourceFailure::Limit))
    ));
    let entries = byte_map_entries(24);
    let mut at = byte_map_limits();
    at.validation_work = 807;
    assert!(
        ByteMapDoc::try_new(ExampleCase::Base, entries.clone(), at).is_ok(),
        "C(24) admitted"
    );
    at.validation_work = 806;
    assert!(matches!(
        ByteMapDoc::try_new(ExampleCase::Base, entries, at),
        Err(pn_envelope::DeclaredConstructError::Resource(ResourceFailure::Limit))
    ));
    let empty = ByteMapDoc::try_new(ExampleCase::Base, vec![], {
        let mut zero = byte_map_limits();
        zero.validation_work = 0;
        zero
    })
    .expect("C(0)=0");
    let mut at = byte_map_limits();
    at.validation_work = 66;
    assert!(ByteMapDoc::read(empty.bytes().as_ref(), at).is_ok(), "R(0)=66");
    at.validation_work = 65;
    assert!(matches!(
        ByteMapDoc::read(empty.bytes().as_ref(), at),
        Err(pn_envelope::DeclaredReadError::Resource(ResourceFailure::Limit))
    ));
    let doc = ByteMapDoc::try_new(ExampleCase::Base, byte_map_entries(24), byte_map_limits()).expect("24 entries for read work");
    let mut at = byte_map_limits();
    at.validation_work = 8230;
    assert!(ByteMapDoc::read(doc.bytes().as_ref(), at).is_ok(), "R(24)=8230");
    at.validation_work = 8229;
    assert!(matches!(
        ByteMapDoc::read(doc.bytes().as_ref(), at),
        Err(pn_envelope::DeclaredReadError::Resource(ResourceFailure::Limit))
    ));
}

/// ´test:integration:byte-map-late-malformed-cell-work-precedence´
#[test]
fn byte_map_late_malformed_cell_work_precedence() {
    let entries = byte_map_entries(2);
    let bytes = with_byte_map_body(&byte_map_body(&[
        (&entries[0].0, &entries[0].1),
        (&entries[1].0, &entries[1].1[..31]),
    ]));
    let mut low = 0;
    let mut high = byte_map_limits().validation_work;
    while low < high {
        let middle = low + (high - low) / 2;
        let mut limits = byte_map_limits();
        limits.validation_work = middle;
        if matches!(
            ByteMapDoc::read(&bytes, limits),
            Err(pn_envelope::DeclaredReadError::Fields(pn_document::FieldError::Rows(_)))
        ) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    assert!(low > 0, "fourth cell has a positive work charge");
    let mut limits = byte_map_limits();
    limits.validation_work = low - 1;
    assert!(matches!(
        ByteMapDoc::read(&bytes, limits),
        Err(pn_envelope::DeclaredReadError::Resource(ResourceFailure::Limit))
    ));
    limits.validation_work = low;
    let Err(pn_envelope::DeclaredReadError::Fields(pn_document::FieldError::Rows(cause))) = ByteMapDoc::read(&bytes, limits)
    else {
        panic!("one more unit reaches the malformed fourth cell")
    };
    assert_eq!(
        (cause.row, cause.cell, cause.kind),
        (1, Some(1), pn_document::ShapeKind::ByteWidth)
    );
}

/// ´test:integration:byte-map-independent-resource-boundaries´
#[test]
fn byte_map_independent_resource_boundaries() {
    let entries = byte_map_entries(1);
    let full = byte_map_limits();
    let doc = ByteMapDoc::try_new(ExampleCase::Base, entries.clone(), full).expect("one map entry");
    let bytes = doc.bytes();
    let envelope = bytes.as_ref().len();
    assert_eq!(envelope, 98);
    let frame_bytes = 2 * std::mem::size_of::<pn_cbor_serde::Frame>();
    for (field, exact, short) in [
        ("output", envelope, envelope - 1),
        ("codec_bytes", envelope, envelope - 1),
        ("items", 12, 11),
        ("work", 110, 109),
        ("depth", 3, 2),
        ("codec_depth", 3, 2),
        ("frames", 2, 1),
        ("frame_bytes", frame_bytes, frame_bytes - 1),
    ] {
        let set = |limits: &mut InstanceLimits, value| match field {
            "output" => limits.output_bytes = value,
            "codec_bytes" => limits.codec.bytes = value,
            "items" => limits.codec.items = value,
            "work" => limits.codec.work = value,
            "depth" => limits.depth = value,
            "codec_depth" => limits.codec.depth = value,
            "frames" => limits.codec.scratch = value,
            "frame_bytes" => limits.scratch_bytes = value,
            _ => unreachable!("fixed control field"),
        };
        let mut at = full;
        set(&mut at, exact);
        assert!(
            ByteMapDoc::try_new(ExampleCase::Base, entries.clone(), at).is_ok(),
            "{field} exact"
        );
        let mut below = full;
        set(&mut below, short);
        assert!(
            matches!(
                ByteMapDoc::try_new(ExampleCase::Base, entries.clone(), below),
                Err(pn_envelope::DeclaredConstructError::Resource(ResourceFailure::Limit))
            ),
            "{field} short"
        );
    }
    for (field, exact, short) in [
        ("input", envelope, envelope - 1),
        ("output", envelope, envelope - 1),
        ("depth", 3, 2),
    ] {
        let set = |limits: &mut InstanceLimits, value| match field {
            "input" => limits.input_bytes = value,
            "output" => limits.output_bytes = value,
            "depth" => limits.depth = value,
            _ => unreachable!("fixed read field"),
        };
        let mut at = full;
        set(&mut at, exact);
        assert!(ByteMapDoc::read(bytes.as_ref(), at).is_ok(), "read {field} exact");
        let mut below = full;
        set(&mut below, short);
        assert!(
            matches!(
                ByteMapDoc::read(bytes.as_ref(), below),
                Err(pn_envelope::DeclaredReadError::Resource(ResourceFailure::Limit))
            ),
            "read {field} short"
        );
    }
    let mut no_writer_scratch = full;
    no_writer_scratch.scratch_bytes = 0;
    assert!(ByteMapDoc::read(bytes.as_ref(), no_writer_scratch).is_ok());
}

/// ´test:integration:byte-map-retained-capacity-boundaries´
#[test]
fn byte_map_retained_capacity_boundaries() {
    let minimum = |capacity: usize| {
        let accepts = |budget| {
            let mut entries = Vec::with_capacity(capacity);
            entries.extend(byte_map_entries(2));
            let mut limits = byte_map_limits();
            limits.typed_bytes = budget;
            ByteMapDoc::try_new(ExampleCase::Base, entries, limits).is_ok()
        };
        let mut low = 0;
        let mut high = byte_map_limits().typed_bytes;
        assert!(accepts(high));
        while low < high {
            let middle = low + (high - low) / 2;
            if accepts(middle) {
                high = middle;
            } else {
                low = middle + 1;
            }
        }
        assert!(accepts(low));
        assert!(!accepts(low - 1));
        low
    };
    let exact = minimum(2);
    let spare = minimum(8);
    assert_eq!(spare - exact, 6 * std::mem::size_of::<([u8; 32], [u8; 32])>());
    let doc = ByteMapDoc::try_new(ExampleCase::Base, byte_map_entries(2), byte_map_limits()).expect("two entries");
    let bytes = doc.bytes();
    let mut at = byte_map_limits();
    at.typed_bytes = exact;
    assert!(ByteMapDoc::read(bytes.as_ref(), at).is_ok(), "requested exact capacity");
    at.typed_bytes -= 1;
    assert!(matches!(
        ByteMapDoc::read(bytes.as_ref(), at),
        Err(pn_envelope::DeclaredReadError::Resource(ResourceFailure::Limit))
    ));
}

/// ´test:integration:byte-map-canonical-allocation-boundary´
#[test]
fn byte_map_canonical_allocation_boundary() {
    let doc = ByteMapDoc::try_new(ExampleCase::Base, byte_map_entries(2), byte_map_limits()).expect("two entry map");
    let bytes = doc.bytes();
    let mut usage = pn_cbor_serde::CanonicalUsage::default();
    pn_cbor_serde::decode::view::validate_view(bytes.as_ref(), usize::MAX, &mut usage).expect("canonical map validation");
    let measured = usage.allocation_bytes;
    assert!(measured > 0);
    let mut at = pn_cbor_serde::CanonicalUsage::default();
    assert!(pn_cbor_serde::decode::view::validate_view(bytes.as_ref(), measured, &mut at).is_ok());
    let mut below = pn_cbor_serde::CanonicalUsage::default();
    assert!(pn_cbor_serde::decode::view::validate_view(bytes.as_ref(), measured - 1, &mut below).is_err());
    let mut short = byte_map_limits();
    short.canonical_allocation_bytes = measured - 1;
    assert!(matches!(
        ByteMapDoc::read(bytes.as_ref(), short),
        Err(pn_envelope::DeclaredReadError::Canonical(_))
    ));
}

/// ´test:integration:byte-map-writer-short-reservation-mutant´
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "inv:xchg:document-budget: writer succeeded")]
fn byte_map_writer_short_reservation_mutant() {
    let mut doc = ByteMapDoc::try_new(ExampleCase::Base, byte_map_entries(1), byte_map_limits()).expect("typed map");
    let plan =
        pn_envelope::__private::PublicationPlan::derive_envelope_byte_map::<32, 32>(20, [0, 0, 0], 0, 0, &byte_map_limits())
            .expect("short mutant plan");
    doc.__publication = pn_envelope::__private::Publication::reserve(plan).expect("mutant reservation");
    drop(doc.bytes());
}

/// ´test:integration:byte-map-writer-long-reservation-mutant´
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "inv:xchg:document-budget: complete extent")]
fn byte_map_writer_long_reservation_mutant() {
    let mut doc = ByteMapDoc::try_new(ExampleCase::Base, byte_map_entries(1), byte_map_limits()).expect("typed map");
    let plan =
        pn_envelope::__private::PublicationPlan::derive_envelope_byte_map::<32, 32>(20, [0, 0, 0], 2, 0, &byte_map_limits())
            .expect("long mutant plan");
    doc.__publication = pn_envelope::__private::Publication::reserve(plan).expect("mutant reservation");
    drop(doc.bytes());
}

/// ´test:integration:byte-map-evaluator-boundary´
#[cfg(debug_assertions)]
#[test]
fn byte_map_evaluator_boundary() {
    if std::env::var_os("PN_MAP_EVAL_CHILD").is_none() {
        let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
            .args(["--exact", "byte_map_evaluator_boundary", "--nocapture"])
            .env("PN_MAP_EVAL_CHILD", "1")
            .output()
            .expect("isolated evaluator child");
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        return;
    }
    let doc = ByteMapDoc::try_new(ExampleCase::Base, byte_map_entries(1024), byte_map_limits()).expect("large map");
    let bytes = doc.bytes();
    let captured = MembershipCapture(Arc::new(Mutex::new(Vec::new())));
    let observed = captured.0.clone();
    tracing::subscriber::with_default(captured, || {
        let mut at = byte_map_limits();
        at.validation_work = 981_454;
        drop(ByteMapDoc::read(bytes.as_ref(), at).expect("exact evaluator allowance reads"));
        at.validation_work -= 1;
        drop(ByteMapDoc::read(bytes.as_ref(), at).expect("one-short evaluator still reads"));
    });
    let events = observed.lock().expect("evaluator boundary events");
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].get("outcome").map(String::as_str), Some("accepted"));
    assert_eq!(events[1].get("outcome").map(String::as_str), Some("skipped"));
    assert_eq!(events[0].get("evaluation_work").map(String::as_str), Some("981454"));
}

#[cfg(debug_assertions)]
fn wrong_rule_schema() -> Result<&'static Schema, pn_document::__private::SchemaEvidenceError> {
    static CELL: OnceLock<Schema> = OnceLock::new();
    let _ = CELL.get_or_init(|| {
        let limits = SchemaLimits { source_bytes: 4096, output_bytes: 4096, allocation_bytes: 4 * 1024 * 1024, work: 4096, depth: 16 };
        parse_schema(
            "; @pn-envelope 1\n; @pn-namespace \"com.example.rows\"\n; @pn-version 0 0 0\n; @pn-instance-rule rule:identity:another-rule\nroot = {0 => \"com.example.rows\", 1 => [0, 0, uint], 2 => [* [first, second]]}\nfirst = bstr .size 32\nsecond = bstr .size 32\n",
            limits,
        )
        .expect("wrong-rule syntax")
        .into_builder(limits).expect("wrong-rule builder")
        .finish().expect("wrong-rule resolves")
    });
    CELL.get().ok_or(pn_document::__private::SchemaEvidenceError::Provider)
}

#[cfg(debug_assertions)]
fn missing_rule_schema() -> Result<&'static Schema, pn_document::__private::SchemaEvidenceError> {
    static CELL: OnceLock<Schema> = OnceLock::new();
    let _ = CELL.get_or_init(|| {
        let limits = SchemaLimits { source_bytes: 4096, output_bytes: 4096, allocation_bytes: 4 * 1024 * 1024, work: 4096, depth: 16 };
        parse_schema(
            "; @pn-envelope 1\n; @pn-namespace \"com.example.rows\"\n; @pn-version 0 0 0\nroot = {0 => \"com.example.rows\", 1 => [0, 0, uint], 2 => [* [first, second]]}\nfirst = bstr .size 32\nsecond = bstr .size 32\n",
            limits,
        )
        .expect("missing-rule syntax")
        .into_builder(limits).expect("missing-rule builder")
        .finish().expect("missing-rule resolves")
    });
    CELL.get().ok_or(pn_document::__private::SchemaEvidenceError::Provider)
}

#[cfg(debug_assertions)]
const WRONG_RULE_SCHEMAS: &[pn_envelope::CaseEvidence<ExampleCase>] = &[pn_envelope::CaseEvidence {
    case: ExampleCase::Base,
    schema: wrong_rule_schema,
}];
#[cfg(debug_assertions)]
const MISSING_RULE_SCHEMAS: &[pn_envelope::CaseEvidence<ExampleCase>] = &[pn_envelope::CaseEvidence {
    case: ExampleCase::Base,
    schema: missing_rule_schema,
}];

struct WrongRuleNamespace;
impl Namespace for WrongRuleNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example.rows");
}
struct MissingRuleNamespace;
impl Namespace for MissingRuleNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example.rows");
}

#[envelope(owner = "ENVELOPE", namespace = WrongRuleNamespace, major = 0, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = CASES, schemas = WRONG_RULE_SCHEMAS, case_type = ExampleCase, operation = ExampleOperation, assignment = rows_assignment, evidence = EVIDENCE)]
#[body_rule(label = "rule:identity:common-document-reading", fields(pairs), check = distinct_first)]
struct WrongRuleRowsDoc {
    #[field(body, rows(arrays, cells(reference, reference)))]
    pairs: Vec<([u8; 32], [u8; 32])>,
}

#[envelope(owner = "ENVELOPE", namespace = MissingRuleNamespace, major = 0, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = CASES, schemas = MISSING_RULE_SCHEMAS, case_type = ExampleCase, operation = ExampleOperation, assignment = rows_assignment, evidence = EVIDENCE)]
#[body_rule(label = "rule:identity:common-document-reading", fields(pairs), check = distinct_first)]
struct MissingRuleRowsDoc {
    #[field(body, rows(arrays, cells(reference, reference)))]
    pairs: Vec<([u8; 32], [u8; 32])>,
}

struct HeaderRowsNamespace;
impl Namespace for HeaderRowsNamespace {
    const LABEL: Result<NamespaceLiteral, pn_envelope::LabelScanError> = NamespaceLiteral::checked("com.example.rows");
}

#[envelope(owner = "ENVELOPE", namespace = HeaderRowsNamespace, major = 0, stamp_relation = pn_envelope::StampRelation::InitialReleasePair, cases = CASES, schemas = ROWS_SCHEMAS, case_type = ExampleCase, operation = ExampleOperation, assignment = rows_assignment, evidence = EVIDENCE)]
#[body_rule(label = "rule:identity:common-document-reading", fields(header), check = distinct_first)]
struct HeaderRowsDoc {
    #[field(body, rows(arrays, cells(reference, reference)))]
    header: Vec<([u8; 32], [u8; 32])>,
}

/// ´test:integration:rows-generated-local-hygiene´
#[test]
fn rows_generated_local_hygiene() {
    let rows = vec![([1; 32], [2; 32])];
    let doc = HeaderRowsDoc::try_new(ExampleCase::Base, rows.clone(), limits()).expect("typed rows");
    let read = HeaderRowsDoc::read(doc.bytes().as_ref(), limits()).expect("borrowed rows");
    assert_eq!(read.header(), &rows);
}

/// ´test:integration:rows-wrong-rule-label-refuses-evidence´
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "envelope binding incomplete")]
fn rows_wrong_rule_label_refuses_evidence() {
    drop(WrongRuleRowsDoc::try_new(ExampleCase::Base, vec![], limits()));
}

/// ´test:integration:rows-missing-rule-refuses-evidence´
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "envelope binding incomplete")]
fn rows_missing_rule_refuses_evidence() {
    drop(MissingRuleRowsDoc::try_new(ExampleCase::Base, vec![], limits()));
}

#[test]
/// ´test:integration:rows-direct-body´
fn rows_direct_body() {
    for (pairs, expected_len) in [
        (vec![], 26),
        (vec![([1; 32], [2; 32])], 95),
        (vec![([2; 32], [1; 32]), ([1; 32], [2; 32])], 164),
        (vec![([3; 32], [1; 32]), ([1; 32], [2; 32]), ([2; 32], [3; 32])], 233),
    ] {
        let doc = RowsDoc::try_new(ExampleCase::Base, pairs.clone(), limits()).expect("typed rows");
        let bytes = doc.bytes();
        assert_eq!(bytes.as_ref().len(), expected_len);
        let read = RowsDoc::read(bytes.as_ref(), limits()).expect("borrowed rows");
        assert_eq!(read.pairs(), &pairs);
        assert_eq!(read.bytes().as_ref(), bytes.as_ref());
    }
    let pairs: Vec<_> = (0_u8..24).map(|ordinal| ([ordinal; 32], [0; 32])).collect();
    let ample = byte_map_limits();
    let doc = RowsDoc::try_new(ExampleCase::Base, pairs.clone(), ample).expect("24 typed rows");
    let bytes = doc.bytes();
    assert_eq!(bytes.as_ref().len(), 1683);
    let read = RowsDoc::read(bytes.as_ref(), ample).expect("24 borrowed rows");
    assert_eq!(read.pairs(), &pairs);
    assert_eq!(read.bytes().as_ref(), bytes.as_ref());
}

fn rows_prefix() -> Vec<u8> {
    let doc = RowsDoc::try_new(ExampleCase::Base, vec![], limits()).expect("empty rows");
    let mut prefix = doc.bytes().as_ref().to_vec();
    assert_eq!(prefix.pop(), Some(0x80));
    prefix
}

fn reference_cell(word: u8) -> Vec<u8> {
    let mut cell = vec![0x58, 0x20];
    cell.extend_from_slice(&[word; 32]);
    cell
}

fn pair_row(first: u8, second: u8) -> Vec<u8> {
    let mut row = vec![0x82];
    row.extend(reference_cell(first));
    row.extend(reference_cell(second));
    row
}

fn with_rows_body(body: &[u8]) -> Vec<u8> {
    let mut bytes = rows_prefix();
    bytes.extend_from_slice(body);
    bytes
}

#[test]
/// ´test:integration:rows-shape-before-predicate-and-patch´
fn rows_shape_before_predicate_and_patch() {
    use pn_document::{FieldError, ShapeKind};
    let mut wrong_row = vec![0x81, 0xf4];
    let mut wrong_count = vec![0x81, 0x81];
    wrong_count.extend(reference_cell(1));
    let mut wrong_type = vec![0x81, 0x82, 0xf4];
    wrong_type.extend(reference_cell(2));
    let mut wrong_width = vec![0x81, 0x82, 0x58, 0x1f];
    wrong_width.extend_from_slice(&[1; 31]);
    wrong_width.extend(reference_cell(2));
    for (body, row, cell, kind) in [
        (&mut wrong_row, 0, None, ShapeKind::Type),
        (&mut wrong_count, 0, None, ShapeKind::Count),
        (&mut wrong_type, 0, Some(0), ShapeKind::Type),
        (&mut wrong_width, 0, Some(0), ShapeKind::ByteWidth),
    ] {
        let bytes = with_rows_body(body);
        let Err(pn_envelope::DeclaredReadError::Fields(FieldError::Rows(cause))) = RowsDoc::read(&bytes, limits()) else {
            panic!("expected row shape refusal");
        };
        assert_eq!((cause.row, cause.cell, cause.kind), (row, cell, kind));
    }
    let mut late = vec![0x83];
    late.extend(pair_row(1, 2));
    late.extend(pair_row(1, 3));
    late.push(0xf4);
    let mut bytes = with_rows_body(&late);
    let patch = rows_prefix().len() - 2;
    bytes[patch] = 1;
    let mut short_storage = limits();
    short_storage.typed_bytes = 0;
    let Err(pn_envelope::DeclaredReadError::Fields(FieldError::Rows(cause))) = RowsDoc::read(&bytes, short_storage) else {
        panic!("late malformed row should precede patch and storage");
    };
    assert_eq!((cause.row, cause.kind), (2, ShapeKind::Type));
    let mut duplicate = vec![0x82];
    duplicate.extend(pair_row(1, 2));
    duplicate.extend(pair_row(1, 3));
    let bytes = with_rows_body(&duplicate);
    assert!(matches!(
        RowsDoc::read(&bytes, limits()),
        Err(pn_envelope::DeclaredReadError::Fields(FieldError::Rule(_)))
    ));
    let nonadjacent = vec![([1; 32], [2; 32]), ([2; 32], [3; 32]), ([1; 32], [4; 32])];
    assert!(matches!(
        RowsDoc::try_new(ExampleCase::Base, nonadjacent.clone(), limits()),
        Err(pn_envelope::DeclaredConstructError::Fields(FieldError::Rule(_)))
    ));
    let mut body = vec![0x83];
    for (first, second) in [(1, 2), (2, 3), (1, 4)] {
        body.extend(pair_row(first, second));
    }
    assert!(matches!(
        RowsDoc::read(&with_rows_body(&body), limits()),
        Err(pn_envelope::DeclaredReadError::Fields(FieldError::Rule(_)))
    ));
}

#[test]
/// ´test:integration:rows-budget-boundaries´
fn rows_budget_boundaries() {
    let pair = vec![([1; 32], [2; 32])];
    let doc = RowsDoc::try_new(ExampleCase::Base, pair.clone(), limits()).expect("one row");
    let bytes = doc.bytes();
    let mut short = limits();
    short.validation_work = 0;
    assert!(matches!(
        RowsDoc::read(bytes.as_ref(), short),
        Err(pn_envelope::DeclaredReadError::Resource(ResourceFailure::Limit))
    ));
    let mut short = limits();
    short.scratch_bytes = 0;
    assert!(matches!(
        RowsDoc::try_new(ExampleCase::Base, pair.clone(), short),
        Err(pn_envelope::DeclaredConstructError::Fields(
            pn_document::FieldError::Predicate {
                cause: PredicateFailure::Resource(ResourceFailure::Limit),
                ..
            }
        ))
    ));
    let mut short = limits();
    short.typed_bytes = 0;
    assert!(matches!(
        RowsDoc::read(bytes.as_ref(), short),
        Err(pn_envelope::DeclaredReadError::Resource(ResourceFailure::Limit))
    ));
    let mut short = limits();
    short.output_bytes = bytes.as_ref().len() - 1;
    assert!(matches!(
        RowsDoc::try_new(ExampleCase::Base, pair.clone(), short),
        Err(pn_envelope::DeclaredConstructError::Resource(ResourceFailure::Limit))
    ));
    let mut spare = Vec::with_capacity(16);
    spare.extend(pair);
    let mut short = limits();
    short.typed_bytes = 512;
    assert!(matches!(
        RowsDoc::try_new(ExampleCase::Base, spare, short),
        Err(pn_envelope::DeclaredConstructError::Resource(ResourceFailure::Limit))
    ));
}

/// ´test:integration:rows-published-boundaries-at-24´
#[test]
fn rows_published_boundaries_at_24() {
    let rows: Vec<_> = (0_u8..24).map(|ordinal| ([ordinal; 32], [0; 32])).collect();
    let full = byte_map_limits();
    let doc = RowsDoc::try_new(ExampleCase::Base, rows.clone(), full).expect("24 rows");
    assert_eq!(doc.bytes().as_ref().len(), 1683);
    for (field, exact, short) in [
        ("output", 1683, 1682),
        ("codec_bytes", 1683, 1682),
        ("items", 82, 81),
        ("work", 1765, 1764),
        ("depth", 4, 3),
        ("codec_depth", 4, 3),
    ] {
        let set = |limits: &mut InstanceLimits, value| match field {
            "output" => limits.output_bytes = value,
            "codec_bytes" => limits.codec.bytes = value,
            "items" => limits.codec.items = value,
            "work" => limits.codec.work = value,
            "depth" => limits.depth = value,
            "codec_depth" => limits.codec.depth = value,
            _ => unreachable!("fixed rows limit"),
        };
        let mut at = full;
        set(&mut at, exact);
        assert!(RowsDoc::try_new(ExampleCase::Base, rows.clone(), at).is_ok(), "{field} exact");
        let mut below = full;
        set(&mut below, short);
        assert!(
            RowsDoc::try_new(ExampleCase::Base, rows.clone(), below).is_err(),
            "{field} short"
        );
    }
    let pair = vec![([1; 32], [2; 32])];
    let frames = 3 * std::mem::size_of::<pn_cbor_serde::Frame>();
    let scratch = frames + std::mem::size_of::<&[u8; 32]>();
    for (field, exact, short) in [("count", 3, 2), ("bytes", scratch, scratch - 1)] {
        let mut at = full;
        let mut below = full;
        if field == "count" {
            at.codec.scratch = exact;
            below.codec.scratch = short;
        } else {
            at.scratch_bytes = exact;
            below.scratch_bytes = short;
        }
        assert!(RowsDoc::try_new(ExampleCase::Base, pair.clone(), at).is_ok(), "{field} exact");
        assert!(
            RowsDoc::try_new(ExampleCase::Base, pair.clone(), below).is_err(),
            "{field} short"
        );
    }
}

/// ´test:integration:rows-work-and-storage-minima´
#[test]
fn rows_work_and_storage_minima() {
    fn minimum(ceiling: usize, mut accepts: impl FnMut(usize) -> bool) -> usize {
        let mut low = 0;
        let mut high = ceiling;
        assert!(accepts(high));
        while low < high {
            let middle = low + (high - low) / 2;
            if accepts(middle) {
                high = middle;
            } else {
                low = middle + 1;
            }
        }
        assert!(accepts(low));
        assert!(!accepts(low - 1));
        low
    }
    let rows: Vec<_> = (0_u8..24).map(|ordinal| ([ordinal; 32], [0; 32])).collect();
    let doc = RowsDoc::try_new(ExampleCase::Base, rows.clone(), byte_map_limits()).expect("24 rows");
    let bytes = doc.bytes();
    let constructor_work = minimum(byte_map_limits().validation_work, |budget| {
        let mut limits = byte_map_limits();
        limits.validation_work = budget;
        RowsDoc::try_new(ExampleCase::Base, rows.clone(), limits).is_ok()
    });
    let read_work = minimum(byte_map_limits().validation_work, |budget| {
        let mut limits = byte_map_limits();
        limits.validation_work = budget;
        RowsDoc::read(bytes.as_ref(), limits).is_ok()
    });
    assert!(constructor_work > 0 && read_work > 0);
    let retained = |capacity, budget| {
        let mut supplied = Vec::with_capacity(capacity);
        supplied.extend(rows.iter().copied());
        let mut limits = byte_map_limits();
        limits.typed_bytes = budget;
        RowsDoc::try_new(ExampleCase::Base, supplied, limits).is_ok()
    };
    let exact = minimum(byte_map_limits().typed_bytes, |budget| retained(24, budget));
    let spare = minimum(byte_map_limits().typed_bytes, |budget| retained(48, budget));
    assert_eq!(spare - exact, 24 * std::mem::size_of::<([u8; 32], [u8; 32])>());
    let read_typed = minimum(byte_map_limits().typed_bytes, |budget| {
        let mut limits = byte_map_limits();
        limits.typed_bytes = budget;
        RowsDoc::read(bytes.as_ref(), limits).is_ok()
    });
    assert_eq!(read_typed, exact);
}

/// ´test:integration:membership-usage-holds´
#[cfg(debug_assertions)]
#[test]
fn membership_usage_holds() {
    if std::env::var_os("PN_MEMBERSHIP_USAGE_CHILD").is_none() {
        let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
            .args(["--exact", "membership_usage_holds", "--nocapture"])
            .env("PN_MEMBERSHIP_USAGE_CHILD", "1")
            .output()
            .expect("isolated membership child");
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        return;
    }
    let captured = MembershipCapture(Arc::new(Mutex::new(Vec::new())));
    let observed = captured.0.clone();
    tracing::subscriber::with_default(captured, || {
        let scalar = ExampleDoc::try_new(ExampleCase::Base, true, limits()).expect("scalar");
        drop(ExampleDoc::read(scalar.bytes().as_ref(), limits()).expect("scalar read"));
        let words = WordsDoc::try_new(ExampleCase::Base, [1; 32], limits()).expect("words");
        drop(WordsDoc::read(words.bytes().as_ref(), limits()).expect("words read"));
        let rows = RowsDoc::try_new(ExampleCase::Base, vec![([1; 32], [2; 32])], limits()).expect("rows");
        drop(RowsDoc::read(rows.bytes().as_ref(), limits()).expect("rows read"));
    });
    let events = observed.lock().expect("membership capture");
    assert_eq!(events.len(), 6);
    for (index, fields) in events.iter().enumerate() {
        assert_eq!(fields.get("outcome").map(String::as_str), Some("accepted"), "event {index}");
        let values = ["evaluation_work", "evaluation_scratch_bytes", "evaluation_allocation_calls"].map(|name| {
            fields
                .get(name)
                .expect("numeric usage field")
                .parse::<usize>()
                .expect("numeric usage")
        });
        assert!(values.iter().all(|value| *value > 0), "event {index}");
    }
}

fn limits() -> InstanceLimits {
    InstanceLimits::new(
        256,
        4096,
        4096,
        256,
        4096,
        4096,
        16,
        pn_cbor_serde::Limits {
            bytes: 256,
            items: 256,
            depth: 16,
            scratch: 4096,
            work: 4096,
        },
    )
}

#[test]
/// ´test:integration:declared-roundtrip-and-precedence´
fn declared_roundtrip_and_precedence() {
    let doc = ExampleDoc::try_new(ExampleCase::Base, true, limits()).expect("fixed case");
    let lease = doc.bytes();
    assert_eq!(lease.as_ref(), b"\xa3\x00\x6bcom.example\x01\x83\x00\x00\x00\x02\x81\xf5");
    let read = ExampleDoc::read(lease.as_ref(), limits()).expect("fixed bytes");
    assert_eq!(doc, read);
    assert_eq!(read.bytes().as_ref(), lease.as_ref());
    assert_eq!(read.version(), Version::new(0, 0, 0));
    assert_eq!(read.namespace().as_str(), "com.example");
    assert!(matches!(
        ExampleDoc::read(&[], limits()),
        Err(pn_envelope::DeclaredReadError::Canonical(_))
    ));
    assert!(matches!(
        ExampleDoc::try_new(ExampleCase::Other, true, limits()),
        Err(pn_envelope::DeclaredConstructError::Case(
            pn_envelope::PairFault::UnofferedCase
        ))
    ));
    let mut unknown_patch = lease.as_ref().to_vec();
    unknown_patch[18] = 1;
    assert!(
        matches!(ExampleDoc::read(&unknown_patch, limits()), Err(pn_envelope::DeclaredReadError::Patch(version)) if version == Version::new(0,0,1))
    );
    unknown_patch[21] = 0xf6;
    assert!(matches!(
        ExampleDoc::read(&unknown_patch, limits()),
        Err(pn_envelope::DeclaredReadError::Fields(_))
    ));
    let mut bad_minor = lease.as_ref().to_vec();
    bad_minor[17] = 1;
    bad_minor[21] = 0xf6;
    assert!(matches!(
        ExampleDoc::read(&bad_minor, limits()),
        Err(pn_envelope::DeclaredReadError::Pair(pn_envelope::PairFault::Minor))
    ));
    let mut bad_namespace = lease.as_ref().to_vec();
    bad_namespace[3] = b'd';
    assert!(matches!(
        ExampleDoc::read(&bad_namespace, limits()),
        Err(pn_envelope::DeclaredReadError::Pair(pn_envelope::PairFault::Namespace))
    ));
    let mut bad_major = lease.as_ref().to_vec();
    bad_major[16] = 1;
    assert!(matches!(
        ExampleDoc::read(&bad_major, limits()),
        Err(pn_envelope::DeclaredReadError::Pair(pn_envelope::PairFault::Major))
    ));
    let mut extra_key = lease.as_ref().to_vec();
    extra_key[0] = 0xa4;
    extra_key.extend_from_slice(&[3, 0xf4]);
    assert!(matches!(
        ExampleDoc::read(&extra_key, limits()),
        Err(pn_envelope::DeclaredReadError::Header(pn_envelope::HeaderFault::Map))
    ));
    let mut extra_key_bad_minor = extra_key.clone();
    extra_key_bad_minor[17] = 1;
    assert!(matches!(
        ExampleDoc::read(&extra_key_bad_minor, limits()),
        Err(pn_envelope::DeclaredReadError::Pair(pn_envelope::PairFault::Minor))
    ));
    let mut unknown_key = lease.as_ref().to_vec();
    unknown_key[19] = 3;
    assert!(matches!(
        ExampleDoc::read(&unknown_key, limits()),
        Err(pn_envelope::DeclaredReadError::Header(pn_envelope::HeaderFault::Key))
    ));
    let mut unknown_key_bad_namespace = unknown_key.clone();
    unknown_key_bad_namespace[3] = b'd';
    assert!(matches!(
        ExampleDoc::read(&unknown_key_bad_namespace, limits()),
        Err(pn_envelope::DeclaredReadError::Pair(pn_envelope::PairFault::Namespace))
    ));
    let mut missing_body = lease.as_ref().to_vec();
    missing_body.truncate(19);
    missing_body[0] = 0xa2;
    assert!(matches!(
        ExampleDoc::read(&missing_body, limits()),
        Err(pn_envelope::DeclaredReadError::Header(pn_envelope::HeaderFault::Map))
    ));
    assert!(matches!(
        ExampleDoc::read(&[0x80], limits()),
        Err(pn_envelope::DeclaredReadError::Header(pn_envelope::HeaderFault::Map))
    ));
    let mut small = limits();
    small.input_bytes = 0;
    assert!(matches!(
        ExampleDoc::read(lease.as_ref(), small),
        Err(pn_envelope::DeclaredReadError::Resource(ResourceFailure::Limit))
    ));
}

#[test]
/// ´test:integration:envelope-generated-looking-field-roundtrips´
fn envelope_generated_looking_field_roundtrips() {
    let built = CollisionEnvelope::try_new(ExampleCase::Base, true, limits()).expect("generated-looking field admitted");
    let bytes = built.bytes();
    let read = CollisionEnvelope::read(bytes.as_ref(), limits()).expect("generated-looking field read");
    assert!(read.__item());
    assert_eq!(read.bytes().as_ref(), bytes.as_ref());
}

#[test]
/// ´test:integration:same-namespace-different-major´
fn same_namespace_different_major() {
    assert_eq!(NominalMajorOne::OFFERED_CASE, CASES[0]);
    assert_eq!(ExampleDoc::OFFERED_CASE, CASES[0]);
    let doc = NominalMajorOne::try_new(ExampleCase::Base, true, limits()).expect("initial pair case");
    assert_eq!(doc.version(), Version::new(0, 0, 0));
    let lease = doc.bytes();
    assert_eq!(NominalMajorOne::read(lease.as_ref(), limits()).expect("initial case"), doc);
    let mut unoffered = lease.as_ref().to_vec();
    unoffered[16] = 1;
    assert!(matches!(
        NominalMajorOne::read(&unoffered, limits()),
        Err(pn_envelope::DeclaredReadError::Patch(stamp)) if stamp == Version::new(1, 0, 0)
    ));
    unoffered[21] = 0xf6;
    assert!(matches!(
        NominalMajorOne::read(&unoffered, limits()),
        Err(pn_envelope::DeclaredReadError::Fields(_))
    ));
}

#[test]
/// ´test:integration:exact-word-roundtrip´
fn exact_word_roundtrip() {
    let word = [7; 32];
    let doc = WordsDoc::try_new(ExampleCase::Base, word, limits()).expect("fixed word");
    let lease = doc.bytes();
    let mut tail = vec![0x58, 0x20];
    tail.extend_from_slice(&word);
    assert!(lease.as_ref().ends_with(&tail));
    assert_eq!(WordsDoc::read(lease.as_ref(), limits()).expect("word bytes"), doc);
}

/// A synthetic native word is carried exactly by a declared reference field; `packages/document/tests/native.rs::native_reference_word_crosscheck` computes it from retained bytes.
/// ´test:integration:native-reference-association´
#[test]
fn native_reference_association() {
    struct ToyRole;
    impl pn_document::NameRole for ToyRole {}
    struct ToyDomainDoc {
        bytes: Vec<u8>,
        name: pn_document::Name<ToyRole>,
    }
    fn associate(expected: pn_document::Name<ToyRole>, supplied: &ToyDomainDoc) -> Option<&ToyDomainDoc> {
        (expected == supplied.name).then_some(supplied)
    }
    const TOY_REFERENCE_WORD: [u8; 32] = {
        let mut word = [0; 32];
        word[0] = 0x43;
        word[1] = 1;
        word
    };
    let decode = |hex: &str| {
        assert_eq!(hex.len() % 2, 0);
        hex.as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).expect("hex pair"), 16).expect("hex byte"))
            .collect::<Vec<_>>()
    };
    let mut fields = include_str!("../../document/tests/native-reference-word.hex")
        .lines()
        .filter(|line| !line.starts_with('#'));
    let preimage = decode(fields.next().expect("preimage hex"));
    let word: [u8; 32] = decode(fields.next().expect("name hex")).try_into().expect("32-byte word");
    assert!(fields.next().is_none());
    assert_eq!(preimage, [0x43]);
    assert_eq!(word, TOY_REFERENCE_WORD);
    let native = ToyDomainDoc {
        bytes: preimage,
        name: pn_document::Name::from_bytes(word),
    };
    let declared = WordsDoc::try_new(ExampleCase::Base, word, limits()).expect("known reference");
    let encoded = declared.bytes();
    let mut tail = vec![0x58, 0x20];
    tail.extend_from_slice(&word);
    assert!(encoded.as_ref().ends_with(&tail));
    let read = WordsDoc::read(encoded.as_ref(), limits()).expect("read reference without lookup");
    assert_eq!(read, declared);
    assert_eq!(read.child(), &word);
    assert_eq!(
        associate(pn_document::Name::from_bytes(*read.child()), &native)
            .expect("associated")
            .bytes,
        [0x43]
    );
    let mut wrong = word;
    wrong[0] ^= 1;
    assert!(associate(pn_document::Name::from_bytes(wrong), &native).is_none());
}
