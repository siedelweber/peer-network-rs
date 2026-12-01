//! mod:module:cddl
//!
//! CDDL, the description language of the interchange conventions.
//!
//! The conventions adopt "CDDL (RFC 8610) entire", narrowing the operator
//! vocabulary nowhere, and the assignable fragment is structural rather
//! than lexical — so fragment membership and the key-by-key identity
//! comparison are both questions about a *whole parsed theory*. Neither is
//! answerable over a theory the crate could not parse. Parsing is
//! therefore complete even where evaluation is not
//! (´[PEERNETWORK-dec:xchg:cddl-coverage]´).
//!
//! # The modules
//!
//! | Module | Role |
//! |---|---|
//! | `pn_cddl_serde` (imported as `ast`, `lex`, `parse`, `printer`, `resolve`) | the notation: tokenizer, syntax tree, parser, printer, rule table |
//! | [`fragment`] | assignable-fragment membership |
//! | [`companion`] | open-companion derivation |
//! | [`inclusion`] | minor inclusion, key by key |
//! | [`restraint`] | the restraint report over an assigned theory |
//! | [`eval`] | satisfaction over assigned, open and base theories, through pn-document |
//! | `pn_document` | the evaluator, its controls and patterns |

pub(crate) mod companion;
pub(crate) mod eval;
pub(crate) mod fragment;
pub(crate) mod inclusion;
pub(crate) mod restraint;

use pn_cddl_serde::{ast, lex, parse, printer, resolve};

pub use companion::OpenTheory;
pub use eval::{Mismatch, MismatchKind, Satisfaction, satisfies, satisfies_global, satisfies_open};
pub use inclusion::{Inclusion, InclusionBreach, check_inclusion};
pub use restraint::{ImplicitReach, Provision, Restrained, RestraintReport};

use std::sync::OnceLock;

#[cfg(test)]
use ast::{Operation, Operator};
use fragment::Fragment;
use lex::{Span, SyntaxError};
use pn_cddl_serde::ResolutionError;
#[cfg(test)]
use pn_document::evaluation::EVALUABLE;
#[cfg(test)]
use pn_document::evaluation::regexp::XsdPattern;
use pn_document::evaluation::{PrepareError, PreparedTheory, prepare_syntax};

use crate::error::TheoryError;
use crate::{ContentKey, NamespaceLabel};

/// An assigned theory: a sentence of the assignable fragment, parsed,
/// resolved, and evaluable. Immutable.
///
/// ```
/// use pn_envelope::Theory;
///
/// let theory = Theory::parse(
///     r#"example = {0 => "com.company.example", 1 => [1, 2, uint], 2 => tstr}"#,
/// )
/// .expect("an assignable theory");
/// assert_eq!(theory.label().as_str(), "com.company.example");
/// assert_eq!(theory.coordinate(), (1, 2));
/// ```
#[derive(Clone, Debug)]
pub struct Theory {
    source: Box<str>,
    pub(crate) prepared: PreparedTheory,
    fragment: Fragment,
}

