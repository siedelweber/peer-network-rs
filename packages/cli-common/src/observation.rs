//! Application-owned observation under (´[ROOT-rule:observe:metering]´),
//! (´[ROOT-dec:observe:sinks]´) and (´[ROOT-inv:observe:noninterference]´).
//! Delivered fields follow (´[ROOT-rule:observe:privacy]´); dependency-origin
//! envelopes identify (´[ROOT-rule:observe:spans]´) without claiming their work.
//! Explicit operation contexts account independently of filtered tracing spans.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io::{self, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Map, Value, json};
use tracing::{
    Subscriber,
    callsite::{Callsite, DefaultCallsite, Identifier},
    field::{Field, Visit},
    span::{Attributes, Id, Record},
};
use tracing_subscriber::fmt::time::FormatTime;
use tracing_subscriber::{Layer, layer::Context, prelude::*, registry::LookupSpan};

use crate::observation_metrics::{JsonRecorder, STEMS, estimate};

mod content;

/// Maximum encoded bytes in one delivered record.
pub const RECORD_LIMIT: usize = 1024 * 1024;
/// Maximum serialized byte charge held by ordinary delivery.
pub const CAPTURE_LIMIT: usize = 64 * 1024 * 1024;
/// Ordinary delivery slots; the independent queued-byte limit also applies.
pub const QUEUE_RECORDS: usize = 1024;
const EVIDENCE_QUEUE_RECORDS: usize = 4096;
/// Inline public-content limits used before content addressing.
pub use content::{INLINE_BYTES, INLINE_NESTING};
/// Reserved final-summary slots, independent of ordinary delivery.
pub const SUMMARY_RECORDS: usize = 2;
/// Reserved diagnostic slots, independent of ordinary delivery.
pub const DIAGNOSTIC_RECORDS: usize = 8;
/// Base exit-drain allowance before the queued-byte charge.
pub const DRAIN_BASE_SECONDS: u64 = 1;
/// Additional exit-drain allowance per queued MiB rounded upward.
pub const DRAIN_SECONDS_PER_MIB: u64 = 1;
static GLOBAL: OnceLock<Observation> = OnceLock::new();
static PROCESS_POLICY: OnceLock<EmissionPolicy> = OnceLock::new();
static PROCESS_ENVIRONMENT: OnceLock<EnvironmentSelection> = OnceLock::new();

/// A fixed marker for environment content that was not admitted to observation.
pub const ENVIRONMENT_WITHHELD: &str = "[environment withheld]";

/// The environment decision of one successfully parsed command.
#[derive(Clone, Copy, Debug)]
pub struct EnvironmentSelection {
    allowed: bool,
}

/// Fix the process decision after a successful parse and return the installed value on every call.
pub(crate) fn complete_environment_selection(requested: bool) -> EnvironmentSelection {
    *PROCESS_ENVIRONMENT.get_or_init(|| EnvironmentSelection { allowed: requested })
}

impl EnvironmentSelection {
    /// A tool with no environment option always uses a denied selection.
    /// Justified: This compile-time denial is available before observation exists and cannot record its own construction.
    #[must_use]
    pub const fn denied() -> Self {
        Self { allowed: false }
    }

    /// Bind an environment value to this command's immutable decision.
    /// Justified: Binding precedes observation representation and must not format the value it receives.
    #[must_use]
    pub fn value<T>(self, value: T) -> EnvironmentValue<T> {
        EnvironmentValue {
            value,
            allowed: self.allowed,
        }
    }
}

/// A host-environment value whose observation representation follows its bound selection.
pub struct EnvironmentValue<T> {
    value: T,
    allowed: bool,
}

impl<T> EnvironmentValue<T> {
    /// Borrow the value for its operational use; callers must not copy it into an ordinary observation field.
    /// Justified: This borrow serves the enclosing operation and cannot observe or format the value itself.
    #[must_use]
    pub fn borrow_for_use(&self) -> &T {
        &self.value
    }
}

impl EnvironmentValue<Vec<OsString>> {
    /// Replace provisional denial after parsing and retain argv in its encoded byte form.
    /// Justified: This conversion is owned by the parse ticket before observer installation and cannot record its input.
    pub(crate) fn bind_completed(self, selection: EnvironmentSelection) -> EnvironmentValue<Vec<Vec<u8>>> {
        selection.value(self.value.into_iter().map(OsString::into_encoded_bytes).collect())
    }
}

impl<T: fmt::Debug> fmt::Debug for EnvironmentValue<T> {
    /// Justified: The guarded formatter can run inside observation delivery and cannot recursively instrument itself.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.allowed {
            self.value.fmt(formatter)
        } else {
            formatter.write_str(ENVIRONMENT_WITHHELD)
        }
    }
}

impl<T: Serialize> Serialize for EnvironmentValue<T> {
    /// Justified: The guarded serializer can run inside observation delivery and cannot recursively instrument itself.
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.allowed {
            self.value.serialize(serializer)
        } else {
            serializer.serialize_str(ENVIRONMENT_WITHHELD)
        }
    }
}

fn process_environment_selection() -> EnvironmentSelection {
    PROCESS_ENVIRONMENT.get().copied().unwrap_or(EnvironmentSelection::denied())
}

/// The observation kind fixed by the executable's production feature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildKind {
    /// Fully optimized release without optional observation.
    Release,
    /// Fully optimized debug with mandatory observation.
    Debug,
}

impl BuildKind {
    /// Return the kind compiled into this executable.
    /// Justified: The compile-time kind is read before observation installation and cannot record itself.
    #[must_use]
    pub const fn compiled() -> Self {
        if cfg!(feature = "debug-observation") {
            Self::Debug
        } else {
            Self::Release
        }
    }

    /// Return the stable public spelling.
    /// Justified: The kind spelling is read by the pre-installation result path and cannot record itself.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Release => "release",
            Self::Debug => "debug",
        }
    }
}

/// Immutable selection made before command output or work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmissionPolicy {
    /// Release observation is deliberately absent.
    Off,
    /// Deliver terminal errors only.
    Error,
    /// Deliver ordinary summaries and diagnostics.
    Default,
    /// Deliver complete public trace content too.
    Trace,
}

impl EmissionPolicy {
    /// Select the policy from the two public inputs and the compiled kind.
    ///
    /// # Errors
    /// Refuses malformed disable values, then valid debug disable, before the silent release conflict and level.
    /// Justified: Pure selection runs before observation installation and cannot record itself.
    pub fn select(disable: Option<&OsStr>, level: Option<&OsStr>, kind: BuildKind) -> Result<Self, EmissionConfigurationError> {
        if let Some(value) = disable {
            match value.to_str() {
                Some("1") => {
                    if kind == BuildKind::Debug {
                        return Err(EmissionConfigurationError::DebugCannotDisable);
                    }
                    if level.is_some() {
                        return Err(EmissionConfigurationError::ConflictingInputs);
                    }
                    return Ok(Self::Off);
                }
                Some(_) => return Err(EmissionConfigurationError::InvalidDisable),
                None => return Err(EmissionConfigurationError::NonUtf8Disable),
            }
        }
        match level.map(OsStr::to_str) {
            None | Some(Some("default")) => Ok(Self::Default),
            Some(Some("error")) => Ok(Self::Error),
            Some(Some("trace")) => Ok(Self::Trace),
            Some(Some(_)) => Err(EmissionConfigurationError::UnknownLevel),
            Some(None) => Err(EmissionConfigurationError::NonUtf8Level),
        }
    }
}

/// Read and retain one process policy before any output attempt.
///
/// # Errors
/// Returns a typed usage refusal without installing observation.
/// Justified: Process selection precedes observation installation and cannot record itself.
pub fn select_process_policy() -> Result<EmissionPolicy, EmissionConfigurationError> {
    if let Some(policy) = PROCESS_POLICY.get() {
        return Ok(*policy);
    }
    let disable = std::env::var_os("PN_OBSERVE_DISABLE");
    let level = std::env::var_os("PN_OBSERVE_LEVEL");
    let selected = EmissionPolicy::select(disable.as_deref(), level.as_deref(), BuildKind::compiled())?;
    let _installed = PROCESS_POLICY.set(selected);
    Ok(PROCESS_POLICY.get().copied().unwrap_or(selected))
}

/// The selected policy, or default when called by a library-only control.
/// Justified: The policy accessor serves pre-installation and terminal routes without recursively recording itself.
#[must_use]
pub fn process_policy() -> EmissionPolicy {
    PROCESS_POLICY.get().copied().unwrap_or(EmissionPolicy::Default)
}

/// Preserve public bytes as tagged UTF-8 or base64 for observation.
/// Justified: Representation runs inside the labelled observation delivery operation and must not recursively observe itself.
#[must_use]
pub fn public_bytes(value: &[u8]) -> Value {
    #[cfg(any(test, feature = "observation-test-hook"))]
    PAYLOAD_BUILDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    content::bytes(value)
}

