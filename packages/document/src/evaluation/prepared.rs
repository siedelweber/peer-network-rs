//! Preparation of a resolved theory for one membership engine.

use std::collections::BTreeMap;

use pn_cddl_serde::ast::{self, Operation, Operator, RuleBody, Type2Kind};
use pn_cddl_serde::{ResolvedSyntax, RuleTable, Span, SyntaxError};

use super::error::RegexpError;
use super::regexp::XsdPattern;

/// The ten control operators the version-1 evaluator implements.
///
/// The four of RFC 8610 §3.8 that remain — `.cbor`, `.cborseq`, `.within`,
/// and `.and` — refuse at preparation (`prepare_syntax`). `.cbor` and
/// `.cborseq` are held back for a reason of substance rather than of budget:
/// they nest the data language inside itself, and whether the nested item
/// must itself be canonical is a question the conventions do not answer.
#[doc(hidden)]
pub const EVALUABLE: [&str; 10] = ["size", "regexp", "gt", "ge", "lt", "le", "eq", "ne", "default", "bits"];

pub(super) fn evaluable_control(name: &str) -> bool {
    EVALUABLE.contains(&name)
}
/// How far a `.regexp` operand is followed through rule references before
/// the search for a text literal gives up.
const PATTERN_DEPTH: usize = 16;

/// A refusal to prepare a resolved theory.
#[derive(Debug, thiserror::Error)]
pub enum PrepareError {
    /// A located literal refusal found while compiling a pattern operand.
    #[error("{0}")]
    Syntax(SyntaxError),
    /// A control outside the supported evaluator vocabulary.
    #[error("theory uses {operator}, which this implementation does not evaluate")]
    UnsupportedControl {
        /// The control with its leading dot.
        operator: String,
    },
    /// A pattern the regular-expression engine cannot use.
    #[error(transparent)]
    Regexp(#[from] RegexpError),
}

/// A parsed, resolved theory with its patterns compiled — the part assigned
/// and base theory facades share.
#[derive(Clone, Debug)]
pub struct PreparedTheory {
    syntax: ResolvedSyntax,
    patterns: BTreeMap<usize, XsdPattern>,
}

impl PreparedTheory {
    /// Derive the open companion from already resolved syntax and compiled patterns.
    ///
    /// References in the new body must resolve in this theory's rule table;
    /// pattern operands must retain their original source offsets.
    #[doc(hidden)]
    #[must_use]
    pub fn with_root_body(&self, body: RuleBody) -> Self {
        // (´[PEERNETWORK-inv:xchg:prepared-controls]´) A derived body may use only prepared controls.
        debug_assert!(
            root_controls_supported(&body),
            "inv:xchg:prepared-controls: derived root control is evaluable"
        );
        Self {
            syntax: self.syntax.with_root_body(body),
            patterns: self.patterns.clone(),
        }
    }

    /// The resolved source syntax.
    #[must_use]
    pub fn ast(&self) -> &ast::Cddl {
        self.syntax.ast()
    }

    /// The checked rule table.
    #[must_use]
    pub fn rules(&self) -> &RuleTable {
        self.syntax.rules()
    }

    #[doc(hidden)]
    #[must_use]
    pub fn patterns(&self) -> &BTreeMap<usize, XsdPattern> {
        &self.patterns
    }

    /// One compiled pattern at its source operand.
    #[doc(hidden)]
    #[must_use]
    pub fn pattern_at(&self, offset: usize) -> Option<&XsdPattern> {
        self.patterns.get(&offset)
    }

