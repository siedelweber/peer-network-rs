//! Checked, immutable Rust schema values over the notation owner's syntax.

use std::sync::Arc;

use crate::ast::{
    Cddl, GenericArgs, Group, GroupEntry, GroupEntryKind, MemberKeyKind, Rule, RuleBody, Type, Type1, Type2, Type2Kind,
};
use crate::comments::{Comment, CommentPosition, collected};
use crate::lex::{CommentToken, Span, SyntaxError, Token};
use crate::parse::{ParseLimit, parse_with_comments};
use crate::printer::{self, PrintFailure};
use crate::resolve::{ResolutionError, ResolvedRule, ResolvedSyntax, RuleTable, resolve};

/// Refuse before parser and resolver allocation. A source byte can begin at
/// most one token; the sum covers every node form and the resolved copy, and
/// four copies cover their vector capacities and temporary traversal storage.
const STORAGE_PER_TEXT_BYTE: usize = 4
    * (std::mem::size_of::<Token>()
        + std::mem::size_of::<CommentToken>()
        + std::mem::size_of::<Cddl>()
        + std::mem::size_of::<Rule>()
        + std::mem::size_of::<Type>()
        + std::mem::size_of::<Type1>()
        + std::mem::size_of::<Type2>()
        + std::mem::size_of::<Group>()
        + std::mem::size_of::<GroupEntry>()
        + std::mem::size_of::<ResolvedRule>()
        + 128);

fn ensure_text_storage(bytes: usize, limit: usize) -> Result<(), SchemaBuildError> {
    let required = bytes.checked_mul(STORAGE_PER_TEXT_BYTE).ok_or(SchemaBuildError::Overflow)?;
    if required > limit {
        return Err(SchemaBuildError::Limit {
            resource: SchemaResource::Allocation,
        });
    }
    Ok(())
}

/// Caller-selected bounds for a schema operation. Allocation bounds each
/// phase's retained storage; it is not a cumulative lifetime total.
#[derive(Clone, Copy, Debug)]
pub struct SchemaLimits {
    /// Maximum acquired source bytes.
    pub source_bytes: usize,
    /// Maximum published text bytes.
    pub output_bytes: usize,
    /// Maximum additional retained bytes in each construction phase. It also bounds the storage
    /// a re-read of the publication would take, checked at finish in every build so that debug
    /// and release accept the same values.
    pub allocation_bytes: usize,
    /// Maximum charged syntax inspections and publication steps.
    pub work: usize,
    /// Maximum nested syntax depth, with the root at one; the parser also caps it at 128.
    pub depth: usize,
}

/// Which caller-supplied schema bound was reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchemaResource {
    /// Source text.
    Source,
    /// Generated publication.
    Output,
    /// Additional retained storage.
    Allocation,
    /// Syntax inspections.
    Work,
    /// Nested syntax depth.
    Depth,
}

/// A refusal to build a checked schema value.
#[derive(Clone, Debug, thiserror::Error)]
pub enum SchemaBuildError {
    /// A located syntax refusal.
    #[error("schema syntax at line {line}, column {column}: {detail}")]
    Syntax {
        /// 1-based source line.
        line: u32,
        /// 1-based source column.
        column: u32,
        /// Syntax diagnostic.
        detail: String,
    },
    /// A reference with no rule.
    #[error("unresolved schema name {name:?} at line {line}")]
    Unresolved {
        /// Unresolved name.
        name: String,
        /// 1-based source line.
        line: u32,
    },
    /// A rule or comment is structurally invalid.
    #[error("invalid schema structure at index {rule}")]
    InvalidStructure {
        /// Zero-based rule or comment index; zero also denotes a whole-value mismatch.
        rule: usize,
    },
    /// A comment-bearing builder was asked for a comment-free shape.
    #[error("comments cannot be part of a shared shape")]
    CommentsInShape,
    /// A declared bound was exhausted.
    #[error("schema {resource:?} limit reached")]
    Limit {
        /// Exhausted resource.
        resource: SchemaResource,
    },
    /// Checked arithmetic could not represent a size.
    #[error("schema size cannot be represented")]
    Overflow,
    /// Storage reservation failed.
    #[error("schema storage reservation failed")]
    Allocation,
}

impl From<SyntaxError> for SchemaBuildError {
    fn from(error: SyntaxError) -> Self {
        Self::Syntax {
            line: error.line,
            column: error.column,
            detail: error.detail,
        }
    }
}