#[cfg(any(test, feature = "observation-test-hook"))]
static PAYLOAD_BUILDS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Read the process-wide byte-representation count in development test builds.
/// Justified: This test-only counter must not recursively observe the observation boundary.
#[cfg(any(test, feature = "observation-test-hook"))]
#[must_use]
pub fn payload_builds_for_test() -> usize {
    PAYLOAD_BUILDS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Whether the executable has selected full payload capture.
/// Justified: This accessor gates representation only; accounting never reads it to decide whether work occurred.
#[must_use]
pub fn trace_enabled() -> bool {
    GLOBAL.get().is_some_and(|observation| observation.full_trace)
}

const LOSS_NAMES: [&str; 9] = [
    "queue_full",
    "byte_charge",
    "record_size",
    "capture_overflow",
    "span_depth",
    "reserved_channel_full",
    "recursive_observation",
    "artifact",
    "writer",
];
#[derive(Default)]
struct LossCauses([AtomicU64; 9]);
impl LossCauses {
    fn note(&self, total: &AtomicU64, cause: usize) {
        self.0[cause].fetch_add(1, Ordering::Relaxed);
        total.fetch_add(1, Ordering::Relaxed);
    }
    fn snapshot(&self) -> Value {
        Value::Object(
            LOSS_NAMES
                .iter()
                .zip(&self.0)
                .map(|(name, count)| ((*name).into(), json!(count.load(Ordering::Relaxed))))
                .collect(),
        )
    }
}

thread_local! { static OBSERVING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
thread_local! { static ROOT_HANDOFF: std::cell::Cell<Option<RootHandoff>> = const { std::cell::Cell::new(None) }; }

#[derive(Clone, Copy)]
struct RootHandoff {
    observation: usize,
    root_id: u64,
}

struct ArmedRootHandoff(Option<RootHandoff>);
impl ArmedRootHandoff {
    /// Justified: This private ticket exists only during construction of the enclosing command root span and has no independent operation.
    fn new(ticket: RootHandoff) -> Self {
        Self(ROOT_HANDOFF.replace(Some(ticket)))
    }
}
/// Justified: This private hand-off helper restores the enclosing command root ticket after span construction and has no independent operation.
fn with_root_handoff<T>(ticket: RootHandoff, construct: impl FnOnce() -> T) -> T {
    let _armed = ArmedRootHandoff::new(ticket);
    construct()
}
impl Drop for ArmedRootHandoff {
    /// Justified: This private construction ticket is contained by the explicit command root and must be restored even during unwinding.
    fn drop(&mut self) {
        ROOT_HANDOFF.set(self.0);
    }
}

static COMMAND_SCOPE_META: tracing::Metadata<'static> = tracing::Metadata::new(
    "rule:observe:spans",
    module_path!(),
    tracing::Level::INFO,
    Some(file!()),
    Some(line!()),
    Some(module_path!()),
    tracing::field::FieldSet::new(
        &["execution_owner", "claim_owner", "claim_label", "source_item", "command_name"],
        Identifier(&COMMAND_SCOPE_CALLSITE),
    ),
    tracing::metadata::Kind::SPAN,
);
static COMMAND_SCOPE_CALLSITE: DefaultCallsite = DefaultCallsite::new(&COMMAND_SCOPE_META);

/// Justified: This private span constructor lends the explicit command root to the accounting layer without creating another operation.
fn command_scope_span(command_name: &str) -> tracing::Span {
    COMMAND_SCOPE_CALLSITE.register();
    let meta = COMMAND_SCOPE_CALLSITE.metadata();
    let fields = meta.fields();
    let execution_owner = required_scope_field(fields, "execution_owner");
    let claim_owner = required_scope_field(fields, "claim_owner");
    let claim_label = required_scope_field(fields, "claim_label");
    let source_item = required_scope_field(fields, "source_item");
    let command_field = required_scope_field(fields, "command_name");
    let pairs = [
        (&execution_owner, Some(&"CLICOMMON" as &dyn tracing::field::Value)),
        (&claim_owner, Some(&"ROOT" as &dyn tracing::field::Value)),
        (&claim_label, Some(&"rule:observe:spans" as &dyn tracing::field::Value)),
        (
            &source_item,
            Some(&"run_stdout_json_command_from_origin" as &dyn tracing::field::Value),
        ),
        (&command_field, Some(&command_name as &dyn tracing::field::Value)),
    ];
    let values = fields.value_set(&pairs);
    tracing::Span::new(meta, &values)
}

fn required_scope_field(fields: &tracing::field::FieldSet, name: &'static str) -> tracing::field::Field {
    // The five calls in command_scope_span use the fixed COMMAND_SCOPE_META names; its scope test resolves each.
    fields
        .field(name)
        .unwrap_or_else(|| unreachable!("fixed command scope field is declared"))
}
struct Observing;
impl Observing {
    fn enter(observation: &Observation) -> Option<Self> {
        if OBSERVING.replace(true) {
            observation.attempted.fetch_add(1, Ordering::Relaxed);
            observation.loss_causes.note(&observation.lost, 6);
            None
        } else {
            Some(Self)
        }
    }
}
impl Drop for Observing {
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    fn drop(&mut self) {
        OBSERVING.set(false);
    }
}

/// Checked synchronous boundary for capabilities without a Debug contract.
/// Public data is supplied in full; opaque capabilities name their unavailable
/// representation rather than adding a new bound to a binding API.
#[must_use]
pub fn scope(owner: &'static str, label: &'static str, item: &'static str, arguments: &dyn fmt::Debug) -> Scope {
    Scope(tracing::info_span!("rule:observe:spans", execution_owner=owner, claim_owner="ROOT", claim_label=label, source_item=item, arguments=?arguments).entered())
}

/// Synchronous span lifetime; never retain this guard across suspension.
#[derive(Debug)]
pub struct Scope(tracing::span::EnteredSpan);
impl Scope {
    /// Record the full public result before the synchronous boundary closes.
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    pub fn finish(self, result: &dyn fmt::Debug) {
        tracing::info!("return"=?result);
        drop(self.0);
    }

    /// Record a bounded terminal class with the full available public result.
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    pub fn finish_with(self, outcome: Outcome, result: &dyn fmt::Debug) {
        tracing::info!(outcome=outcome.name(),"return"=?result);
        drop(self.0);
    }
}

/// A validated explicit-UTC instant; no local-zone inference is performed.
#[derive(Clone, Debug, Serialize)]
pub struct UtcInstant(String);

impl UtcInstant {
    /// Parse a calendar-valid UTC instant with a required Z designator.
    ///
    /// # Errors
    /// Names offset, naive or malformed input; never assigns a zone.
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    pub fn parse(value: &str) -> Result<Self, &'static str> {
        if !value.ends_with('Z') {
            return Err(if value.get(19..).is_some_and(|s| s.contains('+') || s.contains('-')) {
                "offset instant refused"
            } else {
                "naive instant refused"
            });
        }
        let b = value.as_bytes();
        if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' || b[16] != b':' {
            return Err("malformed UTC instant");
        }
        let number = |start, end| {
            value
                .get(start..end)
                .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|s| s.parse::<u32>().ok())
                .ok_or("malformed UTC instant")
        };
        let year = number(0, 4)?;
        let month = number(5, 7)?;
        let day = number(8, 10)?;
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let days = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 => {
                if leap {
                    29
                } else {
                    28
                }
            }
            _ => 0,
        };
        if day == 0 || day > days || number(11, 13)? > 23 || number(14, 16)? > 59 || number(17, 19)? > 59 {
            return Err("malformed UTC instant");
        }
        if b.len() != 20 && (b[19] != b'.' || b.len() < 22 || !b[20..b.len() - 1].iter().all(u8::is_ascii_digit)) {
            return Err("malformed UTC instant");
        }
        Ok(Self(value.into()))
    }
}

trait Clock: Send + Sync {
    fn elapsed(&self) -> Duration;
    fn utc(&self) -> Option<UtcInstant>;
}

struct SystemClock(Instant);
/// An inert monotonic origin captured by an executable at its first statement.
pub struct EntryOrigin {
    started: Instant,
    same_thread: std::marker::PhantomData<std::rc::Rc<()>>,
}

impl EntryOrigin {
    /// Read the monotonic clock without initializing observation or reading configuration.
    #[must_use]
    /// Justified: This entry-origin adapter precedes observation installation and transfers its duration to the explicit command root; instrumenting it separately would start observation during capture.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the entry-origin controls witness its inert capture and enclosing command root.
    pub fn capture() -> Self {
        Self::capture_with(Instant::now)
    }

    fn capture_with(clock: impl FnOnce() -> Instant) -> Self {
        Self {
            started: clock(),
            same_thread: std::marker::PhantomData,
        }
    }
}

/// A second transfer of an installed command root is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("command root already taken")]
pub struct RootAlreadyTaken;

/// Owns the installed observer and its precreated command root until transfer.
pub struct OriginInstallation {
    root: Option<Operation>,
    root_taken: bool,
    _guard: BootstrapGuard,
}

impl OriginInstallation {
    /// Justified: This entry-origin adapter creates the one explicit command root after installation; a span here would create a second operation.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the prefix and root-once controls witness the enclosing operation.
    pub(crate) fn from_guard(guard: BootstrapGuard, arguments: Value) -> Self {
        let root = guard.0.as_ref().map(|observation| {
            let mut root = observation.operation(OperationKind::Command, arguments);
            root.started = Duration::ZERO;
            root
        });
        Self {
            root,
            root_taken: false,
            _guard: guard,
        }
    }

    /// Transfer the command root once. Its lease must finish before this guard drains.
    ///
    /// # Errors
    /// Returns `RootAlreadyTaken` after the root has been transferred.
    /// Justified: This entry-origin adapter precedes the adopted command span and transfers ownership of the explicit root without starting another operation.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the root-once control witnesses the enclosing command operation.
    pub fn take_root(&mut self) -> Result<RootLease<'_>, RootAlreadyTaken> {
        if self.root_taken {
            return Err(RootAlreadyTaken);
        }
        self.root_taken = true;
        Ok(RootLease {
            operation: self.root.take(),
            _guard: std::marker::PhantomData,
        })
    }
}