impl Theory {
    /// Parse, check fragment membership, resolve every reference, compile
    /// every `.regexp` pattern, and verify every control operator is one
    /// the document evaluator evaluates. Every failure mode is a [`TheoryError`].
    ///
    /// The order is the pipeline's, and it is visible in the refusals: a
    /// theory that is not in the fragment is refused as such even where it
    /// also references an undefined rule, because membership is a question
    /// about the root map alone and answering it first gives the more
    /// useful diagnostic.
    ///
    /// Patterns are compiled here and executed nowhere, which is what makes
    /// satisfaction total once a `Theory` exists.
    ///
    /// ```
    /// use pn_envelope::{Theory, TheoryError};
    ///
    /// let err = Theory::parse(r#"e = {0 => "com.example", 1 => [0, 0, uint], 2 => bstr .cbor any}"#)
    ///     .expect_err("`.cbor` is outside the evaluable subset");
    /// assert!(matches!(err, TheoryError::Unevaluable { ref operator } if operator == ".cbor"));
    /// ```
    ///
    /// # Errors
    /// Returns a located syntax error, a fragment refusal, or an unsupported-operator or regular-expression error.
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "ENVELOPE",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "theory::Theory::parse"
        ),
        ret
    )]
    pub fn parse(source: &str) -> Result<Theory, TheoryError> {
        let cddl = parse::parse(source).map_err(syntax)?;
        let fragment = fragment::check(&cddl)?;
        let resolved = resolve::resolve(cddl).map_err(resolution)?;
        let prepared = prepare_syntax(resolved).map_err(preparation)?;

        Ok(Theory {
            source: source.into(),
            prepared,
            fragment,
        })
    }

    /// The source as given, byte for byte.
    ///
    /// This, and not [`Theory::to_cddl`], is what a consumer stores and
    /// compares: the printed form is normalized and its exact shape is not
    /// promised across versions.
    ///
    /// ```
    /// use pn_envelope::Theory;
    ///
    /// let source = r#"e = {0 => "com.example",  1 => [0, 0, uint]}"#;
    /// let theory = Theory::parse(source).expect("an assignable theory");
    /// assert_eq!(theory.source(), source);
    /// ```
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "ENVELOPE",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "theory::Theory::source"
        ),
        ret
    )]
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The label pinned at key 0.
    ///
    /// ```
    /// use pn_envelope::Theory;
    ///
    /// let theory = Theory::parse(r#"e = {0 => "com.example", 1 => [0, 0, uint]}"#)
    ///     .expect("an assignable theory");
    /// assert_eq!(theory.label().as_str(), "com.example");
    /// ```
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "ENVELOPE",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "theory::Theory::label"
        ),
        ret
    )]
    pub fn label(&self) -> &NamespaceLabel {
        self.fragment.label()
    }

    /// The major and minor pinned at key 1; patch is free.
    ///
    /// ```
    /// use pn_envelope::Theory;
    ///
    /// let theory = Theory::parse(r#"e = {0 => "com.example", 1 => [3, 4, uint]}"#)
    ///     .expect("an assignable theory");
    /// assert_eq!(theory.coordinate(), (3, 4));
    /// ```
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "ENVELOPE",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "theory::Theory::coordinate"
        ),
        ret
    )]
    pub fn coordinate(&self) -> (u64, u64) {
        self.fragment.coordinate()
    }

    /// The content keys the theory enumerates, in ascending key order.
    ///
    /// ```
    /// use pn_envelope::Theory;
    ///
    /// let theory = Theory::parse(
    ///     r#"e = {0 => "com.example", 1 => [0, 0, uint], 7 => bstr, ? 2 => tstr}"#,
    /// )
    /// .expect("an assignable theory");
    /// let keys: Vec<u64> = theory.slots().map(|slot| slot.key().get()).collect();
    /// assert_eq!(keys, [2, 7]);
    /// ```
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "ENVELOPE",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "theory::Theory::slots"
        ),
        ret
    )]
    pub fn slots(&self) -> impl Iterator<Item = KeySlot<'_>> + '_ {
        self.fragment.slots().iter().map(|slot| KeySlot {
            key: slot.key(),
            required: slot.required(),
            type_source: self.slice(slot.type_span()),
        })
    }

    /// The slot at one content key, where the theory enumerates it.
    ///
    /// ```
    /// use pn_envelope::Theory;
    ///
    /// let theory = Theory::parse(r#"e = {0 => "com.example", 1 => [0, 0, uint], 2 => tstr}"#)
    ///     .expect("an assignable theory");
    /// assert!(theory.slot(2).is_some());
    /// assert!(theory.slot(3).is_none());
    /// ```
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "ENVELOPE",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "theory::Theory::slot"
        ),
        ret
    )]
    pub fn slot(&self, key: u64) -> Option<KeySlot<'_>> {
        self.slots().find(|slot| slot.key.get() == key)
    }

    /// Normalized CDDL, for diagnostics and for structural comparison.
    ///
    /// What this prints is a normal form and not the source: comments are
    /// gone, layout is fixed, and the exact shape is not stable across
    /// versions of this crate. A consumer diffing it against a stored
    /// string relies on something the crate does not promise, and wants
    /// [`Theory::source`] instead.
    ///
    /// ```
    /// use pn_envelope::Theory;
    ///
    /// let theory = Theory::parse("e = {0 => \"com.example\", ; a comment\n 1 => [0, 0, uint]}")
    ///     .expect("an assignable theory");
    /// assert_eq!(theory.to_cddl(), "e = {0 => \"com.example\", 1 => [0, 0, uint]}\n");
    /// ```
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "ENVELOPE",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "theory::Theory::to_cddl"
        ),
        ret
    )]
    pub fn to_cddl(&self) -> String {
        printer::print(self.prepared.ast())
    }

    /// The open companion: this theory with the minor position of key 1
    /// freed to `uint` and the base theory's wildcard joining the map.
    ///
    /// Derived, total, and of a different type — no registry takes an
    /// [`OpenTheory`]. Every content key keeps its type and its
    /// requiredness: the derivation makes exactly two edits and no third.
    ///
    /// ```
    /// use pn_envelope::Theory;
    ///
    /// let theory = Theory::parse(r#"e = {0 => "com.example", 1 => [1, 2, uint]}"#)
    ///     .expect("an assignable theory");
    /// let open = theory.open_companion();
    /// assert!(open.to_cddl().contains("1 => [1, uint, uint]"));
    /// assert!(open.to_cddl().ends_with("* (uint .gt 1) => any}\n"));
    /// ```
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "ENVELOPE",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "theory::Theory::open_companion"
        ),
        ret
    )]
    pub fn open_companion(&self) -> OpenTheory {
        companion::derive(self)
    }

    /// Which positions of this theory reach a restrained value, and how.
    ///
    /// The report is computed, never enforced: a theory reaching a float
    /// through `any` is refused where it is acquired, and the report is
    /// what such a refusal carries. Nothing here changes what a document
    /// satisfies (´[PEERNETWORK-dec:xchg:restraint-enforcement]´).
    ///
    /// ```
    /// use pn_envelope::Theory;
    ///
    /// let named = Theory::parse(r#"e = {0 => "com.example", 1 => [0, 0, uint], 2 => float64}"#)
    ///     .expect("an assignable theory");
    /// assert!(named.restraint().is_restrained());
    ///
    /// let reaching = Theory::parse(r#"e = {0 => "com.example", 1 => [0, 0, uint], 2 => any}"#)
    ///     .expect("an assignable theory");
    /// assert_eq!(reaching.restraint().implicit_reaches().count(), 3);
    /// ```
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "ENVELOPE",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "theory::Theory::restraint"
        ),
        ret
    )]
    pub fn restraint(&self) -> RestraintReport {
        restraint::report(self)
    }

    fn slice(&self, span: Span) -> &str {
        self.source.get(span.start..span.end).unwrap_or_default()
    }
}