impl From<ResolutionError> for SchemaBuildError {
    fn from(error: ResolutionError) -> Self {
        match error {
            ResolutionError::Syntax { line, column, detail } => Self::Syntax { line, column, detail },
            ResolutionError::UnresolvedRule { name, line } => Self::Unresolved { name, line },
        }
    }
}

impl From<PrintFailure> for SchemaBuildError {
    fn from(error: PrintFailure) -> Self {
        match error {
            PrintFailure::Output => Self::Limit {
                resource: SchemaResource::Output,
            },
            PrintFailure::Work => Self::Limit {
                resource: SchemaResource::Work,
            },
            PrintFailure::Depth => Self::Limit {
                resource: SchemaResource::Depth,
            },
            PrintFailure::Overflow => Self::Overflow,
            PrintFailure::Allocation => Self::Allocation,
        }
    }
}

/// The immutable, resolved syntax shared by schemas of one shape.
#[derive(Debug)]
pub struct Shape {
    resolved: ResolvedSyntax,
    rules_text: String,
    #[cfg(debug_assertions)]
    pub(crate) normalized: String,
    #[cfg(debug_assertions)]
    pub(crate) parse_visits: usize,
}

impl Shape {
    /// The checked syntax, whose spans locate the retained rules text.
    #[must_use]
    pub fn ast(&self) -> &Cddl {
        self.resolved.ast()
    }

    /// The resolved rule table.
    #[must_use]
    pub fn rules(&self) -> &RuleTable {
        self.resolved.rules()
    }

    /// The comment-free rules text located by the checked syntax's spans.
    #[must_use]
    pub fn rules_text(&self) -> &str {
        &self.rules_text
    }
}

/// One checked, immutable schema value and its ordered comments.
#[derive(Debug)]
pub struct Schema {
    pub(crate) shape: Arc<Shape>,
    pub(crate) comments: Vec<Comment>,
    pub(crate) publication: String,
    #[cfg(debug_assertions)]
    pub(crate) limits: SchemaLimits,
    #[cfg(debug_assertions)]
    pub(crate) readback_allocation_bytes: usize,
}

impl Schema {
    /// Borrow the resolved syntax.
    #[must_use]
    pub fn shape(&self) -> &Shape {
        &self.shape
    }

    /// Share this schema's comment-free syntax with another checked value.
    #[must_use]
    pub fn shared_shape(&self) -> Arc<Shape> {
        Arc::clone(&self.shape)
    }

    /// Borrow comments in publication order.
    #[must_use]
    pub fn comments(&self) -> &[Comment] {
        &self.comments
    }
}

/// Unheld parsed or authored rules and comments.
#[derive(Debug)]
pub struct SchemaDraft {
    pub(crate) syntax: Cddl,
    pub(crate) comments: Vec<Comment>,
    pub(crate) original: Option<String>,
}

impl SchemaDraft {
    /// Convert an unheld draft into a checked builder; original text replay ends here.
    ///
    /// # Errors
    /// Refuses malformed or unordered draft comments and exhausted work or storage bounds,
    /// including storage acquisition failure.
    pub fn into_builder(self, limits: SchemaLimits) -> Result<SchemaBuilder, SchemaBuildError> {
        for (index, comment) in self.comments.iter().enumerate() {
            if !comment.is_well_formed() || index > 0 && self.comments[index - 1].position.order() > comment.position.order() {
                return Err(SchemaBuildError::InvalidStructure { rule: index });
            }
        }
        let count = self
            .syntax
            .rules
            .len()
            .checked_add(self.comments.len())
            .ok_or(SchemaBuildError::Overflow)?;
        let rule_storage = self
            .syntax
            .rules
            .len()
            .checked_mul(std::mem::size_of::<Rule>())
            .ok_or(SchemaBuildError::Overflow)?;
        let comment_storage = self
            .comments
            .len()
            .checked_mul(std::mem::size_of::<Comment>())
            .ok_or(SchemaBuildError::Overflow)?;
        let storage = rule_storage.checked_add(comment_storage).ok_or(SchemaBuildError::Overflow)?;
        if count > limits.work {
            return Err(SchemaBuildError::Limit {
                resource: SchemaResource::Work,
            });
        }
        if storage > limits.allocation_bytes {
            return Err(SchemaBuildError::Limit {
                resource: SchemaResource::Allocation,
            });
        }
        let mut builder = SchemaBuilder::new(limits);
        builder.rules = self.syntax.rules;
        builder.comments = self.comments;
        builder.work_used = count;
        Ok(builder)
    }
}