/// Sole completion owner of an origin-rooted command operation.
pub struct RootLease<'a> {
    operation: Option<Operation>,
    _guard: std::marker::PhantomData<&'a OriginInstallation>,
}

impl RootLease<'_> {
    /// Complete the root using its ordinary accounting path.
    /// Justified: This entry-origin adapter completes the already started command operation; instrumenting it separately would create another accounting boundary.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the root-once control witnesses completion through the enclosing operation.
    pub fn finish(self, outcome: Outcome, result: Value) {
        if let Some(operation) = self.operation {
            operation.finish(outcome, result);
        }
    }

    /// Justified: This entry-origin adapter lends the existing root identity to a contextual span without creating another operation.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the runner-order control witnesses child attachment to the enclosing root.
    pub(crate) fn enter_command_scope(&self, command_name: &str) -> Scope {
        let Some(operation) = self.operation.as_ref() else {
            return Scope(tracing::Span::none().entered());
        };
        let ticket = RootHandoff {
            observation: Arc::as_ptr(&operation.observation.next_id) as usize,
            root_id: operation.id,
        };
        let span = with_root_handoff(ticket, || command_scope_span(command_name));
        Scope(span.entered())
    }
}

/// Install observation against an already captured origin and create one command root.
///
/// # Errors
/// Returns the existing configuration or observer-availability refusal.
/// Justified: This entry-origin adapter installs the observer before a command span exists and transfers its duration to the explicit command root.
/// Coverage exception for (´[ROOT-rule:observe:spans]´); the prefix control witnesses the enclosing command operation.
pub fn install_from_origin(
    origin: EntryOrigin,
    debug: bool,
    default_level: tracing::Level,
    arguments: Value,
) -> Result<OriginInstallation, BootstrapError> {
    install_from_origin_with(origin, debug, default_level, arguments, bootstrap_inner)
}

/// Justified: This shared entry-origin seam runs before its explicit command root exists and is witnessed by the transfer control.
// Justified: The shared installation decision consumes the one-use origin even though its stored Instant is Copy.
#[expect(clippy::needless_pass_by_value)]
fn install_from_origin_with(
    origin: EntryOrigin,
    debug: bool,
    default_level: tracing::Level,
    arguments: Value,
    bootstrap: impl FnOnce(
        bool,
        bool,
        tracing::Level,
        Option<Arc<crate::observation_export::Bridge>>,
        Instant,
    ) -> Result<BootstrapGuard, BootstrapError>,
) -> Result<OriginInstallation, BootstrapError> {
    let guard = bootstrap(true, debug, default_level, None, origin.started)?;
    Ok(OriginInstallation::from_guard(guard, arguments))
}
impl Clock for SystemClock {
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    fn elapsed(&self) -> Duration {
        self.0.elapsed()
    }
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    fn utc(&self) -> Option<UtcInstant> {
        let mut text = String::new();
        tracing_subscriber::fmt::time::SystemTime
            .format_time(&mut tracing_subscriber::fmt::format::Writer::new(&mut text))
            .ok()?;
        UtcInstant::parse(&text).ok()
    }
}

enum Message {
    Record(Value, u64),
    Wake,
}

