//! Exact unit carriers and bounded rational arithmetic; no byte encoding.
//! (´def:numerics:exact-carriers´)
use crate::frame::GrossAmount;
use nrz_cas::{
    Rational,
    limits::{Budget, Limits},
};
use std::cmp::Ordering;

/// Explicit comparison fragments with disjoint result kinds.
/// (´[PEERNETWORK-dec:design:comparison-verdict-record]´)
pub mod comparison;
mod price_input;
mod ridge_charge;
pub use price_input::PriceInput;

/// Explicit cumulative comparison attempt/work limits.
/// (´def:numerics:exact-carriers´)
pub use nrz_accuracy::Limits as ComparisonLimits;
/// Explicit CAS representation and work limits, re-exported for records callers.
/// (´def:numerics:exact-carriers´)
pub use nrz_cas::limits::Limits as ExactLimits;

/// A typed refusal; the unpublished surface is exhaustive.
/// (´def:numerics:exact-carriers´)
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NumericError {
    /// The ridge defining object or analytic-premise edition is not admitted.
    #[error("unsupported ridge charge definition")]
    RidgeDefinition,
    /// Defining evidence failed its structural or independent replay checks.
    #[error("ridge charge evidence refused")]
    RidgeEvidence,
    /// Backend syntax or finite resource refusal.
    #[error("exact backend: {0}")]
    Backend(#[from] nrz_cas::Fault),
    /// An operational refusal projected from retained numerical evidence.
    #[error("retained exact backend: {0:?}")]
    RetainedFault(crate::primitive::FaultAssertion),
    /// Scalar spelling or display refusal; never an approximate binding answer.
    #[error("literal or display: {0}")]
    Scalar(#[from] nrz_scalar::ArithmeticFailure),
    /// Quantities cannot be negative; costs, factors and numeraires must be positive.
    #[error("invalid quantity sign")]
    Sign,
    /// A required public identifier or terms string is empty.
    #[error("empty unit, identity or terms")]
    Empty,
    /// Only matching unit names and named numeraires compose.
    #[error("unit or numeraire mismatch")]
    Units,
    /// An exact comparison proves the wall below the floor.
    #[error("wall below declared floor")]
    BelowFloor,
    /// Unsupported or exhausted comparison cannot authorize publication.
    #[error("indecisive comparison")]
    Indecisive,
    /// A display request exceeds its representation bound.
    #[error("display exceeds eighteen fractional digits")]
    DisplayBound,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Exact {
    canonical: String,
    value: Rational,
}
impl Exact {
    fn new(value: Rational, budget: &mut Budget) -> Result<Self, NumericError> {
        let canonical = value.exact_string(budget)?;
        Ok(Self { canonical, value })
    }
}

/// Original exact literal and its reduced rational value, never a rounded display.
/// (´def:numerics:exact-carriers´)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Literal {
    source: String,
    exact: Exact,
}

/// An exact computed rational, with no implicit conversion from display text.
/// (´def:numerics:exact-carriers´)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Computed {
    exact: Exact,
}

/// Nonbinding rounded text and the explicit arithmetic revision used to obtain it.
/// (´def:numerics:exact-carriers´)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoundedDisplay {
    text: String,
    fractional_digits: u8,
    arithmetic_revision: u32,
}

/// Count in actions, not in burn units; no multiplication by a unit cost exists.
/// (´def:numerics:dimensioned-values´)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionCount(pub u64);

/// A positive burn-per-action numeraire; action and action-credit are the same unit.
/// (´def:numerics:dimensioned-values´)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Numeraire {
    identity: String,
    amount: BurnPerAction,
}

/// Full standing divided by the retained, explicitly named numeraire.
/// (´def:numerics:dimensioned-values´)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReducedStanding {
    exact: Exact,
    numeraire: Numeraire,
}

/// Positive external denomination per burn unit, with applicable public terms.
/// (´def:numerics:dimensioned-values´)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitCost {
    exact: Exact,
    denomination: String,
    burn_unit: String,
    terms: String,
}

/// External cost of a burn quantity under the retained terms.
/// (´def:numerics:dimensioned-values´)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalCost {
    exact: Exact,
    denomination: String,
    terms: String,
}

/// Separate recording-event audit evidence, never the destruction price projection.
/// (´def:numerics:dimensioned-values´)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordingEventCost {
    exact: Exact,
    denomination: String,
    terms: String,
}

impl UnitCost {
    /// Borrow the exact amount, denomination, burn unit and terms for durable public evidence.
    /// (´def:numerics:dimensioned-values´)
    /// Justified: Immutable field access inherits the enclosing encoding operation.
    #[must_use]
    pub fn disclosure(&self) -> (&str, &str, &str, &str) {
        (&self.exact.canonical, &self.denomination, &self.burn_unit, &self.terms)
    }
}

impl RecordingEventCost {
    /// Borrow the separate exact event cost, denomination and terms.
    /// (´def:numerics:dimensioned-values´)
    /// Justified: Immutable field access inherits the enclosing encoding operation.
    #[must_use]
    pub fn disclosure(&self) -> (&str, &str, &str) {
        (&self.exact.canonical, &self.denomination, &self.terms)
    }
}

/// Explicit floor alternatives; neither implements Default.
/// (´def:declarations:constants-edition´)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Floor {
    /// Exactly three divided by thirty-seven.
    RationalThreeThirtySevenths,
    /// The defining ridge real mapped by p/(1-p), never an enclosure endpoint.
    RidgeImage,
}

