use pn_cddl_serde::{
    Comment, CommentPosition, CommentValue, SchemaBuildError, SchemaBuilder, SchemaLimits, SchemaResource, parse_schema,
    write_schema, write_schema_draft,
};

fn limits() -> SchemaLimits {
    SchemaLimits {
        source_bytes: 4096,
        output_bytes: 4096,
        allocation_bytes: 4 * 1024 * 1024,
        work: 4096,
        depth: 64,
    }
}

fn authored(source: &str) -> SchemaBuilder {
    let mut builder = SchemaBuilder::new(limits());
    for rule in pn_cddl_serde::parse::parse(source).expect("authored syntax").rules {
        builder.rule(rule).expect("rule storage");
    }
    builder
}

/// ´test:integration:schema-builder-refusals´
#[test]
fn schema_builder_refusals() {
    assert!(matches!(
        SchemaBuilder::new(limits()).finish(),
        Err(SchemaBuildError::InvalidStructure { .. })
    ));
    assert!(matches!(authored("root = absent").finish(), Err(SchemaBuildError::Unresolved { name, .. }) if name == "absent"));
    assert!(matches!(
        authored("root = uint\nroot = tstr").finish(),
        Err(SchemaBuildError::Syntax { .. })
    ));
    let mut with_comment = authored("root = uint");
    with_comment
        .comment(Comment {
            position: CommentPosition::End,
            value: CommentValue::Text(" note".into()),
        })
        .expect("storage");
    assert!(matches!(with_comment.finish_shape(), Err(SchemaBuildError::CommentsInShape)));
    let malformed = parse_schema("; @pn-\nroot = uint\n", limits()).expect("draft syntax");
    assert!(matches!(
        malformed.into_builder(limits()),
        Err(SchemaBuildError::InvalidStructure { rule: 0 })
    ));
    let unresolved = parse_schema("first = uint\n\n\n\nroot = absent", limits()).expect("draft syntax");
    assert!(matches!(
        unresolved.into_builder(limits()).expect("builder").finish(),
        Err(SchemaBuildError::Unresolved { name, line: 5 }) if name == "absent"
    ));
    let shallow = SchemaLimits { depth: 0, ..limits() };
    let mut builder = SchemaBuilder::new(shallow);
    builder
        .rule(pn_cddl_serde::parse::parse("root = uint").expect("syntax").rules.remove(0))
        .expect("storage");
    assert!(matches!(
        builder.finish(),
        Err(SchemaBuildError::Limit {
            resource: SchemaResource::Depth
        })
    ));
    assert!(matches!(
        parse_schema(
            "root = uint",
            SchemaLimits {
                source_bytes: 1,
                ..limits()
            }
        ),
        Err(SchemaBuildError::Limit {
            resource: SchemaResource::Source
        })
    ));
    check_resource_refusals();
    let mut invalid_comment = authored("root = uint");
    assert!(matches!(
        invalid_comment.comment(Comment {
            position: CommentPosition::End,
            value: CommentValue::Text(" bad\nnext = any".into()),
        }),
        Err(SchemaBuildError::InvalidStructure { .. })
    ));
    let mut disguised_directive = authored("root = uint");
    assert!(matches!(
        disguised_directive.comment(Comment {
            position: CommentPosition::End,
            value: CommentValue::Text(" @pn-version 1 0 0".into()),
        }),
        Err(SchemaBuildError::InvalidStructure { .. })
    ));
    let mut split_directive = authored("root = uint");
    assert!(matches!(
        split_directive.comment(Comment {
            position: CommentPosition::End,
            value: CommentValue::Directive {
                name: "@pn-version".into(),
                arguments: vec!["1\u{a0}0".into()],
            },
        }),
        Err(SchemaBuildError::InvalidStructure { .. })
    ));
    let mut unordered = authored("first = uint\nsecond = tstr");
    unordered
        .comment(Comment {
            position: CommentPosition::BeforeRule(1),
            value: CommentValue::Text(" later".into()),
        })
        .expect("first comment");
    assert!(matches!(
        unordered.comment(Comment {
            position: CommentPosition::AfterRule(0),
            value: CommentValue::Text(" earlier".into()),
        }),
        Err(SchemaBuildError::InvalidStructure { .. })
    ));
}

