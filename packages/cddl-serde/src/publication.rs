//! Frozen CDDL publication through the notation owner's existing printer.

use std::borrow::Cow;
use std::fmt;

use crate::comments::{Comment, CommentPosition, CommentValue};
use crate::printer;
#[cfg(debug_assertions)]
use crate::schema::parse_schema;
use crate::schema::{Schema, SchemaBuildError, SchemaDraft, SchemaLimits, SchemaResource, Shape};

/// A refusal while writing a schema text projection.
#[derive(Debug, thiserror::Error)]
pub enum SchemaWriteError {
    /// The caller's output bound was reached.
    #[error("schema output limit reached")]
    Limit,
    /// A size could not be represented.
    #[error("schema output size cannot be represented")]
    Overflow,
    /// The caller's fmt sink refused a write.
    #[error("schema output sink refused a write")]
    Sink,
    /// Checked schema construction or read-back was unable to complete.
    #[error("schema publication check failed: {0}")]
    Build(#[from] SchemaBuildError),
}

fn append_bounded(out: &mut String, fragment: &str, limits: SchemaLimits) -> Result<(), SchemaBuildError> {
    let size = out.len().checked_add(fragment.len()).ok_or(SchemaBuildError::Overflow)?;
    if size > limits.output_bytes {
        return Err(SchemaBuildError::Limit {
            resource: SchemaResource::Output,
        });
    }
    if size > limits.allocation_bytes {
        return Err(SchemaBuildError::Limit {
            resource: SchemaResource::Allocation,
        });
    }
    out.try_reserve(fragment.len()).map_err(|_| SchemaBuildError::Allocation)?;
    out.push_str(fragment);
    Ok(())
}

fn append_comment(out: &mut String, comment: &Comment, limits: SchemaLimits) -> Result<(), SchemaBuildError> {
    append_bounded(out, ";", limits)?;
    match &comment.value {
        CommentValue::Text(text) => append_bounded(out, text, limits),
        CommentValue::Directive { name, arguments } => {
            append_bounded(out, " ", limits)?;
            append_bounded(out, name, limits)?;
            for argument in arguments {
                append_bounded(out, " ", limits)?;
                append_bounded(out, argument, limits)?;
            }
            Ok(())
        }
    }
}

pub(crate) fn frozen_text(shape: &Shape, comments: &[Comment], limits: SchemaLimits) -> Result<String, SchemaBuildError> {
    let (rules, print_visits) = printer::print_bounded(shape.ast(), limits.output_bytes, limits.work, limits.depth)?;
    let mut work = print_visits;
    let mut sections = rules.split("\n\n").peekable();
    let mut out = String::new();
    let mut comments = comments.iter().peekable();
    for index in 0..shape.ast().rules.len() {
        let Some(section) = sections.next() else {
            return Err(SchemaBuildError::InvalidStructure { rule: index });
        };
        work = work.checked_add(1).ok_or(SchemaBuildError::Overflow)?;
        if work > limits.work {
            return Err(SchemaBuildError::Limit {
                resource: SchemaResource::Work,
            });
        }
        while let Some(comment) = comments.next_if(|comment| comment.position == CommentPosition::BeforeRule(index)) {
            work = work.checked_add(1).ok_or(SchemaBuildError::Overflow)?;
            if work > limits.work {
                return Err(SchemaBuildError::Limit {
                    resource: SchemaResource::Work,
                });
            }
            append_comment(&mut out, comment, limits)?;
            append_bounded(&mut out, "\n", limits)?;
        }
        append_bounded(&mut out, section.trim_end_matches('\n'), limits)?;
        while let Some(comment) = comments.next_if(|comment| comment.position == CommentPosition::AfterRule(index)) {
            work = work.checked_add(1).ok_or(SchemaBuildError::Overflow)?;
            if work > limits.work {
                return Err(SchemaBuildError::Limit {
                    resource: SchemaResource::Work,
                });
            }
            append_bounded(&mut out, "\n", limits)?;
            append_comment(&mut out, comment, limits)?;
        }
        append_bounded(&mut out, "\n", limits)?;
        if sections.peek().is_some() {
            append_bounded(&mut out, "\n", limits)?;
        }
    }
    if sections.next().is_some() {
        return Err(SchemaBuildError::InvalidStructure {
            rule: shape.ast().rules.len(),
        });
    }
    if comments.peek().is_some() {
        append_bounded(&mut out, "\n", limits)?;
    }
    for comment in comments {
        work = work.checked_add(1).ok_or(SchemaBuildError::Overflow)?;
        if work > limits.work {
            return Err(SchemaBuildError::Limit {
                resource: SchemaResource::Work,
            });
        }
        append_comment(&mut out, comment, limits)?;
        append_bounded(&mut out, "\n", limits)?;
    }
    Ok(out)
}

/// Check that reading a frozen publication recovers its syntax and ordered comments.
///
/// # Errors
/// Reports inability to read or compare the generated publication; it does not
/// turn such inability into a mismatch.
#[cfg(debug_assertions)]
pub(crate) fn schema_publication_matches(schema: &Schema, text: &str) -> Result<bool, SchemaBuildError> {
    // Comments change the lexical work but not the grammar visits of the
    // already checked shape. Keep those visits and charge the actual text.
    let work = schema
        .shape
        .parse_visits
        .checked_add(text.chars().count())
        .ok_or(SchemaBuildError::Overflow)?;
    let limits = SchemaLimits {
        source_bytes: text.len(),
        output_bytes: text.len(),
        allocation_bytes: schema.readback_allocation_bytes,
        work,
        depth: schema.limits.depth,
    };
    let draft = parse_schema(text, limits)?;
    Ok(printer::print(&draft.syntax) == schema.shape.normalized && draft.comments == schema.comments)
}

fn write_schema_inner(
    schema: &Schema,
    out: &mut impl fmt::Write,
    limits: SchemaLimits,
    omit_first_comment: bool,
) -> Result<(), SchemaWriteError> {
    let text = if omit_first_comment {
        let comments: Vec<_> = schema.comments.iter().skip(1).cloned().collect();
        Cow::Owned(frozen_text(&schema.shape, &comments, limits)?)
    } else {
        if schema.publication.len() > limits.output_bytes {
            return Err(SchemaWriteError::Limit);
        }
        Cow::Borrowed(schema.publication.as_str())
    };
    #[cfg(debug_assertions)]
    {
        let matches = schema_publication_matches(schema, &text)?;
        // (´[PEERNETWORK-inv:xchg:schema-publication]´) A checked publication reads as its held value.
        assert!(
            matches,
            "inv:xchg:schema-publication: published rules or ordered comments differ"
        );
    }
    out.write_str(&text).map_err(|_| SchemaWriteError::Sink)
}

/// Write the frozen text of a checked schema.
///
/// # Errors
/// Refuses exhausted output bounds, an unable debug read-back, or a failing sink.
///
/// # Panics
/// In debug or test builds, panics only if a checked schema's private
/// publication has been corrupted; callers cannot mutate that publication.
pub fn write_schema(schema: &Schema, out: &mut impl fmt::Write, limits: SchemaLimits) -> Result<(), SchemaWriteError> {
    write_schema_inner(schema, out, limits, false)
}

/// Write a draft, reproducing untouched external text when it has one.
///
/// # Errors
/// Refuses exhausted output bounds, invalid authored syntax or a failing sink.
pub fn write_schema_draft(draft: &SchemaDraft, out: &mut impl fmt::Write, limits: SchemaLimits) -> Result<(), SchemaWriteError> {
    let text = match &draft.original {
        Some(text) => Cow::Borrowed(text.as_str()),
        None => Cow::Owned(
            printer::print_bounded(&draft.syntax, limits.output_bytes, limits.work, limits.depth)
                .map_err(SchemaBuildError::from)?
                .0,
        ),
    };
    if text.len() > limits.output_bytes {
        return Err(SchemaWriteError::Limit);
    }
    out.write_str(&text).map_err(|_| SchemaWriteError::Sink)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::SchemaBuilder;

    fn generous() -> SchemaLimits {
        SchemaLimits {
            source_bytes: 4096,
            output_bytes: 4096,
            allocation_bytes: 4 * 1024 * 1024,
            work: 4096,
            depth: 64,
        }
    }

    /// ´test:unit:publication-comment-loss-panics´
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "inv:xchg:schema-publication")]
    fn publication_comment_loss_panics() {
        let mut builder = SchemaBuilder::new(generous());
        let mut rules = crate::parse::parse("root = uint").expect("valid rule").rules;
        builder.rule(rules.remove(0)).expect("rule fits");
        builder
            .comment(Comment {
                position: CommentPosition::BeforeRule(0),
                value: crate::comments::CommentValue::Text(" explanation".to_owned()),
            })
            .expect("comment fits");
        let schema = builder.finish().expect("checked schema");
        drop(write_schema_inner(&schema, &mut String::new(), generous(), true));
    }

    /// ´test:unit:readback-inability-returns-its-error´
    #[cfg(debug_assertions)]
    #[test]
    fn readback_inability_returns_its_error() {
        let mut builder = SchemaBuilder::new(generous());
        builder
            .rule(crate::parse::parse("root = uint").expect("syntax").rules.remove(0))
            .expect("rule");
        let mut schema = builder.finish().expect("checked schema");
        std::sync::Arc::get_mut(&mut schema.shape).expect("unique shape").parse_visits = usize::MAX;
        assert!(matches!(
            write_schema(&schema, &mut String::new(), generous()),
            Err(SchemaWriteError::Build(SchemaBuildError::Overflow))
        ));
    }
}