/// Read external CDDL as an unheld draft, retaining its complete original text.
///
/// # Errors
/// Refuses malformed text or exhausted source, storage, work or depth bounds.
pub fn parse_schema(text: &str, limits: SchemaLimits) -> Result<SchemaDraft, SchemaBuildError> {
    if text.len() > limits.source_bytes {
        return Err(SchemaBuildError::Limit {
            resource: SchemaResource::Source,
        });
    }
    ensure_text_storage(text.len(), limits.allocation_bytes)?;
    let initial_work = text.chars().count();
    if initial_work > limits.work {
        return Err(SchemaBuildError::Limit {
            resource: SchemaResource::Work,
        });
    }
    let (syntax, tokens, _) =
        parse_with_comments(text, limits.depth, limits.work, initial_work).map_err(|(error, limit)| match limit {
            Some(ParseLimit::Depth) => SchemaBuildError::Limit {
                resource: SchemaResource::Depth,
            },
            Some(ParseLimit::Work) => SchemaBuildError::Limit {
                resource: SchemaResource::Work,
            },
            None => SchemaBuildError::from(error),
        })?;
    let comments = collected(&syntax, tokens, text).map_err(|_| SchemaBuildError::Allocation)?;
    let mut original = String::new();
    original.try_reserve(text.len()).map_err(|_| SchemaBuildError::Allocation)?;
    original.push_str(text);
    Ok(SchemaDraft {
        syntax,
        comments,
        original: Some(original),
    })
}

/// The sole checked construction route for a schema value.
pub struct SchemaBuilder {
    pub(crate) rules: Vec<Rule>,
    pub(crate) shape: Option<Arc<Shape>>,
    pub(crate) comments: Vec<Comment>,
    pub(crate) limits: SchemaLimits,
    work_used: usize,
}

impl std::fmt::Debug for SchemaBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SchemaBuilder")
            .field("rule_count", &self.rules.len())
            .field("has_shared_shape", &self.shape.is_some())
            .field("comment_count", &self.comments.len())
            .field("limits", &self.limits)
            .field("work_used", &self.work_used)
            .finish()
    }
}

impl SchemaBuilder {
    /// Start an unheld, caller-bounded schema definition.
    #[must_use]
    pub fn new(limits: SchemaLimits) -> Self {
        Self {
            rules: Vec::new(),
            shape: None,
            comments: Vec::new(),
            limits,
            work_used: 0,
        }
    }

    /// Attach comments to an already checked shared shape.
    #[must_use]
    pub fn from_shape(shape: Arc<Shape>, limits: SchemaLimits) -> Self {
        Self {
            rules: Vec::new(),
            shape: Some(shape),
            comments: Vec::new(),
            limits,
            work_used: 0,
        }
    }

    /// Append one authored rule without cloning its syntax.
    ///
    /// # Errors
    /// Refuses mutation of a shared shape or exhausted rule storage.
    pub fn rule(&mut self, rule: Rule) -> Result<(), SchemaBuildError> {
        if self.shape.is_some() {
            drain_rules(vec![rule]);
            return Err(SchemaBuildError::InvalidStructure { rule: self.rules.len() });
        }
        let Some(next) = self.rules.len().checked_add(1) else {
            drain_rules(vec![rule]);
            return Err(SchemaBuildError::Overflow);
        };
        let Some(work_used) = self.work_used.checked_add(1) else {
            drain_rules(vec![rule]);
            return Err(SchemaBuildError::Overflow);
        };
        if work_used > self.limits.work {
            drain_rules(vec![rule]);
            return Err(SchemaBuildError::Limit {
                resource: SchemaResource::Work,
            });
        }
        let Some(storage) = next.checked_mul(std::mem::size_of::<Rule>()).and_then(|bytes| {
            self.comments
                .len()
                .checked_mul(std::mem::size_of::<Comment>())
                .and_then(|other| bytes.checked_add(other))
        }) else {
            drain_rules(vec![rule]);
            return Err(SchemaBuildError::Overflow);
        };
        if storage > self.limits.allocation_bytes {
            drain_rules(vec![rule]);
            return Err(SchemaBuildError::Limit {
                resource: SchemaResource::Allocation,
            });
        }
        if self.rules.try_reserve(1).is_err() {
            drain_rules(vec![rule]);
            return Err(SchemaBuildError::Allocation);
        }
        self.rules.push(rule);
        self.work_used = work_used;
        Ok(())
    }