/// Exact wall-minus-floor evidence, or an honest lack of a decision.
/// (´def:declarations:constants-edition´)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloorComparison {
    Below,
    Equal,
    Above,
    Indecisive,
}

/// One coupled wall and numeraire; its burn-per-action image cannot be set separately.
/// (´def:ledger:charged-coordinate´)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChargedPrice {
    wall: Computed,
    numeraire: Numeraire,
    price: BurnPerAction,
    floor: Floor,
    ridge: Option<Box<crate::ridge::ChargeEvidence>>,
}

/// Immutable consummated charge with its own price, action count and boundary.
/// (´def:ledger:charged-coordinate´)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChargedVintage {
    price: ChargedPrice,
    actions: ActionCount,
    charged: BurnAmount,
    boundary: u64,
}

/// Caller-supplied exact arithmetic limits and cumulative comparison attempts.
/// (´def:numerics:exact-carriers´)
#[derive(Debug)]
pub struct NumericContext {
    budget: Budget,
    comparisons: nrz_accuracy::WorkBudget,
}

fn nonempty(text: &str) -> Result<(), NumericError> {
    if text.is_empty() { Err(NumericError::Empty) } else { Ok(()) }
}
fn sign(value: &Exact, positive: bool) -> Result<(), NumericError> {
    if value.value.is_negative() || (positive && value.value.is_zero()) {
        Err(NumericError::Sign)
    } else {
        Ok(())
    }
}
fn units(left: &str, right: &str) -> Result<(), NumericError> {
    if left == right { Ok(()) } else { Err(NumericError::Units) }
}

/// A nonnegative amount in the named burn unit.
/// (´def:numerics:dimensioned-values´)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BurnAmount {
    exact: Exact,
    unit: String,
}

/// A nonnegative burn-unit quantity per action, distinct from amounts and counts.
/// (´def:numerics:dimensioned-values´)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BurnPerAction {
    exact: Exact,
    unit: String,
}

/// Nonnegative full standing in the named burn unit.
/// (´def:numerics:dimensioned-values´)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FullStanding {
    exact: Exact,
    unit: String,
}

impl NumericContext {
    /// Start explicit exact-work and comparison-attempt ledgers; zero allowances remain refusing.
    /// (´def:numerics:exact-carriers´)
    ///
    /// # Errors
    /// Refuses invalid signs, units, syntax or exhausted explicit resource limits as applicable.
    #[tracing::instrument(
        name = "sig:design:records",
        fields(
            execution_owner = "RECORDS",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:records",
            operation = "numeric-new",
            source_item = "numerics::NumericContext::new"
        ),
        ret
    )]
    pub fn new(limits: Limits, comparisons: nrz_accuracy::Limits) -> Result<Self, NumericError> {
        let result = (|| {
            Ok(Self {
                budget: Budget::new(limits)?,
                comparisons: comparisons.start(),
            })
        })();
        if result.is_err() {
            super::refused();
        }
        result
    }
}

impl UnitCost {
    /// Borrow the burn denomination of this dimensioned external cost.
    /// (´def:numerics:dimensioned-values´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn burn_unit(&self) -> &str {
        &self.burn_unit
    }
}

impl NumericContext {
    /// Embed every bit of a frame's unsigned gross amount as an exact integer.
    /// (´[PEERNETWORK-rule:identity:frame-amount-boundary]´)
    ///
    /// # Errors
    /// Propagates exact numerical resource inability with its backend cause.
    #[tracing::instrument(
        name = "amend:identity:frame-document-design",
        fields(
            execution_owner = "RECORDS",
            claim_owner = "PEERNETWORK",
            claim_label = "amend:identity:frame-document-design",
            operation = "frame-integer",
            source_item = "numerics::NumericContext::frame_integer"
        ),
        ret
    )]
    pub fn frame_integer(&mut self, amount: GrossAmount) -> Result<Computed, NumericError> {
        let result = (|| {
            let radix = Rational::from_ratio(256, 1, &mut self.budget)?;
            let mut value = Rational::zero();
            for byte in amount.bytes() {
                value = value.mul(&radix, &mut self.budget)?;
                let digit = Rational::from_ratio(i64::from(*byte), 1, &mut self.budget)?;
                value = value.add(&digit, &mut self.budget)?;
            }
            Ok(Computed {
                exact: Exact::new(value, &mut self.budget)?,
            })
        })();
        if result.is_err() {
            super::refused();
        }
        result
    }
}

impl NumericContext {
    /// Parse the original exact rational spelling without evaluating a floating candidate.
    /// (´def:numerics:exact-carriers´)
    ///
    /// # Errors
    /// Refuses invalid signs, units, syntax or exhausted explicit resource limits as applicable.
    #[tracing::instrument(
        name = "sig:design:records",
        fields(
            execution_owner = "RECORDS",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:records",
            operation = "numeric-literal",
            source_item = "numerics::NumericContext::literal"
        ),
        ret
    )]
    pub fn literal(&mut self, source: &str) -> Result<Literal, NumericError> {
        let result = (|| {
            let value = Rational::parse(source, &mut self.budget)?;
            Ok(Literal {
                source: source.into(),
                exact: Exact::new(value, &mut self.budget)?,
            })
        })();
        if result.is_err() {
            super::refused();
        }
        result
    }
}

