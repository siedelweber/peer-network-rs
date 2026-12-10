//! Scoped mock-state subjects and the supported plain-value questions.
//! (´[PEERNETWORK-def:api:mock-state-port]´) (´[PEERNETWORK-def:api:mock-value-questions]´)

use std::future::Future;

macro_rules! identifier {
    ($name:ident) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub [u8; 32]);
        impl $name {
            #[must_use]
            pub const fn as_bytes(&self) -> &[u8; 32] {
                &self.0
            }
        }
    };
}

identifier!(ScopeId);
identifier!(Interpretation);
identifier!(PositionId);
identifier!(Actor);
identifier!(OpaqueTarget);
identifier!(Word);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Revision(pub u64);

/// A canonical unsigned big-endian magnitude. Zero is one zero byte.
/// (´[PEERNETWORK-def:api:mock-value-questions]´)
#[derive(Debug, PartialEq, Eq)]
pub struct Amount(Vec<u8>);
impl Amount {
    /// Validate and own the exact canonical representation.
    /// (´[PEERNETWORK-def:api:mock-value-questions]´)
    /// # Errors
    /// Refuses empty or nonminimal bytes.
    // Justified: The complete fixed conflict cause stays inline and avoids allocating on a refusal.
    #[expect(clippy::result_large_err)]
    #[tracing::instrument(name = "oracle-amount", fields(execution_owner = "ORACLEPORT"))]
    pub fn from_be_bytes(bytes: &[u8]) -> Result<Self, ValueError> {
        if bytes.is_empty() || (bytes.len() > 1 && bytes[0] == 0) {
            return Err(ValueError::Input(InputRefusal::InvalidAmount));
        }
        let mut owned = Vec::new();
        owned.reserve_exact(bytes.len());
        owned.extend_from_slice(bytes);
        Ok(Self(owned))
    }

    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct KeySet(pub Vec<Word>);
#[derive(Debug, PartialEq, Eq)]
pub struct Row {
    pub actor: Actor,
    pub keys: Vec<KeySet>,
}
#[derive(Debug, PartialEq, Eq)]
pub struct TotalRow {
    pub target: OpaqueTarget,
    pub amount: Amount,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Increment {
    pub target: OpaqueTarget,
    pub amount: Amount,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Replacement {
    pub actor: Actor,
    pub keys: Vec<KeySet>,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Changes {
    pub new_rows: Vec<Row>,
    pub new_totals: Vec<TotalRow>,
    pub increments: Vec<Increment>,
    pub replacements: Vec<Replacement>,
}
#[derive(Debug, PartialEq, Eq)]
pub struct FailedRequirement(pub String);
#[derive(Debug, PartialEq, Eq)]
pub enum Target {
    Position(PositionId),
    Empty,
    Error {
        failed: Vec<FailedRequirement>,
        preceding: Option<PositionId>,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subject {
    Carried { revision: Revision, index: u32 },
    Proposed { revision: Revision, word: Word },
    Accepted { word: Word },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionRequest {
    Current,
    At(Revision),
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub rows: u64,
    pub work: u64,
    pub allocation: u64,
    pub delivery: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Base {
    pub scope: ScopeId,
    pub interpretation: Interpretation,
    pub position: PositionId,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    pub word: Word,
    pub base: Base,
    pub established: Revision,
    pub index: u32,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Selection {
    pub revision: Revision,
    pub target: Target,
    pub frontier: Revision,
    pub accepted: Vec<Binding>,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Prepared {
    pub scope: ScopeId,
    pub interpretation: Interpretation,
    pub revision: Revision,
    pub index: u32,
    pub through: PositionId,
    pub next: Option<PositionId>,
    pub word: Word,
    pub rows: Vec<Row>,
    pub totals: Vec<TotalRow>,
    pub target_coverage: TargetCoverage,
    pub included_totals: Vec<TotalRow>,
    pub included_total_coverage: TargetCoverage,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetCoverage {
    Complete,
    Missing,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Question {
    WordEquals(Word),
    GrossEquals { target: OpaqueTarget, amount: Amount },
    IncludedTotalEquals { target: OpaqueTarget, amount: Option<Amount> },
    AnyKey { actor: Actor, candidates: Vec<Word> },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Truth {
    Holds,
    Violated,
    NotEvaluated,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueError {
    Input(InputRefusal),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
// Justified: Both complete bases are a fixed, allocation-free retry subject.
#[expect(clippy::large_enum_variant)]
pub enum InputRefusal {
    InvalidAmount,
    InvalidWord,
    InvalidOrigin,
    DuplicateActor,
    DuplicateTarget,
    InvalidChanges,
    InvalidKeySet,
    InvalidError,
    UnknownScope,
    UnknownPosition,
    UnknownRevision,
    IncompatibleInterpretation,
    InvalidSelectedTip,
    TransitionConflict,
    EpochBaseConflict { word: Word, recorded: Base, offered: Base },
    BoundExceeded,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unable {
    UsageNotRepresentable,
    StorageUnavailable,
    CorruptHistory,
    TargetCoverageMissing,
}
#[derive(Debug, PartialEq, Eq)]
// Justified: A read refusal retains its complete fixed cause without another allocation.
#[expect(clippy::large_enum_variant)]
pub enum Read<T> {
    Ready(T),
    NoReading,
    Refused(InputRefusal),
    Unable(Unable),
}
#[derive(Debug, PartialEq, Eq)]
// Justified: A write refusal retains its complete fixed cause without another allocation.
#[expect(clippy::large_enum_variant)]
pub enum Write<T> {
    Success(T),
    Refused(InputRefusal),
    Unable(Unable),
    UnknownEffect,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AcceptanceSuccess {
    pub position: PositionId,
    pub revision: Revision,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Append,
    Select,
    AcceptEpoch,
    Selection,
    Prepare,
    Compare,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Input,
    Scope,
    Resolve,
    Normalize,
    Reserve,
    Evaluate,
    Establish,
    Complete,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Context {
    pub scope: ScopeId,
    pub interpretation: Interpretation,
    pub operation: Operation,
    pub revision: Option<Revision>,
    pub position: Option<PositionId>,
    pub word: Option<Word>,
    pub subject: Option<Subject>,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Report<T> {
    pub context: Context,
    pub stage: Stage,
    pub outcome: T,
    pub usage: Usage,
}

/// A plain reading port, without source establishment or a database capability.
/// (´[PEERNETWORK-def:api:mock-state-port]´)
pub trait ReadingPort {
    fn selection(&mut self, request: SelectionRequest) -> impl Future<Output = Report<Read<Selection>>>;
    fn prepare(&mut self, subject: Subject) -> impl Future<Output = Report<Read<Prepared>>>;
    fn compare(&self, prepared: &Prepared, questions: &[Question]) -> Report<Read<Vec<Truth>>>;
}

fn canonical_rows(rows: &[Row], totals: &[TotalRow]) -> bool {
    let mut previous_actor = None;
    for row in rows {
        if previous_actor.is_some_and(|actor| actor >= row.actor) {
            return false;
        }
        previous_actor = Some(row.actor);
        let mut previous_set: Option<&[Word]> = None;
        for set in &row.keys {
            if set.0.is_empty() || set.0.windows(2).any(|pair| pair[0] >= pair[1]) {
                return false;
            }
            if previous_set.is_some_and(|words| words >= set.0.as_slice()) {
                return false;
            }
            previous_set = Some(&set.0);
        }
    }
    totals.windows(2).all(|pair| pair[0].target < pair[1].target)
}

fn comparison_work(prepared: &Prepared, questions: &[Question]) -> Option<u64> {
    let visits = prepared
        .totals
        .len()
        .checked_add(prepared.included_totals.len())
        .and_then(|count| u64::try_from(count).ok())
        .and_then(|initial| {
            prepared.rows.iter().try_fold(initial, |total, row| {
                row.keys.iter().try_fold(total.checked_add(1)?, |count, set| {
                    count.checked_add(u64::try_from(set.0.len()).ok()?.checked_add(1)?)
                })
            })
        });
    let visits = visits.and_then(|visits| {
        prepared.included_totals.iter().try_fold(visits, |total, row| {
            total.checked_add(u64::try_from(row.amount.as_bytes().len()).ok()?)
        })
    });
    let candidates = questions.iter().try_fold(0_u64, |total, question| {
        let more = match question {
            Question::AnyKey { candidates, .. } => u64::try_from(candidates.len()).ok()?,
            Question::IncludedTotalEquals { amount, .. } => amount
                .as_ref()
                .map_or(Some(0), |value| u64::try_from(value.as_bytes().len()).ok())?,
            Question::WordEquals(_) | Question::GrossEquals { .. } => 0,
        };
        total.checked_add(more)
    });
    visits.zip(candidates).and_then(|(visits, candidates)| {
        u64::try_from(questions.len())
            .ok()
            .and_then(|count| count.checked_add(1))
            .and_then(|count| count.checked_mul(visits.checked_mul(candidates.checked_add(1)?)?.checked_add(1)?))
            .and_then(|count| count.checked_mul(64))
    })
}

/// Evaluate the supported value questions over a complete, validated reading.
/// (´[PEERNETWORK-def:api:mock-value-questions]´)
#[must_use]
#[tracing::instrument(name = "oracle-values", fields(execution_owner = "ORACLEPORT"))]
pub fn compare_values(context: Context, prepared: &Prepared, questions: &[Question]) -> Report<Read<Vec<Truth>>> {
    let mut usage = Usage::default();
    let mut stage = Stage::Reserve;
    let needed = comparison_work(prepared, questions);
    let output = questions.len().checked_mul(std::mem::size_of::<Truth>());
    let sizes = needed
        .zip(output.and_then(|size| u64::try_from(size).ok()))
        .and_then(|(work, allocation)| allocation.checked_add(512).map(|delivery| (work, allocation, delivery)));
    let outcome = match sizes {
        Some((work, allocation, delivery)) => {
            usage.work = work;
            usage.allocation = allocation;
            usage.delivery = delivery;
            if canonical_rows(&prepared.rows, &prepared.totals) && canonical_rows(&[], &prepared.included_totals) {
                if prepared.target_coverage == TargetCoverage::Missing
                    && questions
                        .iter()
                        .any(|question| matches!(question, Question::GrossEquals { .. }))
                    || (prepared.included_total_coverage == TargetCoverage::Missing
                        && questions
                            .iter()
                            .any(|question| matches!(question, Question::IncludedTotalEquals { .. })))
                {
                    return Report {
                        context,
                        stage: Stage::Evaluate,
                        outcome: Read::Unable(Unable::TargetCoverageMissing),
                        usage,
                    };
                }
                let mut results = Vec::new();
                results.reserve_exact(questions.len());
                let actual = results
                    .capacity()
                    .checked_mul(std::mem::size_of::<Truth>())
                    .and_then(|size| u64::try_from(size).ok());
                let Some(actual) = actual else {
                    return Report {
                        context,
                        stage: Stage::Reserve,
                        outcome: Read::Unable(Unable::UsageNotRepresentable),
                        usage,
                    };
                };
                usage.allocation = actual;
                let mut preceding_violated = false;
                for question in questions {
                    let truth = if preceding_violated {
                        Truth::NotEvaluated
                    } else {
                        let holds = match question {
                            Question::WordEquals(candidate_word) => prepared.word == *candidate_word,
                            Question::GrossEquals { target, amount } => prepared
                                .totals
                                .iter()
                                .find(|row| row.target == *target)
                                .map_or(amount.as_bytes() == [0], |row| row.amount == *amount),
                            Question::IncludedTotalEquals { target, amount } => {
                                prepared
                                    .included_totals
                                    .iter()
                                    .find(|row| row.target == *target)
                                    .map(|row| &row.amount)
                                    == amount.as_ref()
                            }
                            Question::AnyKey { actor, candidates } => {
                                prepared.rows.iter().find(|row| row.actor == *actor).is_some_and(|row| {
                                    row.keys.iter().any(|set| set.0.iter().any(|word| candidates.contains(word)))
                                })
                            }
                        };
                        if holds { Truth::Holds } else { Truth::Violated }
                    };
                    preceding_violated |= truth == Truth::Violated;
                    results.push(truth);
                }
                stage = Stage::Complete;
                Read::Ready(results)
            } else {
                stage = Stage::Normalize;
                Read::Refused(InputRefusal::InvalidChanges)
            }
        }
        _ => Read::Unable(Unable::UsageNotRepresentable),
    };
    Report {
        context,
        stage,
        outcome,
        usage,
    }
}