struct Limited(Vec<u8>);
impl fmt::Write for Limited {
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    fn write_str(&mut self, value: &str) -> fmt::Result {
        self.write_all(value.as_bytes()).map_err(|_| fmt::Error)
    }
}
impl Write for Limited {
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.0.len().saturating_add(bytes.len()) > CAPTURE_LIMIT {
            return Err(io::Error::other("observation record capacity"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Cloneable operation context; no initialization occurs in library operations.
#[derive(Clone)]
pub struct Observation {
    sender: SyncSender<Message>,
    queue_records: usize,
    delivery_start: Option<Arc<Mutex<Option<SyncSender<()>>>>>,
    summary_sender: SyncSender<Value>,
    flush_sender: SyncSender<SyncSender<()>>,
    diagnostic_sender: SyncSender<Value>,
    queued_bytes: Arc<AtomicU64>,
    lost: Arc<AtomicU64>,
    loss_causes: Arc<LossCauses>,
    attempted: Arc<AtomicU64>,
    delivered: Arc<AtomicU64>,
    closing: Arc<std::sync::atomic::AtomicBool>,
    final_writer: Arc<Mutex<Box<dyn Write + Send>>>,
    publication: Arc<Mutex<bool>>,
    #[cfg(test)]
    before_publication: PublicationPause,
    #[cfg(test)]
    before_drain: PublicationPause,
    #[cfg(test)]
    after_drain: PublicationPause,
    #[cfg(test)]
    before_park: PublicationPause,
    drain_timeouts: Arc<AtomicU64>,
    drain_unavailable: Arc<AtomicU64>,
    #[cfg(test)]
    refuse_drain_wait: bool,
    #[cfg(test)]
    drain_wait_observer: Option<SyncSender<Option<Duration>>>,
    full_trace: bool,
    error_only: bool,
    clock: Arc<dyn Clock>,
    recorder: JsonRecorder,
    next_id: Arc<AtomicU64>,
    bridge: Option<Arc<crate::observation_export::Bridge>>,
}

#[cfg(test)]
type PublicationPause = Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>;

#[cfg(test)]
fn publication_pause_pair() -> (PublicationPause, PublicationPause) {
    let pause = Arc::new(Mutex::new(None));
    (Arc::clone(&pause), pause)
}

struct Delivery {
    queue_records: usize,
    worker_delivered: Arc<AtomicU64>,
    worker_lost: Arc<AtomicU64>,
    worker_timeouts: Arc<AtomicU64>,
    worker_unavailable: Arc<AtomicU64>,
    worker_causes: Arc<LossCauses>,
    artifact_root: std::path::PathBuf,
    publication: Arc<Mutex<bool>>,
    #[cfg(test)]
    before_publication: PublicationPause,
    #[cfg(test)]
    before_drain: PublicationPause,
    #[cfg(test)]
    after_drain: PublicationPause,
    #[cfg(test)]
    before_park: PublicationPause,
    closing: Arc<std::sync::atomic::AtomicBool>,
    worker_bridge: Option<Arc<crate::observation_export::Bridge>>,
    worker_queued: Arc<AtomicU64>,
}
impl Delivery {
    fn run(
        self,
        mut writer: impl Write,
        queues: (
            mpsc::Receiver<Message>,
            mpsc::Receiver<Value>,
            mpsc::Receiver<Value>,
            mpsc::Receiver<SyncSender<()>>,
        ),
    ) {
        let (receiver, diagnostic_receiver, summary_receiver, flush_receiver) = queues;
        let worker_closing = &self.closing;
        let worker_queued = &self.worker_queued;
        let delivery = &self;
        while let Ok(first) = receiver.recv() {
            for message in std::iter::once(first).chain(receiver.try_iter().take(self.queue_records)) {
                if worker_closing.load(Ordering::Acquire) {
                    return;
                }
                for diagnostic in diagnostic_receiver.try_iter().take(8) {
                    delivery.deliver(&mut writer, diagnostic);
                }
                for summary in summary_receiver.try_iter().take(2) {
                    delivery.deliver(&mut writer, summary);
                }
                match message {
                    Message::Record(record, charged) => {
                        delivery.deliver(&mut writer, record);
                        worker_queued.fetch_sub(charged, Ordering::Relaxed);
                    }
                    Message::Wake => {}
                }
            }
            #[cfg(test)]
            if let Some(pause) = self.before_drain.lock().unwrap().take() {
                pause();
            }
            // A prefix may consume a later request's wake. Recheck the slot
            // after every prefix before returning to the blocking record receive.
            while let Ok(done) = flush_receiver.try_recv() {
                // A request can arrive after the batch's final empty poll.
                // At most QUEUE_RECORDS earlier messages remain in this bounded
                // channel. Drain that prefix before acknowledging; later sends
                // cannot overtake it. Keep the separate reserved request slot so
                // a saturated record queue cannot reject the drain request.
                for message in receiver.try_iter().take(self.queue_records) {
                    if worker_closing.load(Ordering::Acquire) {
                        return;
                    }
                    for diagnostic in diagnostic_receiver.try_iter().take(8) {
                        delivery.deliver(&mut writer, diagnostic);
                    }
                    for summary in summary_receiver.try_iter().take(2) {
                        delivery.deliver(&mut writer, summary);
                    }
                    if let Message::Record(record, charged) = message {
                        delivery.deliver(&mut writer, record);
                        worker_queued.fetch_sub(charged, Ordering::Relaxed);
                    }
                }
                for diagnostic in diagnostic_receiver.try_iter().take(8) {
                    delivery.deliver(&mut writer, diagnostic);
                }
                for summary in summary_receiver.try_iter().take(2) {
                    delivery.deliver(&mut writer, summary);
                }
                let _ignored = done.try_send(());
                #[cfg(test)]
                if let Some(pause) = self.after_drain.lock().unwrap().take() {
                    pause();
                }
            }
            #[cfg(test)]
            if let Some(pause) = self.before_park.lock().unwrap().take() {
                pause();
            }
        }
    }

    fn deliver(&self, writer: &mut impl Write, mut record: Value) {
        {
            let _publication = self.publication.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if self.closing.load(Ordering::Acquire) {
                return;
            }
        }
        let Self {
            worker_delivered,
            worker_lost,
            worker_timeouts,
            worker_unavailable,
            worker_causes,
            artifact_root,
            worker_bridge,
            ..
        } = self;

        let mut cause = 7;
        let result = (|| -> io::Result<()> {
            if record["kind"] == "observation_status" {
                record["delivered_records"] = json!(worker_delivered.load(Ordering::Relaxed));
                record["lost_records"] = json!(worker_lost.load(Ordering::Relaxed));
                record["loss_causes"] = worker_causes.snapshot();
                record["drain_timeouts"] = json!(worker_timeouts.load(Ordering::Relaxed));
                record["drain_unavailable"] = json!(worker_unavailable.load(Ordering::Relaxed));
            }
            content::compact(&mut record, artifact_root)?;
            let mut compact = serde_json::to_vec(&record)?;
            compact.push(b'\n');
            if compact.len() > RECORD_LIMIT {
                cause = 2;
                return Err(io::Error::other("observation delivery capacity"));
            }
            #[cfg(test)]
            if let Some(pause) = self.before_publication.lock().unwrap().take() {
                pause();
            }
            {
                let mut publication = self.publication.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if self.closing.load(Ordering::Acquire) {
                    return Ok(());
                }
                *publication = true;
            }
            if let Some(bridge) = &worker_bridge {
                bridge.record(&compact);
            }
            cause = 8;
            writer.write_all(&compact)?;
            writer.flush()
        })();
        // Only completion accounting holds this lock; transport I/O never does.
        let mut publication = self.publication.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.closing.load(Ordering::Acquire) {
            return;
        }
        *publication = false;
        if result.is_err() {
            worker_causes.note(worker_lost, cause);
        } else {
            worker_delivered.fetch_add(1, Ordering::Relaxed);
        }
    }
}

impl Observation {
    #[cfg(test)]
    fn with_writer(writer: impl Write + Send + 'static, clock: Arc<dyn Clock>) -> io::Result<Self> {
        Self::with_writer_bridge(writer, clock, None)
    }

    fn with_writer_bridge(
        writer: impl Write + Send + 'static,
        clock: Arc<dyn Clock>,
        bridge: Option<Arc<crate::observation_export::Bridge>>,
    ) -> io::Result<Self> {
        Self::with_delivery(writer, clock, bridge, QUEUE_RECORDS, false)
    }

    fn reserved(ordinary: usize, production: usize, evidence: bool) -> (SyncSender<Value>, mpsc::Receiver<Value>) {
        mpsc::sync_channel(if evidence { ordinary } else { production })
    }

    fn with_delivery(
        writer: impl Write + Send + 'static,
        clock: Arc<dyn Clock>,
        bridge: Option<Arc<crate::observation_export::Bridge>>,
        queue_records: usize,
        hold_until_flush: bool,
    ) -> io::Result<Self> {
        let (delivery_start, started) = match hold_until_flush.then(|| mpsc::sync_channel(1)) {
            Some((start, started)) => (Some(Arc::new(Mutex::new(Some(start)))), Some(started)),
            None => (None, None),
        };
        let (sender, receiver) = mpsc::sync_channel(queue_records);
        let (summary_sender, summary_receiver) = Self::reserved(queue_records, SUMMARY_RECORDS, hold_until_flush);
        let (flush_sender, flush_receiver) = mpsc::sync_channel::<SyncSender<()>>(1);
        let (diagnostic_sender, diagnostic_receiver) = Self::reserved(queue_records, DIAGNOSTIC_RECORDS, hold_until_flush);
        let lost = Arc::new(AtomicU64::new(0));
        let worker_lost = lost.clone();
        let loss_causes = Arc::new(LossCauses::default());
        let worker_causes = loss_causes.clone();
        let delivered = Arc::new(AtomicU64::new(0));
        let worker_delivered = delivered.clone();
        let closing = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let worker_closing = closing.clone();
        let publication = Arc::new(Mutex::new(false));
        #[cfg(test)]
        let [
            (before_publication, worker_before_publication),
            (before_drain, worker_before_drain),
            (after_drain, worker_after_drain),
            (before_park, worker_before_park),
        ] = std::array::from_fn(|_| publication_pause_pair());
        let worker_publication = publication.clone();
        let drain_timeouts = Arc::new(AtomicU64::new(0));
        let worker_timeouts = drain_timeouts.clone();
        let drain_unavailable = Arc::new(AtomicU64::new(0));
        let worker_unavailable = drain_unavailable.clone();
        let queued_bytes = Arc::new(AtomicU64::new(0));
        let worker_queued = queued_bytes.clone();
        let artifact_root = content::root()?;
        let worker_bridge = bridge.clone();
        std::thread::Builder::new().name("observation-json".into()).spawn(move || {
            if let Some(started) = started
                && started.recv().is_err()
            {
                return;
            }
            let delivery = Delivery {
                queue_records,
                worker_delivered,
                worker_lost,
                worker_timeouts,
                worker_unavailable,
                worker_causes,
                artifact_root,
                worker_bridge,
                publication: worker_publication,
                #[cfg(test)]
                before_publication: worker_before_publication,
                #[cfg(test)]
                before_drain: worker_before_drain,
                #[cfg(test)]
                after_drain: worker_after_drain,
                #[cfg(test)]
                before_park: worker_before_park,
                closing: worker_closing.clone(),
                worker_queued,
            };
            delivery.run(writer, (receiver, diagnostic_receiver, summary_receiver, flush_receiver));
        })?;
        Ok(Self {
            sender,
            queue_records,
            delivery_start,
            summary_sender,
            flush_sender,
            diagnostic_sender,
            queued_bytes,
            lost,
            loss_causes,
            attempted: Arc::new(AtomicU64::new(0)),
            delivered,
            closing,
            final_writer: Arc::new(Mutex::new(Box::new(StderrSink))),
            publication,
            #[cfg(test)]
            before_publication,
            #[cfg(test)]
            before_drain,
            #[cfg(test)]
            after_drain,
            #[cfg(test)]
            before_park,
            drain_timeouts,
            drain_unavailable,
            #[cfg(test)]
            refuse_drain_wait: false,
            #[cfg(test)]
            drain_wait_observer: None,
            full_trace: false,
            error_only: false,
            clock,
            recorder: bridge
                .as_ref()
                .map_or_else(JsonRecorder::new, |b| JsonRecorder::with_meter(Some(&b.meter()))),
            next_id: Arc::new(AtomicU64::new(1)),
            bridge,
        })
    }

    /// Borrow the context installed by the executable, if enabled.
    #[must_use]
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    pub fn current() -> Option<Self> {
        GLOBAL.get().cloned()
    }

    fn emit(&self, mut record: Value) {
        if record["kind"] != "observation_status" {
            self.attempted.fetch_add(1, Ordering::Relaxed);
        }
        record["process_id"] = json!(process_environment_selection().value(std::process::id()));
        record["timestamp"] = json!(self.clock.utc());
        record["timestamp_accuracy"] = json!(if record["timestamp"].is_null() {
            "unavailable"
        } else {
            "wall_clock"
        });
        record["lost_records"] = json!(self.lost.load(Ordering::Relaxed));
        let mut bytes = Limited(Vec::new());
        if serde_json::to_writer(&mut bytes, &record).is_err() || bytes.write_all(b"\n").is_err() {
            self.loss_causes.note(&self.lost, 3);
            return;
        }
        let reserved = if record["kind"] == "metric_summary" || record["kind"] == "export_summary" {
            Some(&self.summary_sender)
        } else if record["level"] == "ERROR" || record["level"] == "WARN" {
            Some(&self.diagnostic_sender)
        } else {
            None
        };
        if let Some(sender) = reserved {
            if bytes.0.len() > RECORD_LIMIT {
                self.loss_causes.note(&self.lost, 2);
            } else if sender.try_send(record).is_err() {
                self.loss_causes.note(&self.lost, 5);
            } else {
                let _wake = self.sender.try_send(Message::Wake);
            }
            return;
        }
        let charged = bytes.0.len() as u64;
        if self
            .queued_bytes
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                used.checked_add(charged).filter(|total| *total <= CAPTURE_LIMIT as u64)
            })
            .is_err()
        {
            self.loss_causes.note(&self.lost, 1);
            return;
        }
        if self.sender.try_send(Message::Record(record, charged)).is_err() {
            self.queued_bytes.fetch_sub(charged, Ordering::Relaxed);
            self.loss_causes.note(&self.lost, 0);
        }
    }

    #[track_caller]
    #[cfg(test)]
    fn flush(&self) {
        self.flush_for(Duration::from_millis(100));
    }

    #[track_caller]
    fn flush_for(&self, duration: Duration) {
        #[cfg(test)]
        let caller = std::panic::Location::caller();
        if let Some(release) = &self.delivery_start
            && let Some(start) = release.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()
        {
            let _released = start.send(());
        }
        let (done, wait) = mpsc::sync_channel(1);
        if self.flush_sender.try_send(done).is_err() {
            self.drain_unavailable.fetch_add(1, Ordering::Relaxed);
            return;
        }
        let _wake = self.sender.try_send(Message::Wake);
        #[cfg(test)]
        let duration = if self.refuse_drain_wait {
            Duration::ZERO
        } else {
            // This one-sided test hold witnesses delivery completion: waiting longer
            // can only help a correct worker drain. The bound contains a hang,
            // rather than deciding a duration verdict or a production budget.
            // Explicit zero-deadline controls still exercise the loss accounting.
            duration.max(Duration::from_secs(600))
        };
        let completed = if self.queue_records == QUEUE_RECORDS {
            #[cfg(test)]
            if let Some(observer) = &self.drain_wait_observer {
                observer.try_send(Some(duration)).unwrap_or_else(|error| {
                    panic!("HANG reporting windowed drain selection; caller={caller}; state={error}");
                });
            }
            wait.recv_timeout(duration)
        } else {
            // Complete evidence waits for its finite roster; the fixture process
            // watchdog only refuses. Production retains its bounded drain.
            #[cfg(test)]
            if let Some(observer) = &self.drain_wait_observer {
                observer.try_send(None).unwrap_or_else(|error| {
                    panic!("HANG reporting complete drain selection; caller={caller}; state={error}");
                });
            }
            #[cfg(test)]
            let completed = wait.recv_timeout(Duration::from_secs(600));
            #[cfg(not(test))]
            let completed = wait.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected);
            completed
        };
        match completed {
            Ok(()) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => {
                #[cfg(test)]
                assert!(
                    self.queue_records == QUEUE_RECORDS && self.refuse_drain_wait,
                    "HANG awaiting observation drain acknowledgement; caller={caller}; last state=pending"
                );
                self.drain_timeouts.fetch_add(1, Ordering::Relaxed);
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                self.drain_unavailable.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    #[track_caller]
    fn final_status(&self) {
        // Exit drainage scales with the outstanding byte charge, up to the
        // declared 64 MiB queue: one second plus one second per charged MiB.
        // The deadline bounds waiting for queued and in-flight publication.
        // Completion accounting never holds its lock across transport I/O;
        // A reservation can acquire the transport after status; capture lies between
        // completed deliveries and completed deliveries plus that reservation.
        // One reserved publication at cutoff is reported as in-flight, separately
        // from queued undelivered records. Shipped records and final status
        // share stderr and its write lock; the final write can block there.
        let charged = self.queued_bytes.load(Ordering::Relaxed);
        let millis = (DRAIN_BASE_SECONDS
            + charged.div_ceil(1024 * 1024).min((CAPTURE_LIMIT / (1024 * 1024)) as u64) * DRAIN_SECONDS_PER_MIB)
            * 1000;
        self.flush_for(Duration::from_millis(millis));
        if self.error_only {
            let _publication_guard = self.publication.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            self.closing.store(true, Ordering::Release);
            return;
        }
        let publication = self.publication.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.closing.store(true, Ordering::Release);
        let delivered = self.delivered.load(Ordering::Acquire);
        let lost = self.lost.load(Ordering::Acquire);
        let attempted = self.attempted.load(Ordering::Acquire);
        let in_flight = u64::from(*publication);
        let undelivered = attempted.saturating_sub(delivered.saturating_add(lost).saturating_add(in_flight));
        let record = json!({"kind":"observation_status","availability":"enabled",
            "level":if self.full_trace {"trace"} else {"default"},
            "count_scope":"completed records at cutoff; status excluded; one reserved publication may finish around status",
            "delivered_records":delivered,"lost_records":lost,"undelivered_records":undelivered,"in_flight_records":in_flight,
            "attempted_records":attempted,"loss_causes":self.loss_causes.snapshot(),
            "drain_timeouts":self.drain_timeouts.load(Ordering::Relaxed),
            "drain_unavailable":self.drain_unavailable.load(Ordering::Relaxed),
            "drain_deadline_milliseconds":millis,"process_id":process_environment_selection().value(std::process::id()),"timestamp":self.clock.utc(),
            "claim_owner":"ROOT","claim_label":"dec:observe:sinks","execution_owner":"CLICOMMON"});
        #[cfg(feature = "observation-test-hook")]
        let record = {
            let mut record = record;
            record["drain_route"] = json!(if self.queue_records == QUEUE_RECORDS {
                "windowed"
            } else {
                "complete-evidence"
            });
            record
        };
        drop(publication);
        // A synchronous final status cannot be stranded behind the bounded queue.
        if let (Ok(mut writer), Ok(mut bytes)) = (self.final_writer.lock(), serde_json::to_vec(&record)) {
            // One complete line takes the shared stderr lock once, so an
            // in-flight record cannot split the status's JSON fragments.
            bytes.push(b'\n');
            let _reported = writer.write_all(&bytes).and_then(|()| writer.flush());
        }
    }

    /// Start a declared operation; arguments must already preserve secret typing.
    #[must_use]
    pub fn operation(&self, kind: OperationKind, arguments: Value) -> Operation {
        self.operation_with_parent(kind, arguments, None)
    }

    fn operation_with_parent(&self, kind: OperationKind, arguments: Value, parent: Option<u64>) -> Operation {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let operation = Operation {
            observation: self.clone(),
            kind,
            id,
            parent,
            metric_label: arguments.get("operation").and_then(Value::as_str).unwrap_or("").to_owned(),
            started: self.clock.elapsed(),
            work: 0,
            work_observed: false,
            work_overflow: false,
            current: Resource::unavailable(),
            high_water: Resource::unavailable(),
            cumulative: Resource::unavailable(),
            finished: false,
        };
        metrics::with_local_recorder(&self.recorder, || {
            if matches!(kind, OperationKind::Records) {
                metrics::counter!(format!("{}__started_operations", kind.stem()), "operation" => operation.metric_label.clone())
                    .increment(1);
            } else {
                metrics::counter!(format!("{}__started_operations", kind.stem())).increment(1);
            }
            metrics::counter!(format!("{}__work_operations", kind.stem())).increment(1);
            metrics::gauge!(format!("{}__active_operations", kind.stem())).increment(1.0);
        });
        let mut detail = Map::new();
        detail.insert("arguments".into(), arguments);
        operation.record("start", Value::Object(detail));
        operation
    }

    /// Construct public payloads only when full tracing is selected.
    /// Justified: The observation level gates representation, never binding computation or accounting.
    pub fn capture(&self, payload: impl FnOnce() -> Value) -> Value {
        if self.full_trace { payload() } else { Value::Null }
    }

    /// Emit a bounded snapshot from the same recorder that owns API instruments.
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    pub fn summarize(&self) {
        if self.error_only {
            return;
        }
        if let Some(bridge) = &self.bridge {
            bridge.flush();
            let failures = bridge.failures.try_lock().ok().map(|values| values.clone());
            self.emit(json!({"kind":"export_summary","claim_owner":"ROOT","claim_label":"proposal:observe:export","execution_owner":"CLICOMMON","lost_exports":bridge.lost.load(Ordering::Relaxed),"failures":failures}));
        }
        self.emit(
            json!({"kind":"metric_summary","claim_owner":"ROOT","claim_label":"conv:observe:metrics",
            "execution_owner":"CLICOMMON","metrics":self.recorder.snapshot(self.full_trace)}),
        );
    }
}

/// The finite core operation registry; later instrumentation extends this set.
#[derive(Clone, Copy, Debug)]
pub enum OperationKind {
    /// Shared command work.
    Command,
    /// Public child-process execution and byte relay.
    Child,
    /// Executable-owned subscriber/recorder installation.
    Bootstrap,
    /// Document projection, rendering and checks.
    Document,
    /// Interchange coding, theory evaluation and acceptance.
    Interchange,
    /// Shared CLI public operation.
    PublicCli,
    /// Execution wrapper public operation.
    PublicExec,
    /// Internal records validation and complete-act access.
    Records,
    /// Host service transport and storage boundary operations.
    Host,
    /// Public Elements layout and evidence operations.
    Wallet,
    /// Graph formation and dependency partition operations.
    Graph,
    /// Code-built disposable fixture operations.
    Fixtures,
    /// Epoch compiler parameter and ledger operations.
    Epoch,
    /// Shared act commitment and opening comparisons.
    ActProfile,
    /// Locked secret mapping acquisition.
    SecretHome,
    /// Borrowed credential primitive accounting.
    CredentialDerivation,
    /// Terminal credential generation and delivery.
    CredentialGenerator,
}
impl OperationKind {
    const fn stem(self) -> &'static str {
        match self {
            Self::Command => STEMS[0],
            Self::Child => STEMS[1],
            Self::Bootstrap => STEMS[2],
            Self::Document => STEMS[3],
            Self::Interchange => STEMS[4],
            Self::PublicCli => STEMS[5],
            Self::PublicExec => STEMS[6],
            Self::Records => "records__root__sig__design__records",
            Self::Host => "host__root__sig__design__storage",
            Self::Wallet => "wallet__root__sig__design__devnet",
            Self::Graph => "graph__root__sig__design__graph",
            Self::Fixtures => "fixtures__root__amend__storage__fixture_replay_interface",
            Self::Epoch => "epoch__root__sig__design__epoch",
            Self::ActProfile => "actprofile__root__amend__decomposition__act_profile",
            Self::SecretHome => "secrethome__root__amend__crypto__secret_home",
            Self::CredentialDerivation => "derivation__root__dec__observe__credential_packages",
            Self::CredentialGenerator => "generator__root__dec__observe__first_start_route",
        }
    }
    const fn label(self) -> &'static str {
        match self {
            Self::Command => "rule:observe:metering",
            Self::Child => "rule:observe:privacy",
            Self::Bootstrap => "dec:observe:sinks",
            Self::Document | Self::Interchange | Self::PublicCli | Self::PublicExec => "rule:observe:spans",
            Self::Records => "sig:design:records",
            Self::Host => "sig:design:storage",
            Self::Wallet => "sig:design:devnet",
            Self::Graph => "sig:design:graph",
            Self::Fixtures => "amend:storage:fixture-replay-interface",
            Self::Epoch => "sig:design:epoch",
            Self::ActProfile => "amend:decomposition:act-profile",
            Self::SecretHome => "amend:crypto:secret-home",
            Self::CredentialDerivation => "dec:observe:credential-packages",
            Self::CredentialGenerator => "dec:observe:first-start-route",
        }
    }
    const fn owner(self) -> &'static str {
        match self {
            Self::Child | Self::PublicExec => "EXECWRAP",
            Self::Document => "DOCUMENTS",
            Self::Interchange => "INTERCHANGE",
            Self::Records => "RECORDS",
            Self::Host => "HOST",
            Self::Wallet => "WALLET",
            Self::Graph => "GRAPH",
            Self::Fixtures => "FIXTURES",
            Self::Epoch => "EPOCH",
            Self::ActProfile => "ACTPROFILE",
            Self::SecretHome => "SECRETHOME",
            Self::CredentialDerivation => "DERIVATION",
            Self::CredentialGenerator => "GENERATOR",
            _ => "CLICOMMON",
        }
    }
}

/// Completion classes are finite metric attributes, never error text.
#[derive(Clone, Copy, Debug)]
pub enum Outcome {
    /// Normal completion.
    Success,
    /// Declared refusal.
    Refusal,
    /// Operational error.
    Error,
    /// Explicit cancellation.
    Cancelled,
}
impl Outcome {
    const fn name(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Refusal => "refusal",
            Self::Error => "error",
            Self::Cancelled => "cancelled",
        }
    }
}