impl NumericContext {
    /// Admit an exact literal as a computed rational under the receiving limits.
    /// (´def:numerics:exact-carriers´)
    ///
    /// # Errors
    /// Refuses invalid signs, units, syntax or exhausted explicit resource limits as applicable.
    #[tracing::instrument(
        name = "sig:design:records",
        fields(
            execution_owner = "RECORDS",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:records",
            operation = "numeric-computed",
            source_item = "numerics::NumericContext::computed"
        ),
        ret
    )]
    pub fn computed(&mut self, literal: &Literal) -> Result<Computed, NumericError> {
        let result = (|| {
            literal
                .exact
                .value
                .check(&self.budget, nrz_cas::Location::new("records computed admission"))?;
            Ok(Computed {
                exact: literal.exact.clone(),
            })
        })();
        if result.is_err() {
            super::refused();
        }
        result
    }
}

impl NumericContext {
    /// Admit a nonnegative quantity with an explicit nonempty burn-unit name.
    /// (´def:numerics:exact-carriers´)
    ///
    /// # Errors
    /// Refuses invalid signs, units, syntax or exhausted explicit resource limits as applicable.
    #[tracing::instrument(
        name = "sig:design:records",
        fields(
            execution_owner = "RECORDS",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:records",
            operation = "numeric-burn",
            source_item = "numerics::NumericContext::burn"
        ),
        ret
    )]
    pub fn burn(&mut self, literal: &Literal, unit: &str) -> Result<BurnAmount, NumericError> {
        let result = (|| {
            nonempty(unit)?;
            sign(&literal.exact, false)?;
            Ok(BurnAmount {
                exact: literal.exact.clone(),
                unit: unit.into(),
            })
        })();
        if result.is_err() {
            super::refused();
        }
        result
    }
}

impl NumericContext {
    /// Admit a nonnegative quantity with an explicit nonempty burn-unit name.
    /// (´def:numerics:exact-carriers´)
    ///
    /// # Errors
    /// Refuses invalid signs, units, syntax or exhausted explicit resource limits as applicable.
    #[tracing::instrument(
        name = "sig:design:records",
        fields(
            execution_owner = "RECORDS",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:records",
            operation = "numeric-burn-per-action",
            source_item = "numerics::NumericContext::burn_per_action"
        ),
        ret
    )]
    pub fn burn_per_action(&mut self, literal: &Literal, unit: &str) -> Result<BurnPerAction, NumericError> {
        let result = (|| {
            nonempty(unit)?;
            sign(&literal.exact, false)?;
            Ok(BurnPerAction {
                exact: literal.exact.clone(),
                unit: unit.into(),
            })
        })();
        if result.is_err() {
            super::refused();
        }
        result
    }
}

impl NumericContext {
    /// Admit a nonnegative quantity with an explicit nonempty burn-unit name.
    /// (´def:numerics:exact-carriers´)
    ///
    /// # Errors
    /// Refuses invalid signs, units, syntax or exhausted explicit resource limits as applicable.
    #[tracing::instrument(
        name = "sig:design:records",
        fields(
            execution_owner = "RECORDS",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:records",
            operation = "numeric-standing",
            source_item = "numerics::NumericContext::standing"
        ),
        ret
    )]
    pub fn standing(&mut self, literal: &Literal, unit: &str) -> Result<FullStanding, NumericError> {
        let result = (|| {
            nonempty(unit)?;
            sign(&literal.exact, false)?;
            Ok(FullStanding {
                exact: literal.exact.clone(),
                unit: unit.into(),
            })
        })();
        if result.is_err() {
            super::refused();
        }
        result
    }
}

impl NumericContext {
    /// Declare a strictly positive named numeraire, without an external market price.
    ///
    /// ```compile_fail,E0308
    /// use pn_records::numerics::{BurnAmount, NumericContext};
    /// fn wrong(c: &mut NumericContext, amount: &BurnAmount) {
    ///     let _ = c.numeraire("nu", amount);
    /// }
    /// ```
    /// (´def:numerics:exact-carriers´)
    ///
    /// # Errors
    /// Refuses invalid signs, units, syntax or exhausted explicit resource limits as applicable.
    #[tracing::instrument(
        name = "sig:design:records",
        fields(
            execution_owner = "RECORDS",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:records",
            operation = "numeric-numeraire",
            source_item = "numerics::NumericContext::numeraire"
        ),
        ret
    )]
    pub fn numeraire(&mut self, identity: &str, amount: &BurnPerAction) -> Result<Numeraire, NumericError> {
        let result = (|| {
            nonempty(identity)?;
            sign(&amount.exact, true)?;
            Ok(Numeraire {
                identity: identity.into(),
                amount: amount.clone(),
            })
        })();
        if result.is_err() {
            super::refused();
        }
        result
    }
}

impl NumericContext {
    /// Divide full standing by the explicitly retained numeraire in the same burn unit.
    /// (´def:numerics:exact-carriers´)
    ///
    /// # Errors
    /// Refuses invalid signs, units, syntax or exhausted explicit resource limits as applicable.
    #[tracing::instrument(
        name = "sig:design:records",
        fields(
            execution_owner = "RECORDS",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:records",
            operation = "numeric-reduce",
            source_item = "numerics::NumericContext::reduce"
        ),
        ret
    )]
    pub fn reduce(&mut self, standing: &FullStanding, numeraire: &Numeraire) -> Result<ReducedStanding, NumericError> {
        let result = (|| {
            units(&standing.unit, &numeraire.amount.unit)?;
            let value = standing.exact.value.div(&numeraire.amount.exact.value, &mut self.budget)?;
            Ok(ReducedStanding {
                exact: Exact::new(value, &mut self.budget)?,
                numeraire: numeraire.clone(),
            })
        })();
        if result.is_err() {
            super::refused();
        }
        result
    }
}