/// One enumerated content key of an assigned theory.
///
/// ```
/// use pn_envelope::Theory;
///
/// let theory = Theory::parse(
///     r#"e = {0 => "com.example", 1 => [0, 0, uint], ? 2 => tstr .size 3}"#,
/// )
/// .expect("an assignable theory");
/// let slot = theory.slot(2).expect("key 2 is enumerated");
/// assert_eq!(slot.key().get(), 2);
/// assert!(!slot.required());
/// assert_eq!(slot.type_source(), "tstr .size 3");
/// ```
#[derive(Copy, Clone, Debug)]
pub struct KeySlot<'a> {
    key: ContentKey,
    required: bool,
    type_source: &'a str,
}

impl<'a> KeySlot<'a> {
    /// The key, always greater than 1.
    ///
    /// ```
    /// use pn_envelope::Theory;
    ///
    /// let theory = Theory::parse(r#"e = {0 => "com.example", 1 => [0, 0, uint], 4 => tstr}"#)
    ///     .expect("an assignable theory");
    /// assert_eq!(theory.slot(4).expect("key 4").key().get(), 4);
    /// ```
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "ENVELOPE",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "theory::KeySlot < 'a >::key"
        ),
        ret
    )]
    pub fn key(&self) -> ContentKey {
        self.key
    }

    /// Whether a document must carry this key: false exactly where the
    /// theory marked the entry optional.
    ///
    /// ```
    /// use pn_envelope::Theory;
    ///
    /// let theory = Theory::parse(
    ///     r#"e = {0 => "com.example", 1 => [0, 0, uint], 2 => tstr, ? 3 => tstr}"#,
    /// )
    /// .expect("an assignable theory");
    /// assert!(theory.slot(2).expect("key 2").required());
    /// assert!(!theory.slot(3).expect("key 3").required());
    /// ```
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "ENVELOPE",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "theory::KeySlot < 'a >::required"
        ),
        ret
    )]
    pub fn required(&self) -> bool {
        self.required
    }

    /// The type expression at this key, **as written in the source**.
    ///
    /// This is a slice of [`Theory::source`], for display: it carries the
    /// theory author's spelling, whitespace and all, and two theories
    /// writing the same type differently produce different strings here.
    /// It is therefore not an identity: whether two keys carry the same
    /// type is decided by the normalized printer and never by comparing
    /// these slices.
    ///
    /// ```
    /// use pn_envelope::Theory;
    ///
    /// let theory = Theory::parse(
    ///     r#"e = {0 => "com.example", 1 => [0, 0, uint], 2 => uint  /  tstr}"#,
    /// )
    /// .expect("an assignable theory");
    /// assert_eq!(theory.slot(2).expect("key 2").type_source(), "uint  /  tstr");
    /// ```
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "ENVELOPE",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "theory::KeySlot < 'a >::type_source"
        ),
        ret
    )]
    pub fn type_source(&self) -> &'a str {
        self.type_source
    }
}