/// Accuracy applies to each resource independently.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Accuracy {
    /// Independently counted within the operation.
    Exact,
    /// Estimated by the caller, with that limitation retained.
    Estimated,
    /// No measurement exists.
    Unavailable,
}

#[derive(Clone, Copy, Serialize)]
struct Resource {
    value: Option<u64>,
    accuracy: Accuracy,
    unit: &'static str,
}
impl Resource {
    const fn unavailable() -> Self {
        Self {
            value: None,
            accuracy: Accuracy::Unavailable,
            unit: "bytes",
        }
    }
}

/// Inclusive elapsed accounting that never supplies values to binding computation.
pub struct Operation {
    observation: Observation,
    kind: OperationKind,
    id: u64,
    parent: Option<u64>,
    metric_label: String,
    started: Duration,
    work: u64,
    work_observed: bool,
    work_overflow: bool,
    current: Resource,
    high_water: Resource,
    cumulative: Resource,
    finished: bool,
}
impl Operation {
    fn record(&self, event: &str, mut detail: Value) {
        if self.observation.error_only {
            return;
        }
        if !self.observation.full_trace {
            if !matches!(self.kind, OperationKind::Command) || event != "completion" {
                return;
            }
            if let Some(detail) = detail.as_object_mut() {
                detail.remove("result");
            }
        }
        let mut envelope = json!({"kind":"metering","name":self.kind.label(),"claim_owner":"ROOT","claim_label":self.kind.label(),
            "execution_owner":self.kind.owner(),"operation":format!("{:?}",self.kind),"operation_id":self.id,"parent_id":self.parent,"event_kind":event});
        envelope["detail"] = detail;
        self.observation.emit(envelope);
    }