impl NumericContext {
    /// Declare a positive external denomination per burn unit; no universal lower bound is imposed.
    /// (´def:numerics:exact-carriers´)
    ///
    /// # Errors
    /// Refuses invalid signs, units, syntax or exhausted explicit resource limits as applicable.
    #[tracing::instrument(
        name = "sig:design:records",
        fields(
            execution_owner = "RECORDS",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:records",
            operation = "numeric-unit-cost",
            source_item = "numerics::NumericContext::unit_cost"
        ),
        ret
    )]
    pub fn unit_cost(
        &mut self,
        literal: &Literal,
        denomination: &str,
        burn_unit: &str,
        terms: &str,
    ) -> Result<UnitCost, NumericError> {
        let result = (|| {
            sign(&literal.exact, true)?;
            nonempty(denomination)?;
            nonempty(burn_unit)?;
            nonempty(terms)?;
            Ok(UnitCost {
                exact: literal.exact.clone(),
                denomination: denomination.into(),
                burn_unit: burn_unit.into(),
                terms: terms.into(),
            })
        })();
        if result.is_err() {
            super::refused();
        }
        result
    }
}

impl NumericContext {
    /// Multiply a cost only by a burn amount; action counts cannot inhabit this argument.
    /// (´def:numerics:exact-carriers´)
    ///
    /// ```compile_fail,E0308
    /// use pn_records::numerics::{ActionCount, NumericContext, UnitCost};
    /// fn wrong(c: &mut NumericContext, cost: &UnitCost) {
    ///     let _ = c.apply_cost(cost, &ActionCount(2));
    /// }
    /// ```
    ///
    /// # Errors
    /// Refuses invalid signs, units, syntax or exhausted explicit resource limits as applicable.
    #[tracing::instrument(
        name = "sig:design:records",
        fields(
            execution_owner = "RECORDS",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:records",
            operation = "numeric-apply-cost",
            source_item = "numerics::NumericContext::apply_cost"
        ),
        ret
    )]
    pub fn apply_cost(&mut self, cost: &UnitCost, amount: &BurnAmount) -> Result<ExternalCost, NumericError> {
        let result = (|| {
            units(&cost.burn_unit, &amount.unit)?;
            let value = cost.exact.value.mul(&amount.exact.value, &mut self.budget)?;
            Ok(ExternalCost {
                exact: Exact::new(value, &mut self.budget)?,
                denomination: cost.denomination.clone(),
                terms: cost.terms.clone(),
            })
        })();
        if result.is_err() {
            super::refused();
        }
        result
    }
}

impl NumericContext {
    /// Retain recording-event cost as separate audit evidence, with no unit-cost conversion.
    /// (´def:numerics:exact-carriers´)
    ///
    /// # Errors
    /// Refuses invalid signs, units, syntax or exhausted explicit resource limits as applicable.
    #[tracing::instrument(
        name = "sig:design:records",
        fields(
            execution_owner = "RECORDS",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:records",
            operation = "numeric-recording-cost",
            source_item = "numerics::NumericContext::recording_cost"
        ),
        ret
    )]
    pub fn recording_cost(
        &mut self,
        literal: &Literal,
        denomination: &str,
        terms: &str,
    ) -> Result<RecordingEventCost, NumericError> {
        let result = (|| {
            sign(&literal.exact, false)?;
            nonempty(denomination)?;
            nonempty(terms)?;
            Ok(RecordingEventCost {
                exact: literal.exact.clone(),
                denomination: denomination.into(),
                terms: terms.into(),
            })
        })();
        if result.is_err() {
            super::refused();
        }
        result
    }
}

impl NumericContext {
    /// Co-scale amount and numeraire into the new unit; reduced coordinates then agree.
    /// (´def:numerics:exact-carriers´)
    ///
    /// # Errors
    /// Refuses invalid signs, units, syntax or exhausted explicit resource limits as applicable.
    #[tracing::instrument(
        name = "sig:design:records",
        fields(
            execution_owner = "RECORDS",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:records",
            operation = "numeric-recoin",
            source_item = "numerics::NumericContext::recoin"
        ),
        ret
    )]
    pub fn recoin(
        &mut self,
        amount: &BurnAmount,
        numeraire: &Numeraire,
        factor: &Literal,
        new_unit: &str,
    ) -> Result<(BurnAmount, Numeraire), NumericError> {
        let result = (|| {
            sign(&factor.exact, true)?;
            nonempty(new_unit)?;
            units(&amount.unit, &numeraire.amount.unit)?;
            let a = amount.exact.value.mul(&factor.exact.value, &mut self.budget)?;
            let n = numeraire.amount.exact.value.mul(&factor.exact.value, &mut self.budget)?;
            Ok((
                BurnAmount {
                    exact: Exact::new(a, &mut self.budget)?,
                    unit: new_unit.into(),
                },
                Numeraire {
                    identity: numeraire.identity.clone(),
                    amount: BurnPerAction {
                        exact: Exact::new(n, &mut self.budget)?,
                        unit: new_unit.into(),
                    },
                },
            ))
        })();
        if result.is_err() {
            super::refused();
        }
        result
    }
}

