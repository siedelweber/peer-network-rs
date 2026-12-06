//! Checked admission of a wall gain as a cap over the responsive branch.
//! (´[PEERNETWORK-rule:design:wall-gain-cap-admission]´)

use super::super::{CapMethod, CapReport, Error};
use nrz_cas::{Rational, enclosure::Interval, limits::Budget};
use pn_records::{
    primitive::{Goal, Node, Outcome, PrimitiveRecord, Query},
    solve::{Precision, Procedure},
};

/// A checked cap premise retains the original bleed and its finite evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Admission {
    report: CapReport,
}

impl Admission {
    pub fn bleed_squared(&self) -> &str {
        &self.report.bleed_squared
    }

    pub fn records(&self) -> &[PrimitiveRecord] {
        &self.report.records
    }

    pub fn work(&self) -> u64 {
        self.report.work
    }

    pub fn report(&self) -> &CapReport {
        &self.report
    }
}

fn question(bleed_squared: &str) -> Query {
    Query {
        coordinates: Vec::new(),
        nodes: vec![
            Node::Rational("1".into()),
            Node::Tanh(0),
            Node::Rational(bleed_squared.into()),
            Node::Multiply(2, 1),
        ],
        target: 3,
        goal: Goal::AtMost("1/2".into()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Decision {
    Within,
    Outside,
    Unestablished,
}

fn decide(bounds: &Interval, half: &Rational, budget: &mut Budget) -> Result<Decision, Error> {
    if !bounds.upper().compare(half, budget)?.is_gt() {
        Ok(Decision::Within)
    } else if bounds.lower().compare(half, budget)?.is_gt() {
        Ok(Decision::Outside)
    } else {
        Ok(Decision::Unestablished)
    }
}

/// Admit an original exact profile and positive fixed wall before any cap-consuming shortcut.
/// # Errors
/// Refuses invalid declarations, separated excess, unresolved comparison or operational stops.
pub fn check(procedure: &Procedure, bleed_squared: &str, wall: &str, maximum_work: u64) -> Result<Admission, Error> {
    super::super::preflight(procedure)?;
    let policy = procedure.enclosure.as_ref().ok_or(Error::Unsupported)?;
    let mut limits = policy.operation.clone();
    limits.work = limits.work.min(maximum_work);
    let mut budget = Budget::new(limits)?;
    let zero = Rational::parse("0", &mut budget)?;
    let one = Rational::parse("1", &mut budget)?;
    let half = Rational::parse("1/2", &mut budget)?;
    let bleed = Rational::parse(bleed_squared, &mut budget)?;
    let wall_value = Rational::parse(wall, &mut budget)?;
    if bleed.compare(&zero, &mut budget)?.is_lt()
        || !bleed.compare(&one, &mut budget)?.is_lt()
        || !wall_value.compare(&zero, &mut budget)?.is_gt()
    {
        return Err(Error::Declaration);
    }
    if !bleed.compare(&half, &mut budget)?.is_gt() {
        return Ok(Admission {
            report: CapReport {
                bleed_squared: bleed_squared.into(),
                wall: wall.into(),
                method: CapMethod::RationalImplication,
                records: Vec::new(),
                work: budget.usage().work,
            },
        });
    }
    compare(procedure, bleed_squared, wall, &half, budget)
}

fn compare(
    procedure: &Procedure,
    bleed_squared: &str,
    wall: &str,
    half: &Rational,
    mut budget: Budget,
) -> Result<Admission, Error> {
    let Precision::AbsoluteWidthBits(sequence) = &procedure.precision else {
        return Err(Error::Unsupported);
    };
    let original = question(bleed_squared);
    let mut report = CapReport {
        bleed_squared: bleed_squared.into(),
        wall: wall.into(),
        method: CapMethod::CheckedComparison,
        records: Vec::new(),
        work: 0,
    };
    for precision in sequence {
        let mut attempt = procedure.clone();
        attempt.enclosure.as_mut().ok_or(Error::Unsupported)?.refinement.precision = *precision;
        let evidence = match super::super::run_budget(&attempt, &original, None, None, &mut budget) {
            Ok(evidence) => evidence,
            Err(Error::Backend(fault)) if matches!(&fault.kind, nrz_cas::FaultKind::Exhausted { .. }) => {
                report.work = budget.usage().work;
                return Err(Error::GainCapOperational {
                    outcome: Outcome::Exhausted,
                    resource_fault: Some(fault.into()),
                    report: Box::new(report),
                });
            }
            Err(error) => return Err(error),
        };
        let outcome = evidence.outcome;
        let resource_fault = evidence.resource_fault.clone();
        if let Some(attachment) = evidence.attachment.as_ref() {
            let checked = super::super::replay(&attempt, &original, attachment, None)?;
            if checked.bounds != evidence.bounds || checked.outcome != evidence.outcome {
                return Err(Error::Declaration);
            }
        }
        let bounds = evidence.bounds.clone();
        report.records.push(PrimitiveRecord {
            query: original.clone(),
            precision: *precision,
            evidence,
        });
        if let Some(bounds) = bounds.as_ref() {
            match decide(bounds, half, &mut budget)? {
                Decision::Within => {
                    report.work = budget.usage().work;
                    return Ok(Admission { report });
                }
                Decision::Outside => {
                    report.work = budget.usage().work;
                    return Err(Error::OutsideGainCap {
                        report: Box::new(report),
                    });
                }
                Decision::Unestablished => {}
            }
        }
        if outcome == Outcome::Unsupported {
            report.work = budget.usage().work;
            return Err(Error::GainCapUnestablished {
                report: Box::new(report),
            });
        }
        if !matches!(
            outcome,
            Outcome::Pass | Outcome::Fail | Outcome::Bound | Outcome::Indecisive(_)
        ) {
            report.work = budget.usage().work;
            return Err(Error::GainCapOperational {
                outcome,
                resource_fault,
                report: Box::new(report),
            });
        }
    }
    report.work = budget.usage().work;
    Err(Error::GainCapUnestablished {
        report: Box::new(report),
    })
}

#[cfg(test)]
mod tests {
    use super::{Decision, decide};
    use nrz_cas::{
        Rational,
        enclosure::Interval,
        limits::{Budget, Limits},
    };

    /// Claim: Checked interval endpoints determine cap admission, separated excess and withheld admission.
    /// ´test:unit:cap-interval-decision´
    #[test]
    fn cap_interval_decision() {
        let mut budget = Budget::new(Limits::default()).unwrap();
        let half = Rational::parse("1/2", &mut budget).unwrap();
        for (lower, upper, expected) in [
            ("49/100", "1/2", Decision::Within),
            ("51/100", "52/100", Decision::Outside),
            ("49/100", "51/100", Decision::Unestablished),
        ] {
            let bounds = Interval::new(
                Rational::parse(lower, &mut budget).unwrap(),
                Rational::parse(upper, &mut budget).unwrap(),
                &mut budget,
            )
            .unwrap();
            assert_eq!(decide(&bounds, &half, &mut budget).unwrap(), expected);
        }
    }
}