    /// Start a child with its own work totals; parent elapsed time remains inclusive.
    #[must_use]
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    pub fn child(&self, kind: OperationKind, arguments: Value) -> Self {
        self.observation.operation_with_parent(kind, arguments, Some(self.id))
    }

    /// Add performed bytes, including retries and refused attempts, exactly once.
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    pub fn work_bytes(&mut self, bytes: u64) {
        self.work_observed = true;
        if let Some(total) = self.work.checked_add(bytes) {
            self.work = total;
        } else {
            self.work = u64::MAX;
            self.work_overflow = true;
        }
        metrics::with_local_recorder(&self.observation.recorder, || {
            metrics::counter!(format!("{}__work_bytes", self.kind.stem())).increment(bytes);
        });
    }

    /// Record current, high-water and cumulative resource bytes with explicit accuracy.
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    pub fn resources(&mut self, current: u64, current_accuracy: Accuracy, cumulative: u64, cumulative_accuracy: Accuracy) {
        let accuracy = current_accuracy;
        let previous = self.current.value.unwrap_or(0);
        let measured = if matches!(accuracy, Accuracy::Unavailable) {
            0
        } else {
            current
        };
        if self.current.value.is_some() || !matches!(accuracy, Accuracy::Unavailable) {
            metrics::with_local_recorder(&self.observation.recorder, || {
                let gauge = metrics::gauge!(format!("{}__resource_current_bytes", self.kind.stem()));
                gauge.increment(estimate(measured) - estimate(previous));
            });
        }
        if matches!(accuracy, Accuracy::Unavailable) {
            self.current = Resource::unavailable();
        } else {
            self.current = Resource {
                value: Some(current),
                accuracy,
                unit: "bytes",
            };
            self.high_water = Resource {
                value: Some(current.max(self.high_water.value.unwrap_or(0))),
                accuracy: if matches!(self.high_water.accuracy, Accuracy::Estimated) {
                    Accuracy::Estimated
                } else {
                    accuracy
                },
                unit: "bytes",
            };
        }
        self.cumulative = Resource {
            value: (!matches!(cumulative_accuracy, Accuracy::Unavailable)).then_some(cumulative),
            accuracy: cumulative_accuracy,
            unit: "bytes",
        };
    }

    /// Record full public progress content without affecting the relayed bytes.
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    pub fn progress(&self, content: impl FnOnce() -> Value) {
        if self.observation.full_trace {
            self.record("progress", content());
        }
    }

    /// Complete once with a bounded outcome and full public result or error.
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    pub fn finish(mut self, outcome: Outcome, result: Value) {
        self.complete(outcome.name(), result);
    }

    fn complete(&mut self, outcome: &'static str, result: Value) {
        let elapsed = self
            .observation
            .clock
            .elapsed()
            .checked_sub(self.started)
            .map(|d| d.as_secs_f64());
        let mut detail = json!({"duration_seconds":elapsed,"duration_accuracy":if elapsed.is_some(){"monotonic"}else{"unavailable"},
            "outcome":outcome,"work":{"value":if self.work_overflow {None}else{Some(if self.work_observed {self.work}else{1})},"accuracy":if self.work_overflow {"unavailable; counter overflow"}else{"exact"},"unit":if self.work_observed {"bytes"}else{"operations"},"aggregation":if self.work_observed {"own byte increments only"}else{"one invoked operation; child invocations separate"}},
            "resources":{"current":self.current,"high_water":self.high_water,"cumulative":self.cumulative,"cpu_seconds":{"value":null,"accuracy":"unavailable","unit":"seconds"},"allocation_bytes":{"value":null,"accuracy":"unavailable","unit":"bytes"}},
            "duration_aggregation":"inclusive; do not sum parent and child"});
        detail["result"] = result;
        self.record("completion", detail);
        metrics::with_local_recorder(&self.observation.recorder, || {
            if matches!(self.kind, OperationKind::Records) {
                metrics::counter!(format!("{}__completed_operations",self.kind.stem()),"outcome"=>outcome,"operation"=>self.metric_label.clone()).increment(1);
            } else {
                metrics::counter!(format!("{}__completed_operations",self.kind.stem()),"outcome"=>outcome).increment(1);
            }
            metrics::gauge!(format!("{}__active_operations", self.kind.stem())).decrement(1.0);
            metrics::histogram!(format!("{}__workload_operations", self.kind.stem())).record(1.0);
            if let Some(current) = self.current.value {
                metrics::gauge!(format!("{}__resource_current_bytes", self.kind.stem())).decrement(estimate(current));
            }
            if let Some(seconds) = elapsed {
                metrics::histogram!(format!("{}__elapsed_seconds", self.kind.stem())).record(seconds);
            }
            if self.work_observed && !self.work_overflow {
                metrics::histogram!(format!("{}__workload_bytes", self.kind.stem())).record(estimate(self.work));
            }
        });
        self.finished = true;
    }
}
impl Drop for Operation {
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    fn drop(&mut self) {
        if !self.finished {
            self.complete(if std::thread::panicking() { "unwinding" } else { "incomplete" }, Value::Null);
        }
    }
}

