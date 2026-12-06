//! The evaluated width fence retains the deployed wall gain, not the clean screen.
//! (´def:numerics:width-fence´)

use super::cap::Admission;
use super::{Error, Quantity, Request};
use nrz_cas::{Rational, limits::Budget};
use pn_records::{
    primitive::{Goal, Node, Query, Range},
    solve::Procedure,
};

/// Exact public inputs already joined by the epoch owner to its frozen compiler output.
/// (´def:numerics:width-fence´)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inputs {
    pub wall: String,
    pub bleed_squared: String,
    pub width: String,
    pub cumulative_tilt: String,
    pub margin: String,
}

/// A fence question retained with the original inputs and checked cap admission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparedFence {
    pub input: Inputs,
    pub query: Query,
    admission: Admission,
    preparation_work: u64,
}

impl PreparedFence {
    #[must_use]
    pub fn admission_work(&self) -> u64 {
        self.preparation_work
    }

    #[must_use]
    pub fn admission_records(&self) -> &[pn_records::primitive::PrimitiveRecord] {
        self.admission.records()
    }

    #[must_use]
    pub fn admission_report(&self) -> &super::super::CapReport {
        self.admission.report()
    }

    /// Rebuild the declaration, cap evidence and question from the original inputs.
    /// # Errors
    /// Refuses a changed declaration, question or admission evidence.
    pub fn replay(&self, procedure: &Procedure, input: &Inputs) -> Result<(), Error> {
        if &self.input != input {
            return Err(Error::Declaration);
        }
        let rebuilt = query(procedure, input)?;
        if rebuilt.query != self.query || rebuilt.admission != self.admission {
            return Err(Error::Declaration);
        }
        Ok(())
    }
}

impl std::ops::Deref for PreparedFence {
    type Target = Inputs;

    fn deref(&self) -> &Self::Target {
        &self.input
    }
}

/// Build the original question `mu * 2 * G_wall * S_deep * W <= 1`.
/// (´[PEERNETWORK-alg:design:fence]´)
/// # Errors
/// Refuses malformed domains, unavailable primitives or exhausted preparation resources.
#[tracing::instrument(
    name = "sig:design:graph",
    fields(
        execution_owner = "GRAPH",
        claim_owner = "PEERNETWORK",
        claim_label = "sig:design:graph",
        source_item = "numeric::activation::fence::query"
    ),
    ret
)]
pub fn query(procedure: &Procedure, input: &Inputs) -> Result<PreparedFence, Error> {
    super::super::preflight(procedure)?;
    let policy = procedure.enclosure.as_ref().ok_or(Error::Unsupported)?;
    let mut budget = Budget::new(policy.operation.clone())?;
    let width = super::nonnegative(&input.width, &mut budget)?;
    let tilt = super::nonnegative(&input.cumulative_tilt, &mut budget)?;
    let margin = super::nonnegative(&input.margin, &mut budget)?;
    if !margin.compare(&Rational::parse("1", &mut budget)?, &mut budget)?.is_gt() {
        return Err(Error::Declaration);
    }
    let remaining = policy.operation.work.saturating_sub(budget.usage().work);
    let admission = super::cap::check(procedure, &input.bleed_squared, &input.wall, remaining)?;
    if width.is_zero() || tilt.is_zero() {
        let preparation_work = budget.usage().work.checked_add(admission.work()).ok_or(Error::Declaration)?;
        return Ok(PreparedFence {
            input: input.clone(),
            admission,
            preparation_work,
            query: Query {
                coordinates: Vec::new(),
                nodes: vec![Node::Rational("0".into())],
                target: 0,
                goal: Goal::AtMost("1".into()),
            },
        });
    }
    let request = Request {
        standing: Range {
            lower: input.wall.clone(),
            upper: input.wall.clone(),
        },
        bleed_squared: input.bleed_squared.clone(),
        wall: None,
        wall_enclosure: None,
        quantity: Quantity::ResponsiveLogGain,
    };
    let mut query_limits = policy.operation.clone();
    query_limits.work = query_limits
        .work
        .saturating_sub(budget.usage().work)
        .saturating_sub(admission.work());
    let mut query_budget = Budget::new(query_limits)?;
    let mut result = super::query(&request, &mut query_budget)?;
    for factor in ["2", &input.margin, &input.width, &input.cumulative_tilt] {
        let scalar = super::push(&mut result.nodes, Node::Rational(factor.into()));
        result.target = super::push(&mut result.nodes, Node::Multiply(result.target, scalar));
    }
    result.goal = Goal::AtMost("1".into());
    let preparation_work = budget
        .usage()
        .work
        .checked_add(admission.work())
        .and_then(|work| work.checked_add(query_budget.usage().work))
        .ok_or(Error::Declaration)?;
    Ok(PreparedFence {
        input: input.clone(),
        query: result,
        admission,
        preparation_work,
    })
}