    /// Number of prepared patterns.
    #[doc(hidden)]
    #[must_use]
    pub fn pattern_count(&self) -> usize {
        self.patterns.len()
    }
}

/// Whether a derived root can use the prepared evaluator's control arms.
fn root_controls_supported(body: &RuleBody) -> bool {
    ast::for_each_operation(body, &mut |operation| {
        if let Operator::Control(name) = &operation.operator
            && !evaluable_control(&name.text)
        {
            return Err(());
        }
        Ok(())
    })
    .is_ok()
}

/// Compile patterns, then check controls in their original order.
///
/// # Errors
/// Returns the first located syntax, pattern, or unsupported-control refusal.
pub fn prepare_syntax(syntax: ResolvedSyntax) -> Result<PreparedTheory, PrepareError> {
    let patterns = compile_patterns(syntax.rules())?;
    check_operators(syntax.rules())?;
    Ok(PreparedTheory { syntax, patterns })
}

/// Compile every `.regexp` pattern in the theory, keyed by where its
/// operand stands.
///
/// A pattern is a text literal, directly or through rule references — the
/// conventions' own `namespace-form` writes it directly, and a theory
/// naming its pattern in a rule of its own means the same thing. An operand
/// that is no text literal at all compiles to nothing here and is the
/// evaluator's to refuse: RFC 8610 §3.8.3 gives `.regexp` a text-string
/// control value, and a theory offering something else has a type error
/// rather than a bad pattern.
fn compile_patterns(table: &RuleTable) -> Result<BTreeMap<usize, XsdPattern>, PrepareError> {
    let mut patterns = BTreeMap::new();
    for (_, rule) in table.own_rules() {
        ast::for_each_operation(rule.body(), &mut |operation| -> Result<(), PrepareError> {
            if !is_control(operation, "regexp") {
                return Ok(());
            }
            let Some((raw, span)) = text_literal(table, &operation.operand, PATTERN_DEPTH) else {
                return Ok(());
            };
            let denoted = ast::unescape_text(&raw, span).map_err(PrepareError::Syntax)?;
            let compiled = XsdPattern::compile(&denoted)?;
            patterns.insert(operation.operand.span.start, compiled);
            Ok(())
        })?;
    }
    Ok(patterns)
}

/// Refuse the first control operator outside the evaluable subset.
fn check_operators(table: &RuleTable) -> Result<(), PrepareError> {
    for (_, rule) in table.own_rules() {
        ast::for_each_operation(rule.body(), &mut |operation| {
            let Operator::Control(name) = &operation.operator else {
                return Ok(());
            };
            if evaluable_control(&name.text) {
                Ok(())
            } else {
                Err(PrepareError::UnsupportedControl {
                    operator: format!(".{}", name.text),
                })
            }
        })?;
    }
    Ok(())
}

fn is_control(operation: &Operation, name: &str) -> bool {
    matches!(&operation.operator, Operator::Control(control) if control.text == name)
}

/// The text literal an operand denotes, following rule references while a
/// budget lasts.
fn text_literal(table: &RuleTable, ty: &ast::Type2, depth: usize) -> Option<(String, Span)> {
    if depth == 0 {
        return None;
    }
    match &ty.kind {
        Type2Kind::Value(value) => match &value.kind {
            ast::ValueKind::Text(raw) => Some((raw.clone(), value.span)),
            _ => None,
        },
        Type2Kind::Parenthesized(inner) => text_literal(table, single(inner)?, depth - 1),
        Type2Kind::Typename { name, args: None } => match table.get(&name.text)?.body() {
            RuleBody::Type(inner) => text_literal(table, single(inner)?, depth - 1),
            RuleBody::Group(_) => None,
        },
        _ => None,
    }
}

/// The one `type2` a type carries, where it is neither a choice nor an
/// operation.
fn single(ty: &ast::Type) -> Option<&ast::Type2> {
    match ty.choices.as_slice() {
        [only] if only.operation.is_none() => Some(&only.target),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #[cfg(debug_assertions)]
    use pn_cddl_serde::ast::RuleBody;

    #[cfg(debug_assertions)]
    use super::prepare_syntax;

    /// A derived root cannot bypass the prepared-control boundary.
    /// ´test:unit:derived-root-control-assertion´
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "inv:xchg:prepared-controls: derived root control is evaluable")]
    fn derived_root_control_assertion() {
        let base = pn_cddl_serde::parse::parse("e = uint").expect("valid base syntax");
        let base = pn_cddl_serde::resolve::resolve(base).expect("resolved base syntax");
        let prepared = prepare_syntax(base).expect("prepared base theory");
        let mock = pn_cddl_serde::parse::parse("e = uint .within uint").expect("valid mock syntax");
        let body: RuleBody = mock.rules.first().expect("mock root").body.clone();
        drop(prepared.with_root_body(body));
    }
}