#[derive(Default)]
struct Fields(Map<String, Value>, usize, bool, Option<&'static str>);
impl Fields {
    fn insert(&mut self, field: &Field, value: Value, bytes: usize) {
        self.1 = self.1.saturating_add(field.name().len()).saturating_add(bytes);
        if self.1 > CAPTURE_LIMIT {
            self.2 = true;
        } else {
            self.0.insert(field.name().into(), value);
        }
    }
}
impl Visit for Fields {
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        if field.name() == "return" {
            self.3 = Some(return_outcome(value));
        }
        let mut text = Limited(Vec::new());
        if fmt::write(&mut text, format_args!("{value:?}")).is_err() {
            self.2 = true;
            return;
        }
        let length = text.0.len();
        if let Ok(text) = String::from_utf8(text.0) {
            self.insert(field, content::structured(&text), length);
        } else {
            self.2 = true;
        }
    }
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    fn record_str(&mut self, field: &Field, value: &str) {
        if value.len().saturating_add(self.1) > CAPTURE_LIMIT {
            self.2 = true;
        } else {
            self.insert(field, json!(value), value.len());
        }
    }
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    fn record_u64(&mut self, field: &Field, value: u64) {
        self.insert(field, json!(value), 20);
    }
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    fn record_i64(&mut self, field: &Field, value: i64) {
        self.insert(field, json!(value), 21);
    }
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    fn record_bool(&mut self, field: &Field, value: bool) {
        self.insert(field, json!(value), 5);
    }
}
// Stop at the first mismatch or at Err(: no result payload is retained.
fn return_outcome(value: &dyn fmt::Debug) -> &'static str {
    struct Prefix {
        matched: usize,
        stopped: bool,
    }
    impl fmt::Write for Prefix {
        fn write_str(&mut self, text: &str) -> fmt::Result {
            if self.stopped {
                return Err(fmt::Error);
            }
            for byte in text.bytes() {
                if byte != b"Err("[self.matched] {
                    self.stopped = true;
                    return Err(fmt::Error);
                }
                self.matched += 1;
                if self.matched == 4 {
                    self.stopped = true;
                    return Err(fmt::Error);
                }
            }
            Ok(())
        }
    }
    let mut prefix = Prefix {
        matched: 0,
        stopped: false,
    };
    let _bounded = fmt::write(&mut prefix, format_args!("{value:?}"));
    if prefix.matched == 4 { "error" } else { "success" }
}

// Identity and bounded outcome classification, without public payload capture.
#[derive(Default)]
struct SummaryFields(Fields);
impl Visit for SummaryFields {
    /// Justified: The delivery visitor selects accounting identity without recursively observing itself.
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        if field.name() == "return" && !self.0.0.contains_key("outcome") {
            self.0.3 = Some(return_outcome(value));
        }
    }
    /// Justified: Accounting accepts declared work without capturing public payloads.
    fn record_u64(&mut self, field: &Field, value: u64) {
        if field.name() == "work_bytes" {
            self.0.record_u64(field, value);
        }
    }
    /// Justified: Accounting retains asynchronous identity without capturing public payloads.
    fn record_bool(&mut self, field: &Field, value: bool) {
        if field.name() == "asynchronous" {
            self.0.record_bool(field, value);
        }
    }
    /// Justified: The delivery visitor selects accounting identity without recursively observing itself.
    fn record_str(&mut self, field: &Field, value: &str) {
        if matches!(field.name(), "execution_owner" | "source_item" | "operation" | "outcome") {
            self.0.record_str(field, value);
        }
    }
}
struct SpanAccount {
    fields: Fields,
    started: Duration,
    operation: Option<Operation>,
    adopted_root_id: Option<u64>,
    result: Option<Value>,
    outcome: Option<&'static str>,
    explicit_outcome: bool,
}
struct AccountingLayer(Observation, Option<tracing_subscriber::EnvFilter>);
impl<S: Subscriber + for<'a> LookupSpan<'a>> Layer<S> for AccountingLayer {
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    fn on_new_span(&self, attributes: &Attributes<'_>, id: &Id, context: Context<'_, S>) {
        let Some(_observing) = Observing::enter(&self.0) else {
            return;
        };
        if let Some(span) = context.span(id) {
            let mut fields = Fields::default();
            if self.0.full_trace {
                attributes.record(&mut fields);
            } else {
                let mut summary = SummaryFields::default();
                attributes.record(&mut summary);
                fields = summary.0;
            }
            if fields.2 {
                self.0.attempted.fetch_add(1, Ordering::Relaxed);
                self.0.loss_causes.note(&self.0.lost, 3);
                return;
            }
            let adopted_root_id = (attributes.metadata().callsite() == Identifier(&COMMAND_SCOPE_CALLSITE))
                .then(|| {
                    ROOT_HANDOFF.with(|slot| {
                        let ticket = slot.get()?;
                        (ticket.observation == Arc::as_ptr(&self.0.next_id) as usize).then(|| {
                            slot.set(None);
                            ticket.root_id
                        })
                    })
                })
                .flatten();
            let command = matches!(
                fields.0.get("source_item").and_then(Value::as_str),
                Some(
                    "run_stdout_json_command"
                        | "run_no_stdout_command"
                        | "run_no_stdout_command_async"
                        | "run_check_command"
                        | "run_document_mode"
                        | "execute"
                )
            );
            let kind = if command {
                Some(OperationKind::Command)
            } else {
                match fields.0.get("execution_owner").and_then(Value::as_str) {
                    Some("DOCUMENTS") => Some(OperationKind::Document),
                    Some("INTERCHANGE") => Some(OperationKind::Interchange),
                    Some("RECORDS") => Some(OperationKind::Records),
                    Some("HOST") => Some(OperationKind::Host),
                    Some("WALLET") => Some(OperationKind::Wallet),
                    Some("GRAPH") => Some(OperationKind::Graph),
                    Some("FIXTURES") => Some(OperationKind::Fixtures),
                    Some("EPOCH") => Some(OperationKind::Epoch),
                    Some("ACTPROFILE") => Some(OperationKind::ActProfile),
                    Some("SECRETHOME") => Some(OperationKind::SecretHome),
                    Some("DERIVATION") => Some(OperationKind::CredentialDerivation),
                    Some("GENERATOR") => Some(OperationKind::CredentialGenerator),
                    Some("CLICOMMON") if adopted_root_id.is_none() => Some(OperationKind::PublicCli),
                    Some("EXECWRAP") => Some(OperationKind::PublicExec),
                    _ => None,
                }
            };
            let parent = span.parent().and_then(|parent| {
                parent.extensions().get::<SpanAccount>().and_then(|account| {
                    account
                        .operation
                        .as_ref()
                        .map(|operation| operation.id)
                        .or(account.adopted_root_id)
                })
            });
            let operation = kind.map(|kind| self.0.operation_with_parent(kind, json!(fields.0), parent));
            span.extensions_mut().insert(SpanAccount {
                fields,
                started: if adopted_root_id.is_some() {
                    Duration::ZERO
                } else {
                    self.0.clock.elapsed()
                },
                operation,
                adopted_root_id,
                result: None,
                outcome: None,
                explicit_outcome: false,
            });
        }
    }
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    fn on_record(&self, id: &Id, values: &Record<'_>, context: Context<'_, S>) {
        let Some(_observing) = Observing::enter(&self.0) else {
            return;
        };
        if let Some(span) = context.span(id)
            && let Some(account) = span.extensions_mut().get_mut::<SpanAccount>()
            && self.0.full_trace
        {
            values.record(&mut account.fields);
        }
    }
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    fn on_event(&self, event: &tracing::Event<'_>, context: Context<'_, S>) {
        let Some(_observing) = Observing::enter(&self.0) else {
            return;
        };
        let mut fields = Fields::default();
        let diagnostic = *event.metadata().level() <= tracing::Level::WARN;
        if self.0.full_trace || diagnostic {
            event.record(&mut fields);
        } else {
            let mut summary = SummaryFields::default();
            event.record(&mut summary);
            fields = summary.0;
        }
        if let Some(span) = context.event_span(event)
            && let Some(account) = span.extensions_mut().get_mut::<SpanAccount>()
        {
            if let Some(value) = fields.0.get("return") {
                account.result = Some(value.clone());
            }
            if !account.explicit_outcome {
                account.outcome = fields.3.or(account.outcome);
            }
            let explicit = match fields.0.get("outcome").and_then(Value::as_str) {
                Some("success") => Some("success"),
                Some("refusal") => Some("refusal"),
                Some("error") => Some("error"),
                Some("cancelled") => Some("cancelled"),
                Some("unwinding") => Some("unwinding"),
                _ => None,
            };
            if let Some(outcome) = explicit {
                account.outcome = Some(outcome);
                account.explicit_outcome = true;
            }
            if let Some(bytes) = fields.0.get("work_bytes").and_then(Value::as_u64)
                && let Some(operation) = &mut account.operation
            {
                operation.work_bytes(bytes);
            }
        }
        if self.0.error_only && *event.metadata().level() != tracing::Level::ERROR {
            return;
        }
        if !self.0.full_trace && !diagnostic {
            return;
        }
        if fields.2 {
            self.0.attempted.fetch_add(1, Ordering::Relaxed);
            self.0.loss_causes.note(&self.0.lost, 3);
            return;
        }
        if self.1.as_ref().is_some_and(|filter| {
            !<tracing_subscriber::EnvFilter as Layer<S>>::enabled(filter, event.metadata(), context.clone())
        }) {
            return;
        }
        let mut spans = Vec::new();
        if let Some(scope) = context.event_scope(event) {
            for span in scope.from_root() {
                if let Some(account) = span.extensions().get::<SpanAccount>() {
                    if account.fields.2 || spans.len() == 64 {
                        self.0.attempted.fetch_add(1, Ordering::Relaxed);
                        self.0.loss_causes.note(&self.0.lost, if account.fields.2 { 3 } else { 4 });
                        return;
                    }
                    spans.push(json!({"name":span.name(),"fields":account.fields.0}));
                }
            }
        }
        self.0.emit(json!({"kind":"trace","claim_owner":"ROOT","claim_label":"rule:observe:spans","execution_owner":"CLICOMMON",
            "origin":event.metadata().target(),"name":"rule:observe:spans","origin_name":event.metadata().name(),"level":event.metadata().level().as_str(),"fields":fields.0,"spans":spans}));
    }
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    fn on_close(&self, id: Id, context: Context<'_, S>) {
        let Some(_observing) = Observing::enter(&self.0) else {
            return;
        };
        if let Some(span) = context.span(&id)
            && let Some(account) = span.extensions_mut().remove::<SpanAccount>()
        {
            if let Some(mut operation) = account.operation {
                let outcome = if std::thread::panicking() {
                    "unwinding"
                } else if let Some(outcome) = account.outcome {
                    outcome
                } else if account.result.as_ref().is_some_and(|value| value["constructor"] == "Err") {
                    "error"
                } else if account.result.is_some() {
                    "success"
                } else if account.fields.0.get("asynchronous").and_then(Value::as_bool) == Some(true) {
                    "cancelled"
                } else {
                    "incomplete"
                };
                operation.complete(outcome, account.result.unwrap_or(Value::Null));
            }
            if !self.0.full_trace {
                return;
            }
            if account.fields.2 {
                self.0.attempted.fetch_add(1, Ordering::Relaxed);
                self.0.loss_causes.note(&self.0.lost, 3);
                return;
            }
            self.0.emit(json!({"kind":"span_envelope","claim_owner":"ROOT","claim_label":"rule:observe:spans","execution_owner":"CLICOMMON",
                "name":"rule:observe:spans","origin_name":span.name(),"fields":account.fields.0,"duration_seconds":self.0.clock.elapsed().checked_sub(account.started).map(|d|d.as_secs_f64()),"outcome":"unobservable; explicit operation completion is authoritative"}));
        }
    }
}