impl NumericContext {
    /// At fixed purchasing power divide the numeric amount by the market factor; the unit and numeraire do not change.
    /// (´def:numerics:exact-carriers´)
    ///
    /// # Errors
    /// Refuses invalid signs, units, syntax or exhausted explicit resource limits as applicable.
    #[tracing::instrument(
        name = "sig:design:records",
        fields(
            execution_owner = "RECORDS",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:records",
            operation = "numeric-reprice",
            source_item = "numerics::NumericContext::reprice"
        ),
        ret
    )]
    pub fn reprice(&mut self, amount: &BurnAmount, market_factor: &Literal) -> Result<BurnAmount, NumericError> {
        let result = (|| {
            sign(&market_factor.exact, true)?;
            let value = amount.exact.value.div(&market_factor.exact.value, &mut self.budget)?;
            Ok(BurnAmount {
                exact: Exact::new(value, &mut self.budget)?,
                unit: amount.unit.clone(),
            })
        })();
        if result.is_err() {
            super::refused();
        }
        result
    }
}

impl NumericContext {
    /// Compare with the exact rational floor; unresolved ridge or exhausted work remains indecisive.
    /// (´def:numerics:exact-carriers´)
    ///
    /// # Errors
    /// Refuses invalid signs, units, syntax or exhausted explicit resource limits as applicable.
    #[tracing::instrument(
        name = "sig:design:records",
        fields(
            execution_owner = "RECORDS",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:records",
            operation = "numeric-compare-floor",
            source_item = "numerics::NumericContext::compare_floor"
        ),
        ret
    )]
    pub fn compare_floor(&mut self, wall: &Computed, floor: Floor) -> Result<FloorComparison, NumericError> {
        let result = (|| {
            if self.comparisons.reserve_attempt(1).is_err() {
                return Ok(FloorComparison::Indecisive);
            }
            if floor == Floor::RidgeImage {
                return Ok(FloorComparison::Indecisive);
            }
            let compared = (|| {
                let rational = Rational::parse("3/37", &mut self.budget)?;
                wall.exact.value.compare(&rational, &mut self.budget)
            })();
            Ok(match compared {
                Ok(Ordering::Less) => FloorComparison::Below,
                Ok(Ordering::Equal) => FloorComparison::Equal,
                Ok(Ordering::Greater) => FloorComparison::Above,
                Err(_) => FloorComparison::Indecisive,
            })
        })();
        if result.is_err() {
            super::refused();
        }
        result
    }
}

impl NumericContext {
    /// Certify the rational wall and derive its sole charged price as wall times numeraire.
    /// (´def:numerics:exact-carriers´)
    ///
    /// ```compile_fail,E0308
    /// use pn_records::numerics::{Floor, NumericContext, Numeraire, RoundedDisplay};
    /// fn wrong(c: &mut NumericContext, display: &RoundedDisplay, nu: &Numeraire) {
    ///     let _ = c.charged_price(display, nu, Floor::RationalThreeThirtySevenths);
    /// }
    /// ```
    ///
    /// # Errors
    /// Refuses invalid signs, units, syntax or exhausted explicit resource limits as applicable.
    #[tracing::instrument(
        name = "sig:design:records",
        fields(
            execution_owner = "RECORDS",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:records",
            operation = "numeric-charged-price",
            source_item = "numerics::NumericContext::charged_price"
        ),
        ret
    )]
    pub fn charged_price(&mut self, wall: &Computed, numeraire: &Numeraire, floor: Floor) -> Result<ChargedPrice, NumericError> {
        let result = (|| {
            match self.compare_floor(wall, floor)? {
                FloorComparison::Below => return Err(NumericError::BelowFloor),
                FloorComparison::Indecisive => return Err(NumericError::Indecisive),
                FloorComparison::Equal | FloorComparison::Above => {}
            }
            let price = self.per_action(wall, numeraire)?;
            Ok(ChargedPrice {
                wall: wall.clone(),
                numeraire: numeraire.clone(),
                floor,
                price,
                ridge: None,
            })
        })();
        if result.is_err() {
            super::refused();
        }
        result
    }
}

impl NumericContext {
    /// Retain this consummated action count and charged pair independently of later prices.
    /// (´def:numerics:exact-carriers´)
    ///
    /// # Errors
    /// Refuses invalid signs, units, syntax or exhausted explicit resource limits as applicable.
    #[tracing::instrument(
        name = "sig:design:records",
        fields(
            execution_owner = "RECORDS",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:records",
            operation = "numeric-consummate",
            source_item = "numerics::NumericContext::consummate"
        ),
        ret
    )]
    pub fn consummate(
        &mut self,
        price: &ChargedPrice,
        actions: ActionCount,
        boundary: u64,
    ) -> Result<ChargedVintage, NumericError> {
        let result = (|| {
            let count = Rational::parse(&actions.0.to_string(), &mut self.budget)?;
            let value = price.price.exact.value.mul(&count, &mut self.budget)?;
            Ok(ChargedVintage {
                price: price.clone(),
                actions,
                boundary,
                charged: BurnAmount {
                    exact: Exact::new(value, &mut self.budget)?,
                    unit: price.price.unit.clone(),
                },
            })
        })();
        if result.is_err() {
            super::refused();
        }
        result
    }
}

