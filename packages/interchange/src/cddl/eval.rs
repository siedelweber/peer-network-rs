//! Satisfaction over assigned and open theories.

use super::{OpenTheory, Theory};
use crate::{ContentKey, Document};

/// The outcome of `d ⊨ S`. Structural only: it inspects the shape and the
/// values of `d` against `S` and nothing else.
///
/// A negative outcome is a verdict and not an error — the document was
/// exactly the kind of thing the judgment takes, and the answer is no
/// (´[ROOT-crit:xchg:error-or-verdict]´).
///
/// ```
/// use pn_interchange::{satisfies_global, Content, Document, Envelope, NamespaceLabel, Version};
///
/// let label = NamespaceLabel::parse("com.example").expect("a label");
/// let document = Document::new(Envelope::new(label, Version::new(1, 0, 0)), Content::new());
/// assert!(satisfies_global(&document).holds());
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Satisfaction {
    /// The document satisfies the theory.
    Holds,
    /// It does not, and here is every way it failed, in ascending key
    /// order.
    Fails(Vec<Mismatch>),
}

impl Satisfaction {
    /// Whether the judgment is positive.
    ///
    /// ```
    /// use pn_interchange::Satisfaction;
    ///
    /// assert!(Satisfaction::Holds.holds());
    /// assert!(!Satisfaction::Fails(Vec::new()).holds());
    /// ```
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "INTERCHANGE",
            claim_owner = "ROOT",
            claim_label = "rule:observe:spans",
            source_item = "cddl::eval::Satisfaction::holds"
        ),
        ret
    )]
    pub fn holds(&self) -> bool {
        matches!(self, Satisfaction::Holds)
    }
}

pub use pn_document::MismatchKind;

/// One way a document failed a theory, located by content key where the
/// failure has one.
///
/// Keys 0 and 1 belong to the envelope and are no content keys, so
/// [`Mismatch::key`] is `None` for a failure at either; [`Mismatch::at`]
/// names the position in every case.
///
/// ```
/// use pn_interchange::{
///     satisfies, Content, ContentKey, Document, Envelope, NamespaceLabel, Satisfaction, Theory,
///     Value, Version,
/// };
///
/// let theory = Theory::parse(r#"e = {0 => "com.example", 1 => [1, 0, uint], 2 => tstr}"#)
///     .expect("an assignable theory");
/// let label = NamespaceLabel::parse("com.example").expect("a label");
/// let mut content = Content::new();
/// content.insert(ContentKey::new(2).expect("a content key"), Value::Unsigned(7));
/// let document = Document::new(Envelope::new(label, Version::new(1, 0, 0)), content);
///
/// let Satisfaction::Fails(mismatches) = satisfies(&document, &theory) else {
///     panic!("a uint is no tstr")
/// };
/// assert_eq!(mismatches[0].key().map(|key| key.get()), Some(2));
/// assert_eq!(mismatches[0].expected(), "tstr");
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Mismatch {
    key: Option<ContentKey>,
    at: Box<str>,
    expected: Box<str>,
    found: Box<str>,
    kind: MismatchKind,
}