/// Executable-owned lifetime for a bounded final metric snapshot and drain.
pub struct BootstrapGuard(Option<Observation>);
impl Drop for BootstrapGuard {
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    fn drop(&mut self) {
        if let Some(observation) = &self.0 {
            observation.summarize();
            observation.final_status();
        }
    }
}

/// Executable startup distinguishes invalid configuration from nonbinding observer availability.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BootstrapError {
    /// The command must refuse invalid observation configuration before executing work.
    #[error(transparent)]
    Configuration(#[from] EmissionConfigurationError),
    /// Observation cannot be installed; command computation may continue unchanged.
    #[error(transparent)]
    Unavailable(#[from] ObserverUnavailable),
}

/// Refused values of the executable-owned emission setting.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EmissionConfigurationError {
    /// A valid release disable request conflicts with an explicit level.
    #[error("PN_OBSERVE_DISABLE conflicts with PN_OBSERVE_LEVEL")]
    ConflictingInputs,
    /// Only one exact spelling selects quiet release.
    #[error("PN_OBSERVE_DISABLE must be 1 when present")]
    InvalidDisable,
    /// The disable input is public UTF-8 text.
    #[error("PN_OBSERVE_DISABLE must be UTF-8: 1")]
    NonUtf8Disable,
    /// A debug build always observes terminal errors.
    #[error("debug observation cannot be disabled")]
    DebugCannotDisable,
    /// Environment-owned exporter settings bypass secret-owned acquisition.
    #[error("{0} refused; use secret-owned ExportConfig")]
    ExporterEnvironment(String),
    /// Only the two declared emission modes are accepted.
    #[error("PN_OBSERVE_LEVEL must be error, default or trace")]
    UnknownLevel,
    /// Configuration is text and must not be decoded lossily.
    #[error("PN_OBSERVE_LEVEL must be UTF-8: error, default or trace")]
    NonUtf8Level,
}

/// Nonbinding failures of the observer's process-global installation or delivery worker.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ObserverUnavailable {
    /// The local SDK or export worker could not be initialized.
    #[error("{0}")]
    Exporter(String),
    /// The disabled-status writer could not start.
    #[error("observation status writer unavailable")]
    StatusWriter,
    /// The observation writer could not start.
    #[error("observation writer unavailable")]
    Writer,
    /// The process already owns an observation installation.
    #[error("observation already initialized")]
    ObservationAlreadyInitialized,
    /// A subscriber already owns the process.
    #[error("subscriber already initialized")]
    SubscriberAlreadyInitialized,
    /// A recorder already owns the process.
    #[error("metrics recorder already initialized")]
    MetricsAlreadyInitialized,
}

/// Compose one subscriber/accounting layer and one metrics recorder at executable startup.
/// Disabled observation installs nothing. Library operations never call this function.
///
/// # Errors
/// Refuses an unknown or non-UTF-8 `PN_OBSERVE_LEVEL`, an existing global installation or an unavailable writer thread by name.
/// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
/// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
pub fn bootstrap(enabled: bool, debug: bool, default_level: tracing::Level) -> Result<BootstrapGuard, BootstrapError> {
    bootstrap_inner(enabled, debug, default_level, None, Instant::now())
}

/// Compose the same subscriber and recorder with the bounded SDK export bridge.
/// The executable calls this before spawning threads; environment mutation after
/// startup is outside the admitted configuration. The transport must have passed
/// its secret-boundary review; credentials never enter SDK headers or endpoints.
///
/// # Errors
/// Returns full public initialization errors, or names forbidden environment input.
/// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
/// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
pub fn bootstrap_with_export(
    enabled: bool,
    debug: bool,
    default_level: tracing::Level,
    config: crate::observation_export::ExportConfig,
) -> Result<BootstrapGuard, BootstrapError> {
    let policy = configured_policy()?;
    let started = Instant::now();
    let bridge = if enabled && policy != EmissionPolicy::Off {
        Some(Arc::new(crate::observation_export::Bridge::new(config)?))
    } else {
        None
    };
    bootstrap_inner(enabled, debug, default_level, bridge, started)
}

fn configured_policy() -> Result<EmissionPolicy, BootstrapError> {
    if let Some(policy) = PROCESS_POLICY.get() {
        return Ok(*policy);
    }
    let disable = std::env::var_os("PN_OBSERVE_DISABLE");
    let level = std::env::var_os("PN_OBSERVE_LEVEL");
    EmissionPolicy::select(disable.as_deref(), level.as_deref(), BuildKind::compiled()).map_err(Into::into)
}

fn install_selected(
    policy: EmissionPolicy,
    initialize: impl FnOnce() -> Result<BootstrapGuard, BootstrapError>,
) -> Result<BootstrapGuard, BootstrapError> {
    if policy == EmissionPolicy::Off {
        Ok(BootstrapGuard(None))
    } else {
        initialize()
    }
}

/// Justified: Bootstrap installs the observer before any instrumented command span can exist; its unchanged body is reviewed and pinned.
fn bootstrap_inner(
    enabled: bool,
    _debug: bool,
    _default_level: tracing::Level,
    bridge: Option<Arc<crate::observation_export::Bridge>>,
    started: Instant,
) -> Result<BootstrapGuard, BootstrapError> {
    let policy = configured_policy()?;
    let selected = if enabled { policy } else { EmissionPolicy::Off };
    install_selected(selected, || {
        if GLOBAL.get().is_some() {
            return Err(ObserverUnavailable::ObservationAlreadyInitialized.into());
        }
        let evidence_capture = false;
        #[cfg(feature = "observation-test-hook")]
        let evidence_capture = evidence_capture || std::env::var_os("PN_OBSERVE_COMPLETE_EVIDENCE").is_some();
        let mut observation = if evidence_capture {
            // The finite evidence roster fits these slots and the unchanged byte bound.
            // Holding the worker until flush makes completeness independent of scheduling.
            Observation::with_delivery(
                StderrSink,
                Arc::new(SystemClock(started)),
                bridge,
                EVIDENCE_QUEUE_RECORDS,
                true,
            )
        } else {
            Observation::with_writer_bridge(StderrSink, Arc::new(SystemClock(started)), bridge)
        }
        .map_err(|_| ObserverUnavailable::Writer)?;
        observation.full_trace = policy == EmissionPolicy::Trace;
        observation.error_only = policy == EmissionPolicy::Error;
        // Legacy verbosity arguments do not silently enable payload persistence.
        tracing_subscriber::registry()
            .with(AccountingLayer(observation.clone(), None))
            .try_init()
            .map_err(|_| ObserverUnavailable::SubscriberAlreadyInitialized)?;
        metrics::set_global_recorder(observation.recorder.clone()).map_err(|_| ObserverUnavailable::MetricsAlreadyInitialized)?;
        GLOBAL
            .set(observation.clone())
            .map_err(|_| ObserverUnavailable::ObservationAlreadyInitialized)?;
        let mut operation=observation.operation(OperationKind::Bootstrap,json!({"level":match policy {EmissionPolicy::Error=>"error",EmissionPolicy::Trace=>"trace",_=>"default"},"queue_records":observation.queue_records,"record_capacity_bytes":RECORD_LIMIT}));
        operation.started = Duration::ZERO;
        operation.finish(
            Outcome::Success,
            json!({"subscriber":"accounting_layer","metrics_recorder":"json"}),
        );
        Ok(BootstrapGuard(Some(observation)))
    })
}

struct StderrSink;
impl Write for StderrSink {
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        crate::LockedStderrWriter::locked_stderr().write_all(bytes)?;
        Ok(bytes.len())
    }
    /// Justified: This observation or protected-carrier primitive executes inside the explicit operation and delivery machinery; instrumenting it recursively would make observation observe itself.
    /// Coverage exception for (´[ROOT-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests;
