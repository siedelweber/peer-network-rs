//! Regular-expression and preparation refusals.

/// A `.regexp` pattern the crate cannot use.
///
/// Two arms and no third: a pattern the engine reports as not well formed
/// under XML Schema rules, and a well-formed pattern the engine declines
/// for a reason of its own. There is no translation arm, because there is
/// no translator — the engine implements the XSD flavor itself.
///
/// Both arms carry the engine's own account rather than a location. The
/// engine's error type offers no position into the pattern, and inventing
/// one — reporting every refusal at character zero — would be a located
/// error in name only.
///
/// A pattern is compiled at preparation and executed nowhere else, so
/// the compile-time variants are reached through a preparation refusal;
/// [`RegexpError::BudgetExhausted`] alone can
/// arise at match time, and it is a refusal, never an answer.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum RegexpError {
    /// The pattern is not a well-formed XSD regular expression.
    #[error("pattern is not a well-formed XSD regular expression: {detail}")]
    Malformed {
        /// The engine's account of what was wrong.
        detail: String,
    },
    /// A well-formed pattern the engine declined for a reason of its own.
    #[error("engine refused the pattern: {detail}")]
    EngineRefused {
        /// The engine's account of why it declined.
        detail: String,
    },
    /// A match that did not complete within the seam's operation budget.
    ///
    /// The budget counts matching operations, never time, so the same
    /// pattern, subject, and budget give the same outcome on every
    /// machine. This is the one failure the seam can raise at match time;
    /// the evaluator surfaces it as a located mismatch, never as a silent
    /// answer.
    #[error("pattern match exhausted the {budget}-operation budget")]
    BudgetExhausted {
        /// The budget that was in force.
        budget: usize,
    },
}