fn check_resource_refusals() {
    let tiny_output = SchemaLimits {
        output_bytes: 1,
        ..limits()
    };
    let mut output_builder = SchemaBuilder::new(tiny_output);
    output_builder
        .rule(pn_cddl_serde::parse::parse("root = uint").expect("syntax").rules.remove(0))
        .expect("rule");
    assert!(matches!(
        output_builder.finish(),
        Err(SchemaBuildError::Limit {
            resource: SchemaResource::Output
        })
    ));
    let mut work_builder = SchemaBuilder::new(SchemaLimits { work: 1, ..limits() });
    work_builder
        .rule(pn_cddl_serde::parse::parse("root = uint").expect("syntax").rules.remove(0))
        .expect("rule");
    assert!(matches!(
        work_builder.finish(),
        Err(SchemaBuildError::Limit {
            resource: SchemaResource::Work
        })
    ));
    let mut storage_builder = SchemaBuilder::new(SchemaLimits {
        allocation_bytes: 1,
        ..limits()
    });
    assert!(matches!(
        storage_builder.rule(pn_cddl_serde::parse::parse("root = uint").expect("syntax").rules.remove(0)),
        Err(SchemaBuildError::Limit {
            resource: SchemaResource::Allocation
        })
    ));
}

/// ´test:integration:text-pair-comments´
#[test]
fn text_pair_comments() {
    let external = "; @pn-envelope 1\n; ordinary note\nroot = {0 => uint} ; tail\n";
    let draft = parse_schema(external, limits()).expect("external syntax");
    let mut replay = String::new();
    write_schema_draft(&draft, &mut replay, limits()).expect("replay");
    assert_eq!(replay, external);
    let schema = draft
        .into_builder(limits())
        .expect("builder")
        .finish()
        .expect("checked schema");
    let mut publication = String::new();
    write_schema(&schema, &mut publication, limits()).expect("publication");
    assert!(publication.contains("@pn-envelope 1"));
    assert!(publication.contains("ordinary note"));
    assert!(publication.contains("tail"));
    assert_eq!(schema.comments().len(), 3);
    let positions = parse_schema(
        "; before\nfirst = uint ; after\n\n; before second\nsecond = tstr\n\n; end\n",
        limits(),
    )
    .expect("commented draft")
    .into_builder(limits())
    .expect("builder")
    .finish()
    .expect("checked");
    assert_eq!(
        positions
            .comments()
            .iter()
            .map(|comment| comment.position)
            .collect::<Vec<_>>(),
        vec![
            CommentPosition::BeforeRule(0),
            CommentPosition::AfterRule(0),
            CommentPosition::BeforeRule(1),
            CommentPosition::End,
        ]
    );
    let crlf = parse_schema("first = uint\r\n\r\n; above second\r\nsecond = tstr\r\n", limits())
        .expect("CRLF draft")
        .into_builder(limits())
        .expect("builder")
        .finish()
        .expect("checked");
    assert_eq!(crlf.comments()[0].position, CommentPosition::BeforeRule(1));
    for source in [
        "first = uint\n  ; note\nsecond = tstr\n",
        "first = uint\r\n  ; note\r\nsecond = tstr\r\n",
    ] {
        let indented = parse_schema(source, limits())
            .expect("indented comment draft")
            .into_builder(limits())
            .expect("builder")
            .finish()
            .expect("checked");
        assert_eq!(indented.comments()[0].position, CommentPosition::AfterRule(0));
    }
}

/// ´test:integration:shared-shape-keeps-distinct-comments´
#[test]
fn shared_shape_keeps_distinct_comments() {
    let shape = authored("root = uint").finish_shape().expect("shape");
    let mut first = SchemaBuilder::from_shape(shape.clone(), limits());
    first
        .comment(Comment {
            position: CommentPosition::End,
            value: CommentValue::Text(" first".into()),
        })
        .expect("storage");
    let first = first.finish().expect("first");
    let mut second = SchemaBuilder::from_shape(shape, limits());
    second
        .comment(Comment {
            position: CommentPosition::End,
            value: CommentValue::Text(" second".into()),
        })
        .expect("storage");
    let second = second.finish().expect("second");
    assert!(std::sync::Arc::ptr_eq(&first.shared_shape(), &second.shared_shape()));
    assert_ne!(first.comments(), second.comments());
}