    /// Append a comment at an authored top-level position.
    ///
    /// # Errors
    /// Refuses exhausted comment storage.
    pub fn comment(&mut self, comment: Comment) -> Result<(), SchemaBuildError> {
        if !comment.is_well_formed() {
            return Err(SchemaBuildError::InvalidStructure {
                rule: self.comments.len(),
            });
        }
        if self
            .comments
            .last()
            .is_some_and(|last| last.position.order() > comment.position.order())
        {
            return Err(SchemaBuildError::InvalidStructure {
                rule: self.comments.len(),
            });
        }
        let next = self.comments.len().checked_add(1).ok_or(SchemaBuildError::Overflow)?;
        let work_used = self.work_used.checked_add(1).ok_or(SchemaBuildError::Overflow)?;
        if work_used > self.limits.work {
            return Err(SchemaBuildError::Limit {
                resource: SchemaResource::Work,
            });
        }
        let comment_storage = next
            .checked_mul(std::mem::size_of::<Comment>())
            .ok_or(SchemaBuildError::Overflow)?;
        let rule_storage = self
            .rules
            .len()
            .checked_mul(std::mem::size_of::<Rule>())
            .ok_or(SchemaBuildError::Overflow)?;
        let storage = rule_storage.checked_add(comment_storage).ok_or(SchemaBuildError::Overflow)?;
        if storage > self.limits.allocation_bytes {
            return Err(SchemaBuildError::Limit {
                resource: SchemaResource::Allocation,
            });
        }
        self.comments.try_reserve(1).map_err(|_| SchemaBuildError::Allocation)?;
        self.comments.push(comment);
        self.work_used = work_used;
        Ok(())
    }

    fn checked_shape(&mut self) -> Result<Arc<Shape>, SchemaBuildError> {
        if let Some(shape) = &self.shape {
            return Ok(Arc::clone(shape));
        }
        if self.rules.is_empty() {
            return Err(SchemaBuildError::InvalidStructure { rule: 0 });
        }
        let syntax = Cddl {
            rules: std::mem::take(&mut self.rules),
            span: Span {
                start: 0,
                end: 0,
                line: 1,
                column: 1,
            },
        };
        let remaining = self.limits.work.saturating_sub(self.work_used);
        let (text, print_visits) = match printer::print_bounded(&syntax, self.limits.output_bytes, remaining, self.limits.depth) {
            Ok(result) => result,
            Err(error) => {
                drain_rules(syntax.rules);
                return Err(error.into());
            }
        };
        ensure_text_storage(text.len(), self.limits.allocation_bytes)?;
        self.work_used = self.work_used.checked_add(print_visits).ok_or(SchemaBuildError::Overflow)?;
        let initial_work = text.chars().count();
        let remaining = self.limits.work.saturating_sub(self.work_used);
        if initial_work > remaining {
            return Err(SchemaBuildError::Limit {
                resource: SchemaResource::Work,
            });
        }
        // A re-read refusal is located in this generated rules text, not the caller's draft.
        let (reparsed, _, parse_visits) =
            parse_with_comments(&text, self.limits.depth, remaining, initial_work).map_err(|(error, limit)| match limit {
                Some(ParseLimit::Depth) => SchemaBuildError::Limit {
                    resource: SchemaResource::Depth,
                },
                Some(ParseLimit::Work) => SchemaBuildError::Limit {
                    resource: SchemaResource::Work,
                },
                None => SchemaBuildError::from(error),
            })?;
        self.work_used = self
            .work_used
            .checked_add(initial_work)
            .and_then(|used| used.checked_add(parse_visits))
            .ok_or(SchemaBuildError::Overflow)?;
        let normalized = printer::print(&reparsed);
        let authored_normalized = printer::print(&syntax);
        if normalized != authored_normalized {
            return Err(SchemaBuildError::InvalidStructure { rule: 0 });
        }
        // Resolve the authored tree first so a draft's refusal locates its own source.
        resolve(syntax)?;
        let resolved = resolve(reparsed)?;
        Ok(Arc::new(Shape {
            resolved,
            rules_text: text,
            #[cfg(debug_assertions)]
            normalized,
            #[cfg(debug_assertions)]
            parse_visits,
        }))
    }