/// The base theory, satisfied by every document before any assignment is
/// consulted. Constitutionally prior: reached without dispatch.
///
/// ```
/// use pn_envelope::global;
///
/// assert!(global().source().contains("namespace-form"));
/// ```
#[tracing::instrument(
    name = "rule:observe:spans",
    fields(
        execution_owner = "ENVELOPE",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "theory::global"
    ),
    ret
)]
pub fn global() -> &'static BaseTheory {
    static GLOBAL: OnceLock<BaseTheory> = OnceLock::new();
    GLOBAL.get_or_init(BaseTheory::build)
}

/// The conventions' base theory, verbatim.
///
/// Constructed from its own CDDL text rather than from a hand-built tree,
/// so that the theory the crate applies and the theory the conventions
/// publish are the same string.
const GLOBAL_SOURCE: &str = r#"global = {
  0 => namespace-label,
  1 => version,
  * (uint .gt 1) => any
}

version = [major: uint, minor: uint, patch: uint]

namespace-label = namespace-form .size (3..255)

namespace-form = tstr .regexp "[a-z0-9]([a-z0-9-]*[a-z0-9])?(\\.[a-z0-9]([a-z0-9-]*[a-z0-9])?)+"
"#;

/// The base theory: a theory of the description language that is not in the
/// assignable fragment and never could be.
///
/// It is a distinct type from [`Theory`] for that reason. Its wildcard is
/// what an assigned theory replaces by enumeration, and its key 0 is a type
/// rather than a pin, so every clause of fragment membership it fails, it
/// fails by design.
#[derive(Debug)]
pub struct BaseTheory {
    prepared: Option<PreparedTheory>,
}