impl NumericContext {
    /// Create nonbinding rounded candidate text; it is not accepted by a numeric comparison.
    /// (´def:numerics:exact-carriers´)
    ///
    /// # Errors
    /// Refuses invalid signs, units, syntax or exhausted explicit resource limits as applicable.
    #[tracing::instrument(
        name = "sig:design:records",
        fields(
            execution_owner = "RECORDS",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:records",
            operation = "numeric-display",
            source_item = "numerics::NumericContext::display"
        ),
        ret
    )]
    pub fn display(&mut self, value: &Computed, fractional_digits: u8) -> Result<RoundedDisplay, NumericError> {
        let result = (|| {
            if fractional_digits > 18 {
                return Err(NumericError::DisplayBound);
            }
            let arithmetic = nrz_scalar::ArithmeticContext::new()?;
            let literal = nrz_scalar::NumericLiteral::new(&value.exact.canonical, nrz_scalar::LiteralLimits::default())?;
            let decoded = literal.decode::<f64>(&arithmetic)?;
            Ok(RoundedDisplay {
                text: format!("{:.*}", usize::from(fractional_digits), decoded.center().get()),
                fractional_digits,
                arithmetic_revision: arithmetic.revision(),
            })
        })();
        if result.is_err() {
            super::refused();
        }
        result
    }
}

impl Literal {
    /// Borrow the exact reduced rational spelling, never display rounding.
    /// (´def:numerics:exact-carriers´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn exact(&self) -> &str {
        &self.exact.canonical
    }
}

impl Computed {
    /// Borrow the exact reduced rational spelling, never display rounding.
    /// (´def:numerics:exact-carriers´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn exact(&self) -> &str {
        &self.exact.canonical
    }
}

impl BurnAmount {
    /// Borrow the exact reduced rational spelling, never display rounding.
    /// (´def:numerics:exact-carriers´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn exact(&self) -> &str {
        &self.exact.canonical
    }
}

impl BurnPerAction {
    /// Borrow the exact reduced rational spelling, never display rounding.
    /// (´def:numerics:exact-carriers´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn exact(&self) -> &str {
        &self.exact.canonical
    }
}

impl FullStanding {
    /// Borrow the exact reduced rational spelling, never display rounding.
    /// (´def:numerics:exact-carriers´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn exact(&self) -> &str {
        &self.exact.canonical
    }
}

impl ReducedStanding {
    /// Borrow the exact reduced rational spelling, never display rounding.
    /// (´def:numerics:exact-carriers´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn exact(&self) -> &str {
        &self.exact.canonical
    }
}

impl UnitCost {
    /// Borrow the exact reduced rational spelling, never display rounding.
    /// (´def:numerics:exact-carriers´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn exact(&self) -> &str {
        &self.exact.canonical
    }
}

impl ExternalCost {
    /// Borrow the exact reduced rational spelling, never display rounding.
    /// (´def:numerics:exact-carriers´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn exact(&self) -> &str {
        &self.exact.canonical
    }
}

impl RecordingEventCost {
    /// Borrow the exact reduced rational spelling, never display rounding.
    /// (´def:numerics:exact-carriers´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn exact(&self) -> &str {
        &self.exact.canonical
    }
}

impl BurnAmount {
    /// Borrow the explicit burn-unit name.
    /// (´def:numerics:exact-carriers´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn unit(&self) -> &str {
        &self.unit
    }
}

impl BurnPerAction {
    /// Borrow the explicit burn-unit name.
    /// (´def:numerics:exact-carriers´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn unit(&self) -> &str {
        &self.unit
    }
}

impl FullStanding {
    /// Borrow the explicit burn-unit name.
    /// (´def:numerics:exact-carriers´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn unit(&self) -> &str {
        &self.unit
    }
}

impl Literal {
    /// Borrow the original declaration spelling.
    /// (´def:numerics:exact-carriers´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }
}

impl Numeraire {
    /// Borrow the coordinate-system identity.
    /// (´def:numerics:exact-carriers´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn identity(&self) -> &str {
        &self.identity
    }
}

impl Numeraire {
    /// Borrow the positive burn-per-action coordinate defining this numeraire.
    /// (´def:numerics:exact-carriers´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn amount(&self) -> &BurnPerAction {
        &self.amount
    }
}

impl ReducedStanding {
    /// Borrow the coordinate system retained by this reduction.
    /// (´def:numerics:exact-carriers´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn numeraire(&self) -> &Numeraire {
        &self.numeraire
    }
}

impl RoundedDisplay {
    /// Borrow illustrative text; no exact-value conversion is provided.
    /// (´def:numerics:exact-carriers´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
}

impl ChargedPrice {
    /// Borrow the derived price, which cannot be independently set.
    /// (´def:numerics:exact-carriers´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn price(&self) -> &BurnPerAction {
        &self.price
    }
}

impl ChargedPrice {
    /// Borrow the exact wall used for this charge.
    /// (´def:numerics:exact-carriers´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn wall(&self) -> &Computed {
        &self.wall
    }
}

impl ChargedPrice {
    /// Borrow this price coordinate system.
    /// (´def:numerics:exact-carriers´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn numeraire(&self) -> &Numeraire {
        &self.numeraire
    }
}

impl ChargedVintage {
    /// Borrow the retained historical charge.
    /// (´def:numerics:exact-carriers´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn charged(&self) -> &BurnAmount {
        &self.charged
    }
}

impl ChargedVintage {
    /// Borrow the consummated price, not a current-price lookup.
    /// (´def:numerics:exact-carriers´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn price(&self) -> &ChargedPrice {
        &self.price
    }
}

impl ChargedVintage {
    /// Read the consummation boundary.
    /// (´def:numerics:exact-carriers´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn boundary(&self) -> u64 {
        self.boundary
    }
}

/// Burn divided by its named numeraire, in action credits; distinct from full burn and standing.
/// (´def:numerics:dimensioned-values´)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReducedBurn {
    exact: Exact,
    numeraire: Numeraire,
}