/// ´test:integration:generated-publication-exceeds-input-ceiling-without-reusing-it´
#[test]
fn generated_publication_exceeds_input_ceiling_without_reusing_it() {
    let mut builder = SchemaBuilder::new(SchemaLimits {
        source_bytes: 1,
        ..limits()
    });
    builder
        .rule(
            pn_cddl_serde::parse::parse("root = {0 => uint, 1 => tstr}")
                .expect("syntax")
                .rules
                .remove(0),
        )
        .expect("storage");
    let schema = builder.finish().expect("checked schema");
    assert_eq!(schema.shape().rules_text(), "root = {\n  0 => uint,\n  1 => tstr\n}\n");
    let mut output = String::new();
    write_schema(&schema, &mut output, limits()).expect("read-back uses publication bounds");
    assert!(output.len() > 1);
    assert_eq!(output, "root = {\n  0 => uint,\n  1 => tstr\n}\n");
}

/// ´test:integration:publication-readback-storage-is-admitted-at-finish´
#[test]
fn publication_readback_storage_is_admitted_at_finish() {
    let restricted = SchemaLimits {
        allocation_bytes: 256 * 1024,
        ..limits()
    };
    let mut builder = SchemaBuilder::new(restricted);
    builder
        .rule(pn_cddl_serde::parse::parse("root = uint").expect("syntax").rules.remove(0))
        .expect("rule");
    builder
        .comment(Comment {
            position: CommentPosition::End,
            value: CommentValue::Text(" long".repeat(200)),
        })
        .expect("comment");
    assert!(matches!(
        builder.finish(),
        Err(SchemaBuildError::Limit {
            resource: SchemaResource::Allocation
        })
    ));
}

/// ´test:integration:write-refuses-output-bound´
#[test]
fn write_refuses_output_bound() {
    let schema = authored("root = uint").finish().expect("checked schema");
    let error = pn_cddl_serde::write_schema(
        &schema,
        &mut String::new(),
        SchemaLimits {
            output_bytes: 0,
            ..limits()
        },
    )
    .expect_err("output limit");
    assert!(matches!(error, pn_cddl_serde::SchemaWriteError::Limit));
}

/// ´test:integration:hostile-owned-draft-is-drained-after-depth-refusal´
#[test]
fn hostile_owned_draft_is_drained_after_depth_refusal() {
    use pn_cddl_serde::ast::{RuleBody, Type, Type1, Type2, Type2Kind};

    let mut rule = pn_cddl_serde::parse::parse("root = uint").expect("syntax").rules.remove(0);
    let RuleBody::Type(mut body) = rule.body else {
        panic!("type rule");
    };
    let span = rule.span;
    for _ in 0..4_000 {
        body = Type {
            choices: vec![Type1 {
                target: Type2 {
                    kind: Type2Kind::Parenthesized(Box::new(body)),
                    span,
                },
                operation: None,
                span,
            }],
            span,
        };
    }
    rule.body = RuleBody::Type(body);
    let mut builder = SchemaBuilder::new(SchemaLimits { depth: 2, ..limits() });
    builder.rule(rule).expect("rule storage");
    assert!(format!("{builder:?}").contains("rule_count: 1"));
    assert!(matches!(
        builder.finish(),
        Err(SchemaBuildError::Limit {
            resource: SchemaResource::Depth
        })
    ));
}

/// ´test:integration:parsed-source-obeys-caller-depth´
#[test]
fn parsed_source_obeys_caller_depth() {
    let limited = SchemaLimits { depth: 1, ..limits() };
    assert!(matches!(
        parse_schema("root = [(uint)]", limited),
        Err(SchemaBuildError::Limit {
            resource: SchemaResource::Depth
        })
    ));
    let groups = "root = { (()) }";
    assert!(matches!(
        parse_schema(groups, SchemaLimits { depth: 2, ..limits() }),
        Err(SchemaBuildError::Limit {
            resource: SchemaResource::Depth
        })
    ));
}

/// ´test:integration:conventions-shape-prints-the-pinned-range-and-layout´
#[test]
fn conventions_shape_prints_the_pinned_range_and_layout() {
    let source = r#"global = {
  0 => namespace-label,
  1 => version,
  * (uint .gt 1) => any
}

version = [major: uint, minor: uint, patch: uint]

namespace-label = namespace-form .size (3..255)

namespace-form = tstr .regexp "[a-z0-9]([a-z0-9-]*[a-z0-9])?(\\.[a-z0-9]([a-z0-9-]*[a-z0-9])?)+"
"#;
    let schema = parse_schema(source, limits())
        .expect("conventions syntax")
        .into_builder(limits())
        .expect("builder")
        .finish()
        .expect("checked");
    let mut output = String::new();
    write_schema(&schema, &mut output, limits()).expect("publication");
    assert_eq!(output, source);
}