impl BaseTheory {
    /// The base theory's CDDL, byte for byte as the conventions write it.
    ///
    /// ```
    /// use pn_envelope::global;
    ///
    /// assert!(global().source().starts_with("global = {"));
    /// ```
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "ENVELOPE",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "theory::BaseTheory::source"
        ),
        ret
    )]
    pub fn source(&self) -> &'static str {
        GLOBAL_SOURCE
    }

    /// Normalized CDDL, on the same terms as [`Theory::to_cddl`].
    ///
    /// ```
    /// use pn_envelope::global;
    ///
    /// assert!(global().to_cddl().starts_with("global = {0 => namespace-label"));
    /// ```
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "ENVELOPE",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "theory::BaseTheory::to_cddl"
        ),
        ret
    )]
    pub fn to_cddl(&self) -> String {
        match &self.prepared {
            Some(prepared) => printer::print(prepared.ast()),
            None => GLOBAL_SOURCE.to_owned(),
        }
    }

    /// The compiled pattern of a rule that carries one `.regexp`.
    ///
    /// Read out of the parsed theory rather than from a copy of the pattern
    /// text, which is what lets the cross-check of the two label
    /// recognizers be a check and not a restatement
    /// (´[PEERNETWORK-verif:xchg:label-pattern-crosscheck]´).
    #[cfg(test)]
    pub(crate) fn pattern_of(&self, rule: &str) -> Option<&XsdPattern> {
        let prepared = self.prepared.as_ref()?;
        let body = prepared.rules().get(rule)?.body();
        let mut found = None;
        let _ = ast::for_each_operation::<()>(body, &mut |operation| {
            if found.is_none() && is_control(operation, "regexp") {
                found = prepared.pattern_at(operation.operand.span.start);
            }
            Ok(())
        });
        found
    }

    /// `None` where the shipped base theory did not go through the
    /// pipeline, which would mean this crate cannot read the conventions'
    /// own schema. It fails closed — no pattern, no normalized form — and a
    /// unit test keeps the case theoretical.
    fn build() -> BaseTheory {
        BaseTheory {
            prepared: prepare(GLOBAL_SOURCE).ok(),
        }
    }
}

/// Parse, resolve, and compile: everything `Theory::parse` does except
/// decide fragment membership, which the base theory does not satisfy.
fn prepare(source: &str) -> Result<PreparedTheory, TheoryError> {
    let cddl = parse::parse(source).map_err(syntax)?;
    let resolved = resolve::resolve(cddl).map_err(resolution)?;
    prepare_syntax(resolved).map_err(preparation)
}

#[cfg(test)]
fn is_control(operation: &Operation, name: &str) -> bool {
    matches!(&operation.operator, Operator::Control(control) if control.text == name)
}

fn preparation(error: PrepareError) -> TheoryError {
    match error {
        PrepareError::Syntax(error) => syntax(error),
        PrepareError::UnsupportedControl { operator } => TheoryError::Unevaluable { operator },
        PrepareError::Regexp(error) => TheoryError::Regexp(error),
    }
}

fn syntax(error: SyntaxError) -> TheoryError {
    TheoryError::Syntax {
        line: error.line,
        column: error.column,
        detail: error.detail,
    }
}

