//! Bounded in-process byte entry for the unserved control edition.
//! (´[PEERNETWORK-amend:api:node-package]´) (´[PEERNETWORK-amend:api:control-message-errors]´)

#[cfg(feature = "fixture")]
use pn_graphql_cbor::engine::futures_util::future::{Either, select};
use pn_graphql_cbor::engine::{
    Context, EmptySubscription, Object, Request, Response, Schema, ServerError, SimpleObject, Value as GraphValue,
    extensions::{Extension, ExtensionContext, ExtensionFactory, NextExecute},
};
use pn_graphql_cbor::parser::{
    Positioned,
    types::{Directive, OperationType},
};
use pn_interchange::{
    DecodeError, EncodingError, EncodingUsage, Map, ResponseView, ResponseWriteError, Text, TransportLimits, TransportMessage,
    TransportUsage, Value, write_transport_response,
};
use std::{
    future::Future,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
#[cfg(feature = "fixture")]
use tokio::sync::{mpsc, oneshot};

use crate::admission as admitted_source;
use pn_graphql_cbor as graphql_cbor;

/// A refusal for which no response message exists.
/// (´[PEERNETWORK-amend:api:control-message-errors]´)
/// After dispatch, a response-limit or typed presentation refusal means the result was not presented;
/// the start outcome is unknown, and neither readiness nor rollback can be inferred.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryError {
    /// A served context cannot be constructed without its checked bootstrap and controller.
    Configuration,
    /// A new decoder refusal has no decided message class.
    DecoderContract,
    /// Neither the original response nor its one replacement could be written.
    ResponseLimit(EncodingError),
    /// Response presentation repeated one name.
    DuplicateResponseName,
    /// Response presentation supplied a value outside its vocabulary.
    ResponseValueUnsupported,
}

/// A completed fixture start, retaining its caller-owned state or typed failure.
/// (´[PEERNETWORK-amend:api:fixture-dispatch-bridge]´)
#[cfg(feature = "fixture")]
pub enum FixtureStartOutcome<S, E> {
    /// Connection, catalogue opening, replay and reader endings completed.
    Complete(S),
    /// A deterministic refusal selected by the caller's typed replay classification.
    TerminalRefusal(E),
    /// A runtime or store failure, retaining the caller's typed cause and usage.
    RuntimeFailure(E),
}

#[cfg(feature = "fixture")]
impl<S, E> std::fmt::Debug for FixtureStartOutcome<S, E> {
    /// Justified: Outcome formatting names only the class, because the caller owns its state and cause and neither type needs a representation here.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let class = match self {
            Self::Complete(_) => "Complete",
            Self::TerminalRefusal(_) => "TerminalRefusal",
            Self::RuntimeFailure(_) => "RuntimeFailure",
        };
        formatter.debug_tuple(class).finish_non_exhaustive()
    }
}

/// The byte message and the separately retained fixture start outcome.
/// (´[PEERNETWORK-amend:api:fixture-dispatch-bridge]´)
#[cfg(feature = "fixture")]
pub struct FixtureDispatch<S, E> {
    /// Ordinary bounded byte-entry result.
    pub message: Result<TransportMessage, EntryError>,
    /// Present only when the admitted Start resolver invoked the scoped operation.
    pub start: Option<FixtureStartOutcome<S, E>>,
}

#[cfg(feature = "fixture")]
impl<S, E> std::fmt::Debug for FixtureDispatch<S, E> {
    /// Justified: Dispatch formatting gives the enclosing byte-entry span its message and the start's class.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FixtureDispatch")
            .field("message", &self.message)
            .field("start", &self.start)
            .finish()
    }
}

#[cfg(feature = "fixture")]
#[derive(Clone, Copy)]
enum FixtureStartSignal {
    Complete,
    Failed,
    ResourceLimit,
}

#[cfg(feature = "fixture")]
type FixtureRequest = oneshot::Sender<FixtureStartSignal>;

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DraftRefusal {
    LimitsUnadmitted,
    Configuration,
}

type Limits = crate::admission::Admitted;

impl Limits {
    #[cfg(test)]
    fn positive(&self) -> bool {
        [
            self.schema_source,
            self.register_source,
            self.graphql_source,
            self.transport,
            self.decoded_bytes,
            self.decoded_items,
            self.cbor_nesting,
            self.input_nesting,
            self.decoding_work,
            self.lexical_tokens,
            self.source_nesting,
            self.selection_depth,
            self.root_selections,
            self.fields,
            self.aliases,
            self.fragment_work,
            self.resolver_work,
            self.response,
            self.concurrency,
            self.start_weight,
        ]
        .into_iter()
        .all(|value| value > 0)
            && self.execution > 0
            && self.cancellation_drain > 0
            && self.shell_start > 0
            && self.shell_stop > 0
    }

    fn transport_limits(&self) -> TransportLimits {
        TransportLimits {
            input_bytes: self.transport,
            allocation_bytes: self.decoded_bytes,
            items: self.decoded_items,
            depth: self.input_nesting,
            nesting: self.cbor_nesting,
            work: self.decoding_work,
        }
    }

    fn graphql_limits(&self) -> graphql_cbor::Limits {
        graphql_cbor::Limits {
            source_bytes: self.graphql_source,
            tokens: self.lexical_tokens,
            source_nesting: self.source_nesting,
            selection_depth: self.selection_depth,
            root_selections: self.root_selections,
            fields: self.fields,
            aliases: self.aliases,
            fragment_work: self.fragment_work,
        }
    }
}

#[cfg(test)]
#[derive(Clone, Debug)]
struct StartInputs {
    bootstrap_valid: bool,
    cancelled: bool,
    failures: StartFailures,
    count: Arc<AtomicUsize>,
}

#[cfg(test)]
#[derive(Clone, Debug)]
struct StartFailures {
    resource_exhausted: bool,
    start_failed: bool,
}

#[derive(Clone)]
struct StartRun {
    #[cfg(test)]
    inputs: StartInputs,
    cancelled: Arc<AtomicBool>,
    deadline: Instant,
    edition: String,
    #[cfg(feature = "fixture")]
    fixture_request: Option<mpsc::Sender<FixtureRequest>>,
}

/// An admitted execution context. The build-owned draft cannot construct a served context while any value is pending.
/// (´[PEERNETWORK-amend:api:test-schema-plan]´)
#[derive(Debug)]
pub struct ExecutionContext {
    limits: Limits,
    #[cfg(test)]
    start: StartInputs,
    cancelled: Arc<AtomicBool>,
    active: AtomicUsize,
    edition: String,
    #[cfg(test)]
    dependency_validation_entered: AtomicBool,
}

impl ExecutionContext {
    pub(crate) fn lifecycle_edition(&self) -> &str {
        &self.edition
    }