impl NumericContext {
    /// Form a nonnegative reduced per-action coordinate times nu exactly once, in burn per action.
    /// (´def:numerics:exact-carriers´)
    ///
    /// # Errors
    /// Refuses mismatched units, invalid signs or exhausted explicit arithmetic limits.
    #[tracing::instrument(
        name = "sig:design:records",
        fields(
            execution_owner = "RECORDS",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:records",
            operation = "numeric-per-action",
            source_item = "numerics::NumericContext::per_action"
        ),
        ret
    )]
    pub fn per_action(&mut self, rho: &Computed, numeraire: &Numeraire) -> Result<BurnPerAction, NumericError> {
        let result = (|| {
            sign(&rho.exact, false)?;
            let value = rho.exact.value.mul(&numeraire.amount.exact.value, &mut self.budget)?;
            Ok(BurnPerAction {
                exact: Exact::new(value, &mut self.budget)?,
                unit: numeraire.amount.unit.clone(),
            })
        })();
        if result.is_err() {
            super::refused();
        }
        result
    }
}

impl NumericContext {
    /// Form m times the per-action sum theta plus nu times rho, before any external cost projection.
    ///
    /// ```compile_fail,E0308
    /// use pn_records::numerics::{ActionCount, BurnAmount, Computed, NumericContext, Numeraire};
    /// fn wrong(c: &mut NumericContext, theta: &BurnAmount, rho: &Computed, nu: &Numeraire) {
    ///     let _ = c.door_amount(ActionCount(3), theta, rho, nu);
    /// }
    /// ```
    /// (´def:numerics:exact-carriers´)
    ///
    /// # Errors
    /// Refuses mismatched units, invalid signs or exhausted explicit arithmetic limits.
    #[tracing::instrument(
        name = "sig:design:records",
        fields(
            execution_owner = "RECORDS",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:records",
            operation = "numeric-door-amount",
            source_item = "numerics::NumericContext::door_amount"
        ),
        ret
    )]
    pub fn door_amount(
        &mut self,
        actions: ActionCount,
        theta: &BurnPerAction,
        rho: &Computed,
        numeraire: &Numeraire,
    ) -> Result<BurnAmount, NumericError> {
        let result = (|| {
            let additional = self.per_action(rho, numeraire)?;
            units(&theta.unit, &additional.unit)?;
            let sum = theta.exact.value.add(&additional.exact.value, &mut self.budget)?;
            let count = Rational::parse(&actions.0.to_string(), &mut self.budget)?;
            let value = sum.mul(&count, &mut self.budget)?;
            Ok(BurnAmount {
                exact: Exact::new(value, &mut self.budget)?,
                unit: theta.unit.clone(),
            })
        })();
        if result.is_err() {
            super::refused();
        }
        result
    }
}

impl NumericContext {
    /// Divide a burn amount by the explicitly retained per-action numeraire, yielding action credits.
    /// (´def:numerics:exact-carriers´)
    ///
    /// # Errors
    /// Refuses mismatched units, invalid signs or exhausted explicit arithmetic limits.
    #[tracing::instrument(
        name = "sig:design:records",
        fields(
            execution_owner = "RECORDS",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:records",
            operation = "numeric-reduce-burn",
            source_item = "numerics::NumericContext::reduce_burn"
        ),
        ret
    )]
    pub fn reduce_burn(&mut self, amount: &BurnAmount, numeraire: &Numeraire) -> Result<ReducedBurn, NumericError> {
        let result = (|| {
            units(&amount.unit, &numeraire.amount.unit)?;
            let value = amount.exact.value.div(&numeraire.amount.exact.value, &mut self.budget)?;
            Ok(ReducedBurn {
                exact: Exact::new(value, &mut self.budget)?,
                numeraire: numeraire.clone(),
            })
        })();
        if result.is_err() {
            super::refused();
        }
        result
    }
}
impl NumericContext {
    /// Co-scale full standing and numeraire into the new unit; reduced coordinates then agree.
    /// (´def:numerics:exact-carriers´)
    ///
    /// # Errors
    /// Refuses invalid signs, units, syntax or exhausted explicit resource limits as applicable.
    #[tracing::instrument(
        name = "sig:design:records",
        fields(
            execution_owner = "RECORDS",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:records",
            operation = "numeric-recoin-standing",
            source_item = "numerics::NumericContext::recoin_standing"
        ),
        ret
    )]
    pub fn recoin_standing(
        &mut self,
        amount: &FullStanding,
        numeraire: &Numeraire,
        factor: &Literal,
        new_unit: &str,
    ) -> Result<(FullStanding, Numeraire), NumericError> {
        let result = (|| {
            sign(&factor.exact, true)?;
            nonempty(new_unit)?;
            units(&amount.unit, &numeraire.amount.unit)?;
            let a = amount.exact.value.mul(&factor.exact.value, &mut self.budget)?;
            let n = numeraire.amount.exact.value.mul(&factor.exact.value, &mut self.budget)?;
            Ok((
                FullStanding {
                    exact: Exact::new(a, &mut self.budget)?,
                    unit: new_unit.into(),
                },
                Numeraire {
                    identity: numeraire.identity.clone(),
                    amount: BurnPerAction {
                        exact: Exact::new(n, &mut self.budget)?,
                        unit: new_unit.into(),
                    },
                },
            ))
        })();
        if result.is_err() {
            super::refused();
        }
        result
    }
}
impl NumericContext {
    /// At fixed purchasing power divide the numeric standing by the market factor; the unit and numeraire do not change.
    /// (´def:numerics:exact-carriers´)
    ///
    /// # Errors
    /// Refuses invalid signs, units, syntax or exhausted explicit resource limits as applicable.
    #[tracing::instrument(
        name = "sig:design:records",
        fields(
            execution_owner = "RECORDS",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:records",
            operation = "numeric-reprice-standing",
            source_item = "numerics::NumericContext::reprice_standing"
        ),
        ret
    )]
    pub fn reprice_standing(&mut self, amount: &FullStanding, market_factor: &Literal) -> Result<FullStanding, NumericError> {
        let result = (|| {
            sign(&market_factor.exact, true)?;
            let value = amount.exact.value.div(&market_factor.exact.value, &mut self.budget)?;
            Ok(FullStanding {
                exact: Exact::new(value, &mut self.budget)?,
                unit: amount.unit.clone(),
            })
        })();
        if result.is_err() {
            super::refused();
        }
        result
    }
}