fn resolution(error: ResolutionError) -> TheoryError {
    match error {
        ResolutionError::Syntax { line, column, detail } => TheoryError::Syntax { line, column, detail },
        ResolutionError::UnresolvedRule { name, line } => TheoryError::UnresolvedRule { name, line },
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// An incomplete pattern escape retains its located syntax refusal after preparation.
    /// ´test:unit:regexp-escape-refusal-preserves-location´
    #[test]
    fn regexp_escape_refusal_preserves_location() {
        let source = r#"e = {0 => "com.example", 1 => [0, 0, uint], 2 => tstr .regexp "\u12"}"#;
        let error = Theory::parse(source).expect_err("incomplete escape");
        assert!(matches!(
            error,
            TheoryError::Syntax { line: 1, column: 63, ref detail }
                if detail == "text literal carries an incomplete \\u escape"
        ));
    }

    /// The label alphabet, the separator, and a selection of near misses.
    const ALPHABET: [char; 10] = ['a', 'b', '0', '9', '-', '.', 'A', '_', ' ', 'ä'];

    fn near_label() -> impl Strategy<Value = String> {
        proptest::collection::vec(proptest::sample::select(ALPHABET.as_slice()), 0..12)
            .prop_map(|chars| chars.into_iter().collect())
    }

    fn namespace_form() -> &'static XsdPattern {
        match global().pattern_of("namespace-form") {
            Some(pattern) => pattern,
            None => panic!("the base theory has no compiled namespace-form pattern"),
        }
    }

    proptest! {
        /// The crate recognizes namespace labels twice by two independent
        /// routes — the ABNF scanner and the base theory's `.regexp` — and
        /// the two agreeing is a checkable fact
        /// (`adr/010-interchange-design.md`, (´[PEERNETWORK-verif:xchg:label-pattern-crosscheck]´)). The pattern
        /// is read out of the parsed base theory, so the check holds for
        /// whatever pattern the conventions ship.
        ///
        /// The full biconditional: the scanner accepts a near miss exactly
        /// when the pattern matches it. Anchored matching
        /// (´[PEERNETWORK-dec:xchg:regexp-engine]´) is what lets it hold in both
        /// directions — an unanchored matcher would answer true for every
        /// near miss that merely *contains* a label, and only the forward
        /// half would survive.
        #[doc = "´claim:cddl:sampled-near-labels-have-agreeing-recognizers´"]
        #[doc = "´test:unit:the-two-label-recognizers-agree´"]
        #[test]
        fn the_two_label_recognizers_agree(text in near_label()) {
            prop_assert_eq!(
                crate::NamespaceLabel::parse(&text).is_ok(),
                namespace_form().is_match(&text).expect("within budget"),
                "the scanner and the pattern disagree about {:?}",
                text
            );
        }

        /// Every label the ABNF scanner accepts, the conventions' pattern
        /// matches — the forward half of the biconditional above, called out
        /// on its own because it is what would catch a pattern that had
        /// drifted from the grammar.
        #[doc = "´claim:cddl:sampled-scanner-labels-match-the-schema-pattern´"]
        #[doc = "´test:unit:the-pattern-matches-every-label-the-scanner-accepts´"]
        #[test]
        fn the_pattern_matches_every_label_the_scanner_accepts(text in near_label()) {
            if crate::NamespaceLabel::parse(&text).is_ok() {
                prop_assert!(
                    namespace_form().is_match(&text).expect("within budget"),
                    "the scanner accepted {:?} and the pattern did not match it",
                    text
                );
            }
        }
    }

    /// Claim: The ABNF scanner and the conventions' compiled pattern agree on the labels checked here by hand.
    /// ´claim:cddl:the-two-label-recognizers-agree-by-hand´
    /// ´test:unit:the-pattern-matches-labels-the-scanner-accepts-by-hand´
    #[test]
    fn the_pattern_matches_labels_the_scanner_accepts_by_hand() {
        for label in ["com.example", "a.b", "a-b.c9", "0.0", "com.example.thing"] {
            assert!(crate::NamespaceLabel::parse(label).is_ok(), "{label}");
            assert!(namespace_form().is_match(label).expect("within budget"), "{label}");
        }
    }

    /// Claim: The conventions' base theory parses, resolves and compiles like any other source.
    /// ´claim:cddl:the-base-theory-goes-through-the-pipeline´
    /// ´test:unit:the-base-theory-goes-through-the-pipeline´
    #[test]
    fn the_base_theory_goes_through_the_pipeline() {
        assert!(
            global().prepared.is_some(),
            "the conventions' own base theory did not parse, resolve, and compile"
        );
    }

    /// The expected source is what reaches the engine, `\.`, and not what the
    /// CDDL literal writes for it, `\\.`.
    ///
    /// Claim: The pattern the base theory compiles is what reaches the engine, one level of escaping already undone.
    /// ´claim:cddl:the-compiled-pattern-is-what-reaches-the-engine´
    /// ´test:unit:the-base-theory-carries-the-conventions-pattern´
    #[test]
    fn the_base_theory_carries_the_conventions_pattern() {
        let Some(pattern) = global().pattern_of("namespace-form") else {
            panic!("the base theory has no compiled namespace-form pattern")
        };
        assert_eq!(
            pattern.source(),
            r"[a-z0-9]([a-z0-9-]*[a-z0-9])?(\.[a-z0-9]([a-z0-9-]*[a-z0-9])?)+"
        );
    }

    /// Claim: Reading the unpinned global source as an assigned theory fails, preserving the distinction between the base and assignable theories.
    /// (´claim:theories:the-base-theory-is-not-assignable´)
    /// ´test:unit:the-base-theory-is-not-in-the-assignable-fragment´
    #[test]
    fn the_base_theory_is_not_in_the_assignable_fragment() {
        assert!(Theory::parse(GLOBAL_SOURCE).is_err());
    }

    /// Claim: A pattern reached through a rule reference is compiled along with the theory.
    /// ´claim:cddl:a-pattern-behind-a-reference-is-compiled´
    /// ´test:unit:a-pattern-reached-through-a-rule-reference-is-compiled´
    #[test]
    fn a_pattern_reached_through_a_rule_reference_is_compiled() {
        let theory = Theory::parse(concat!(
            "e = {0 => \"com.example\", 1 => [0, 0, uint], 2 => tstr .regexp shape}\n",
            "shape = \"a+\"\n",
        ))
        .expect("an assignable theory");
        assert_eq!(theory.prepared.pattern_count(), 1);
    }

    /// Claim: An unclosed character class in a theory returns a `Regexp` error during parsing, preventing malformed patterns from reaching document evaluation.
    /// (´claim:theories:a-pattern-is-compiled-at-parse´)
    /// ´test:unit:a-malformed-pattern-is-refused-at-parse´
    #[test]
    fn a_malformed_pattern_is_refused_at_parse() {
        let error = Theory::parse(r#"e = {0 => "com.example", 1 => [0, 0, uint], 2 => tstr .regexp "[a-"}"#)
            .expect_err("the pattern is malformed");
        assert!(matches!(error, TheoryError::Regexp(_)));
    }

    /// Claim: Every operator of the evaluable subset is admitted in a theory.
    /// ´claim:cddl:every-operator-of-the-subset-is-admitted´
    /// ´test:unit:every-operator-of-the-subset-is-admitted´
    #[test]
    fn every_operator_of_the_subset_is_admitted() {
        for operator in EVALUABLE {
            let source = format!(r#"e = {{0 => "com.example", 1 => [0, 0, uint], 2 => tstr .{operator} "a"}}"#);
            assert!(Theory::parse(&source).is_ok(), ".{operator} should be admitted");
        }
    }

    /// Claim: The cbor, cborseq, within and and fixtures return `Unevaluable` naming their operator, preserving explicit refusal outside the evaluable subset.
    /// (´claim:theories:an-operator-outside-the-subset-is-unevaluable´)
    /// ´test:unit:the-operators-outside-the-subset-are-refused´
    #[test]
    fn the_operators_outside_the_subset_are_refused() {
        for operator in ["cbor", "cborseq", "within", "and"] {
            let source = format!(r#"e = {{0 => "com.example", 1 => [0, 0, uint], 2 => bstr .{operator} any}}"#);
            match Theory::parse(&source) {
                Err(TheoryError::Unevaluable { operator: named }) => {
                    assert_eq!(named, format!(".{operator}"));
                }
                other => panic!(".{operator} should be unevaluable, got {other:?}"),
            }
        }
    }

    /// Claim: An operator outside the subset is refused however deep below a content key it stands.
    /// ´claim:cddl:an-unevaluable-operator-is-refused-wherever-it-stands´
    /// ´test:unit:an-unevaluable-operator-below-a-content-key-is-still-refused´
    #[test]
    fn an_unevaluable_operator_below_a_content_key_is_still_refused() {
        let error = Theory::parse(concat!(
            "e = {0 => \"com.example\", 1 => [0, 0, uint], 2 => inner}\n",
            "inner = [* (bstr .cbor any)]\n",
        ))
        .expect_err("the operator is outside the subset wherever it stands");
        assert!(matches!(error, TheoryError::Unevaluable { .. }));
    }
}