    /// Check rules, references, comments and publication before lending a Schema.
    ///
    /// # Errors
    /// Refuses invalid syntax, unresolved names, bad positions and resource limits, including
    /// the storage a re-read of the publication would take in any build.
    pub fn finish(mut self) -> Result<Schema, SchemaBuildError> {
        let shape = self.checked_shape()?;
        for comment in &self.comments {
            let index = match comment.position {
                CommentPosition::BeforeRule(index) | CommentPosition::AfterRule(index) => index,
                CommentPosition::End => continue,
            };
            if index >= shape.ast().rules.len() {
                return Err(SchemaBuildError::InvalidStructure { rule: index });
            }
        }
        let mut publication_limits = self.limits;
        publication_limits.work = publication_limits.work.saturating_sub(self.work_used);
        let publication = crate::publication::frozen_text(&shape, &self.comments, publication_limits)?;
        let readback_allocation_bytes = publication
            .len()
            .checked_mul(STORAGE_PER_TEXT_BYTE)
            .ok_or(SchemaBuildError::Overflow)?;
        if readback_allocation_bytes > self.limits.allocation_bytes {
            return Err(SchemaBuildError::Limit {
                resource: SchemaResource::Allocation,
            });
        }
        Ok(Schema {
            shape,
            comments: std::mem::take(&mut self.comments),
            publication,
            #[cfg(debug_assertions)]
            limits: self.limits,
            #[cfg(debug_assertions)]
            readback_allocation_bytes,
        })
    }

    /// Check and share a comment-free shape.
    ///
    /// # Errors
    /// Refuses comments, invalid syntax or exhausted bounds.
    pub fn finish_shape(mut self) -> Result<Arc<Shape>, SchemaBuildError> {
        if !self.comments.is_empty() {
            return Err(SchemaBuildError::CommentsInShape);
        }
        self.checked_shape()
    }
}

impl Drop for SchemaBuilder {
    fn drop(&mut self) {
        drain_rules(std::mem::take(&mut self.rules));
    }
}

/// Consume a hostile authored tree without relying on recursive `Box` drop.
fn drain_rules(rules: Vec<Rule>) {
    enum Node {
        Ty(Type),
        One(Type1),
        Atom(Type2),
        Group(Group),
        Entry(GroupEntry),
        Args(GenericArgs),
    }

    let mut pending = Vec::new();
    for rule in rules {
        match rule.body {
            RuleBody::Type(ty) => pending.push(Node::Ty(ty)),
            RuleBody::Group(entry) => pending.push(Node::Entry(*entry)),
        }
    }
    while let Some(node) = pending.pop() {
        match node {
            Node::Ty(ty) => pending.extend(ty.choices.into_iter().map(Node::One)),
            Node::One(one) => {
                pending.push(Node::Atom(one.target));
                if let Some(operation) = one.operation {
                    pending.push(Node::Atom(operation.operand));
                }
            }
            Node::Atom(atom) => match atom.kind {
                Type2Kind::Parenthesized(inner) | Type2Kind::Tagged { inner, .. } => pending.push(Node::Ty(*inner)),
                Type2Kind::Map(group) | Type2Kind::Array(group) => pending.push(Node::Group(group)),
                Type2Kind::EnumInline(group) => pending.push(Node::Group(*group)),
                Type2Kind::Typename { args, .. } | Type2Kind::Unwrap { args, .. } | Type2Kind::EnumGroup { args, .. } => {
                    if let Some(args) = args {
                        pending.push(Node::Args(args));
                    }
                }
                Type2Kind::Value(_) | Type2Kind::Representation { .. } | Type2Kind::Any => {}
            },
            Node::Group(group) => {
                for choice in group.choices {
                    pending.extend(choice.entries.into_iter().map(Node::Entry));
                }
            }
            Node::Entry(entry) => match entry.kind {
                GroupEntryKind::Member { key, value } => {
                    pending.push(Node::Ty(value));
                    if let Some(key) = key
                        && let MemberKeyKind::Type { key, .. } = key.kind
                    {
                        pending.push(Node::One(*key));
                    }
                }
                GroupEntryKind::Inline(group) => pending.push(Node::Group(group)),
            },
            Node::Args(args) => pending.extend(args.args.into_iter().map(Node::One)),
        }
    }
}