    #[cfg(test)]
    pub(crate) fn lifecycle_start_calls(&self) -> usize {
        self.start.count.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(crate) fn lifecycle_dependency_validation_entered(&self) -> bool {
        self.dependency_validation_entered.load(Ordering::Acquire)
    }

    pub(crate) fn lifecycle_caps(&self) -> crate::lifecycle::Caps {
        crate::lifecycle::Caps {
            transport: self.limits.transport,
            response: self.limits.response,
            decoded_bytes: self.limits.decoded_bytes,
            decoded_items: self.limits.decoded_items,
            input_nesting: self.limits.input_nesting,
            cbor_nesting: self.limits.cbor_nesting,
            decoding_work: self.limits.decoding_work,
            shell_start: self.limits.shell_start,
            shell_stop: self.limits.shell_stop,
            cancellation_drain: self.limits.cancellation_drain,
        }
    }

    /// A no-argument call has no checked bootstrap or controller and cannot construct a served context.
    /// (´[PEERNETWORK-amend:api:test-schema-plan]´)
    ///
    /// # Errors
    /// Returns `Configuration` because the required construction inputs are absent.
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "NODE",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "executor::ExecutionContext::served"
        ),
        ret
    )]
    pub fn served() -> Result<Self, EntryError> {
        #[cfg(debug_assertions)]
        let _ = admitted_source::embedded_limits();
        Err(EntryError::Configuration)
    }

    pub(crate) fn checked_from_bootstrap(
        _bootstrap: &crate::lifecycle::CheckedBootstrap,
        cancelled: Arc<AtomicBool>,
    ) -> Result<Self, EntryError> {
        let admitted = admitted_source::embedded_limits().map_err(|()| EntryError::Configuration)?;
        let limits = admitted;
        #[cfg(test)]
        let start = StartInputs {
            bootstrap_valid: true,
            cancelled: false,
            failures: StartFailures {
                resource_exhausted: false,
                start_failed: false,
            },
            count: Arc::new(AtomicUsize::new(0)),
        };
        Ok(Self {
            limits,
            #[cfg(test)]
            start,
            cancelled,
            active: AtomicUsize::new(0),
            edition: admitted_source::embedded_edition(),
            #[cfg(test)]
            dependency_validation_entered: AtomicBool::new(false),
        })
    }

    #[cfg(test)]
    pub(crate) fn pending_unserved() -> Result<(), DraftRefusal> {
        match crate::admission::synthetic_pending(include_str!("../schema/control-register-draft.toml")) {
            Ok(true) => Err(DraftRefusal::LimitsUnadmitted),
            Ok(false) | Err(()) => Err(DraftRefusal::Configuration),
        }
    }

    #[cfg(test)]
    pub(crate) fn test_checked_from_bootstrap(
        _bootstrap: &crate::lifecycle::CheckedBootstrap,
        cancelled: Arc<AtomicBool>,
        caps: crate::lifecycle::Caps,
    ) -> Result<Self, EntryError> {
        let start = StartInputs {
            bootstrap_valid: true,
            cancelled: false,
            failures: StartFailures {
                resource_exhausted: false,
                start_failed: false,
            },
            count: Arc::new(AtomicUsize::new(0)),
        };
        let limits = Limits {
            schema_source: 16_384,
            register_source: 16_384,
            graphql_source: 16_384,
            transport: caps.transport,
            decoded_bytes: caps.decoded_bytes,
            decoded_items: caps.decoded_items,
            cbor_nesting: caps.cbor_nesting,
            input_nesting: caps.input_nesting,
            decoding_work: caps.decoding_work,
            lexical_tokens: 4_096,
            source_nesting: 32,
            selection_depth: 16,
            root_selections: 16,
            fields: 4_096,
            aliases: 4_096,
            fragment_work: 4_096,
            resolver_work: 4_096,
            response: caps.response,
            concurrency: 1,
            execution: 1_000_000_000,
            cancellation_drain: caps.cancellation_drain,
            shell_start: caps.shell_start,
            shell_stop: caps.shell_stop,
            start_weight: 1,
        };
        let mut context = Self::unserved(limits, start)?;
        context.cancelled = cancelled;
        Ok(context)
    }

    #[cfg(test)]
    fn unserved(limits: Limits, start: StartInputs) -> Result<Self, EntryError> {
        if !limits.positive()
            || limits.schema_source < include_str!("../schema/control.graphql").len()
            || limits.register_source < include_str!("../schema/control-register-draft.toml").len()
        {
            return Err(EntryError::Configuration);
        }
        Ok(Self {
            limits,
            start,
            cancelled: Arc::new(AtomicBool::new(false)),
            active: AtomicUsize::new(0),
            edition: admitted_source::embedded_edition(),
            dependency_validation_entered: AtomicBool::new(false),
        })
    }

    #[cfg(test)]
    fn checked_unserved(draft: &str, limits: Limits, start: StartInputs) -> Result<Self, DraftRefusal> {
        match crate::admission::synthetic_pending(draft) {
            Ok(true) => Err(DraftRefusal::LimitsUnadmitted),
            Ok(false) => Self::unserved(limits, start).map_err(|_| DraftRefusal::Configuration),
            Err(()) => Err(DraftRefusal::Configuration),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Malformed,
    Invalid,
    Unsupported,
    ResourceLimit,
    Cancelled,
}

impl Class {
    fn name(self) -> &'static str {
        match self {
            Self::Malformed => "Malformed",
            Self::Invalid => "Invalid",
            Self::Unsupported => "Unsupported",
            Self::ResourceLimit => "ResourceLimit",
            Self::Cancelled => "Cancelled",
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::Malformed => "Request syntax is malformed.",
            Self::Invalid => "Request validation failed.",
            Self::Unsupported => "Request exceeds the supported operation or limits.",
            Self::ResourceLimit => "Response cannot be completed within the declared limits.",
            Self::Cancelled => "Request was cancelled before dispatch.",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Refusal {
    class: Class,
    ceiling: Option<&'static str>,
}

impl Refusal {
    const fn new(class: Class, ceiling: Option<&'static str>) -> Self {
        Self { class, ceiling }
    }
    const fn malformed() -> Self {
        Self::new(Class::Malformed, None)
    }
    const fn invalid() -> Self {
        Self::new(Class::Invalid, None)
    }
    const fn unsupported(ceiling: Option<&'static str>) -> Self {
        Self::new(Class::Unsupported, ceiling)
    }
    const fn limit(ceiling: Option<&'static str>) -> Self {
        Self::new(Class::ResourceLimit, ceiling)
    }
}

fn graphql_refusal(error: graphql_cbor::Refusal) -> Refusal {
    use graphql_cbor::{Refusal as GraphqlRefusal, Resource};
    match error {
        GraphqlRefusal::LexicalSyntax | GraphqlRefusal::ParserSyntax => Refusal::malformed(),
        GraphqlRefusal::ParserDepth | GraphqlRefusal::DefaultDocument => Refusal::unsupported(None),
        GraphqlRefusal::OperationSelection
        | GraphqlRefusal::MissingFragment
        | GraphqlRefusal::FragmentCycle
        | GraphqlRefusal::GraphWalkLimit => Refusal::invalid(),
        GraphqlRefusal::Allocation => Refusal::limit(None),
        GraphqlRefusal::Limit(resource) => Refusal::unsupported(Some(match resource {
            Resource::SourceBytes => "graphql_source",
            Resource::Tokens => "lexical_tokens",
            Resource::SourceNesting => "source_nesting",
            Resource::SelectionDepth => "selection_depth",
            Resource::RootSelections => "root_selections",
            Resource::Fields => "fields",
            Resource::Aliases => "aliases",
            Resource::FragmentWork => "fragment_work",
        })),
    }
}

struct Permit<'a>(&'a AtomicUsize);

impl Drop for Permit<'_> {
    #[doc = "Justified: Permit release inherits the enclosing byte execution span; another span would duplicate the same concurrency outcome."]
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn admit_concurrency(context: &ExecutionContext) -> Result<Permit<'_>, Refusal> {
    let mut current = context.active.load(Ordering::Acquire);
    loop {
        if current >= context.limits.concurrency {
            return Err(Refusal::unsupported(Some("concurrency")));
        }
        match context
            .active
            .compare_exchange_weak(current, current + 1, Ordering::AcqRel, Ordering::Acquire)
        {
            Ok(_) => return Ok(Permit(&context.active)),
            Err(observed) => current = observed,
        }
    }
}

fn boundary(context: &ExecutionContext, deadline: Instant) -> Result<(), Refusal> {
    if context.cancelled.load(Ordering::Acquire) {
        Err(Refusal::new(Class::Cancelled, None))
    } else if Instant::now() >= deadline {
        Err(Refusal::limit(Some("execution")))
    } else {
        Ok(())
    }
}

fn start_execution(context: &ExecutionContext, deadline: Instant) -> Result<(Permit<'_>, Result<(), Refusal>), Refusal> {
    boundary(context, deadline)?;
    let permit = admit_concurrency(context)?;
    Ok((permit, boundary(context, deadline)))
}

fn decode_refusal(error: &DecodeError) -> Result<Refusal, EntryError> {
    let result = match error {
        DecodeError::Truncated { .. }
        | DecodeError::TrailingBytes { .. }
        | DecodeError::IllFormed { .. }
        | DecodeError::InvalidUtf8 { .. }
        | DecodeError::TransportValue { .. }
        | DecodeError::DuplicateMapKey { .. } => Refusal::malformed(),
        DecodeError::TransportLimit { resource, .. } => {
            let key = match *resource {
                "input bytes" => "transport",
                "allocation bytes" => "decoded_bytes",
                "items" => "decoded_items",
                "depth" => "input_nesting",
                "nesting" => "cbor_nesting",
                "work" => "decoding_work",
                _ => return Err(EntryError::DecoderContract),
            };
            Refusal::unsupported(Some(key))
        }
        DecodeError::TransportAllocation { .. } => Refusal::limit(None),
        _ => return Err(EntryError::DecoderContract),
    };
    Ok(result)
}

struct Message<'a> {
    query: &'a str,
    operation_name: Option<&'a str>,
    variables: Option<&'a Map>,
}

fn graphql_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    matches!(bytes.next(), Some(b'a'..=b'z' | b'A'..=b'Z' | b'_'))
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn message(value: &Value) -> Result<Message<'_>, Refusal> {
    let Value::Map(map) = value else {
        return Err(Refusal::invalid());
    };
    let mut query = None;
    let mut operation_name = None;
    let mut variables = None;
    for (key, item) in map.iter() {
        let Value::Text(name) = key else {
            return Err(Refusal::invalid());
        };
        match name.as_str() {
            "query" => {
                let Value::Text(text) = item else {
                    return Err(Refusal::invalid());
                };
                query = Some(text.as_str());
            }
            "operationName" => {
                let Value::Text(text) = item else {
                    return Err(Refusal::invalid());
                };
                if !graphql_name(text.as_str()) {
                    return Err(Refusal::invalid());
                }
                operation_name = Some(text.as_str());
            }
            "variables" => {
                let Value::Map(bindings) = item else {
                    return Err(Refusal::invalid());
                };
                if bindings
                    .iter()
                    .any(|(key, _)| !matches!(key, Value::Text(text) if graphql_name(text.as_str())))
                {
                    return Err(Refusal::invalid());
                }
                variables = Some(bindings);
            }
            _ => return Err(Refusal::invalid()),
        }
    }
    Ok(Message {
        query: query.ok_or(Refusal::invalid())?,
        operation_name,
        variables,
    })
}

fn has_unadmitted_directive(directives: &[Positioned<Directive>]) -> bool {
    directives
        .iter()
        .any(|directive| !matches!(directive.node.name.node.as_str(), "skip" | "include"))
}

fn directive_profile_invalid(admitted: &graphql_cbor::Admitted<'_, '_>, selections_invalid: bool) -> bool {
    selections_invalid
        || has_unadmitted_directive(&admitted.operation().directives)
        || admitted
            .document()
            .fragments
            .iter()
            .any(|(name, fragment)| admitted.reaches(name.as_str()) && has_unadmitted_directive(&fragment.node.directives))
}

fn control_profile_and_cost(
    context: &ExecutionContext,
    deadline: Instant,
    message: &Message<'_>,
    admitted: &graphql_cbor::Admitted<'_, '_>,
    unsupported_field: bool,
    unadmitted_directive: bool,
) -> Result<Option<usize>, Refusal> {
    if matches!(admitted.operation().ty, OperationType::Query | OperationType::Subscription)
        || unsupported_field
        || !admitted.operation().variable_definitions.is_empty()
    {
        return Err(Refusal::unsupported(None));
    }
    if admitted.counts().roots != 1 {
        return Err(Refusal::invalid());
    }
    boundary(context, deadline)?;
    if message.variables.is_some_and(|bindings| !bindings.is_empty()) {
        return Err(Refusal::invalid());
    }
    if directive_profile_invalid(admitted, unadmitted_directive) {
        return Err(Refusal::invalid());
    }
    Ok(context.limits.start_weight.checked_mul(admitted.counts().roots))
}

#[derive(Clone)]
struct CostGate {
    cost: Option<usize>,
    limit: usize,
    exceeded: Arc<AtomicBool>,
}

impl ExtensionFactory for CostGate {
    #[doc = "Justified: GraphQL extension construction inherits the enclosing byte execution span and has no independent input or outcome."]
    fn create(&self) -> Arc<dyn Extension> {
        Arc::new(self.clone())
    }
}

#[pn_graphql_cbor::engine::async_trait::async_trait]
impl Extension for CostGate {
    #[doc = "Justified: Resolver cost checking inherits the enclosing byte execution span and reports its refusal through that result."]
    async fn execute(&self, context: &ExtensionContext<'_>, operation_name: Option<&str>, next: NextExecute<'_>) -> Response {
        if self.cost.is_none_or(|cost| cost > self.limit) {
            self.exceeded.store(true, Ordering::Release);
            Response::from_errors(vec![ServerError::new("bounded resolver work refused", None)])
        } else {
            next.run(context, operation_name).await
        }
    }
}

struct ControlQuery;

#[Object(crate = "::pn_graphql_cbor::engine", name = "ControlQuery")]
impl ControlQuery {
    async fn unavailable(&self) -> Option<bool> {
        None
    }
}

struct ControlMutation;

#[derive(Clone, SimpleObject)]
#[graphql(crate = "::pn_graphql_cbor::engine", name = "ControlStartResult")]
struct ControlStartResult {
    ready: bool,
    edition: String,
    failure: Option<String>,
}

#[Object(crate = "::pn_graphql_cbor::engine", name = "ControlMutation")]
impl ControlMutation {
    #[doc = "Justified: The private start decision inherits the enclosing byte execution span and returns its closed result through that entry."]
    async fn start(&self, context: &Context<'_>) -> ControlStartResult {
        let run = context.data_unchecked::<StartRun>();
        #[cfg(test)]
        run.inputs.count.fetch_add(1, Ordering::AcqRel);
        #[cfg(test)]
        let bootstrap_valid = run.inputs.bootstrap_valid;
        #[cfg(not(test))]
        let bootstrap_valid = true;
        #[cfg(test)]
        let forced_cancelled = run.inputs.cancelled;
        #[cfg(not(test))]
        let forced_cancelled = false;
        #[cfg(test)]
        let forced_resource = run.inputs.failures.resource_exhausted;
        #[cfg(not(test))]
        let forced_resource = false;
        #[cfg(test)]
        let forced_failure = run.inputs.failures.start_failed;
        #[cfg(not(test))]
        let forced_failure = false;
        let failure = if !bootstrap_valid {
            Some("BootstrapInvalid")
        } else if forced_cancelled || run.cancelled.load(Ordering::Acquire) {
            Some("Cancelled")
        } else if Instant::now() >= run.deadline || forced_resource {
            Some("ResourceLimit")
        } else if forced_failure {
            Some("StartFailed")
        } else {
            #[cfg(feature = "fixture")]
            {
                if let Some(request) = &run.fixture_request {
                    let (reply, completed) = oneshot::channel();
                    if request.send(reply).await.is_err() {
                        Some("StartFailed")
                    } else {
                        match completed.await {
                            // (´[PEERNETWORK-amend:api:fixture-dispatch-bridge]´) A stop that arrived while the start was pending withholds readiness; a returned failure keeps its cause.
                            Ok(FixtureStartSignal::Complete) if run.cancelled.load(Ordering::Acquire) => Some("Cancelled"),
                            Ok(FixtureStartSignal::Complete) => None,
                            Ok(FixtureStartSignal::Failed) | Err(_) => Some("StartFailed"),
                            Ok(FixtureStartSignal::ResourceLimit) => Some("ResourceLimit"),
                        }
                    }
                } else {
                    None
                }
            }
            #[cfg(not(feature = "fixture"))]
            {
                None
            }
        };
        ControlStartResult {
            ready: failure.is_none(),
            edition: run.edition.clone(),
            failure: failure.map(str::to_owned),
        }
    }
}