impl Mismatch {
    /// The content key the failure concerns, where it concerns one.
    ///
    /// ```
    /// use pn_interchange::{
    ///     satisfies_global, Content, Document, Envelope, NamespaceLabel, Satisfaction, Version,
    /// };
    ///
    /// let label = NamespaceLabel::parse("com.example").expect("a label");
    /// let document = Document::new(Envelope::new(label, Version::new(1, 0, 0)), Content::new());
    /// assert!(matches!(satisfies_global(&document), Satisfaction::Holds));
    /// ```
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "INTERCHANGE",
            claim_owner = "ROOT",
            claim_label = "rule:observe:spans",
            source_item = "cddl::eval::Mismatch::key"
        ),
        ret
    )]
    pub fn key(&self) -> Option<ContentKey> {
        self.key
    }

    /// Where the failure stands, as a phrase: `key 3`, or `the document`.
    ///
    /// ```
    /// use pn_interchange::{satisfies, Content, Document, Envelope, NamespaceLabel, Satisfaction, Theory, Version};
    ///
    /// let theory = Theory::parse(r#"e = {0 => "com.other", 1 => [1, 0, uint]}"#)
    ///     .expect("an assignable theory");
    /// let label = NamespaceLabel::parse("com.example").expect("a label");
    /// let document = Document::new(Envelope::new(label, Version::new(1, 0, 0)), Content::new());
    ///
    /// let Satisfaction::Fails(mismatches) = satisfies(&document, &theory) else {
    ///     panic!("the label is pinned to another")
    /// };
    /// assert_eq!(mismatches[0].at(), "key 0");
    /// ```
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "INTERCHANGE",
            claim_owner = "ROOT",
            claim_label = "rule:observe:spans",
            source_item = "cddl::eval::Mismatch::at"
        ),
        ret
    )]
    pub fn at(&self) -> &str {
        &self.at
    }

    /// The type the theory writes at that position, as the normalized
    /// printer renders it.
    ///
    /// Normalized rather than quoted from the source, because a companion's
    /// wildcard was never written in any source
    /// (´[ROOT-dec:xchg:public-printer]´).
    ///
    /// ```
    /// use pn_interchange::{satisfies, Content, ContentKey, Document, Envelope, NamespaceLabel, Satisfaction, Theory, Value, Version};
    ///
    /// let theory = Theory::parse(r#"e = {0 => "com.example", 1 => [1, 0, uint], 2 => uint / tstr}"#)
    ///     .expect("an assignable theory");
    /// let label = NamespaceLabel::parse("com.example").expect("a label");
    /// let mut content = Content::new();
    /// content.insert(ContentKey::new(2).expect("a content key"), Value::Null);
    /// let document = Document::new(Envelope::new(label, Version::new(1, 0, 0)), content);
    ///
    /// let Satisfaction::Fails(mismatches) = satisfies(&document, &theory) else {
    ///     panic!("null is neither")
    /// };
    /// assert_eq!(mismatches[0].expected(), "uint / tstr");
    /// ```
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "INTERCHANGE",
            claim_owner = "ROOT",
            claim_label = "rule:observe:spans",
            source_item = "cddl::eval::Mismatch::expected"
        ),
        ret
    )]
    pub fn expected(&self) -> &str {
        &self.expected
    }

    /// What stood there, rendered for a diagnostic.
    ///
    /// ```
    /// use pn_interchange::{satisfies, Content, ContentKey, Document, Envelope, NamespaceLabel, Satisfaction, Theory, Value, Version};
    ///
    /// let theory = Theory::parse(r#"e = {0 => "com.example", 1 => [1, 0, uint], 2 => tstr}"#)
    ///     .expect("an assignable theory");
    /// let label = NamespaceLabel::parse("com.example").expect("a label");
    /// let mut content = Content::new();
    /// content.insert(ContentKey::new(2).expect("a content key"), Value::Unsigned(7));
    /// let document = Document::new(Envelope::new(label, Version::new(1, 0, 0)), content);
    ///
    /// let Satisfaction::Fails(mismatches) = satisfies(&document, &theory) else {
    ///     panic!("a uint is no tstr")
    /// };
    /// assert_eq!(mismatches[0].found(), "the unsigned integer 7");
    /// ```
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "INTERCHANGE",
            claim_owner = "ROOT",
            claim_label = "rule:observe:spans",
            source_item = "cddl::eval::Mismatch::found"
        ),
        ret
    )]
    pub fn found(&self) -> &str {
        &self.found
    }

    /// Which kind of failure this is.
    ///
    /// ```
    /// use pn_interchange::{satisfies, Content, Document, Envelope, MismatchKind, NamespaceLabel, Satisfaction, Theory, Version};
    ///
    /// let theory = Theory::parse(r#"e = {0 => "com.other", 1 => [1, 0, uint]}"#)
    ///     .expect("an assignable theory");
    /// let label = NamespaceLabel::parse("com.example").expect("a label");
    /// let document = Document::new(Envelope::new(label, Version::new(1, 0, 0)), Content::new());
    ///
    /// let Satisfaction::Fails(mismatches) = satisfies(&document, &theory) else {
    ///     panic!("the label is pinned to another")
    /// };
    /// assert_eq!(mismatches[0].kind(), MismatchKind::Unsatisfied);
    /// ```
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "INTERCHANGE",
            claim_owner = "ROOT",
            claim_label = "rule:observe:spans",
            source_item = "cddl::eval::Mismatch::kind"
        ),
        ret
    )]
    pub fn kind(&self) -> MismatchKind {
        self.kind
    }

    /// A failure with no key of its own: the theory itself is unusable.
    fn whole(expected: String, found: String) -> Mismatch {
        Mismatch {
            key: None,
            at: "the document".into(),
            expected: expected.into(),
            found: found.into(),
            kind: MismatchKind::Unsatisfied,
        }
    }
}

/// Whether a document satisfies an assigned theory.
///
/// Total: a [`Theory`] exists only downstream of a successful
/// [`Theory::parse`], which compiled every pattern and refused every
/// operator this crate does not evaluate, so there is nothing left for the
/// judgment to fail *to compute* (´[ROOT-judg:xchg:satisfaction-total]´).
///
/// ```
/// use pn_interchange::{
///     satisfies, Content, ContentKey, Document, Envelope, NamespaceLabel, Theory, Value, Version,
/// };
///
/// let theory = Theory::parse(r#"e = {0 => "com.example", 1 => [1, 2, uint], 2 => tstr}"#)
///     .expect("an assignable theory");
/// let label = NamespaceLabel::parse("com.example").expect("a label");
/// let mut content = Content::new();
/// content.insert(
///     ContentKey::new(2).expect("a content key"),
///     Value::Text("hello".to_owned().into()),
/// );
///
/// let document = Document::new(Envelope::new(label.clone(), Version::new(1, 2, 9)), content);
/// assert!(satisfies(&document, &theory).holds());
///
/// // The minor is pinned, so a document stamped 1.3 is not this theory's.
/// let other = Document::new(Envelope::new(label, Version::new(1, 3, 0)), Content::new());
/// assert!(!satisfies(&other, &theory).holds());
/// ```
#[must_use]
#[tracing::instrument(
    name = "rule:observe:spans",
    fields(
        execution_owner = "INTERCHANGE",
        claim_owner = "ROOT",
        claim_label = "rule:observe:spans",
        source_item = "cddl::eval::satisfies"
    ),
    ret
)]
pub fn satisfies(d: &Document, s: &Theory) -> Satisfaction {
    judge(d, &s.prepared)
}