impl ReducedBurn {
    /// Borrow the exact reduced rational spelling.
    /// (´def:numerics:exact-carriers´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn exact(&self) -> &str {
        &self.exact.canonical
    }
}

impl ReducedBurn {
    /// Borrow the named per-action coordinate system.
    /// (´def:numerics:exact-carriers´)
    /// Justified: Pure immutable field access inherits the labelled numeric operation that produced this carrier; it performs no numeric computation.
    #[must_use]
    pub fn numeraire(&self) -> &Numeraire {
        &self.numeraire
    }
}

#[cfg(test)]
mod tests {
    use super::{ComparisonLimits, ExactLimits, NumericContext, NumericError};
    use crate::frame::GrossAmount;

    /// Claim: Frame integers retain independently specified unsigned totals with denominator one, and a measured resource boundary refuses rather than approximates.
    /// ´claim:identity:frame-document-exact-input´
    /// ´test:unit:frame-document-exact-input´
    #[test]
    fn frame_document_exact_input() {
        let cases = [
            ([0; 32], "0"),
            (
                {
                    let mut bytes = [0; 32];
                    bytes[30] = 1;
                    bytes[31] = 0;
                    bytes
                },
                "256",
            ),
            (
                {
                    let mut bytes = [0; 32];
                    bytes[23] = 1;
                    bytes
                },
                "18446744073709551616",
            ),
            (
                {
                    let mut bytes = [0; 32];
                    bytes[15] = 1;
                    bytes[31] = 1;
                    bytes
                },
                "340282366920938463463374607431768211457",
            ),
            (
                [255; 32],
                "115792089237316195423570985008687907853269984665640564039457584007913129639935",
            ),
        ];
        for (bytes, expected) in cases {
            let mut context = NumericContext::new(ExactLimits::default(), ComparisonLimits::new(0, 0)).unwrap();
            let computed = context.frame_integer(GrossAmount::from_be_bytes(bytes)).unwrap();
            assert_eq!(computed.exact(), expected);
            assert!(computed.exact.value.is_integer());
            let usage = context.budget.usage();
            let measured = usage.arithmetic_steps;
            assert!(measured > 0);
            let mut below = NumericContext::new(
                ExactLimits {
                    arithmetic_steps: measured - 1,
                    ..ExactLimits::default()
                },
                ComparisonLimits::new(0, 0),
            )
            .unwrap();
            assert!(matches!(
                below.frame_integer(GrossAmount::from_be_bytes(bytes)),
                Err(NumericError::Backend(_))
            ));
            let mut equal = NumericContext::new(
                ExactLimits {
                    arithmetic_steps: measured,
                    ..ExactLimits::default()
                },
                ComparisonLimits::new(0, 0),
            )
            .unwrap();
            assert_eq!(
                equal.frame_integer(GrossAmount::from_be_bytes(bytes)).unwrap().exact(),
                expected
            );
            assert!(matches!(
                equal.frame_integer(GrossAmount::from_be_bytes(bytes)),
                Err(NumericError::Backend(_))
            ));
        }
    }

    /// Claim: Exact decimal import retains its source and canonical rational, negative quantities and zero costs refuse, and an exhausted arithmetic budget returns a typed backend refusal instead of an approximate value.
    /// ´claim:numerics:literal-signs-and-resources-refuse-explicitly´
    /// ´test:unit:literal-admission´
    #[test]
    fn literal_admission() {
        let mut c = NumericContext::new(ExactLimits::default(), ComparisonLimits::new(10, 10)).unwrap();
        let literal = c.literal("1.25").unwrap();
        assert_eq!((literal.source(), literal.exact()), ("1.25", "5/4"));
        let negative = c.literal("-1").unwrap();
        let zero = c.literal("0").unwrap();
        assert_eq!(c.burn(&negative, "burn"), Err(NumericError::Sign));
        assert_eq!(c.unit_cost(&zero, "USD", "burn", "terms"), Err(NumericError::Sign));
        let tiny = c.literal("1/1000000000000").unwrap();
        assert!(c.unit_cost(&tiny, "USD", "burn", "terms").is_ok());
        assert!(c.literal("NaN").is_err());
        let mut exhausted = NumericContext::new(
            ExactLimits {
                arithmetic_steps: 0,
                ..ExactLimits::default()
            },
            ComparisonLimits::new(0, 0),
        )
        .unwrap();
        assert!(matches!(exhausted.literal("1/3"), Err(NumericError::Backend(_))));
    }
}