struct PresentationBudget {
    ceiling: usize,
    used: usize,
}

impl PresentationBudget {
    fn new(ceiling: usize) -> Self {
        Self { ceiling, used: 0 }
    }

    fn charge(&mut self, bytes: usize) -> Result<(), EntryError> {
        self.used = self
            .used
            .checked_add(bytes)
            .ok_or(EntryError::ResponseLimit(EncodingError::Length))?;
        if self.used > self.ceiling {
            return Err(EntryError::ResponseLimit(EncodingError::Limit));
        }
        Ok(())
    }

    fn text(&mut self, source: &str) -> Result<Value, EntryError> {
        self.charge(source.len())?;
        let mut text = String::new();
        text.try_reserve_exact(source.len())
            .map_err(|_| EntryError::ResponseLimit(EncodingError::Allocation))?;
        text.push_str(source);
        if text.capacity() != source.len() {
            return Err(EntryError::ResponseLimit(EncodingError::Allocation));
        }
        Ok(Value::Text(Text::from(text)))
    }

    fn reserve_vec<T>(&mut self, vector: &mut Vec<T>, extra: usize) -> Result<(), EntryError> {
        self.charge(
            extra
                .checked_mul(std::mem::size_of::<T>())
                .ok_or(EntryError::ResponseLimit(EncodingError::Length))?,
        )?;
        vector
            .try_reserve_exact(extra)
            .map_err(|_| EntryError::ResponseLimit(EncodingError::Allocation))
    }

    fn writer_ceiling(&self) -> Result<usize, EntryError> {
        self.ceiling
            .checked_sub(self.used)
            .filter(|remaining| *remaining > 0)
            .ok_or(EntryError::ResponseLimit(EncodingError::Limit))
    }
}

fn writer(fields: &[(&str, ResponseView<'_>)], budget: &PresentationBudget) -> Result<TransportMessage, EntryError> {
    let mut usage = EncodingUsage::default();
    write_transport_response(fields, budget.writer_ceiling()?, &mut usage, |_| Ok(())).map_err(|error| match error {
        ResponseWriteError::ResponseLimit(cause) => EntryError::ResponseLimit(cause),
        ResponseWriteError::DuplicateResponseName => EntryError::DuplicateResponseName,
        ResponseWriteError::ResponseValueUnsupported => EntryError::ResponseValueUnsupported,
    })
}

fn present_error(context: &ExecutionContext, refusal: Refusal) -> Result<TransportMessage, EntryError> {
    let mut budget = PresentationBudget::new(context.limits.response);
    let message = budget.text(refusal.class.message())?;
    let class = budget.text(refusal.class.name())?;
    let edition = budget.text(&context.edition)?;
    let ceiling = match refusal.ceiling {
        Some(key) => budget.text(key)?,
        None => Value::Null,
    };
    let extensions = [
        ("class", ResponseView::Value(&class)),
        ("edition", ResponseView::Value(&edition)),
        ("ceiling", ResponseView::Value(&ceiling)),
    ];
    let error = [
        ("message", ResponseView::Value(&message)),
        ("extensions", ResponseView::Object(&extensions)),
    ];
    let errors = [ResponseView::Object(&error)];
    let root = [("errors", ResponseView::Array(&errors))];
    writer(&root, &budget)
}

fn graph_scalar(value: &GraphValue, budget: &mut PresentationBudget) -> Result<Value, EntryError> {
    match value {
        GraphValue::Boolean(boolean) => Ok(Value::Bool(*boolean)),
        GraphValue::String(text) => budget.text(text),
        GraphValue::Null => Ok(Value::Null),
        _ => Err(EntryError::ResponseValueUnsupported),
    }
}

fn present_result(context: &ExecutionContext, response: &Response) -> Result<TransportMessage, EntryError> {
    let mut budget = PresentationBudget::new(context.limits.response);
    let root = match &response.data {
        GraphValue::Object(root) => Some(root),
        GraphValue::Null => None,
        _ => return Err(EntryError::ResponseValueUnsupported),
    };
    let Some(root) = root else {
        let empty = [];
        let message = [("data", ResponseView::Object(&empty))];
        return writer(&message, &budget);
    };
    if root.is_empty() {
        let empty = [];
        let message = [("data", ResponseView::Object(&empty))];
        return writer(&message, &budget);
    }
    if root.len() != 1 {
        return Err(EntryError::ResponseValueUnsupported);
    }
    let Some((root_name, start_value)) = root.iter().next() else {
        return Err(EntryError::ResponseValueUnsupported);
    };
    if matches!(start_value, GraphValue::Null) {
        let empty = [];
        let data = [(root_name.as_str(), ResponseView::Object(&empty))];
        let message = [("data", ResponseView::Object(&data))];
        return writer(&message, &budget);
    }
    let GraphValue::Object(start) = start_value else {
        return Err(EntryError::ResponseValueUnsupported);
    };
    let mut values = Vec::new();
    let mut names = Vec::new();
    for (name, value) in start {
        budget.reserve_vec(&mut values, 1)?;
        values.push(graph_scalar(value, &mut budget)?);
        budget.reserve_vec(&mut names, 1)?;
        names.push(name.as_str());
    }
    let mut fields = Vec::new();
    budget.reserve_vec(&mut fields, names.len())?;
    for (name, value) in names.iter().zip(&values) {
        fields.push((*name, ResponseView::Value(value)));
    }
    let data = [(root_name.as_str(), ResponseView::Object(&fields))];
    let message = [("data", ResponseView::Object(&data))];
    writer(&message, &budget)
}

fn present_with_replacement(
    context: &ExecutionContext,
    original: impl FnOnce() -> Result<TransportMessage, EntryError>,
) -> Result<TransportMessage, EntryError> {
    match original() {
        Ok(message) => Ok(message),
        Err(EntryError::ResponseLimit(cause)) => {
            let ceiling = match cause {
                EncodingError::Length | EncodingError::Limit => Some("response"),
                EncodingError::Allocation => None,
                EncodingError::Reservation => return Err(EntryError::ResponseLimit(cause)),
            };
            present_error(context, Refusal::limit(ceiling))
        }
        Err(error) => Err(error),
    }
}

fn refuse(context: &ExecutionContext, refusal: Refusal) -> Result<TransportMessage, EntryError> {
    present_with_replacement(context, || present_error(context, refusal))
}

async fn dispatch_graphql(
    context: &ExecutionContext,
    source: &str,
    operation_name: Option<&str>,
    deadline: Instant,
    cost: Option<usize>,
    #[cfg(feature = "fixture")] fixture_request: Option<mpsc::Sender<FixtureRequest>>,
) -> Result<Response, Refusal> {
    let exceeded = Arc::new(AtomicBool::new(false));
    let cost_gate = CostGate {
        cost,
        limit: context.limits.resolver_work,
        exceeded: exceeded.clone(),
    };
    let schema = Schema::build(ControlQuery, ControlMutation, EmptySubscription)
        .extension(cost_gate)
        .finish();
    let run = StartRun {
        #[cfg(test)]
        inputs: context.start.clone(),
        cancelled: context.cancelled.clone(),
        deadline,
        edition: context.edition.clone(),
        #[cfg(feature = "fixture")]
        fixture_request,
    };
    let mut request = Request::new(source).data(run);
    if let Some(name) = operation_name {
        request = request.operation_name(name);
    }
    #[cfg(test)]
    context.dependency_validation_entered.store(true, Ordering::Release);
    let response = schema.execute(request).await;
    if exceeded.load(Ordering::Acquire) {
        return Err(Refusal::unsupported(Some("resolver_work")));
    }
    if !response.errors.is_empty() {
        return Err(Refusal::invalid());
    }
    Ok(response)
}

async fn present_admitted<D, F>(
    context: &ExecutionContext,
    source: &str,
    operation: Option<&str>,
    deadline: Instant,
    cost: Option<usize>,
    dispatch: D,
) -> Result<TransportMessage, EntryError>
where
    D: FnOnce(String, Option<String>, Instant, Option<usize>) -> F,
    F: Future<Output = Result<Response, Refusal>>,
{
    let response = match dispatch(source.to_owned(), operation.map(str::to_owned), deadline, cost).await {
        Ok(response) => response,
        Err(refusal) => return refuse(context, refusal),
    };
    present_with_replacement(context, || present_result(context, &response))
}

async fn execute_inner<D, F>(bytes: &[u8], context: &ExecutionContext, dispatch: D) -> Result<TransportMessage, EntryError>
where
    D: FnOnce(String, Option<String>, Instant, Option<usize>) -> F,
    F: Future<Output = Result<Response, Refusal>>,
{
    let nanoseconds = context.limits.execution;
    let deadline = Instant::now()
        .checked_add(Duration::from_nanos(nanoseconds))
        .ok_or(EntryError::Configuration)?;
    let (_permit, after_admission) = match start_execution(context, deadline) {
        Ok(admission) => admission,
        Err(refusal) => return refuse(context, refusal),
    };
    if let Err(refusal) = after_admission {
        return refuse(context, refusal);
    }

    let mut usage = TransportUsage::default();
    let value = match Value::from_transport_bytes(bytes, context.limits.transport_limits(), &mut usage) {
        Ok(value) => value,
        Err(error) => {
            return match decode_refusal(&error) {
                Ok(refusal) => refuse(context, refusal),
                Err(typed) => Err(typed),
            };
        }
    };
    if let Err(refusal) = boundary(context, deadline) {
        return refuse(context, refusal);
    }
    let message = match message(&value) {
        Ok(message) => message,
        Err(refusal) => return refuse(context, refusal),
    };
    if let Err(refusal) = boundary(context, deadline) {
        return refuse(context, refusal);
    }
    let graphql_limits = context.limits.graphql_limits();
    let lexed = match graphql_cbor::lexical(message.query, &graphql_limits) {
        Ok(lexed) => lexed,
        Err(error) => return refuse(context, graphql_refusal(error)),
    };
    if let Err(refusal) = boundary(context, deadline) {
        return refuse(context, refusal);
    }
    let parsed = match graphql_cbor::parse(lexed) {
        Ok(parsed) => parsed,
        Err(error) => return refuse(context, graphql_refusal(error)),
    };
    if let Err(refusal) = boundary(context, deadline) {
        return refuse(context, refusal);
    }
    let selected = match graphql_cbor::select(&parsed, message.operation_name) {
        Ok(selected) => selected,
        Err(error) => return refuse(context, graphql_refusal(error)),
    };
    if let Err(refusal) = boundary(context, deadline) {
        return refuse(context, refusal);
    }
    let reachable = match graphql_cbor::graph(selected) {
        Ok(reachable) => reachable,
        Err(error) => return refuse(context, graphql_refusal(error)),
    };
    if let Err(refusal) = boundary(context, deadline) {
        return refuse(context, refusal);
    }
    let mut unsupported_field = false;
    let mut unadmitted_directive = false;
    let counted = match graphql_cbor::count(reachable, |item| match item {
        graphql_cbor::Inspection::Directives(directives) => {
            unadmitted_directive |= has_unadmitted_directive(directives);
        }
        graphql_cbor::Inspection::Field { field, depth } => {
            let name = field.name.node.as_str();
            unsupported_field |=
                matches!(name, "__schema" | "__type" | "__typename") || (depth == 1 && matches!(name, "inspect" | "administer"));
        }
    }) {
        Ok(counted) => counted,
        Err(error) => return refuse(context, graphql_refusal(error)),
    };
    if let Err(refusal) = boundary(context, deadline) {
        return refuse(context, refusal);
    }
    let admitted = match graphql_cbor::check_default(counted) {
        Ok(admitted) => admitted,
        Err(error) => return refuse(context, graphql_refusal(error)),
    };
    let cost = match control_profile_and_cost(
        context,
        deadline,
        &message,
        &admitted,
        unsupported_field,
        unadmitted_directive,
    ) {
        Ok(cost) => cost,
        Err(refusal) => return refuse(context, refusal),
    };
    present_admitted(context, admitted.source(), message.operation_name, deadline, cost, dispatch).await
}

/// Execute one bounded CBOR GraphQL control message in process.
/// A served context cannot currently be constructed from the pending build-owned register.
/// (´[PEERNETWORK-amend:api:node-package]´) (´[PEERNETWORK-amend:api:control-message-errors]´)
/// A `ResourceLimit` with `response` or no ceiling after dispatch, or any typed refusal,
/// means only that the result was not presented. Its start outcome is unknown, never readiness.
///
/// # Errors
/// Returns a typed no-message refusal when construction, decoder contracts, or both bounded response attempts prevent a message.
#[tracing::instrument(
    name = "rule:observe:spans",
    fields(
        execution_owner = "NODE",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "executor::execute"
    ),
    ret
)]
pub async fn execute(bytes: &[u8], context: &ExecutionContext) -> Result<TransportMessage, EntryError> {
    execute_inner(bytes, context, |source, operation, deadline, cost| async move {
        dispatch_graphql(
            context,
            &source,
            operation.as_deref(),
            deadline,
            cost,
            #[cfg(feature = "fixture")]
            None,
        )
        .await
    })
    .await
}