/// Whether a document satisfies an open companion — the tolerant judgment.
///
/// The companion frees the minor and admits unknown content keys, so a
/// document stamped above the reader's ceiling can still be judged against
/// the greatest theory the reader holds.
///
/// ```
/// use pn_interchange::{
///     satisfies, satisfies_open, Content, ContentKey, Document, Envelope, NamespaceLabel, Theory,
///     Value, Version,
/// };
///
/// let theory = Theory::parse(r#"e = {0 => "com.example", 1 => [1, 2, uint], 2 => tstr}"#)
///     .expect("an assignable theory");
/// let open = theory.open_companion();
///
/// let label = NamespaceLabel::parse("com.example").expect("a label");
/// let mut content = Content::new();
/// content.insert(
///     ContentKey::new(2).expect("a content key"),
///     Value::Text("hello".to_owned().into()),
/// );
/// content.insert(ContentKey::new(9).expect("a content key"), Value::Bool(true));
/// let later = Document::new(Envelope::new(label, Version::new(1, 5, 0)), content);
///
/// // Stamped above the theory's minor, and carrying a key it never named.
/// assert!(!satisfies(&later, &theory).holds());
/// assert!(satisfies_open(&later, &open).holds());
/// ```
#[must_use]
#[tracing::instrument(
    name = "rule:observe:spans",
    fields(
        execution_owner = "INTERCHANGE",
        claim_owner = "ROOT",
        claim_label = "rule:observe:spans",
        source_item = "cddl::eval::satisfies_open"
    ),
    ret
)]
pub fn satisfies_open(d: &Document, s: &OpenTheory) -> Satisfaction {
    let (cddl, table, patterns) = s.parts();
    judge_parts(d, cddl, table, patterns)
}

/// Whether a document satisfies the base theory.
///
/// Constitutionally prior: reached without dispatch, and satisfied by every
/// document before any assignment is consulted.
///
/// ```
/// use pn_interchange::{
///     satisfies_global, Content, ContentKey, Document, Envelope, NamespaceLabel, Value, Version,
/// };
///
/// let label = NamespaceLabel::parse("com.example.thing").expect("a label");
/// let mut content = Content::new();
/// content.insert(ContentKey::new(4).expect("a content key"), Value::Null);
/// let document = Document::new(Envelope::new(label, Version::new(3, 1, 4)), content);
/// assert!(satisfies_global(&document).holds());
/// ```
#[must_use]
#[tracing::instrument(
    name = "rule:observe:spans",
    fields(
        execution_owner = "INTERCHANGE",
        claim_owner = "ROOT",
        claim_label = "rule:observe:spans",
        source_item = "cddl::eval::satisfies_global"
    ),
    ret
)]
pub fn satisfies_global(d: &Document) -> Satisfaction {
    match super::global().prepared.as_ref() {
        Some(prepared) => judge(d, prepared),
        None => Satisfaction::Fails(vec![Mismatch::whole(
            "the base theory of the conventions".to_owned(),
            "a base theory this build could not parse".to_owned(),
        )]),
    }
}

/// The judgment over an assigned, open or base instrument.
fn judge(d: &Document, prepared: &pn_document::PreparedTheory) -> Satisfaction {
    let value = d.to_value();
    from_evaluation(pn_document::evaluation::judge_map(&value, prepared))
}

fn judge_parts(
    d: &Document,
    cddl: &pn_cddl_serde::ast::Cddl,
    table: &pn_cddl_serde::RuleTable,
    patterns: &std::collections::BTreeMap<usize, pn_document::evaluation::regexp::XsdPattern>,
) -> Satisfaction {
    from_evaluation(pn_document::evaluation::judge_map_parts(&d.to_value(), cddl, table, patterns))
}

fn from_evaluation(evaluation: pn_document::evaluation::Evaluation) -> Satisfaction {
    match evaluation {
        pn_document::evaluation::Evaluation::Holds => Satisfaction::Holds,
        pn_document::evaluation::Evaluation::Fails(faults) => Satisfaction::Fails(
            faults
                .into_iter()
                .map(|fault| {
                    let (key, at, expected, found, kind) = fault.into_parts();
                    Mismatch {
                        key: key.and_then(|key| ContentKey::new(key).ok()),
                        at,
                        expected,
                        found,
                        kind,
                    }
                })
                .collect(),
        ),
    }
}