#[cfg(feature = "fixture")]
async fn dispatch_fixture<S, E, Start, StartFuture>(
    context: &ExecutionContext,
    source: &str,
    operation: Option<&str>,
    deadline: Instant,
    cost: Option<usize>,
    start: Start,
) -> (Result<Response, Refusal>, Option<FixtureStartOutcome<S, E>>)
where
    Start: FnOnce() -> StartFuture,
    StartFuture: Future<Output = FixtureStartOutcome<S, E>>,
{
    let (request, mut requested) = mpsc::channel(1);
    let schema = dispatch_graphql(context, source, operation, deadline, cost, Some(request));
    let mut schema = std::pin::pin!(schema);
    let next = requested.recv();
    let mut next = std::pin::pin!(next);
    match select(schema.as_mut(), next.as_mut()).await {
        Either::Left((response, _)) => (response, None),
        Either::Right((None, schema)) => (schema.await, None),
        Either::Right((Some(reply), schema)) => {
            if Instant::now() >= deadline {
                let _ = reply.send(FixtureStartSignal::ResourceLimit);
                return (schema.await, None);
            }
            let completed = start().await;
            let signal = match &completed {
                FixtureStartOutcome::Complete(_) => FixtureStartSignal::Complete,
                FixtureStartOutcome::TerminalRefusal(_) | FixtureStartOutcome::RuntimeFailure(_) => FixtureStartSignal::Failed,
            };
            let _ = reply.send(signal);
            (schema.await, Some(completed))
        }
    }
}

/// Execute the admitted control bytes with one invocation-scoped fixture start.
/// The returned typed outcome remains separate from response presentation.
/// (´[PEERNETWORK-amend:api:fixture-dispatch-bridge]´)
///
/// # Errors
/// The message field retains the ordinary byte-entry typed refusal.
#[cfg(feature = "fixture")]
#[tracing::instrument(
    name = "rule:observe:spans",
    fields(
        execution_owner = "NODE",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "executor::execute_with_fixture_start"
    ),
    skip(start),
    ret
)]
pub async fn execute_with_fixture_start<S, E, Start, StartFuture>(
    bytes: &[u8],
    context: &ExecutionContext,
    start: Start,
) -> FixtureDispatch<S, E>
where
    Start: FnOnce() -> StartFuture,
    StartFuture: Future<Output = FixtureStartOutcome<S, E>>,
{
    let mut outcome = None;
    let slot = &mut outcome;
    let message = execute_inner(bytes, context, |source, operation, deadline, cost| async move {
        let (response, completed) = dispatch_fixture(context, &source, operation.as_deref(), deadline, cost, start).await;
        *slot = completed;
        response
    })
    .await;
    FixtureDispatch { message, start: outcome }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use pn_graphql_cbor::engine::futures_util::FutureExt;

    const EDITION: &str =
        "schema=org.peer-network.test.api-control-schema@1.0.0;register=org.peer-network.test.api-control-register@1.0.0";
    const DRAFT: &str = include_str!("../schema/control-register-draft.toml");

    fn limits() -> Limits {
        Limits {
            schema_source: 16_384,
            register_source: 16_384,
            graphql_source: 16_384,
            transport: 16_384,
            decoded_bytes: 16_384,
            decoded_items: 16_384,
            cbor_nesting: 32,
            input_nesting: 32,
            decoding_work: 65_536,
            lexical_tokens: 4_096,
            source_nesting: 32,
            selection_depth: 16,
            root_selections: 16,
            fields: 4_096,
            aliases: 4_096,
            fragment_work: 4_096,
            resolver_work: 1_024,
            response: 16_384,
            concurrency: 1,
            execution: 10_000_000_000,
            cancellation_drain: 1_000_000_000,
            shell_start: 1_000_000_000,
            shell_stop: 1_000_000_000,
            start_weight: 1,
        }
    }

    fn fixed_limits() -> Limits {
        let admitted = crate::admission::embedded_limits().expect("completed embedded register");
        let value = |name| admitted.value(name).expect("declared count cap");
        let mut caps = limits();
        caps.schema_source = value("schema_source");
        caps.register_source = value("register_source");
        caps.graphql_source = value("graphql_source");
        caps.transport = value("transport");
        caps.decoded_bytes = value("decoded_bytes");
        caps.decoded_items = value("decoded_items");
        caps.cbor_nesting = value("cbor_nesting");
        caps.input_nesting = value("input_nesting");
        caps.decoding_work = value("decoding_work");
        caps.lexical_tokens = value("lexical_tokens");
        caps.source_nesting = value("source_nesting");
        caps.selection_depth = value("selection_depth");
        caps.root_selections = value("root_selections");
        caps.fields = value("fields");
        caps.aliases = value("aliases");
        caps.fragment_work = value("fragment_work");
        caps.resolver_work = value("resolver_work");
        caps.response = value("response");
        caps.concurrency = value("concurrency");
        caps.start_weight = admitted.start_weight();
        caps
    }

    fn start() -> StartInputs {
        StartInputs {
            bootstrap_valid: true,
            cancelled: false,
            failures: StartFailures {
                resource_exhausted: false,
                start_failed: false,
            },
            count: Arc::new(AtomicUsize::new(0)),
        }
    }

    fn context(limits: Limits, start: StartInputs) -> ExecutionContext {
        ExecutionContext::unserved(limits, start).expect("positive explicit unserved caps")
    }

    fn run(bytes: &[u8], context: &ExecutionContext) -> Result<TransportMessage, EntryError> {
        execute(bytes, context)
            .now_or_never()
            .expect("immediate in-process control resolver")
    }

    fn request(query: &str) -> Vec<u8> {
        request_parts(query, None, None)
    }

    /// Claim: Byte and operation admission refuse before invoking a fixture start.
    /// (´[PEERNETWORK-amend:api:fixture-dispatch-bridge]´)
    /// ´test:unit:fixture-dispatch-admission-blocks-start´
    #[cfg(feature = "fixture")]
    #[test]
    fn fixture_dispatch_admission_blocks_start() {
        for bytes in [
            vec![0],
            request("query { unavailable }"),
            request("mutation { missing }"),
            request("mutation { start @skip(if:true) { ready edition failure } }"),
        ] {
            let called = Arc::new(AtomicUsize::new(0));
            let seen = Arc::clone(&called);
            let result = execute_with_fixture_start(&bytes, &context(limits(), start()), || async move {
                seen.fetch_add(1, Ordering::AcqRel);
                FixtureStartOutcome::<(), ()>::Complete(())
            })
            .now_or_never()
            .expect("pre-start refusal settles");
            assert!(result.start.is_none());
            assert_eq!(called.load(Ordering::Acquire), 0);
        }
        let mut cost_context = context(limits(), start());
        cost_context.limits.resolver_work = 0;
        let called = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&called);
        let result = execute_with_fixture_start(&request("mutation { start { ready } }"), &cost_context, || async move {
            seen.fetch_add(1, Ordering::AcqRel);
            FixtureStartOutcome::<(), ()>::Complete(())
        })
        .now_or_never()
        .expect("cost refusal settles");
        assert!(result.start.is_none());
        assert_eq!(called.load(Ordering::Acquire), 0);
    }

    /// Counts the wakes a hand-polled dispatch receives.
    #[cfg(feature = "fixture")]
    struct WakeCount(AtomicUsize);

    #[cfg(feature = "fixture")]
    impl std::task::Wake for WakeCount {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::AcqRel);
        }
    }

    /// Claim: The admitted resolver requests one borrowed start, withholds its result until completion wakes it,
    /// and answers from the returned outcome and any stop that arrived meanwhile.
    /// (´[PEERNETWORK-amend:api:fixture-dispatch-bridge]´)
    /// ´test:unit:fixture-dispatch-pending-then-complete´
    #[cfg(feature = "fixture")]
    #[test]
    fn fixture_dispatch_pending_then_complete() {
        /// Caller state with neither a static lifetime nor a `Debug` representation.
        struct Carried<'a>(&'a str);

        let prepared = String::from("prepared owner");
        let carried = || Carried(&prepared);
        for (outcome, stop, class, failure) in [
            (FixtureStartOutcome::Complete(carried()), false, "Complete", None),
            (
                FixtureStartOutcome::TerminalRefusal(carried()),
                false,
                "TerminalRefusal",
                Some("StartFailed"),
            ),
            (
                FixtureStartOutcome::RuntimeFailure(carried()),
                false,
                "RuntimeFailure",
                Some("StartFailed"),
            ),
            (FixtureStartOutcome::Complete(carried()), true, "Complete", Some("Cancelled")),
            (
                FixtureStartOutcome::TerminalRefusal(carried()),
                true,
                "TerminalRefusal",
                Some("StartFailed"),
            ),
        ] {
            let context = context(limits(), start());
            let bytes = request("mutation { start { ready edition failure } }");
            let (release, wait) = oneshot::channel();
            let called = AtomicUsize::new(0);
            let seen = &called;
            let tally = Arc::new(WakeCount(AtomicUsize::new(0)));
            let waker = std::task::Waker::from(Arc::clone(&tally));
            let mut task = std::task::Context::from_waker(&waker);
            let mut dispatch = std::pin::pin!(execute_with_fixture_start(&bytes, &context, || async move {
                seen.fetch_add(1, Ordering::AcqRel);
                wait.await.expect("test releases start");
                outcome
            }));

            assert!(
                dispatch.as_mut().poll(&mut task).is_pending(),
                "the result waits for the start"
            );
            assert_eq!(called.load(Ordering::Acquire), 1, "one request invokes one start");
            context.cancelled.store(stop, Ordering::Release);
            let pending = tally.0.load(Ordering::Acquire);
            release.send(()).expect("waiting start");
            let released = tally.0.load(Ordering::Acquire);
            assert!(released > pending, "start completion wakes the dispatch");
            let std::task::Poll::Ready(result) = dispatch.as_mut().poll(&mut task) else {
                panic!("the completed start settles the dispatch");
            };
            assert!(
                tally.0.load(Ordering::Acquire) > released,
                "the completion signal wakes the resolver"
            );

            let message = result.message.as_ref().expect("bounded start result");
            assert_eq!(
                start_result(message, "start"),
                (failure.is_none(), failure.map(str::to_owned)),
                "{class} with stop {stop}"
            );
            assert_eq!(format!("{:?}", result.start), format!("Some({class}(..))"));
            let Some(
                FixtureStartOutcome::Complete(returned)
                | FixtureStartOutcome::TerminalRefusal(returned)
                | FixtureStartOutcome::RuntimeFailure(returned),
            ) = result.start
            else {
                panic!("the completed start is retained");
            };
            assert_eq!(returned.0, prepared);
        }
    }

    /// Claim: A completed typed fixture failure keeps its phase, coordinate, cause, target disposition and attempted usage even when response presentation refuses.
    /// ´test:unit:fixture-start-preserves-cause-and-usage´
    #[cfg(feature = "fixture")]
    #[test]
    fn fixture_start_preserves_cause_and_usage() {
        struct Evidence {
            phase: &'static str,
            coordinate: usize,
            cause: &'static str,
            disposition: &'static str,
            usage: Vec<Option<u64>>,
        }
        let evidence = Evidence {
            phase: "TargetOpening",
            coordinate: 7,
            cause: "TargetNotEmpty",
            disposition: "RejectedNonempty",
            usage: vec![Some(3), None],
        };
        let mut bounded = limits();
        bounded.response = 1;
        let context = context(bounded, start());
        let bytes = request("mutation { start { ready edition failure } }");
        let mut dispatch = std::pin::pin!(execute_with_fixture_start(&bytes, &context, || async {
            FixtureStartOutcome::<(), _>::TerminalRefusal(evidence)
        }));
        let mut task = std::task::Context::from_waker(std::task::Waker::noop());
        let result = (0..10)
            .find_map(|_| match dispatch.as_mut().poll(&mut task) {
                std::task::Poll::Ready(result) => Some(result),
                std::task::Poll::Pending => None,
            })
            .expect("an immediate fixture start settles without an external wake");
        assert!(result.message.is_err(), "response presentation must refuse its tiny ceiling");
        let Some(FixtureStartOutcome::TerminalRefusal(returned)) = result.start else {
            panic!("completed typed failure remains available");
        };
        assert_eq!(
            (returned.phase, returned.coordinate, returned.cause, returned.disposition),
            ("TargetOpening", 7, "TargetNotEmpty", "RejectedNonempty")
        );
        assert_eq!(returned.usage, vec![Some(3), None]);
    }

    pub(crate) fn assert_served_unsupported(context: &ExecutionContext, source: &str) {
        let admitted = crate::admission::embedded_limits().expect("completed register");
        let value = |name| admitted.value(name).expect("admitted ceiling");
        let bytes = request(source);
        let (source_bytes, transport_bytes, tokens, nesting, depth, fields, work) = match source {
            "query { __type(name:\"ControlQuery\"){name} }" => (43, 52, 12, 2, 2, 2, 151),
            "query { unavailable }" => (21, 29, 4, 1, 1, 1, 84),
            _ => panic!("fixed served refusal source"),
        };
        assert_eq!(source.len(), source_bytes);
        assert_eq!(bytes.len(), transport_bytes);
        assert!(source.len() <= value("graphql_source"));
        assert!(bytes.len() <= value("transport"));
        for (name, used) in [
            ("lexical_tokens", tokens),
            ("source_nesting", nesting),
            ("selection_depth", depth),
            ("root_selections", 1),
            ("fields", fields),
            ("aliases", 0),
            ("fragment_work", 0),
            ("resolver_work", 1),
            ("decoded_items", 3),
            ("input_nesting", 2),
            ("cbor_nesting", 1),
            ("decoding_work", work),
            ("concurrency", 1),
        ] {
            assert!(used <= value(name), "{name} premise");
        }
        assert_eq!(admitted.start_weight(), 1);
        let mut usage = TransportUsage::default();
        Value::from_transport_bytes(&bytes, fixed_limits().transport_limits(), &mut usage)
            .expect("fixed request fits all six production reader budgets");
        context.dependency_validation_entered.store(false, Ordering::Release);
        context.start.count.store(0, Ordering::Release);
        let message = run(&bytes, context).expect("served refusal message");
        assert_eq!(error_class(&message), ("Unsupported".to_owned(), None));
        assert!(optional_member(&read(&message), "data").is_none(), "refusal has no data");
        assert!(!context.dependency_validation_entered.load(Ordering::Acquire));
        assert_eq!(context.start.count.load(Ordering::Acquire), 0);
    }

    pub(crate) fn assert_served_start(context: &ExecutionContext, bytes: &[u8], failure: Option<&str>) {
        let admitted = crate::admission::embedded_limits().expect("completed register");
        let value = |name| admitted.value(name).expect("admitted ceiling");
        assert_eq!(bytes, request("mutation { start { ready edition failure } }"));
        assert_eq!(bytes.len(), 53);
        for (name, used) in [
            ("graphql_source", 44),
            ("transport", 53),
            ("lexical_tokens", 9),
            ("source_nesting", 2),
            ("selection_depth", 2),
            ("root_selections", 1),
            ("fields", 4),
            ("aliases", 0),
            ("fragment_work", 0),
            ("resolver_work", 1),
            ("decoded_items", 3),
            ("input_nesting", 2),
            ("cbor_nesting", 1),
            ("decoding_work", 154),
            ("concurrency", 1),
        ] {
            assert!(used <= value(name), "{name} premise");
        }
        assert_eq!(admitted.start_weight(), 1);
        Value::from_transport_bytes(bytes, fixed_limits().transport_limits(), &mut TransportUsage::default())
            .expect("fixed start fits all six production reader budgets");
        context.dependency_validation_entered.store(false, Ordering::Release);
        context.start.count.store(0, Ordering::Release);
        let message = run(bytes, context).expect("served start message");
        assert_eq!(
            start_result(&message, "start"),
            (failure.is_none(), failure.map(str::to_owned))
        );
        assert_eq!(
            member(member(member(&read(&message), "data"), "start"), "edition"),
            &Value::Text(Text::from(EDITION.to_owned()))
        );
        assert!(context.dependency_validation_entered.load(Ordering::Acquire));
        assert_eq!(context.start.count.load(Ordering::Acquire), 1);
    }

    fn request_parts(query: &str, operation_name: Option<&str>, variables: Option<Value>) -> Vec<u8> {
        let mut members = vec![(
            Value::Text(Text::from("query".to_owned())),
            Value::Text(Text::from(query.to_owned())),
        )];
        if let Some(name) = operation_name {
            members.push((
                Value::Text(Text::from("operationName".to_owned())),
                Value::Text(Text::from(name.to_owned())),
            ));
        }
        if let Some(value) = variables {
            members.push((Value::Text(Text::from("variables".to_owned())), value));
        }
        Value::Map(Map::new(members).expect("distinct request members")).to_canonical_bytes()
    }

    fn bindings(members: Vec<(&str, Value)>) -> Value {
        Value::Map(
            Map::new(
                members
                    .into_iter()
                    .map(|(name, value)| (Value::Text(Text::from(name.to_owned())), value)),
            )
            .expect("distinct binding names"),
        )
    }

    fn large_query(count: usize) -> String {
        use std::fmt::Write;
        let mut query = String::from("mutation { start { ");
        for index in 0..count {
            write!(&mut query, "a{index}: ready ").expect("String write");
        }
        query.push_str("} }");
        query
    }

    fn read(message: &TransportMessage) -> Value {
        let mut usage = TransportUsage::default();
        Value::from_transport_bytes(
            message.as_bytes(),
            TransportLimits {
                input_bytes: 65_536,
                allocation_bytes: 65_536,
                items: 65_536,
                depth: 64,
                nesting: 64,
                work: 262_144,
            },
            &mut usage,
        )
        .expect("emitted transport response is readable")
    }

    fn member<'a>(value: &'a Value, name: &str) -> &'a Value {
        let Value::Map(map) = value else {
            panic!("expected map");
        };
        map.iter()
            .find(|(key, _)| matches!(key, Value::Text(text) if text.as_str() == name))
            .map(|(_, value)| value)
            .expect("named member")
    }

    fn optional_member<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
        let Value::Map(map) = value else {
            panic!("expected map");
        };
        map.iter()
            .find(|(key, _)| matches!(key, Value::Text(text) if text.as_str() == name))
            .map(|(_, value)| value)
    }

    fn encoded_key_position(bytes: &[u8], name: &str) -> usize {
        let name_len = u8::try_from(name.len()).expect("short test key");
        let mut encoded = vec![0x60 | name_len];
        encoded.extend_from_slice(name.as_bytes());
        bytes
            .windows(encoded.len())
            .position(|window| window == encoded)
            .expect("encoded response key")
    }

    fn error_class(message: &TransportMessage) -> (String, Option<String>) {
        let value = read(message);
        let Value::Array(errors) = member(&value, "errors") else {
            panic!("error array");
        };
        let error = &errors.as_slice()[0];
        let extension = member(error, "extensions");
        let Value::Text(class) = member(extension, "class") else {
            panic!("class text");
        };
        let ceiling = match member(extension, "ceiling") {
            Value::Text(text) => Some(text.as_str().to_owned()),
            Value::Null => None,
            _ => panic!("ceiling text or null"),
        };
        (class.as_str().to_owned(), ceiling)
    }

    fn start_result(message: &TransportMessage, root_name: &str) -> (bool, Option<String>) {
        let value = read(message);
        let result = member(member(&value, "data"), root_name);
        let Value::Bool(ready) = member(result, "ready") else {
            panic!("ready boolean");
        };
        let failure = match member(result, "failure") {
            Value::Text(text) => Some(text.as_str().to_owned()),
            Value::Null => None,
            _ => panic!("failure text or null"),
        };
        (*ready, failure)
    }

    fn assert_skipped_root_spread(context: &ExecutionContext, calls: &Arc<AtomicUsize>) {
        let before = calls.load(Ordering::Acquire);
        let message = run(
            &request("mutation { ...F @skip(if: true) } fragment F on ControlMutation { start { ready } }"),
            context,
        )
        .expect("removed root spread response");
        let response = read(&message);
        let Value::Map(data) = member(&response, "data") else {
            panic!("empty data map");
        };
        assert!(data.is_empty());
        assert_eq!(calls.load(Ordering::Acquire), before, "skipped spread does not call start");
    }

    /// Claim: Valid byte requests dispatch through actual GraphQL exactly when their root survives literal conditional selection.
    /// ´claim:executor:start-through-bytes´
    /// ´test:unit:start-through-bytes´
    #[test]
    fn start_through_bytes() {
        let state = start();
        let calls = state.count.clone();
        let fixed_state = start();
        let fixed_calls = fixed_state.count.clone();
        let fixed = context(fixed_limits(), fixed_state);
        let message = run(&request("mutation { start { ready edition failure } }"), &fixed).expect("fixed start response");
        assert_eq!(start_result(&message, "start"), (true, None));
        assert_eq!(fixed_calls.load(Ordering::Acquire), 1, "fixed call dispatches once");
        let context = context(limits(), state);
        let message = run(&request("mutation { start { ready edition failure } }"), &context).expect("start response");
        assert_eq!(start_result(&message, "start"), (true, None));
        assert_eq!(calls.load(Ordering::Acquire), 1, "actual resolver called once");
        let value = read(&message);
        let Value::Text(edition) = member(member(member(&value, "data"), "start"), "edition") else {
            panic!("edition text");
        };
        assert_eq!(edition.as_str(), EDITION);

        let empty_bindings = Value::Map(Map::new(std::iter::empty()).expect("empty bindings"));
        let message = run(
            &request_parts("mutation { start { ready } }", None, Some(empty_bindings)),
            &context,
        )
        .expect("empty bindings admit the same request");
        assert!(optional_member(member(&read(&message), "data"), "start").is_some());
        assert_eq!(calls.load(Ordering::Acquire), 2);

        for (source, survives) in [
            ("mutation { start @skip(if: true) { ready } }", false),
            ("mutation { start @skip(if: false) { ready } }", true),
            ("mutation { start @include(if: false) { ready } }", false),
            ("mutation { start @include(if: true) { ready } }", true),
            ("mutation { start @skip(if: false) @include(if: true) { ready } }", true),
            ("mutation { start @skip(if: true) @include(if: true) { ready } }", false),
            ("mutation { start @skip(if: false) @include(if: false) { ready } }", false),
        ] {
            let before = calls.load(Ordering::Acquire);
            let message = run(&request(source), &context).expect("literal root directive response");
            let data = read(&message);
            let Value::Map(fields) = member(&data, "data") else {
                panic!("data map");
            };
            assert_eq!(fields.len(), usize::from(survives), "root inclusion for {source}");
            assert_eq!(calls.load(Ordering::Acquire), before + usize::from(survives));
        }

        assert_skipped_root_spread(&context, &calls);

        let child = run(
            &request("mutation { start { ready @skip(if: true) edition @include(if: true) } }"),
            &context,
        )
        .expect("child directive response");
        let data = read(&child);
        let start = member(member(&data, "data"), "start");
        assert!(optional_member(start, "ready").is_none());
        assert!(optional_member(start, "edition").is_some());

        let before_empty = calls.load(Ordering::Acquire);
        let empty_child =
            run(&request("mutation { start { ready @skip(if: true) } }"), &context).expect("retained root with omitted child");
        let data = read(&empty_child);
        let Value::Map(fields) = member(member(&data, "data"), "start") else {
            panic!("empty retained root");
        };
        assert!(fields.is_empty());
        assert_eq!(calls.load(Ordering::Acquire), before_empty + 1);

        let spread = "mutation { start { ...Keep @include(if: true) ...Keep @skip(if: true) } } fragment Keep on ControlStartResult { ready }";
        let spread_result = run(&request(spread), &context).expect("reachable conditional fragment");
        let data = read(&spread_result);
        assert!(optional_member(member(member(&data, "data"), "start"), "ready").is_some());

        let inline = "mutation { start { ... on ControlStartResult @include(if: true) { edition } ... on ControlStartResult @skip(if: true) { ready } } }";
        let inline_result = run(&request(inline), &context).expect("conditional inline fragment");
        let data = read(&inline_result);
        let start = member(member(&data, "data"), "start");
        assert!(optional_member(start, "edition").is_some());
        assert!(optional_member(start, "ready").is_none());

        for (directive, survives) in [
            ("@skip(if: true)", false),
            ("@skip(if: false)", true),
            ("@include(if: true)", true),
            ("@include(if: false)", false),
            ("@skip(if: false) @include(if: true)", true),
            ("@skip(if: true) @include(if: true)", false),
        ] {
            let sources = [
                format!("mutation {{ start {{ ready {directive} }} }}"),
                format!("mutation {{ start {{ ...Keep {directive} }} }} fragment Keep on ControlStartResult {{ ready }}"),
                format!("mutation {{ start {{ ... on ControlStartResult {directive} {{ ready }} }} }}"),
            ];
            for source in sources {
                let before = calls.load(Ordering::Acquire);
                let result = run(&request(&source), &context).expect("literal child or fragment directive");
                let data = read(&result);
                let start = member(member(&data, "data"), "start");
                assert_eq!(optional_member(start, "ready").is_some(), survives, "{source}");
                assert_eq!(calls.load(Ordering::Acquire), before + 1, "retained root calls once");
            }
        }

        let skipped_early = "mutation { start { early: ready @skip(if: true) later: failure early: ready } }";
        let ordered = run(&request(skipped_early), &context).expect("merged surviving response names");
        assert!(encoded_key_position(ordered.as_bytes(), "later") < encoded_key_position(ordered.as_bytes(), "early"));
    }

    /// Claim: Malformed transport or source syntax refuses before resolver entry while a complete neighbour dispatches.
    /// ´claim:executor:malformed-message-refuses´
    /// ´test:unit:malformed-message-refuses´
    #[test]
    fn malformed_message_refuses() {
        let state = start();
        let calls = state.count.clone();
        let context = context(limits(), state);
        let complete = request("mutation { start { ready edition failure } }");
        let malformed = &complete[..complete.len() - 1];
        let message = run(malformed, &context).expect("bounded malformed error");
        assert_eq!(error_class(&message), ("Malformed".to_owned(), None));
        assert_eq!(calls.load(Ordering::Acquire), 0);
        assert!(run(&complete, &context).is_ok());
        assert_eq!(calls.load(Ordering::Acquire), 1);
        for source in [
            "mutation { start { ready",
            "mutation { start( }",
            "mutation { start { ready } } ~",
        ] {
            let error = run(&request(source), &context).expect("malformed source error");
            assert_eq!(error_class(&error), ("Malformed".to_owned(), None));
            assert_eq!(calls.load(Ordering::Acquire), 1, "malformed source did not call start");
        }
    }

    /// Claim: The fixed schema-introspection request succeeds only in an isolated finite conformance witness and refuses before dependency validation or start work through checked served construction.
    /// ´claim:executor:served-introspection-refuses´
    /// ´test:unit:served-introspection-refuses´
    #[test]
    fn served_introspection_refuses() {
        let source = "query { __type(name:\"ControlQuery\"){name} }";
        let (_controller, context, bytes) = crate::lifecycle::tests::served_start();
        assert_served_unsupported(&context, source);
        let (_neighbour_controller, neighbour, _) = crate::lifecycle::tests::served_start();
        assert_served_start(&neighbour, &bytes, None);

        let admitted = crate::admission::embedded_limits().expect("completed register witness inputs");
        let ceiling = |name| admitted.value(name).expect("finite witness ceiling");
        assert!(source.len() <= ceiling("graphql_source"));
        assert!(request(source).len() <= ceiling("transport"));
        let witness_start = start();
        let witness_calls = Arc::clone(&witness_start.count);
        let duration = Duration::from_nanos(u64::try_from(ceiling("execution")).expect("finite execution clock"));
        let run = StartRun {
            inputs: witness_start,
            cancelled: Arc::new(AtomicBool::new(false)),
            deadline: Instant::now().checked_add(duration).expect("finite witness deadline"),
            edition: EDITION.to_owned(),
            #[cfg(feature = "fixture")]
            fixture_request: None,
        };
        let schema = Schema::build(ControlQuery, ControlMutation, EmptySubscription).finish();
        let direct = schema
            .execute(Request::new(source).data(run))
            .now_or_never()
            .expect("immediate isolated conformance witness");
        assert!(
            direct.errors.is_empty(),
            "isolated introspection succeeds: {:?}",
            direct.errors
        );
        assert_eq!(
            serde_json::to_value(&direct.data).expect("isolated response value"),
            serde_json::json!({"__type": {"name": "ControlQuery"}})
        );
        assert!(serde_json::to_vec(&direct.data).expect("finite witness result").len() <= ceiling("response"));
        assert_eq!(
            witness_calls.load(Ordering::Acquire),
            0,
            "introspection performs no start work"
        );
    }

    /// Claim: The schema-validity scaffold remains in the committed SDL but refuses before dependency validation or resolver work through checked served construction.
    /// ´claim:executor:served-scaffold-query-refuses´
    /// ´test:unit:served-scaffold-query-refuses´
    #[test]
    fn served_scaffold_query_refuses() {
        use pn_graphql_cbor::parser::types::{TypeKind, TypeSystemDefinition};

        let source = include_str!("../schema/control.graphql");
        let parsed = pn_graphql_cbor::parser::parse_schema(source).expect("committed SDL parses");
        let scaffold = parsed.definitions.into_iter().any(|definition| match definition {
            TypeSystemDefinition::Type(definition) if definition.node.name.node == "ControlQuery" => {
                matches!(definition.node.kind, TypeKind::Object(object) if object.fields.iter().any(|field| {
                    field.node.name.node == "unavailable" && field.node.ty.node.to_string() == "Boolean"
                }))
            }
            _ => false,
        });
        assert!(scaffold, "committed SDL retains ControlQuery.unavailable: Boolean");

        let (_controller, context, _) = crate::lifecycle::tests::served_start();
        assert_served_unsupported(&context, "query { unavailable }");
        let (_neighbour_controller, neighbour, bytes) = crate::lifecycle::tests::served_start();
        assert_served_start(&neighbour, &bytes, None);
    }

    /// Claim: Requests outside the supported operation or limits, the explicit set and the dependency's depth guard, refuse Unsupported with a null ceiling before dispatch.
    /// ´claim:executor:unsupported-operation-refuses´
    /// ´test:unit:unsupported-operation-refuses´
    #[test]
    fn unsupported_operation_refuses() {
        let state = start();
        let calls = state.count.clone();
        let context = context(limits(), state);
        for name in ["inspect", "administer"] {
            let message = run(&request(&format!("mutation {{ {name} }}")), &context).expect("unsupported message");
            assert_eq!(error_class(&message), ("Unsupported".to_owned(), None));
        }
        for source in ["mutation { start { ready } inspect }", "mutation { inspect start { ready } }"] {
            let message = run(&request(source), &context).expect("unsupported root in either order");
            assert_eq!(error_class(&message), ("Unsupported".to_owned(), None));
        }
        let declared = vec![
            ("mutation($x: Boolean!) { start { ready @include(if: $x) } }", None),
            (
                "mutation($x: Boolean) { start { ready @include(if: $x) } }",
                Some(bindings(vec![("x", Value::Null)])),
            ),
            (
                "mutation($x: Boolean = true) { start { ready @include(if: $x) } }",
                Some(bindings(vec![("x", Value::Bool(false))])),
            ),
            (
                "mutation($x: Boolean) { start { ready } }",
                Some(bindings(vec![("x", Value::Bool(false)), ("extra", Value::Bool(true))])),
            ),
            ("mutation($x: Boolean) { start { ready } }", None),
            ("mutation($x: Boolean) { a: start { ready } b: start { ready } }", None),
        ];
        for (source, variables) in declared {
            let message = run(&request_parts(source, None, variables), &context).expect("declared variable refusal");
            assert_eq!(error_class(&message), ("Unsupported".to_owned(), None), "{source}");
        }
        for (source, operation_name) in [
            (
                "mutation First { start { ready } } mutation Second { start { ready } }",
                Some("First"),
            ),
            (
                "mutation First { a: start { ready } b: start { ready } } mutation Second { start { ready } }",
                Some("First"),
            ),
            (
                "mutation { start { ready } } fragment Spare on ControlStartResult { edition }",
                None,
            ),
            ("mutation { start { ready } inspect @skip(if: true) }", None),
            ("mutation { start { __typename @skip(if: true) } }", None),
        ] {
            let message = run(&request_parts(source, operation_name, None), &context).expect("explicit profile refusal");
            assert_eq!(error_class(&message), ("Unsupported".to_owned(), None), "{source}");
        }
        assert_eq!(calls.load(Ordering::Acquire), 0);

        let mut deep = String::from("mutation { start { ");
        for _ in 0..65 {
            deep.push_str("... on ControlStartResult { ");
        }
        deep.push_str("ready");
        for _ in 0..65 {
            deep.push_str(" }");
        }
        deep.push_str(" } }");
        let mut deep_limits = limits();
        deep_limits.source_nesting = 100;
        assert!(
            graphql_cbor::lexical(&deep, &deep_limits.graphql_limits()).is_ok(),
            "finite walk admits deep valid source"
        );
        assert!(matches!(
            graphql_cbor::parser::parse_query(&deep),
            Err(graphql_cbor::parser::Error::RecursionLimitExceeded)
        ));
        let deep_state = start();
        let deep_calls = deep_state.count.clone();
        let deep_message = run(&request(&deep), &self::context(deep_limits, deep_state)).expect("typed depth guard message");
        assert_eq!(error_class(&deep_message), ("Unsupported".to_owned(), None));
        assert_eq!(deep_calls.load(Ordering::Acquire), 0);
    }

    /// Claim: Each pending synthetic register value and the private pending source refuse context construction without serving an edition.
    /// ´claim:executor:pending-configuration-refuses´
    /// ´test:unit:pending-configuration-refuses´
    #[test]
    fn pending_configuration_refuses() {
        assert!(matches!(
            ExecutionContext::pending_unserved(),
            Err(DraftRefusal::LimitsUnadmitted)
        ));
        assert!(matches!(ExecutionContext::served(), Err(EntryError::Configuration)));
        let complete = DRAFT.replace("status = \"not-yet-admitted\"", "status = \"admitted\", value = 1");
        let marker = "status = \"admitted\", value = 1";
        let slots = complete.match_indices(marker).count();
        assert!(slots > 20);
        assert!(ExecutionContext::checked_unserved(&complete, limits(), start()).is_ok());
        for index in 0..slots {
            let at = complete.match_indices(marker).nth(index).expect("synthetic slot").0;
            let mut pending = complete.clone();
            pending.replace_range(at..at + marker.len(), "status = \"not-yet-admitted\"");
            assert!(matches!(
                ExecutionContext::checked_unserved(&pending, limits(), start()),
                Err(DraftRefusal::LimitsUnadmitted)
            ));
        }
    }

    /// Claim: The decoder's allocation-byte ceiling refuses before work or an unbudgeted reservation.
    /// ´claim:executor:reservation-limit-precedes-work´
    /// ´test:unit:reservation-limit-precedes-work´
    #[test]
    fn reservation_limit_precedes_work() {
        let bytes = request("mutation { start { ready edition failure } }");
        let mut limits = limits();
        limits.decoded_bytes = 1;
        let context = context(limits, start());
        let message = run(&bytes, &context).expect("bounded decoder error");
        assert_eq!(
            error_class(&message),
            ("Unsupported".to_owned(), Some("decoded_bytes".to_owned()))
        );
        let mut usage = TransportUsage::default();
        assert!(matches!(
            Value::from_transport_bytes(&bytes, limits.transport_limits(), &mut usage),
            Err(DecodeError::TransportLimit {
                resource: "allocation bytes",
                ..
            })
        ));
        assert_eq!(usage.allocation_calls, 0, "refusal precedes reservation");
        for frame in [b"\x5f\x42ab\x41c\xff".as_slice(), b"\x9f\x01\x02\xff".as_slice()] {
            let mut sufficient = TransportUsage::default();
            let mut exact = limits.transport_limits();
            exact.allocation_bytes = 16_384;
            assert!(Value::from_transport_bytes(frame, exact, &mut sufficient).is_ok());
            assert!(sufficient.allocation_bytes > 0);
            exact.allocation_bytes = sufficient.allocation_bytes;
            assert!(
                Value::from_transport_bytes(frame, exact, &mut TransportUsage::default()).is_ok(),
                "exact reservation fits"
            );
            exact.allocation_bytes -= 1;
            let mut refused = TransportUsage::default();
            assert!(matches!(
                Value::from_transport_bytes(frame, exact, &mut refused),
                Err(DecodeError::TransportLimit {
                    resource: "allocation bytes",
                    ..
                })
            ));
            assert!(
                refused.allocation_bytes <= exact.allocation_bytes,
                "no over-budget reservation call"
            );
        }
    }

    /// Claim: A value-head depth excess refuses before GraphQL expansion, with root depth one.
    /// ´claim:executor:depth-limit-precedes-expansion´
    /// ´test:unit:depth-limit-precedes-expansion´
    #[test]
    fn depth_limit_precedes_expansion() {
        let bytes = request("mutation { start { ready edition failure } }");
        let mut limits = limits();
        limits.input_nesting = 1;
        let mut exact = limits.transport_limits();
        let context = context(limits, start());
        let message = run(&bytes, &context).expect("depth error");
        assert_eq!(
            error_class(&message),
            ("Unsupported".to_owned(), Some("input_nesting".to_owned()))
        );
        exact.depth = 2;
        assert!(Value::from_transport_bytes(&bytes, exact, &mut TransportUsage::default()).is_ok());
        exact.depth = 1;
        assert!(matches!(
            Value::from_transport_bytes(&bytes, exact, &mut TransportUsage::default()),
            Err(DecodeError::TransportLimit { resource: "depth", .. })
        ));
    }

    /// Claim: The source walk agrees with the locked parser at CR comments, ignored BOM and escaped block quotes.
    /// ´claim:node:lexical-walk-matches-parser´
    /// ´test:unit:lexical-walk-matches-parser´
    #[test]
    fn lexical_walk_matches_parser() {
        let state = start();
        let calls = state.count.clone();
        let context = context(limits(), state);
        let carriage = "# ignored until carriage return\rmutation { start { ready } }";
        let bom = "\u{feff}mutation { start { ready } }";
        for source in [carriage, bom] {
            assert!(
                graphql_cbor::lexical(source, &limits().graphql_limits()).is_ok(),
                "walk admits parser source"
            );
            assert!(
                graphql_cbor::parser::parse_query(source).is_ok(),
                "locked parser admits source"
            );
            let response = run(&request(source), &context).expect("lexical neighbour dispatches");
            let data = read(&response);
            assert!(optional_member(member(&data, "data"), "start").is_some());
        }
        assert_eq!(calls.load(Ordering::Acquire), 2);

        let escaped_block = r#"mutation { start(arg: """a \""" b""") { ready } }"#;
        assert!(graphql_cbor::lexical(escaped_block, &limits().graphql_limits()).is_ok());
        assert!(
            graphql_cbor::parser::parse_query(escaped_block).is_ok(),
            "escaped triple quote stays in block string"
        );
        let invalid = run(&request(escaped_block), &context).expect("schema-invalid argument response");
        assert_eq!(error_class(&invalid), ("Invalid".to_owned(), None));
        assert_eq!(calls.load(Ordering::Acquire), 2, "invalid argument never calls start");

        let mut narrow = limits();
        narrow.source_nesting = 1;
        assert!(matches!(
            graphql_cbor::lexical(carriage, &narrow.graphql_limits()),
            Err(graphql_cbor::Refusal::Limit(graphql_cbor::Resource::SourceNesting))
        ));
        let refused = run(&request(carriage), &self::context(narrow, start())).expect("hidden nesting refusal");
        assert_eq!(
            error_class(&refused),
            ("Unsupported".to_owned(), Some("source_nesting".to_owned()))
        );
    }

    /// Claim: Each bounded GraphQL resource refuses through the byte entry with its node key before start runs.
    /// ´claim:executor:graphql-resource-keys´
    /// ´test:unit:graphql-resource-keys´
    #[test]
    fn graphql_resource_keys() {
        use graphql_cbor::Resource;

        let ordinary = "mutation { start { ready } }";
        let two_roots = "mutation { a: start { ready } b: start { ready } }";
        let two_spreads = "mutation { ...Part ...Part } fragment Part on ControlMutation { start { ready } }";
        for (resource, key, source) in [
            (Resource::SourceBytes, "graphql_source", ordinary),
            (Resource::Tokens, "lexical_tokens", ordinary),
            (Resource::SourceNesting, "source_nesting", ordinary),
            (Resource::SelectionDepth, "selection_depth", ordinary),
            (Resource::RootSelections, "root_selections", two_roots),
            (Resource::Fields, "fields", ordinary),
            (Resource::Aliases, "aliases", two_roots),
            (Resource::FragmentWork, "fragment_work", two_spreads),
        ] {
            let mut caps = limits();
            match resource {
                Resource::SourceBytes => caps.graphql_source = 1,
                Resource::Tokens => caps.lexical_tokens = 1,
                Resource::SourceNesting => caps.source_nesting = 1,
                Resource::SelectionDepth => caps.selection_depth = 1,
                Resource::RootSelections => caps.root_selections = 1,
                Resource::Fields => caps.fields = 1,
                Resource::Aliases => caps.aliases = 1,
                Resource::FragmentWork => caps.fragment_work = 1,
            }
            let state = start();
            let calls = state.count.clone();
            let message = run(&request(source), &context(caps, state)).expect("bounded GraphQL refusal");
            assert_eq!(
                error_class(&message),
                ("Unsupported".to_owned(), Some(key.to_owned())),
                "{key}"
            );
            assert_eq!(calls.load(Ordering::Acquire), 0, "{key} refuses before start");
        }
    }

    /// Claim: Decode work is an independent pre-dispatch ceiling; a sufficient work cap admits the same bytes.
    /// ´claim:executor:decoding-work-is-independent´
    /// ´test:unit:decoding-work-is-independent´
    #[test]
    fn decoding_work_is_independent() {
        let bytes = request("mutation { start { ready edition failure } }");
        let mut small = limits();
        small.decoding_work = 1;
        let message = run(&bytes, &context(small, start())).expect("work error");
        assert_eq!(
            error_class(&message),
            ("Unsupported".to_owned(), Some("decoding_work".to_owned()))
        );
        assert!(run(&bytes, &context(limits(), start())).is_ok());
    }

    /// Claim: Produced start data has ready exactly when failure is null across success and every closed failure name.
    /// ´claim:executor:result-invariant´
    /// ´test:unit:result-invariant´
    #[test]
    fn result_invariant() {
        let bytes = request("mutation { start { ready edition failure } }");
        for (kind, expected) in [
            (0, None),
            (1, Some("BootstrapInvalid")),
            (2, Some("Cancelled")),
            (3, Some("ResourceLimit")),
            (4, Some("StartFailed")),
        ] {
            let mut state = start();
            state.bootstrap_valid = kind != 1;
            state.cancelled = kind == 2;
            state.failures.resource_exhausted = kind == 3;
            state.failures.start_failed = kind == 4;
            let message = run(&bytes, &context(fixed_limits(), state)).expect("produced result");
            let (ready, failure) = start_result(&message, "start");
            assert_eq!(ready, failure.is_none());
            assert_eq!(failure.as_deref(), expected);
        }
        let mut simultaneous = start();
        simultaneous.bootstrap_valid = false;
        simultaneous.cancelled = true;
        simultaneous.failures.resource_exhausted = true;
        simultaneous.failures.start_failed = true;
        let message = run(&bytes, &context(limits(), simultaneous)).expect("first startup check");
        assert_eq!(start_result(&message, "start").1.as_deref(), Some("BootstrapInvalid"));
        let mut simultaneous = start();
        simultaneous.cancelled = true;
        simultaneous.failures.resource_exhausted = true;
        simultaneous.failures.start_failed = true;
        let message = run(&bytes, &context(limits(), simultaneous)).expect("bounded startup cause order");
        assert_eq!(start_result(&message, "start").1.as_deref(), Some("Cancelled"));
    }

    /// Claim: Execute applies its closed executable-directive check before dependency validation.
    /// ´claim:executor:directive-admission-is-closed´
    /// ´test:unit:directive-admission-is-closed´
    #[test]
    fn directive_admission_is_closed() {
        let context = context(limits(), start());
        let refused = run(&request("mutation { start { absent @ifdef } }"), &context).expect("closed directive refusal");
        assert_eq!(error_class(&refused), ("Invalid".to_owned(), None));
        assert!(!context.dependency_validation_entered.load(Ordering::Acquire));

        context.dependency_validation_entered.store(false, Ordering::Release);
        let admitted =
            run(&request("mutation { start { absent @skip(if: true) } }"), &context).expect("dependency validation refusal");
        assert_eq!(error_class(&admitted), ("Invalid".to_owned(), None));
        assert!(context.dependency_validation_entered.load(Ordering::Acquire));
    }

    /// Claim: Five closed classes and validation defects retain exact literal message bytes and ordered members.
    /// ´claim:executor:message-error-bytes´
    /// ´test:unit:message-error-bytes´
    #[test]
    fn message_error_bytes() {
        const MALFORMED: &[u8] = b"\xa1\x66errors\x81\xa2\x67message\x78\x1cRequest syntax is malformed.\x6aextensions\xa3\x65class\x69Malformed\x67edition\x78\x6fschema=org.peer-network.test.api-control-schema@1.0.0;register=org.peer-network.test.api-control-register@1.0.0\x67ceiling\xf6";
        const INVALID: &[u8] = b"\xa1\x66errors\x81\xa2\x67message\x78\x1aRequest validation failed.\x6aextensions\xa3\x65class\x67Invalid\x67edition\x78\x6fschema=org.peer-network.test.api-control-schema@1.0.0;register=org.peer-network.test.api-control-register@1.0.0\x67ceiling\xf6";
        const UNSUPPORTED: &[u8] = b"\xa1\x66errors\x81\xa2\x67message\x78\x32Request exceeds the supported operation or limits.\x6aextensions\xa3\x65class\x6bUnsupported\x67edition\x78\x6fschema=org.peer-network.test.api-control-schema@1.0.0;register=org.peer-network.test.api-control-register@1.0.0\x67ceiling\xf6";
        const RESOURCE_LIMIT: &[u8] = b"\xa1\x66errors\x81\xa2\x67message\x78\x38Response cannot be completed within the declared limits.\x6aextensions\xa3\x65class\x6dResourceLimit\x67edition\x78\x6fschema=org.peer-network.test.api-control-schema@1.0.0;register=org.peer-network.test.api-control-register@1.0.0\x67ceiling\x68response";
        const CANCELLED: &[u8] = b"\xa1\x66errors\x81\xa2\x67message\x78\x26Request was cancelled before dispatch.\x6aextensions\xa3\x65class\x69Cancelled\x67edition\x78\x6fschema=org.peer-network.test.api-control-schema@1.0.0;register=org.peer-network.test.api-control-register@1.0.0\x67ceiling\xf6";
        let bytes = request("mutation { start { ready edition failure } }");
        let malformed = run(&bytes[..bytes.len() - 1], &context(fixed_limits(), start())).expect("malformed response");
        assert_eq!(malformed.as_bytes(), MALFORMED);
        let invalid_input = Value::Map(Map::new(std::iter::empty()).expect("empty map")).to_canonical_bytes();
        let invalid = run(&invalid_input, &context(fixed_limits(), start())).expect("invalid response");
        assert_eq!(invalid.as_bytes(), INVALID);
        let state = start();
        let invalid_calls = state.count.clone();
        let invalid_context = context(limits(), state);
        let invalid_cases = vec![
            request_parts(
                "mutation { start { ready } }",
                None,
                Some(bindings(vec![("extra", Value::Bool(true))])),
            ),
            request_parts("mutation { start { ready } }", None, Some(Value::Null)),
            request_parts("mutation { start { ready } }", None, Some(Value::Bool(true))),
            request_parts(
                "mutation { start { ready } }",
                None,
                Some(bindings(vec![("$bad", Value::Bool(true))])),
            ),
            request("mutation { start { ready @include(if: $missing) } }"),
            request("mutation { start { ready @skip } }"),
            request("mutation { start { ready @skip(if: 1) } }"),
            request("mutation { start { ready @skip(if: false, extra: true) } }"),
            request("mutation { start { ready @skip(if: false) @skip(if: true) } }"),
            request("mutation @skip(if: true) { start { ready } }"),
            request("mutation { start { ready @deprecated } }"),
            request("mutation { start { absent @ifdef } }"),
            request_parts("mutation Named { start { ready } }", Some("Other"), None),
            request("mutation { start { ...A } } fragment A on ControlStartResult { ...A }"),
            request("mutation { start { ...Missing } }"),
            request("mutation { start { absent @skip(if: true) } }"),
        ];
        for case in invalid_cases {
            let invalid = run(&case, &invalid_context).expect("validation error message");
            assert_eq!(invalid.as_bytes(), INVALID, "validation case keeps Invalid bytes");
            assert_eq!(invalid_calls.load(Ordering::Acquire), 0, "invalid request never calls start");
        }
        let unsupported = run(&request("mutation { inspect }"), &context(fixed_limits(), start())).expect("unsupported response");
        assert_eq!(unsupported.as_bytes(), UNSUPPORTED);
        let mut small = limits();
        small.response = 800;
        let exhausted = run(&request(&large_query(50)), &context(small, start())).expect("replacement response");
        assert_eq!(exhausted.as_bytes(), RESOURCE_LIMIT);
        let cancelled = context(fixed_limits(), start());
        cancelled.cancelled.store(true, Ordering::Release);
        let cancelled = run(&bytes, &cancelled).expect("cancelled response");
        assert_eq!(cancelled.as_bytes(), CANCELLED);
    }

    pub(super) fn register_fixed_messages_fit_inner() {
        let caps = fixed_limits();
        let context = context(caps, start());
        let read_fixed = |bytes: &[u8]| {
            let mut usage = TransportUsage::default();
            Value::from_transport_bytes(bytes, caps.transport_limits(), &mut usage).expect("six-budget read-back")
        };
        let query = "mutation { start { ready edition failure } }";
        let bytes = request(query);
        assert!(bytes.len() <= caps.transport);
        assert_eq!(
            read_fixed(&bytes),
            bindings(vec![("query", Value::Text(Text::from(query.to_owned())))]),
            "fixed request tree"
        );
        for failure in [
            None,
            Some("BootstrapInvalid"),
            Some("ResourceLimit"),
            Some("Cancelled"),
            Some("StartFailed"),
        ] {
            let ready = failure.is_none();
            let graph = GraphValue::from_json(serde_json::json!({
                "start": { "ready": ready, "edition": EDITION, "failure": failure }
            }))
            .expect("fixed GraphQL fixture");
            let response = Response::new(graph);
            let message = present_result(&context, &response).expect("declared presentation storage");
            let expected = bindings(vec![(
                "data",
                bindings(vec![(
                    "start",
                    bindings(vec![
                        ("ready", Value::Bool(ready)),
                        ("edition", Value::Text(Text::from(EDITION.to_owned()))),
                        (
                            "failure",
                            failure.map_or(Value::Null, |name| Value::Text(Text::from(name.to_owned()))),
                        ),
                    ]),
                )]),
            )]);
            assert_eq!(read_fixed(message.as_bytes()), expected, "closed start outcome {failure:?}");
        }
        let cases = [
            (Class::Malformed, None),
            (Class::Invalid, None),
            (Class::Cancelled, None),
            (Class::Unsupported, None),
            (Class::ResourceLimit, None),
            (Class::ResourceLimit, Some("response")),
            (Class::ResourceLimit, Some("execution")),
        ];
        for (class, ceiling) in cases.into_iter().chain(
            [
                "transport",
                "decoded_bytes",
                "decoded_items",
                "cbor_nesting",
                "input_nesting",
                "decoding_work",
                "graphql_source",
                "lexical_tokens",
                "source_nesting",
                "selection_depth",
                "root_selections",
                "fields",
                "aliases",
                "fragment_work",
                "resolver_work",
                "concurrency",
            ]
            .into_iter()
            .map(|ceiling| (Class::Unsupported, Some(ceiling))),
        ) {
            let message = present_error(&context, Refusal::new(class, ceiling)).expect("declared error presentation storage");
            let extension = bindings(vec![
                ("class", Value::Text(Text::from(class.name().to_owned()))),
                ("edition", Value::Text(Text::from(EDITION.to_owned()))),
                (
                    "ceiling",
                    ceiling.map_or(Value::Null, |name| Value::Text(Text::from(name.to_owned()))),
                ),
            ]);
            let error = bindings(vec![
                ("message", Value::Text(Text::from(class.message().to_owned()))),
                ("extensions", extension),
            ]);
            let expected = bindings(vec![("errors", Value::Array(pn_interchange::Array::new([error])))]);
            assert_eq!(read_fixed(message.as_bytes()), expected, "closed error {class:?} {ceiling:?}");
        }
    }

    /// Claim: An oversized aliased start result is discarded once and replaced under a fresh response budget without rerunning start.
    /// ´claim:executor:response-replacement-fits´
    /// ´test:unit:response-replacement-fits´
    #[test]
    fn response_replacement_fits() {
        let state = start();
        let calls = state.count.clone();
        let mut small = limits();
        small.response = 800;
        let message = run(&request(&large_query(50)), &context(small, state)).expect("fitting replacement");
        assert_eq!(
            error_class(&message),
            ("ResourceLimit".to_owned(), Some("response".to_owned()))
        );
        assert_eq!(calls.load(Ordering::Acquire), 1);
        assert!(message.as_bytes().len() <= 800);
        let value = read(&message);
        let Value::Map(map) = value else {
            panic!("root map");
        };
        assert_eq!(map.len(), 1, "replacement has errors alone");
    }

    /// Claim: A positive cap that fits neither the result nor one replacement returns typed `ResponseLimit` and no bytes.
    /// ´claim:executor:response-nothing-fits´
    /// ´test:unit:response-nothing-fits´
    #[test]
    fn response_nothing_fits() {
        let state = start();
        let calls = state.count.clone();
        let mut tiny = limits();
        tiny.response = 1;
        assert!(matches!(
            run(
                &request("mutation { start { ready edition failure } }"),
                &context(tiny, state)
            ),
            Err(EntryError::ResponseLimit(EncodingError::Limit))
        ));
        assert_eq!(calls.load(Ordering::Acquire), 1, "start is never retried");
        assert!(matches!(
            present_with_replacement(&context(limits(), start()), || {
                Err(EntryError::ResponseLimit(EncodingError::Reservation))
            }),
            Err(EntryError::ResponseLimit(EncodingError::Reservation))
        ));
    }
}

/// Claim: The fixed request and every closed result and message class fit production presentation storage and all six declared response-reader budgets with independent expected trees.
/// ´claim:executor:register-fixed-messages-fit´
/// ´test:unit:register-fixed-messages-fit´
#[cfg(test)]
#[test]
fn register_fixed_messages_fit() {
    tests::register_fixed_messages_fit_inner();
}
