//! Private operating-system acquisition and lifecycle driving for the `pn` binary.
//! (´[PEERNETWORK-amend:api:health-lifecycle]´)

use std::{
    ffi::{OsStr, OsString},
    fmt, fs,
    future::{Future, poll_fn},
    io,
    os::unix::{ffi::OsStrExt, fs::FileTypeExt, net::UnixDatagram},
    path::Path,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::Poll,
    time::{Duration, Instant},
};

use cli_common::observation::{EnvironmentSelection, EnvironmentValue};
use cli_common::{CliExit, CommandExit, ControlPlaneRecord, OriginPreparation};
use pn::lifecycle::{
    Action, Cause, CheckedBootstrap, Controller, Event, PreparationFacts, PreparationRefusal, PublicOutput, State,
};
use serde_json::{Value, json};

use crate::{Command, FixtureRequest};

#[cfg(feature = "fixture")]
use pn::lifecycle::FixtureCompletion;
#[cfg(feature = "fixture")]
use pn_host::storage::tree::ServerTree;
#[cfg(feature = "fixture")]
use pn_host::storage::tree::rebuild::{
    CompletedMemory, PreparedReplay, ReplayCause, ReplayExecution, ReplayFailure, ReplaySchedule, ReplayUsage,
};
#[cfg(feature = "fixture")]
use std::{cell::OnceCell, path::PathBuf};

#[cfg(feature = "fixture")]
pub(super) type FixtureOwner = OnceCell<PreparedReplay>;
#[cfg(not(feature = "fixture"))]
pub(super) struct FixtureOwner;

#[cfg(not(feature = "fixture"))]
impl FixtureOwner {
    pub(super) const fn new() -> Self {
        Self
    }
}

type BoundArguments = EnvironmentValue<Vec<OsString>>;
type BoundObservedArguments = EnvironmentValue<Vec<Vec<u8>>>;

#[derive(Debug)]
struct NotificationAddress {
    bytes: EnvironmentValue<Vec<u8>>,
    environment: EnvironmentSelection,
}

type NotificationMetadata = Result<(bool, bool), (io::ErrorKind, EnvironmentValue<Option<i32>>)>;

// Justified: The four Booleans mirror the four independently checked notification validity facts in the controller contract.
#[expect(clippy::struct_excessive_bools)]
struct NotificationValidity {
    present: bool,
    form_valid: bool,
    final_symlink: bool,
    is_socket: bool,
    reason: &'static str,
    error_kind: Option<io::ErrorKind>,
    os_code: EnvironmentValue<Option<i32>>,
}

impl NotificationValidity {
    fn public_detail(&self) -> Value {
        json!({
            "reason": self.reason,
            "kind": self.error_kind.map(|kind| format!("{kind:?}")),
            "os_code": self.os_code,
        })
    }
}

impl NotificationAddress {
    fn acquire(environment: EnvironmentSelection) -> Option<Self> {
        std::env::var_os("NOTIFY_SOCKET").map(|owned| Self {
            bytes: environment.value(owned.into_encoded_bytes()),
            environment,
        })
    }

    fn form_valid(&self) -> bool {
        let bytes = self.bytes.borrow_for_use();
        (1..=107).contains(&bytes.len()) && bytes.first() == Some(&b'/') && !bytes.contains(&0)
    }

    #[tracing::instrument(
        name = "rule:observe:spans",
        ret,
        fields(
            execution_owner = "NODE",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "process_adapter::NotificationAddress::metadata_validity"
        )
    )]
    fn metadata_validity(&self) -> NotificationMetadata {
        let bytes = self.bytes.borrow_for_use();
        let path = Path::new(OsStr::from_bytes(bytes));
        match fs::symlink_metadata(path) {
            Ok(metadata) => Ok((metadata.file_type().is_symlink(), metadata.file_type().is_socket())),
            Err(error) => Err((error.kind(), self.environment.value(error.raw_os_error()))),
        }
    }

    fn validity(&self) -> NotificationValidity {
        let form_valid = self.form_valid();
        let (final_symlink, is_socket, reason, error_kind, os_code) = if form_valid {
            match self.metadata_validity() {
                Ok((true, _)) => (true, false, "final_symlink", None, self.environment.value(None)),
                Ok((false, true)) => (false, true, "valid_socket", None, self.environment.value(None)),
                Ok((false, false)) => (false, false, "not_socket", None, self.environment.value(None)),
                Err((kind, code)) => (false, false, "metadata_failed", Some(kind), code),
            }
        } else {
            (false, false, "form_refused", None, self.environment.value(None))
        };
        NotificationValidity {
            present: true,
            form_valid,
            final_symlink,
            is_socket,
            reason,
            error_kind,
            os_code,
        }
    }

    fn send_once_with(
        &self,
        bytes: &[u8],
        send: impl FnOnce(&Path, &[u8]) -> io::Result<usize>,
    ) -> Result<usize, (io::ErrorKind, EnvironmentValue<Option<i32>>)> {
        let address = self.bytes.borrow_for_use();
        let path = Path::new(OsStr::from_bytes(address));
        send(path, bytes).map_err(|error| (error.kind(), self.environment.value(error.raw_os_error())))
    }

    #[tracing::instrument(
        name = "rule:observe:spans",
        ret,
        fields(
            execution_owner = "NODE",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "process_adapter::NotificationAddress::send_once"
        )
    )]
    fn send_once(
        &self,
        endpoint: EnvironmentValue<&UnixDatagram>,
        bytes: &[u8],
    ) -> Result<usize, (io::ErrorKind, EnvironmentValue<Option<i32>>)> {
        let endpoint = *endpoint.borrow_for_use();
        self.send_once_with(bytes, |path, payload| endpoint.send_to(payload, path))
    }
}

pub(super) struct Prepared<'a> {
    controller: Controller,
    clock: Instant,
    stop: Option<Arc<AtomicBool>>,
    address: Option<NotificationAddress>,
    environment: cli_common::observation::EnvironmentSelection,
    #[cfg(feature = "fixture")]
    fixture: Option<FixturePrepared<'a>>,
    #[cfg(not(feature = "fixture"))]
    lifetime: std::marker::PhantomData<&'a ()>,
}

#[cfg(feature = "fixture")]
struct FixturePrepared<'a> {
    reference: CompletedMemory<'a>,
    schedule: ReplaySchedule,
    usage: ReplayUsage,
    configuration: pn_host::Configuration,
}

#[cfg(feature = "fixture")]
struct FixtureStarted {
    tree: ServerTree,
}

#[cfg(feature = "fixture")]
fn replay_completion(failure: &ReplayFailure) -> FixtureCompletion {
    use pn_host::storage::{
        StorageError,
        tree::{AuditFailure, Error as TreeError},
    };
    match &failure.cause {
        ReplayCause::TargetNotEmpty
        | ReplayCause::Tree(TreeError::Storage(StorageError::ReadLimit))
        | ReplayCause::Audit(AuditFailure::Refused {
            error: TreeError::Storage(StorageError::ReadLimit),
            ..
        }) => FixtureCompletion::TerminalRefusal,
        _ => FixtureCompletion::RuntimeFailure,
    }
}

#[cfg(feature = "fixture")]
fn opening_completion(cause: pn_host::storage::StorageError) -> FixtureCompletion {
    use pn_host::storage::StorageError;
    if matches!(
        cause,
        StorageError::SchemaIdentity | StorageError::IndexDefinition | StorageError::Representation
    ) {
        FixtureCompletion::TerminalRefusal
    } else {
        FixtureCompletion::RuntimeFailure
    }
}

#[cfg(feature = "fixture")]
fn start_refusal(class: FixtureCompletion) -> pn::FixtureStartOutcome<FixtureStarted, ()> {
    match class {
        FixtureCompletion::TerminalRefusal => pn::FixtureStartOutcome::TerminalRefusal(()),
        FixtureCompletion::RuntimeFailure | FixtureCompletion::Complete => pn::FixtureStartOutcome::RuntimeFailure(()),
    }
}

#[cfg(feature = "fixture")]
async fn start_fixture(fixture: FixturePrepared<'_>) -> pn::FixtureStartOutcome<FixtureStarted, ()> {
    let FixturePrepared {
        reference,
        schedule,
        mut usage,
        configuration,
    } = fixture;
    let Ok(session) = pn_host::Session::connect(configuration).await else {
        return pn::FixtureStartOutcome::RuntimeFailure(());
    };
    let mut tree = match ServerTree::open(session).await {
        Ok(tree) => tree,
        Err(cause) => return start_refusal(opening_completion(cause)),
    };
    let result = pn_host::storage::tree::rebuild::replay_server(
        reference.prepared(),
        &mut tree,
        &reference,
        &mut ReplayExecution {
            schedule: &schedule,
            usage: &mut usage,
        },
    )
    .await;
    match result {
        Ok(_complete) => pn::FixtureStartOutcome::Complete(FixtureStarted { tree }),
        Err(cause) => start_refusal(replay_completion(&cause)),
    }
}

impl fmt::Debug for Prepared<'_> {
    /// Justified: This formatter reports only lifecycle state and capability presence, suppressing the monotonic origin and private address.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = formatter.debug_struct("Prepared");
        debug
            .field("controller", &self.controller.state())
            .field("clock", &"[monotonic origin]")
            .field("stop", &self.stop.is_some())
            .field("address", &self.address.is_some())
            .field("environment", &self.environment);
        #[cfg(feature = "fixture")]
        debug.field("fixture", &self.fixture.is_some());
        debug.finish()
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum AdapterFailure {
    Configuration,
    Selected(Cause),
    #[cfg(feature = "fixture")]
    Terminal(&'static str),
}

impl fmt::Display for AdapterFailure {
    /// Justified: This formatter emits a closed public cause name after the controller selects an exit; the binary entry remains the observed command root.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Configuration => formatter.write_str("Configuration"),
            #[cfg(feature = "fixture")]
            Self::Terminal(name) => formatter.write_str(name),
            Self::Selected(Cause::PreDispatchFailure { class, ceiling }) => match ceiling {
                Some(key) => write!(formatter, "{class} ceiling={key}"),
                None => write!(formatter, "{class} ceiling=null"),
            },
            Self::Selected(cause) => write!(formatter, "{}", cause_name(*cause)),
        }
    }
}

fn cause_name(cause: Cause) -> &'static str {
    match cause {
        Cause::BeforeReadyStop => "BeforeReadyStop",
        Cause::AfterReadyStop => "AfterReadyStop",
        Cause::StartupTimeout => "StartupTimeout",
        Cause::StoppingTimeout => "StoppingTimeout",
        Cause::PresentationUnknown => "PresentationUnknown",
        Cause::StartFailure(name) | Cause::EntryFailure(name) => name,
        Cause::PreDispatchFailure { class, .. } => class,
        Cause::NotificationFailed => "NotificationFailed",
        Cause::CleanupFailed => "CleanupFailed",
        Cause::TransitionRefused => "TransitionRefused",
    }
}

fn elapsed_ns(clock: Instant) -> u64 {
    u64::try_from(clock.elapsed().as_nanos()).unwrap_or(u64::MAX)
}

fn usage(reason: PreparationRefusal) -> CliExit {
    let kind = match reason {
        PreparationRefusal::Arguments => "arguments",
        PreparationRefusal::ReservedInput => "reserved_input",
        PreparationRefusal::Notification => "notification",
    };
    CliExit::new(ControlPlaneRecord::usage_error("pn", kind), CommandExit::Usage)
}

fn runtime_terminal(reason: &'static str) -> CliExit {
    CliExit::new(ControlPlaneRecord::diagnostic("pn", reason), CommandExit::Failure)
}

#[cfg(feature = "fixture")]
fn fixture_terminal(reason: &'static str) -> CliExit {
    CliExit::new(ControlPlaneRecord::diagnostic("pn", reason), CommandExit::Usage)
}

#[cfg(feature = "fixture")]
fn configuration_refusal_name(cause: pn_host::Refusal) -> &'static str {
    use pn_host::Refusal;
    match cause {
        Refusal::MissingCase => "MissingCase",
        Refusal::UnknownCase => "UnknownCase",
        Refusal::HeldCase => "HeldCase",
        Refusal::ConfigurationIo => "ConfigurationIo",
        Refusal::ConfigurationSyntax => "ConfigurationSyntax",
        Refusal::RepresentationLimit => "RepresentationLimit",
        Refusal::NumericEndpointRequired => "NumericEndpointRequired",
        Refusal::Transport => "Transport",
        Refusal::Protocol => "Protocol",
        Refusal::Server(_) => "Server",
        Refusal::Cleartext => "Cleartext",
        Refusal::Md5 => "Md5",
        Refusal::Gss => "Gss",
        Refusal::Sspi => "Sspi",
        Refusal::Kerberos => "Kerberos",
        Refusal::PrematureAuthenticationOk => "PrematureAuthenticationOk",
        Refusal::UnsupportedAuthentication => "UnsupportedAuthentication",
        Refusal::ScramFormat => "ScramFormat",
        Refusal::ScramIterations => "ScramIterations",
        Refusal::ServerNonce => "ServerNonce",
        Refusal::ServerSignature => "ServerSignature",
        Refusal::Entropy => "Entropy",
        Refusal::DriverHandoff => "DriverHandoff",
        Refusal::PrivateDiagnostic => "PrivateDiagnostic",
        Refusal::UnclassifiedParameter => "UnclassifiedParameter",
        Refusal::Cancellation => "Cancellation",
    }
}

fn checked_bootstrap(facts: &PreparationFacts<'_>, fixture: bool) -> Result<CheckedBootstrap, PreparationRefusal> {
    #[cfg(feature = "fixture")]
    if fixture {
        return CheckedBootstrap::new_fixture(facts);
    }
    let _ = fixture;
    CheckedBootstrap::new(facts)
}

#[cfg(feature = "fixture")]
fn prepare_fixture<'a>(
    name: &str,
    owner: &'a FixtureOwner,
    environment: EnvironmentSelection,
    directory: impl FnOnce() -> Option<OsString>,
) -> Result<FixturePrepared<'a>, Box<CliExit>> {
    let fixture = pn_fixtures::select(name)
        .map_err(|_| Box::new(runtime_terminal("FixtureDefective")))?
        .ok_or_else(|| Box::new(runtime_terminal("FixtureDefective")))?;
    let prepared = fixture
        .prepare()
        .map_err(|_| Box::new(runtime_terminal("FixturePreparation")))?;
    owner
        .set(prepared)
        .map_err(|_| Box::new(runtime_terminal("FixturePreparation")))?;
    let prepared = owner.get().ok_or_else(|| Box::new(runtime_terminal("FixturePreparation")))?;
    let mut usage = ReplayUsage::default();
    let reference = pn_fixtures::Fixture::replay_memory(prepared, &mut usage)
        .map_err(|_| Box::new(runtime_terminal("FixtureMemoryReplay")))?;
    let schedule = pn_fixtures::Fixture::server_schedule(prepared);

    // The pathname is host environment; the file contents pass directly to the host's protected reader.
    // (´[PEERNETWORK-cav:observe:secret-node-connection-path-form]´)
    let directory = directory()
        .filter(|value| !value.is_empty() && !value.as_bytes().contains(&0))
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| Box::new(fixture_terminal("Configuration")))?;
    let path = directory.join("pn-connection-input");
    // (´[PEERNETWORK-cav:observe:secret-node-connection-path-open]´)
    let mut file = fs::File::open(&path).map_err(|error| {
        tracing::error!(reason = "connection_input_open_failed", kind = ?error.kind(), os_code = ?environment.value(error.raw_os_error()));
        Box::new(runtime_terminal("ConfigurationIo"))
    })?;
    let configuration =
        pn_host::Configuration::acquire_with_environment(Some("host-secured"), &mut file, environment).map_err(|cause| {
            let name = configuration_refusal_name(cause);
            let exit = if matches!(
                cause,
                pn_host::Refusal::MissingCase
                    | pn_host::Refusal::UnknownCase
                    | pn_host::Refusal::HeldCase
                    | pn_host::Refusal::ConfigurationSyntax
                    | pn_host::Refusal::RepresentationLimit
                    | pn_host::Refusal::NumericEndpointRequired
            ) {
                CommandExit::Usage
            } else {
                CommandExit::Failure
            };
            Box::new(CliExit::new(ControlPlaneRecord::diagnostic("pn", name), exit))
        })?;
    Ok(FixturePrepared {
        reference,
        schedule,
        usage,
        configuration,
    })
}

fn terminal<'a>(exit: CliExit, arguments: Value) -> OriginPreparation<Prepared<'a>> {
    OriginPreparation::Terminal { exit, arguments }
}

fn no_notification() -> NotificationValidity {
    NotificationValidity {
        present: false,
        form_valid: false,
        final_symlink: false,
        is_socket: false,
        reason: "absent",
        error_kind: None,
        os_code: EnvironmentSelection::denied().value(None),
    }
}

/// Acquire only the named public inputs before handing a checked decision to the runner.
/// (´[PEERNETWORK-amend:api:health-lifecycle]´)
pub(super) fn prepare<'a>(
    command: &Command,
    arguments: &BoundObservedArguments,
    shared: &EnvironmentValue<Vec<OsString>>,
    clock: Instant,
    fixture: &FixtureRequest,
    environment: cli_common::observation::EnvironmentSelection,
    owner: &'a FixtureOwner,
) -> OriginPreparation<Prepared<'a>> {
    prepare_with(
        command,
        (arguments, shared, environment),
        clock,
        fixture,
        owner,
        (
            || acquire_actual_public_inputs(environment),
            || {
                let address = NotificationAddress::acquire(environment);
                let validity = address.as_ref().map_or_else(no_notification, NotificationAddress::validity);
                (address, validity)
            },
            |flag| signal_hook::flag::register(signal_hook::consts::SIGTERM, flag).map(|_| ()),
            || std::env::var_os("CREDENTIALS_DIRECTORY"),
        ),
    )
}

fn prepare_with<'a>(
    command: &Command,
    argument_views: (&BoundObservedArguments, &BoundArguments, EnvironmentSelection),
    clock: Instant,
    fixture: &FixtureRequest,
    owner: &'a FixtureOwner,
    access: (
        impl FnOnce() -> PublicInputs,
        impl FnOnce() -> (Option<NotificationAddress>, NotificationValidity),
        impl FnOnce(Arc<AtomicBool>) -> io::Result<()>,
        impl FnOnce() -> Option<OsString>,
    ),
) -> OriginPreparation<Prepared<'a>> {
    let (arguments, shared, environment) = argument_views;
    let (acquire_public, notification, register_stop, directory) = access;
    let mut initial_arguments = observed_command_arguments(arguments, environment);
    let mut controller = Controller::new();
    if controller.advance(Event::Prepare { at: 0 }).is_err() {
        return terminal(runtime_terminal("Configuration"), initial_arguments);
    }
    let fixture_name: Option<String> = match fixture.accepted(command) {
        #[cfg(not(feature = "fixture"))]
        super::FixtureAdmission::Unselected => None,
        #[cfg(feature = "fixture")]
        super::FixtureAdmission::Selected(name) => Some(name),
        #[cfg(feature = "fixture")]
        super::FixtureAdmission::Refused(exit) => return terminal(*exit, initial_arguments),
    };
    let stop = {
        let flag = Arc::new(AtomicBool::new(false));
        if let Err(error) = register_stop(Arc::clone(&flag)) {
            initial_arguments["failure"] = json!({
                "reason": "signal_registration_failed",
                "kind": format!("{:?}", error.kind()),
                "os_code": environment.value(error.raw_os_error()),
            });
            return terminal(runtime_terminal("Configuration"), initial_arguments);
        }
        Some(flag)
    };
    let public = acquire_public();
    let mut observed = public.observed(arguments, environment);
    let Some(argument_text) = checked_argument_text(shared) else {
        return terminal(usage(PreparationRefusal::Arguments), observed);
    };
    match command {
        Command::Start => {
            let preliminary = match public.facts(&argument_text, &no_notification()) {
                Ok(facts) => checked_bootstrap(&facts, fixture_name.is_some()),
                Err(reason) => Err(reason),
            };
            if let Err(reason) = preliminary {
                if reason != PreparationRefusal::Notification {
                    return terminal(usage(reason), observed);
                }
            } else {
                return terminal(runtime_terminal("Configuration"), observed);
            }
            let (address, validity) = notification();
            observed["notification"] = validity.public_detail();
            let facts = match public.facts(&argument_text, &validity) {
                Ok(facts) => facts,
                Err(reason) => return terminal(usage(reason), observed),
            };
            let bootstrap = match checked_bootstrap(&facts, fixture_name.is_some()) {
                Ok(bootstrap) => bootstrap,
                Err(reason) => return terminal(usage(reason), observed),
            };
            #[cfg(feature = "fixture")]
            let fixture = if let Some(name) = fixture_name {
                if public.connection_name.borrow_for_use().as_deref() != Some(b"pn-connection-input".as_slice()) {
                    return terminal(fixture_terminal("Configuration"), observed);
                }
                match prepare_fixture(&name, owner, environment, directory) {
                    Ok(fixture) => Some(fixture),
                    Err(exit) => return terminal(*exit, observed),
                }
            } else {
                None
            };
            #[cfg(not(feature = "fixture"))]
            drop((fixture_name, owner, directory));
            if controller.advance(Event::PreparedStart(bootstrap)).is_err() {
                return terminal(runtime_terminal("Configuration"), observed);
            }
            if stop.as_ref().is_some_and(|flag| flag.load(Ordering::SeqCst)) {
                let _actions = controller.advance(Event::Stop { at: elapsed_ns(clock) });
                return terminal(runtime_terminal("BeforeReadyStop"), observed);
            }
            OriginPreparation::Continue {
                context: Prepared {
                    controller,
                    clock,
                    stop,
                    address,
                    environment,
                    #[cfg(feature = "fixture")]
                    fixture,
                    #[cfg(not(feature = "fixture"))]
                    lifetime: std::marker::PhantomData,
                },
                arguments: observed,
            }
        }
    }
}

/// Justified: This bounded borrow only prepares the enclosing command's argument view and emits no record.
fn checked_argument_text(arguments: &BoundArguments) -> Option<Vec<&str>> {
    arguments.borrow_for_use().iter().map(|argument| argument.to_str()).collect()
}

fn observed_command_arguments(
    arguments: &BoundObservedArguments,
    environment: cli_common::observation::EnvironmentSelection,
) -> Value {
    json!({
        "arguments": environment.value(arguments.borrow_for_use())
    })
}

#[derive(Debug)]
struct PublicInputs {
    listen_pid: EnvironmentValue<Option<Vec<u8>>>,
    listen_fds: EnvironmentValue<Option<Vec<u8>>>,
    listen_fdnames: EnvironmentValue<Option<Vec<u8>>>,
    listen_pidfdid: EnvironmentValue<bool>,
    connection_input: EnvironmentValue<bool>,
    #[cfg(feature = "fixture")]
    connection_name: EnvironmentValue<Option<Vec<u8>>>,
}

impl PublicInputs {
    fn observed(&self, arguments: &BoundObservedArguments, environment: EnvironmentSelection) -> Value {
        json!({
            "arguments": environment.value(arguments.borrow_for_use()),
            "LISTEN_PID": self.listen_pid,
            "LISTEN_FDS": self.listen_fds,
            "LISTEN_FDNAMES": self.listen_fdnames,
            "LISTEN_PIDFDID": self.listen_pidfdid,
            "PN_CONNECTION_INPUT": self.connection_input,
        })
    }

    fn facts<'a>(
        &'a self,
        arguments: &'a [&'a str],
        notification: &NotificationValidity,
    ) -> Result<PreparationFacts<'a>, PreparationRefusal> {
        let listen_pid = self
            .listen_pid
            .borrow_for_use()
            .as_deref()
            .map(str::from_utf8)
            .transpose()
            .map_err(|_| PreparationRefusal::ReservedInput)?;
        let listen_fds = self
            .listen_fds
            .borrow_for_use()
            .as_deref()
            .map(str::from_utf8)
            .transpose()
            .map_err(|_| PreparationRefusal::ReservedInput)?;
        let listen_fdnames = self
            .listen_fdnames
            .borrow_for_use()
            .as_deref()
            .map(str::from_utf8)
            .transpose()
            .map_err(|_| PreparationRefusal::ReservedInput)?;
        Ok(PreparationFacts {
            arguments,
            listen_pid,
            listen_fds,
            listen_fdnames,
            listen_pidfdid: *self.listen_pidfdid.borrow_for_use(),
            connection_input: *self.connection_input.borrow_for_use(),
            process_id: std::process::id(),
            notification_present: notification.present,
            notification_form_valid: notification.form_valid,
            notification_final_symlink: notification.final_symlink,
            notification_is_socket: notification.is_socket,
        })
    }
}

fn render_output(output: PublicOutput) -> Value {
    match output {
        PublicOutput::Stopped { edition } => json!({"edition": edition, "outcome": "stopped"}),
    }
}

#[tracing::instrument(
    name = "rule:observe:spans",
    ret,
    fields(
        execution_owner = "NODE",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "process_adapter::classify_complete"
    )
)]
fn classify_complete(exit: u8, stdout: Option<PublicOutput>, cause: Option<Cause>) -> Result<Value, AdapterFailure> {
    if exit == 0 {
        stdout.map(render_output).ok_or(AdapterFailure::Configuration)
    } else if exit == 2 {
        #[cfg(feature = "fixture")]
        {
            Err(AdapterFailure::Terminal(cause.map_or("Configuration", cause_name)))
        }
        #[cfg(not(feature = "fixture"))]
        {
            Err(AdapterFailure::Configuration)
        }
    } else {
        Err(cause.map_or(AdapterFailure::Configuration, AdapterFailure::Selected))
    }
}

#[cfg(feature = "fixture")]
pub(super) fn run_outcome(prepared: Prepared<'_>) -> cli_common::OriginCallbackOutcome<Value, AdapterFailure> {
    match run(prepared) {
        Ok(value) => cli_common::OriginCallbackOutcome::Success(value),
        Err(AdapterFailure::Terminal(name)) => {
            cli_common::OriginCallbackOutcome::TerminalRefusal(ControlPlaneRecord::diagnostic("pn", name))
        }
        Err(error) => cli_common::OriginCallbackOutcome::RuntimeFailure(error),
    }
}

fn selected_completion(actions: Vec<Action>, controller: &mut Controller) -> Result<Value, AdapterFailure> {
    for action in actions {
        if let Action::Complete {
            exit,
            stdout,
            cause,
            retirement_diagnostics: _,
        } = action
        {
            let _finalized = controller
                .advance(Event::Finalized)
                .map_err(|_| AdapterFailure::Configuration)?;
            return classify_complete(exit, stdout, cause);
        }
    }
    Err(AdapterFailure::Configuration)
}

#[tracing::instrument(
    name = "rule:observe:spans",
    ret,
    fields(
        execution_owner = "NODE",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "process_adapter::complete_retirement"
    )
)]
fn complete_retirement(prepared: &mut Prepared<'_>, mut actions: Vec<Action>) -> Result<Value, AdapterFailure> {
    if prepared.controller.state() != State::Retiring {
        return selected_completion(actions, &mut prepared.controller);
    }
    for action in actions.drain(..) {
        match action {
            Action::ReleaseEndpoint => drop(prepared.address.take()),
            Action::ReleaseBuffers
            | Action::ReleaseContext
            | Action::ReleasePreparation
            | Action::Close
            | Action::Cancel { .. } => {}
            _ => return Err(AdapterFailure::Configuration),
        }
    }
    let completed = prepared
        .controller
        .advance(Event::Retired {
            at: elapsed_ns(prepared.clock),
            cleanup_failed: false,
        })
        .map_err(|_| AdapterFailure::Configuration)?;
    selected_completion(completed, &mut prepared.controller)
}

/// Drive the checked pure lifecycle after the runner has attempted installation.
/// (´[PEERNETWORK-amend:api:health-lifecycle]´)
#[tracing::instrument(
    name = "rule:observe:spans",
    ret,
    fields(
        execution_owner = "NODE",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "process_adapter::run"
    )
)]
pub(super) fn run(mut prepared: Prepared<'_>) -> Result<Value, AdapterFailure> {
    prepared
        .controller
        .advance(Event::Installed)
        .map_err(|_| AdapterFailure::Configuration)?;
    let actions = prepared
        .controller
        .advance(Event::Continue)
        .map_err(|_| AdapterFailure::Configuration)?;
    match actions.as_slice() {
        [Action::Complete { .. }] => selected_completion(actions, &mut prepared.controller),
        [Action::Construct] => {
            let construction = prepared
                .controller
                .construct_context()
                .map_err(|_| AdapterFailure::Configuration)?;
            match construction {
                Ok(context) => run_served(prepared, context),
                Err(error) => {
                    let actions = prepared
                        .controller
                        .advance(Event::Constructed {
                            result: Err(error),
                            at: elapsed_ns(prepared.clock),
                        })
                        .map_err(|_| AdapterFailure::Configuration)?;
                    complete_retirement(&mut prepared, actions)
                }
            }
        }
        _ => Err(AdapterFailure::Configuration),
    }
}

fn stop_latched(flag: &AtomicBool) -> bool {
    flag.load(Ordering::SeqCst)
}

fn notification_sent<E>(result: &Result<usize, E>) -> bool {
    matches!(result, Ok(7))
}

fn subscribe_and_check<S, E>(flag: &AtomicBool, subscribe: impl FnOnce() -> Result<S, E>) -> Result<(S, bool), E> {
    let stream = subscribe()?;
    Ok((stream, stop_latched(flag)))
}

fn setup_endpoint_with(
    at: u64,
    environment: cli_common::observation::EnvironmentSelection,
    create: impl FnOnce() -> io::Result<UnixDatagram>,
    mode: impl FnOnce(&UnixDatagram) -> io::Result<()>,
) -> Result<UnixDatagram, Event> {
    let endpoint = create().map_err(|error| {
        tracing::error!(reason = "endpoint_create_failed", kind = ?error.kind(), os_code = ?environment.value(error.raw_os_error()));
        Event::EndpointSetupFailed { at }
    })?;
    mode(&endpoint).map_err(|error| {
        tracing::error!(reason = "endpoint_mode_failed", kind = ?error.kind(), os_code = ?environment.value(error.raw_os_error()));
        Event::EndpointSetupFailed { at }
    })?;
    Ok(endpoint)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WaitPlan {
    poll_work: bool,
    deadline: Option<u64>,
}

#[tracing::instrument(
    name = "rule:observe:spans",
    ret,
    fields(
        execution_owner = "NODE",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "process_adapter::wait_plan"
    )
)]
fn wait_plan(state: State, active: (Option<u64>, Option<u64>, Option<u64>)) -> WaitPlan {
    match state {
        State::Starting => WaitPlan {
            poll_work: true,
            deadline: active.0,
        },
        State::Retiring => WaitPlan {
            poll_work: true,
            deadline: active.1.into_iter().chain(active.2).min(),
        },
        State::Ready => WaitPlan {
            poll_work: false,
            deadline: None,
        },
        _ => WaitPlan {
            poll_work: false,
            deadline: active.0.into_iter().chain(active.1).chain(active.2).min(),
        },
    }
}

fn deadline_reached(now: u64, deadline: Option<u64>) -> bool {
    deadline.is_some_and(|bound| now >= bound)
}

fn poll_before_bound<T>(now: u64, deadline: Option<u64>, poll: impl FnOnce() -> T) -> Option<T> {
    (!deadline_reached(now, deadline)).then(poll)
}

fn timer_at(clock: Instant, deadline: Option<u64>) -> Result<Option<Pin<Box<tokio::time::Sleep>>>, AdapterFailure> {
    deadline
        .map(|bound| {
            let absolute = clock
                .checked_add(Duration::from_nanos(bound))
                .ok_or(AdapterFailure::Configuration)?;
            Ok(Box::pin(tokio::time::sleep_until(tokio::time::Instant::from_std(absolute))))
        })
        .transpose()
}

enum Wake<T> {
    Entry(T, u64),
    PendingCheck(u64, bool),
    Signal(u64, bool),
}

struct EntryResult {
    message: Result<pn_interchange::TransportMessage, pn::EntryError>,
    #[cfg(feature = "fixture")]
    start: Option<pn::FixtureStartOutcome<FixtureStarted, ()>>,
}

struct DriveResult {
    actions: Vec<Action>,
    #[cfg(feature = "fixture")]
    active: Option<FixtureStarted>,
}

#[cfg(feature = "fixture")]
fn retain_start(
    start: pn::FixtureStartOutcome<FixtureStarted, ()>,
    end: &mut Option<pn_host::SessionEnd>,
    active: &mut Option<FixtureStarted>,
) -> FixtureCompletion {
    match start {
        pn::FixtureStartOutcome::Complete(started) => {
            end.replace(started.tree.session_end());
            active.replace(started);
            FixtureCompletion::Complete
        }
        pn::FixtureStartOutcome::TerminalRefusal(()) => FixtureCompletion::TerminalRefusal,
        pn::FixtureStartOutcome::RuntimeFailure(()) => FixtureCompletion::RuntimeFailure,
    }
}

fn ready_check_event(
    prepared: &mut Prepared<'_>,
    flag: &AtomicBool,
    #[cfg(feature = "fixture")] end: &mut Option<pn_host::SessionEnd>,
) -> Event {
    Event::ReadyChecked {
        at: elapsed_ns(prepared.clock),
        stop: stop_latched(flag),
        checked_failure: {
            #[cfg(feature = "fixture")]
            {
                end.as_mut().is_some_and(session_ended)
            }
            #[cfg(not(feature = "fixture"))]
            {
                false
            }
        },
    }
}

#[cfg(feature = "fixture")]
fn session_ended(end: &mut pn_host::SessionEnd) -> bool {
    use std::task::{Context, Waker};
    let mut wait = std::pin::pin!(end.wait());
    wait.as_mut().poll(&mut Context::from_waker(Waker::noop())).is_ready()
}

#[cfg(feature = "fixture")]
async fn ready_event(
    signal: &mut tokio::signal::unix::Signal,
    end: Option<&mut pn_host::SessionEnd>,
    flag: &AtomicBool,
    clock: Instant,
) -> Event {
    if let Some(end) = end {
        let mut ending = std::pin::pin!(end.wait());
        let mut receive = std::pin::pin!(signal.recv());
        let result = poll_fn(|cx| {
            if ending.as_mut().poll(cx).is_ready() {
                return Poll::Ready(false);
            }
            match receive.as_mut().poll(cx) {
                Poll::Ready(received) => Poll::Ready(received.is_some()),
                Poll::Pending => Poll::Pending,
            }
        })
        .await;
        if result {
            flag.store(true, Ordering::SeqCst);
            Event::Stop { at: elapsed_ns(clock) }
        } else {
            Event::RuntimeFailure { at: elapsed_ns(clock) }
        }
    } else if signal.recv().await.is_some() {
        flag.store(true, Ordering::SeqCst);
        Event::Stop { at: elapsed_ns(clock) }
    } else {
        Event::RuntimeFailure { at: elapsed_ns(clock) }
    }
}

async fn wait_entry<F>(
    mut work: Pin<&mut F>,
    signal: &mut tokio::signal::unix::Signal,
    flag: &AtomicBool,
    clock: Instant,
    deadline: Option<u64>,
) -> Result<Wake<F::Output>, AdapterFailure>
where
    F: Future,
{
    let mut receive = Box::pin(signal.recv());
    let mut timer = timer_at(clock, deadline)?;
    let mut work_was_pending = false;
    Ok(poll_fn(|cx| {
        let at = elapsed_ns(clock);
        let stop = stop_latched(flag);
        if work_was_pending && (stop || deadline_reached(at, deadline)) {
            return Poll::Ready(Wake::PendingCheck(at, stop));
        }
        if let Poll::Ready(result) = work.as_mut().poll(cx) {
            return Poll::Ready(Wake::Entry(result, at));
        }
        work_was_pending = true;
        if stop || deadline_reached(at, deadline) {
            return Poll::Ready(Wake::PendingCheck(at, stop));
        }
        if let Poll::Ready(received) = receive.as_mut().poll(cx) {
            return Poll::Ready(Wake::Signal(elapsed_ns(clock), received.is_some()));
        }
        if let Some(timer) = &mut timer
            && timer.as_mut().poll(cx).is_ready()
        {
            return Poll::Ready(Wake::PendingCheck(elapsed_ns(clock), stop_latched(flag)));
        }
        Poll::Pending
    })
    .await)
}

async fn settle_work<F>(mut work: Pin<&mut F>, clock: Instant, deadline: Option<u64>) -> Result<bool, AdapterFailure>
where
    F: Future,
{
    let Some(deadline) = deadline else { return Ok(false) };
    let mut timer = timer_at(clock, Some(deadline))?.ok_or(AdapterFailure::Configuration)?;
    Ok(poll_fn(|cx| {
        match poll_before_bound(elapsed_ns(clock), Some(deadline), || work.as_mut().poll(cx)) {
            None => return Poll::Ready(false),
            Some(Poll::Ready(_)) => return Poll::Ready(true),
            Some(Poll::Pending) => {}
        }
        if timer.as_mut().poll(cx).is_ready() {
            return Poll::Ready(false);
        }
        Poll::Pending
    })
    .await)
}

async fn drive_entry(
    prepared: &mut Prepared<'_>,
    context: &pn::ExecutionContext,
    endpoint: &UnixDatagram,
    signal: &mut tokio::signal::unix::Signal,
    flag: &AtomicBool,
    bytes: &[u8],
) -> Result<DriveResult, AdapterFailure> {
    #[cfg(feature = "fixture")]
    let fixture = prepared.fixture.take();
    let work = execute_entry(
        bytes,
        context,
        #[cfg(feature = "fixture")]
        fixture,
    );
    let mut work = std::pin::pin!(work);
    #[cfg(feature = "fixture")]
    let mut active: Option<FixtureStarted> = None;
    #[cfg(feature = "fixture")]
    let mut end: Option<pn_host::SessionEnd> = None;
    loop {
        let actions = match prepared.controller.state() {
            State::Starting => {
                let plan = wait_plan(State::Starting, prepared.controller.active_deadlines());
                if !plan.poll_work {
                    return Err(AdapterFailure::Configuration);
                }
                match wait_entry(work.as_mut(), signal, flag, prepared.clock, plan.deadline).await? {
                    Wake::Entry(result, at) => {
                        #[cfg(feature = "fixture")]
                        if let Some(start) = result.start {
                            let completion = retain_start(start, &mut end, &mut active);
                            prepared
                                .controller
                                .advance(Event::FixtureCompleted(completion))
                                .map_err(|_| AdapterFailure::Configuration)?;
                        }
                        prepared.controller.advance(Event::EntryCompleted {
                            result: result.message,
                            at,
                        })
                    }
                    Wake::PendingCheck(at, stop) => prepared.controller.advance(Event::EntryPendingCheck { at, stop }),
                    Wake::Signal(at, true) => {
                        flag.store(true, Ordering::SeqCst);
                        prepared.controller.advance(Event::EntryPendingCheck { at, stop: true })
                    }
                    Wake::Signal(at, false) => prepared.controller.advance(Event::RuntimeFailure { at }),
                }
            }
            State::ReadyCheck => {
                let event = ready_check_event(
                    prepared,
                    flag,
                    #[cfg(feature = "fixture")]
                    &mut end,
                );
                prepared.controller.advance(event)
            }
            State::Ready => {
                let at = elapsed_ns(prepared.clock);
                if stop_latched(flag) {
                    prepared.controller.advance(Event::Stop { at })
                } else {
                    #[cfg(feature = "fixture")]
                    {
                        prepared
                            .controller
                            .advance(ready_event(signal, end.as_mut(), flag, prepared.clock).await)
                    }
                    #[cfg(not(feature = "fixture"))]
                    {
                        if signal.recv().await.is_some() {
                            flag.store(true, Ordering::SeqCst);
                            prepared.controller.advance(Event::Stop {
                                at: elapsed_ns(prepared.clock),
                            })
                        } else {
                            prepared.controller.advance(Event::RuntimeFailure {
                                at: elapsed_ns(prepared.clock),
                            })
                        }
                    }
                }
            }
            _ => return Err(AdapterFailure::Configuration),
        }
        .map_err(|_| AdapterFailure::Configuration)?;
        if let Some(result) = settle_driver(
            prepared,
            endpoint,
            flag,
            work.as_mut(),
            actions,
            #[cfg(feature = "fixture")]
            (end.as_mut(), &mut active),
        )
        .await?
        {
            return Ok(result);
        }
    }
}

async fn execute_entry(
    bytes: &[u8],
    context: &pn::ExecutionContext,
    #[cfg(feature = "fixture")] fixture: Option<FixturePrepared<'_>>,
) -> EntryResult {
    #[cfg(feature = "fixture")]
    if let Some(fixture) = fixture {
        let dispatch = Box::pin(pn::execute_with_fixture_start(bytes, context, || start_fixture(fixture))).await;
        return EntryResult {
            message: dispatch.message,
            start: dispatch.start,
        };
    }
    EntryResult {
        message: pn::execute(bytes, context).await,
        #[cfg(feature = "fixture")]
        start: None,
    }
}

async fn settle_driver<W: Future<Output = EntryResult>>(
    prepared: &mut Prepared<'_>,
    endpoint: &UnixDatagram,
    flag: &AtomicBool,
    mut work: Pin<&mut W>,
    actions: Vec<Action>,
    #[cfg(feature = "fixture")] fixture_state: (Option<&mut pn_host::SessionEnd>, &mut Option<FixtureStarted>),
) -> Result<Option<DriveResult>, AdapterFailure> {
    #[cfg(feature = "fixture")]
    let (end, active) = fixture_state;
    let actions = if prepared.controller.state() == State::Notifying {
        let [Action::Notify(payload)] = actions.as_slice() else {
            return Err(AdapterFailure::Configuration);
        };
        let address = prepared.address.as_ref().ok_or(AdapterFailure::Configuration)?;
        let sent = notification_sent(&address.send_once(address.environment.value(endpoint), payload));
        prepared
            .controller
            .advance(Event::NotificationCompleted {
                sent,
                at: elapsed_ns(prepared.clock),
                stop: stop_latched(flag),
                checked_failure: {
                    #[cfg(feature = "fixture")]
                    {
                        end.is_some_and(session_ended)
                    }
                    #[cfg(not(feature = "fixture"))]
                    {
                        false
                    }
                },
            })
            .map_err(|_| AdapterFailure::Configuration)?
    } else {
        actions
    };
    if prepared.controller.state() != State::Retiring {
        return Ok(None);
    }
    let actions = if actions.iter().any(|action| matches!(action, Action::Cancel { .. })) {
        let plan = wait_plan(State::Retiring, prepared.controller.active_deadlines());
        let complete = settle_work(work.as_mut(), prepared.clock, plan.deadline).await?;
        prepared
            .controller
            .advance(Event::WorkSettled {
                at: elapsed_ns(prepared.clock),
                complete,
            })
            .map_err(|_| AdapterFailure::Configuration)?
    } else {
        actions
    };
    Ok(Some(DriveResult {
        actions,
        #[cfg(feature = "fixture")]
        active: active.take(),
    }))
}

fn fail_served(mut prepared: Prepared<'_>, context: pn::ExecutionContext, event: Event) -> Result<Value, AdapterFailure> {
    let actions = prepared
        .controller
        .advance(event)
        .map_err(|_| AdapterFailure::Configuration)?;
    drop(context);
    complete_retirement(&mut prepared, actions)
}

#[tracing::instrument(
    name = "rule:observe:spans",
    ret,
    fields(
        execution_owner = "NODE",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "process_adapter::run_served"
    )
)]
fn run_served(mut prepared: Prepared<'_>, context: pn::ExecutionContext) -> Result<Value, AdapterFailure> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build();
    let runtime = match runtime {
        Ok(runtime) => runtime,
        Err(error) => {
            tracing::error!(reason = "runtime_build_failed", kind = ?error.kind(), os_code = ?prepared.environment.value(error.raw_os_error()));
            let at = elapsed_ns(prepared.clock);
            return fail_served(prepared, context, Event::RuntimeFailure { at });
        }
    };
    let subscribed = {
        let _entered = runtime.enter();
        let flag = prepared.stop.as_ref().ok_or(AdapterFailure::Configuration)?;
        subscribe_and_check(flag, || {
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        })
    };
    let (mut signal, stop_after_subscription) = match subscribed {
        Ok(result) => result,
        Err(error) => {
            tracing::error!(reason = "signal_subscription_failed", kind = ?error.kind(), os_code = ?prepared.environment.value(error.raw_os_error()));
            let at = elapsed_ns(prepared.clock);
            return fail_served(prepared, context, Event::RuntimeFailure { at });
        }
    };
    let Some(flag) = prepared.stop.as_ref().map(Arc::clone) else {
        let at = elapsed_ns(prepared.clock);
        return fail_served(prepared, context, Event::RuntimeFailure { at });
    };
    let at = elapsed_ns(prepared.clock);
    if stop_after_subscription || stop_latched(&flag) {
        return fail_served(prepared, context, Event::Stop { at });
    }
    if deadline_reached(at, prepared.controller.active_deadlines().0) {
        return fail_served(prepared, context, Event::Constructed { result: Ok(()), at });
    }
    let endpoint = match setup_endpoint_with(
        elapsed_ns(prepared.clock),
        prepared.environment,
        UnixDatagram::unbound,
        |endpoint| endpoint.set_nonblocking(true),
    ) {
        Ok(endpoint) => endpoint,
        Err(event) => return fail_served(prepared, context, event),
    };
    let at = elapsed_ns(prepared.clock);
    if stop_latched(&flag) {
        return fail_served(prepared, context, Event::Stop { at });
    }
    let actions = prepared
        .controller
        .advance(Event::Constructed { result: Ok(()), at })
        .map_err(|_| AdapterFailure::Configuration)?;
    let [Action::Dispatch(_)] = actions.as_slice() else {
        drop(endpoint);
        drop(context);
        return complete_retirement(&mut prepared, actions);
    };
    let Some(Action::Dispatch(bytes)) = actions.into_iter().next() else {
        return Err(AdapterFailure::Configuration);
    };
    let driven = runtime.block_on(drive_entry(&mut prepared, &context, &endpoint, &mut signal, &flag, &bytes))?;
    #[cfg(feature = "fixture")]
    let mut active = driven.active;
    let mut owned_bytes = Some(bytes);
    let mut owned_context = Some(context);
    let mut owned_endpoint = Some(endpoint);
    for action in driven.actions {
        match action {
            Action::Close => {
                #[cfg(feature = "fixture")]
                drop(active.take());
            }
            Action::Cancel { .. } | Action::ReleasePreparation => {}
            Action::ReleaseBuffers => drop(owned_bytes.take()),
            Action::ReleaseContext => drop(owned_context.take()),
            Action::ReleaseEndpoint => {
                drop(owned_endpoint.take());
                drop(prepared.address.take());
            }
            _ => return Err(AdapterFailure::Configuration),
        }
    }
    let completed = prepared
        .controller
        .advance(Event::Retired {
            at: elapsed_ns(prepared.clock),
            cleanup_failed: false,
        })
        .map_err(|_| AdapterFailure::Configuration)?;
    selected_completion(completed, &mut prepared.controller)
}

#[tracing::instrument(
    name = "rule:observe:spans",
    ret,
    fields(
        execution_owner = "NODE",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "process_adapter::acquire_actual_public_inputs"
    )
)]
fn acquire_actual_public_inputs(environment: cli_common::observation::EnvironmentSelection) -> PublicInputs {
    acquire_public_inputs(environment, std::env::var_os)
}

fn acquire_public_inputs(
    environment: EnvironmentSelection,
    mut lookup: impl FnMut(&'static str) -> Option<OsString>,
) -> PublicInputs {
    let mut inputs = PublicInputs {
        listen_pid: environment.value(None),
        listen_fds: environment.value(None),
        listen_fdnames: environment.value(None),
        listen_pidfdid: environment.value(false),
        connection_input: environment.value(false),
        #[cfg(feature = "fixture")]
        connection_name: environment.value(None),
    };
    inputs.listen_pid = environment.value(lookup("LISTEN_PID").map(OsString::into_encoded_bytes));
    inputs.listen_fds = environment.value(lookup("LISTEN_FDS").map(OsString::into_encoded_bytes));
    inputs.listen_fdnames = environment.value(lookup("LISTEN_FDNAMES").map(OsString::into_encoded_bytes));
    inputs.listen_pidfdid = environment.value(lookup("LISTEN_PIDFDID").is_some());
    let advertised = lookup("PN_CONNECTION_INPUT");
    inputs.connection_input = environment.value(advertised.is_some());
    #[cfg(feature = "fixture")]
    {
        inputs.connection_name = environment.value(advertised.map(OsString::into_encoded_bytes));
    }
    inputs
}

#[cfg(test)]
pub(super) fn tested_prepare<'a>(
    command: &Command,
    argument_views: (
        &BoundObservedArguments,
        &EnvironmentValue<Vec<OsString>>,
        cli_common::observation::EnvironmentSelection,
    ),
    clock: Instant,
    fixture: &FixtureRequest,
    valid_notification: bool,
    calls: &std::cell::RefCell<Vec<&'static str>>,
    owner: &'a FixtureOwner,
) -> OriginPreparation<Prepared<'a>> {
    prepare_with(
        command,
        argument_views,
        clock,
        fixture,
        owner,
        (
            || {
                calls.borrow_mut().push("public_inputs");
                PublicInputs {
                    listen_pid: argument_views.2.value(None),
                    listen_fds: argument_views.2.value(None),
                    listen_fdnames: argument_views.2.value(None),
                    listen_pidfdid: argument_views.2.value(false),
                    connection_input: argument_views.2.value(false),
                    #[cfg(feature = "fixture")]
                    connection_name: argument_views.2.value(None),
                }
            },
            || {
                calls.borrow_mut().push("notification");
                (
                    None,
                    NotificationValidity {
                        present: true,
                        form_valid: valid_notification,
                        final_symlink: false,
                        is_socket: valid_notification,
                        reason: if valid_notification { "valid_socket" } else { "form_refused" },
                        error_kind: None,
                        os_code: argument_views.2.value(None),
                    },
                )
            },
            |_| {
                calls.borrow_mut().push("signal_registration");
                Ok(())
            },
            || None,
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::{Cell, RefCell},
        io,
    };

    #[cfg(feature = "fixture")]
    fn fixture_attempt<'a>(
        owner: &'a FixtureOwner,
        advertisement: Option<&[u8]>,
        descriptors: Option<(&[u8], &[u8], &[u8])>,
        directory: Option<OsString>,
        calls: &RefCell<Vec<&'static str>>,
    ) -> OriginPreparation<Prepared<'a>> {
        let selection = EnvironmentSelection::denied();
        let observed = selection.value(vec![b"pn".to_vec(), b"start".to_vec()]);
        let arguments = selection.value(vec![OsString::from("pn"), OsString::from("start")]);
        let fixture = FixtureRequest::Candidate("root".to_owned());
        prepare_with(
            &Command::Start,
            (&observed, &arguments, selection),
            Instant::now(),
            &fixture,
            owner,
            (
                || {
                    calls.borrow_mut().push("public");
                    PublicInputs {
                        listen_pid: selection.value(descriptors.map(|value| value.0.to_vec())),
                        listen_fds: selection.value(descriptors.map(|value| value.1.to_vec())),
                        listen_fdnames: selection.value(descriptors.map(|value| value.2.to_vec())),
                        listen_pidfdid: selection.value(false),
                        connection_input: selection.value(advertisement.is_some()),
                        connection_name: selection.value(advertisement.map(<[u8]>::to_vec)),
                    }
                },
                || {
                    calls.borrow_mut().push("notification");
                    (
                        None,
                        NotificationValidity {
                            present: true,
                            form_valid: true,
                            final_symlink: false,
                            is_socket: true,
                            reason: "valid_socket",
                            error_kind: None,
                            os_code: selection.value(None),
                        },
                    )
                },
                |_| {
                    calls.borrow_mut().push("signal");
                    Ok(())
                },
                || {
                    calls.borrow_mut().push("directory");
                    directory
                },
            ),
        )
    }

    #[cfg(feature = "fixture")]
    fn test_directory(name: &str, bytes: &[u8]) -> PathBuf {
        let directory = std::env::temp_dir().join(format!("pn-fixture-{name}-{}", std::process::id()));
        fs::create_dir_all(&directory).expect("test-owned directory");
        fs::write(directory.join("pn-connection-input"), bytes).expect("test-owned connection input");
        directory
    }

    #[cfg(feature = "fixture")]
    const TEST_CONNECTION: &[u8] = br#"{"transport":"unix","endpoint":"/socket","port":"42100","user":"person","password":"planted-password","database":"db"}"#;

    /// Claim: Only the exact public fixture advertisement with the ordinary empty descriptor grammar reaches private acquisition.
    /// ´test:unit:fixture-connection-delivery-is-closed´
    #[cfg(feature = "fixture")]
    #[test]
    fn fixture_connection_delivery_is_closed() {
        let directory = test_directory("delivery", TEST_CONNECTION);
        let pid = std::process::id().to_string().into_bytes();
        for (advertisement, descriptors, expected, private) in [
            (None, None, CommandExit::Usage, false),
            (Some(b"".as_slice()), None, CommandExit::Usage, false),
            (Some(b"other".as_slice()), None, CommandExit::Usage, false),
            (
                Some(b"pn-connection-input".as_slice()),
                Some((pid.as_slice(), b"1".as_slice(), b"store".as_slice())),
                CommandExit::Usage,
                false,
            ),
            (
                Some(b"pn-connection-input".as_slice()),
                Some((pid.as_slice(), b"0".as_slice(), b"wrong".as_slice())),
                CommandExit::Usage,
                false,
            ),
            (
                Some(b"pn-connection-input".as_slice()),
                Some((pid.as_slice(), b"0".as_slice(), b"".as_slice())),
                CommandExit::Success,
                true,
            ),
        ] {
            let calls = RefCell::new(Vec::new());
            let owner = FixtureOwner::new();
            let result = fixture_attempt(
                &owner,
                advertisement,
                descriptors,
                Some(directory.clone().into_os_string()),
                &calls,
            );
            match result {
                OriginPreparation::Terminal { exit, .. } => assert_eq!(exit.exit, expected),
                OriginPreparation::Continue { .. } => assert_eq!(expected, CommandExit::Success),
            }
            assert_eq!(calls.borrow().contains(&"directory"), private);
        }
        fs::remove_dir_all(directory).expect("remove test-owned directory");
    }

    /// Claim: A fixture input file is opened once and passed to the protected host reader; malformed content, missing path and open failure keep distinct public classes.
    /// ´test:unit:fixture-connection-acquisition-is-private´
    #[cfg(feature = "fixture")]
    #[test]
    fn fixture_connection_acquisition_is_private() {
        let valid = test_directory("private-valid", TEST_CONNECTION);
        let malformed = test_directory(
            "private-malformed",
            br#"{"transport":"unix","password":"one","password":"two"}"#,
        );
        let absent = std::env::temp_dir().join(format!("pn-fixture-absent-{}", std::process::id()));
        for (directory, expected_exit, expected_message) in [
            (Some(valid.clone()), CommandExit::Success, None),
            (Some(malformed.clone()), CommandExit::Usage, Some("ConfigurationSyntax")),
            (Some(absent), CommandExit::Failure, Some("ConfigurationIo")),
            (None, CommandExit::Usage, Some("Configuration")),
        ] {
            let calls = RefCell::new(Vec::new());
            let owner = FixtureOwner::new();
            let result = fixture_attempt(
                &owner,
                Some(b"pn-connection-input"),
                None,
                directory.map(PathBuf::into_os_string),
                &calls,
            );
            match result {
                OriginPreparation::Terminal { exit, .. } => {
                    assert_eq!(exit.exit, expected_exit);
                    assert_eq!(Some(exit.record.message.as_str()), expected_message);
                }
                OriginPreparation::Continue { context, .. } => {
                    assert_eq!(expected_exit, CommandExit::Success);
                    assert!(!format!("{context:?}").contains("planted-password"));
                }
            }
            assert_eq!(calls.borrow().iter().filter(|call| **call == "directory").count(), 1);
        }
        fs::remove_dir_all(valid).expect("remove test-owned directory");
        fs::remove_dir_all(malformed).expect("remove test-owned directory");
    }

    /// Claim: Deterministic fixture, declared-allowance, schema and identity refusals select terminal two; host-call misuse, transport, allocation, mismatch, corruption and interference failures stay runtime one.
    /// ´test:unit:fixture-start-failure-classes´
    #[cfg(feature = "fixture")]
    #[test]
    fn fixture_start_failure_classes() {
        use pn_host::storage::tree::rebuild::{Mismatch, ReplayPhase, TargetDisposition};
        use pn_host::storage::{
            StorageError,
            tree::{AuditBudget, AuditFailure, AuditUsage, Error as TreeError, MemoryTree},
        };
        let failure = |cause, phase, disposition| ReplayFailure {
            cause,
            phase,
            coordinate: None,
            disposition,
        };
        assert_eq!(
            replay_completion(&failure(
                ReplayCause::TargetNotEmpty,
                ReplayPhase::TargetOpening,
                TargetDisposition::RejectedNonempty
            )),
            FixtureCompletion::TerminalRefusal
        );
        assert_eq!(
            replay_completion(&failure(
                ReplayCause::ResourcesUnspecified,
                ReplayPhase::ExecutionStart,
                TargetDisposition::NotTouched
            )),
            FixtureCompletion::RuntimeFailure
        );
        assert_eq!(
            replay_completion(&failure(
                ReplayCause::TargetInterference,
                ReplayPhase::Installation,
                TargetDisposition::MustDiscard
            )),
            FixtureCompletion::RuntimeFailure
        );
        assert_eq!(
            (
                opening_completion(StorageError::SchemaIdentity),
                opening_completion(StorageError::CorruptHistory),
            ),
            (FixtureCompletion::TerminalRefusal, FixtureCompletion::RuntimeFailure),
        );
        assert_eq!(
            replay_completion(&failure(
                ReplayCause::Tree(TreeError::Storage(StorageError::ReadLimit)),
                ReplayPhase::Commit,
                TargetDisposition::MustDiscard,
            )),
            FixtureCompletion::TerminalRefusal,
        );
        assert_eq!(
            replay_completion(&failure(
                ReplayCause::Tree(TreeError::Storage(StorageError::Transport)),
                ReplayPhase::Commit,
                TargetDisposition::MustDiscard,
            )),
            FixtureCompletion::RuntimeFailure,
        );
        let audit = MemoryTree::default()
            .audit(
                AuditBudget {
                    page_rows: 0,
                    rows: None,
                    allocation_bytes: None,
                    retained_bytes: 65_536,
                    items: 512,
                },
                &mut AuditUsage::default(),
            )
            .expect_err("zero page rows refuse the audit");
        let allocation = match &audit {
            AuditFailure::Refused { location, .. } => AuditFailure::Allocation {
                location: location.clone(),
            },
            AuditFailure::Allocation { .. } => panic!("the page-row limit must refuse before allocation"),
        };
        assert_eq!(
            replay_completion(&failure(
                ReplayCause::Audit(audit),
                ReplayPhase::Audit,
                TargetDisposition::MustDiscard,
            )),
            FixtureCompletion::TerminalRefusal,
        );
        assert_eq!(
            replay_completion(&failure(
                ReplayCause::Audit(allocation),
                ReplayPhase::Audit,
                TargetDisposition::MustDiscard,
            )),
            FixtureCompletion::RuntimeFailure,
        );
        assert_eq!(
            replay_completion(&failure(
                ReplayCause::Mismatch(Mismatch::Inventory),
                ReplayPhase::PostcommitComparison,
                TargetDisposition::MustDiscard,
            )),
            FixtureCompletion::RuntimeFailure,
        );
    }

    #[cfg(feature = "fixture")]
    fn service_input(suffix: &str) -> (PathBuf, PathBuf) {
        use std::process::Command as ProcessCommand;
        let root = PathBuf::from(std::env::var_os("PN_HOST_TEST_ROOT").expect("manual PostgreSQL service root"));
        let bin = PathBuf::from(std::env::var_os("PN_POSTGRESQL_BIN").expect("declared PostgreSQL programs"));
        let owner_path = root.join(format!("{suffix}.json"));
        let mut owner_file = fs::File::open(&owner_path).expect("setup owner configuration");
        let owner_config = pn_host::Configuration::acquire(Some("host-secured"), &mut owner_file).expect("setup owner input");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        runtime.block_on(async {
            let mut session = pn_host::Session::connect(owner_config).await.expect("setup owner connection");
            pn_host::storage::catalogue::open(&mut session)
                .await
                .expect("setup owner opens catalogue");
        });
        let owner: Value =
            serde_json::from_slice(&fs::read(&owner_path).expect("setup input bytes")).expect("test-owned setup JSON");
        let text = |key| owner[key].as_str().expect("setup field").to_owned();
        let endpoint = Path::new(&text("endpoint")).parent().expect("socket directory").to_owned();
        let sql = format!(
            "GRANT CONNECT ON DATABASE {} TO pn_mock_runtime; GRANT USAGE ON SCHEMA public TO pn_mock_runtime; GRANT SELECT ON public.pn_store_identity TO pn_mock_runtime; GRANT SELECT, INSERT ON public.pn_versions,public.pn_closures,public.pn_admission_generations,public.pn_admission_versions,public.pn_admission_closures,public.pn_epoch_scopes,public.pn_epoch_branches,public.pn_epoch_results,public.pn_epoch_package_chunks,public.pn_epoch_references,public.pn_epoch_debits,public.pn_epoch_debit_chunks,public.pn_epoch_result_debits TO pn_mock_runtime; GRANT MAINTAIN ON public.pn_versions TO pn_mock_runtime; TRUNCATE pn_epoch_debit_chunks,pn_epoch_result_debits,pn_epoch_debits,pn_epoch_references,pn_epoch_package_chunks,pn_epoch_results,pn_epoch_branches,pn_epoch_scopes,pn_admission_versions,pn_admission_closures,pn_admission_generations,pn_versions,pn_closures",
            text("database")
        );
        let output = ProcessCommand::new(bin.join("psql"))
            .arg("-h")
            .arg(endpoint)
            .arg("-p")
            .arg(text("port"))
            .arg("-U")
            .arg(text("user"))
            .arg("-d")
            .arg(text("database"))
            .arg("-v")
            .arg("ON_ERROR_STOP=1")
            .arg("-c")
            .arg(sql)
            .env("PGPASSWORD", text("password"))
            .output()
            .expect("setup owner SQL command");
        assert!(
            output.status.success(),
            "setup owner SQL: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let mut input = owner;
        input["user"] = json!("pn_mock_runtime");
        input["password"] = json!("public-mock-role-fixture");
        let directory = root.join(format!("node-{suffix}-credentials"));
        fs::create_dir_all(&directory).expect("test-owned credential directory");
        fs::write(
            directory.join("pn-connection-input"),
            serde_json::to_vec(&input).expect("test runtime input"),
        )
        .expect("test runtime credential file");
        (root, directory)
    }

    #[cfg(feature = "fixture")]
    fn service_prepared(owner: &FixtureOwner, directory: PathBuf, notification_path: PathBuf) -> Prepared<'_> {
        let selection = EnvironmentSelection::denied();
        let observed = selection.value(vec![b"pn".to_vec(), b"start".to_vec()]);
        let arguments = selection.value(vec![OsString::from("pn"), OsString::from("start")]);
        let fixture = FixtureRequest::Candidate("root".to_owned());
        let result = prepare_with(
            &Command::Start,
            (&observed, &arguments, selection),
            Instant::now(),
            &fixture,
            owner,
            (
                || PublicInputs {
                    listen_pid: selection.value(None),
                    listen_fds: selection.value(None),
                    listen_fdnames: selection.value(None),
                    listen_pidfdid: selection.value(false),
                    connection_input: selection.value(true),
                    connection_name: selection.value(Some(b"pn-connection-input".to_vec())),
                },
                || {
                    let address = NotificationAddress {
                        bytes: selection.value(notification_path.into_os_string().into_encoded_bytes()),
                        environment: selection,
                    };
                    let validity = address.validity();
                    (Some(address), validity)
                },
                |_| Ok(()),
                || Some(directory.into_os_string()),
            ),
        );
        match result {
            OriginPreparation::Continue { context, .. } => context,
            OriginPreparation::Terminal { exit, .. } => panic!("real fixture preparation refused: {exit:?}"),
        }
    }

    #[cfg(feature = "fixture")]
    fn service_run(
        prepared: Prepared<'_>,
        notification: &UnixDatagram,
        expect_ready: bool,
    ) -> cli_common::OriginCallbackOutcome<Value, AdapterFailure> {
        if expect_ready {
            let receiver = notification.try_clone().expect("test receiver");
            let stop = std::thread::spawn(move || {
                receiver
                    .set_read_timeout(Some(Duration::from_secs(20)))
                    .expect("bounded ready wait");
                let mut bytes = [0_u8; 16];
                let count = match receiver.recv(&mut bytes) {
                    Ok(count) => count,
                    Err(error) => return Err(error),
                };
                assert_eq!(&bytes[..count], b"READY=1");
                let status = std::process::Command::new("kill")
                    .arg("-TERM")
                    .arg(std::process::id().to_string())
                    .status()
                    .expect("test stop signal");
                assert!(status.success());
                Ok(())
            });
            let outcome = run_outcome(prepared);
            let ready = stop.join().expect("ready witness");
            assert!(ready.is_ok(), "complete replay publishes ready");
            outcome
        } else {
            let outcome = run_outcome(prepared);
            notification.set_nonblocking(true).expect("test receiver mode");
            let mut bytes = [0_u8; 16];
            assert_eq!(
                notification
                    .recv(&mut bytes)
                    .expect_err("failed start never publishes ready")
                    .kind(),
                io::ErrorKind::WouldBlock
            );
            outcome
        }
    }

    /// Claim: An empty, catalogue-ready target replays the selected fixture fully before the first ready notification.
    /// ´test:unit:fixture-start-replays-empty-target´
    #[cfg(feature = "fixture")]
    #[test]
    #[ignore = "requires isolated PostgreSQL, PN_HOST_TEST_ROOT and --test-threads=1"]
    fn fixture_start_replays_empty_target() {
        let (root, directory) = service_input("storage-tree-reads");
        let socket = root.join("reads.sock");
        let notification = UnixDatagram::bind(&socket).expect("test ready sink");
        let owner = FixtureOwner::new();
        let prepared = service_prepared(&owner, directory, socket.clone());
        assert!(matches!(
            service_run(prepared, &notification, true),
            cli_common::OriginCallbackOutcome::Success(_)
        ));
        fs::remove_file(socket).expect("remove test ready sink");
        let (root, directory) = service_input("storage-tree-audit");
        let socket = root.join("audit.sock");
        let notification = UnixDatagram::bind(&socket).expect("second ready sink");
        let owner = FixtureOwner::new();
        let prepared = service_prepared(&owner, directory, socket.clone());
        assert!(matches!(
            service_run(prepared, &notification, true),
            cli_common::OriginCallbackOutcome::Success(_)
        ));
        fs::remove_file(socket).expect("remove second ready sink");
    }

    /// Claim: A completed fixture makes the passing ready neighbour, while the unchanged nonempty target refuses without a second ready notification.
    /// ´test:unit:fixture-start-failure-stays-unready´
    #[cfg(feature = "fixture")]
    #[test]
    #[ignore = "requires isolated PostgreSQL, PN_HOST_TEST_ROOT and --test-threads=1"]
    fn fixture_start_failure_stays_unready() {
        let (root, directory) = service_input("storage-tree-audit");
        let socket = root.join("nonempty.sock");
        let notification = UnixDatagram::bind(&socket).expect("test ready sink");
        let owner = FixtureOwner::new();
        let prepared = service_prepared(&owner, directory.clone(), socket.clone());
        assert!(matches!(
            service_run(prepared, &notification, true),
            cli_common::OriginCallbackOutcome::Success(_)
        ));
        let second = FixtureOwner::new();
        let prepared = service_prepared(&second, directory, socket.clone());
        assert!(matches!(
            service_run(prepared, &notification, false),
            cli_common::OriginCallbackOutcome::TerminalRefusal(record) if record.message == "StartFailed"
        ));
        fs::remove_file(socket).expect("remove test ready sink");
    }

    /// Claim: Terminating the ready fixture's owned server session wakes its wait, retires with runtime failure, and never resumes that invocation.
    /// ´test:unit:fixture-ready-session-loss´
    #[cfg(feature = "fixture")]
    #[test]
    #[ignore = "requires isolated PostgreSQL, PN_HOST_TEST_ROOT and --test-threads=1"]
    fn fixture_ready_session_loss() {
        use std::process::Command as ProcessCommand;
        let (root, directory) = service_input("storage-tree-reads");
        let socket = root.join("loss.sock");
        let notification = UnixDatagram::bind(&socket).expect("test ready sink");
        let owner = FixtureOwner::new();
        let prepared = service_prepared(&owner, directory, socket.clone());
        let receiver = notification.try_clone().expect("test receiver");
        let end_session = std::thread::spawn(move || {
            receiver
                .set_read_timeout(Some(Duration::from_secs(20)))
                .expect("bounded ready wait");
            let mut bytes = [0_u8; 16];
            let ready = receiver.recv(&mut bytes).is_ok_and(|count| &bytes[..count] == b"READY=1");
            assert!(ready, "complete replay publishes ready before loss");
            let owner: Value =
                serde_json::from_slice(&fs::read(root.join("storage-tree-reads.json")).expect("setup owner input"))
                    .expect("test-owned setup JSON");
            let field = |key| owner[key].as_str().expect("setup field").to_owned();
            let endpoint = Path::new(&field("endpoint")).parent().expect("socket directory").to_owned();
            let output = ProcessCommand::new(PathBuf::from(std::env::var_os("PN_POSTGRESQL_BIN").expect("PostgreSQL programs")).join("psql"))
                .arg("-h")
                .arg(endpoint)
                .arg("-p")
                .arg(field("port"))
                .arg("-U")
                .arg(field("user"))
                .arg("-d")
                .arg(field("database"))
                .arg("-t")
                .arg("-A")
                .arg("-v")
                .arg("ON_ERROR_STOP=1")
                .arg("-c")
                .arg("SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE usename='pn_mock_runtime' AND pid <> pg_backend_pid()")
                .env("PGPASSWORD", field("password"))
                .output()
                .expect("terminate fixture-owned runtime session");
            let terminated =
                output.status.success() && String::from_utf8_lossy(&output.stdout).lines().any(|line| line.trim() == "t");
            if !terminated {
                let status = ProcessCommand::new("kill")
                    .arg("-TERM")
                    .arg(std::process::id().to_string())
                    .status()
                    .expect("release test driver after failed termination");
                assert!(status.success());
            }
            assert!(
                terminated,
                "runtime session termination: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        });
        let (completed, bounded) = std::sync::mpsc::channel::<()>();
        let timed_out = Arc::new(AtomicBool::new(false));
        let timeout_flag = Arc::clone(&timed_out);
        let release = std::thread::spawn(move || {
            if bounded.recv_timeout(Duration::from_secs(30)).is_err() {
                timeout_flag.store(true, Ordering::SeqCst);
                let status = ProcessCommand::new("kill")
                    .arg("-TERM")
                    .arg(std::process::id().to_string())
                    .status()
                    .expect("release stalled ready wait");
                assert!(status.success());
            }
        });
        let outcome = run_outcome(prepared);
        completed.send(()).expect("tell release thread the run ended");
        release.join().expect("bounded release");
        end_session.join().expect("session-loss witness");
        assert!(!timed_out.load(Ordering::SeqCst), "store loss wakes the ready wait");
        assert!(matches!(outcome, cli_common::OriginCallbackOutcome::RuntimeFailure(_)));
        notification.set_nonblocking(true).expect("test receiver mode");
        let mut bytes = [0_u8; 16];
        assert_eq!(
            notification.recv(&mut bytes).expect_err("no resumed readiness").kind(),
            io::ErrorKind::WouldBlock
        );
        fs::remove_file(socket).expect("remove test ready sink");
    }

    /// Claim: Named public lookups inspect only descriptor advertisements and connection-input presence, without opening a credential directory.
    /// ´claim:lifecycle:adapter-preparation-order´
    /// ´test:unit:adapter-preparation-order´
    #[test]
    fn adapter_preparation_order() {
        let calls = RefCell::new(Vec::new());
        let read = acquire_public_inputs(EnvironmentSelection::denied(), |name| {
            calls.borrow_mut().push(name);
            None
        });
        assert!(read.listen_pid.borrow_for_use().is_none());
        assert!(read.listen_fds.borrow_for_use().is_none());
        assert!(read.listen_fdnames.borrow_for_use().is_none());
        assert!(!*read.listen_pidfdid.borrow_for_use());
        assert!(!*read.connection_input.borrow_for_use());
        assert_eq!(
            calls.borrow().as_slice(),
            [
                "LISTEN_PID",
                "LISTEN_FDS",
                "LISTEN_FDNAMES",
                "LISTEN_PIDFDID",
                "PN_CONNECTION_INPUT"
            ]
        );
    }

    /// Claim: A stop set on the owned atomic before subscription handoff remains visible through handoff and repeated reads without clearing or counting deliveries.
    /// ´claim:lifecycle:adapter-stop-is-latched´
    /// ´test:unit:adapter-stop-is-latched´
    #[test]
    fn adapter_stop_is_latched() {
        let flag = Arc::new(AtomicBool::new(false));
        let producer = Arc::clone(&flag);
        producer.store(true, Ordering::SeqCst);
        let (stream, observed) = subscribe_and_check(&flag, || Ok::<_, ()>("test stream")).expect("handoff");
        assert_eq!(stream, "test stream");
        assert!(observed);
        assert!(stop_latched(&flag));
        assert!(stop_latched(&producer));
    }

    /// Claim: Supplied pending and wake phases schedule only the one active absolute bound, and a ready command waits for signal without work polling or a timer.
    /// ´claim:lifecycle:adapter-wait-plan´
    /// ´test:unit:adapter-wait-plan´
    #[test]
    fn adapter_wait_plan() {
        assert_eq!(
            wait_plan(State::Starting, (Some(20), None, None)),
            WaitPlan {
                poll_work: true,
                deadline: Some(20)
            }
        );
        assert_eq!(
            wait_plan(State::Retiring, (None, Some(100), Some(30))),
            WaitPlan {
                poll_work: true,
                deadline: Some(30)
            }
        );
        assert_eq!(
            wait_plan(State::Retiring, (None, Some(100), None)),
            WaitPlan {
                poll_work: true,
                deadline: Some(100)
            }
        );
        assert_eq!(
            wait_plan(State::Ready, (None, None, None)),
            WaitPlan {
                poll_work: false,
                deadline: None
            }
        );
    }

    /// Claim: At the retained stopping or capped drain bound, supplied instants prevent another work poll before release, while an earlier instant admits exactly one poll.
    /// ´claim:lifecycle:adapter-stop-bound-precedes-wait´
    /// ´test:unit:adapter-stop-bound-precedes-wait´
    #[test]
    fn adapter_stop_bound_precedes_wait() {
        let polls = Cell::new(0);
        for deadline in [Some(30), Some(100)] {
            let result = poll_before_bound(deadline.expect("finite bound"), deadline, || polls.set(polls.get() + 1));
            assert_eq!(result, None);
        }
        assert_eq!(polls.get(), 0);
        assert_eq!(poll_before_bound(29, Some(30), || polls.set(polls.get() + 1)), Some(()));
        assert_eq!(polls.get(), 1);
    }

    /// Claim: One unbound nonblocking sender enqueues exactly READY=1 to a test-owned local receiver, and injected failed counts or errors consume one attempt without a retry.
    /// ´claim:lifecycle:adapter-ready-datagram´
    /// ´test:unit:adapter-ready-datagram´
    #[test]
    fn adapter_ready_datagram() {
        let directory = std::env::temp_dir().join(format!("pa-{}", std::process::id()));
        fs::create_dir_all(&directory).expect("test-owned socket directory");
        let path = directory.join("n");
        let receiver = UnixDatagram::bind(&path).expect("test-only receiver");
        receiver.set_nonblocking(true).expect("nonblocking receiver");
        let sender = UnixDatagram::unbound().expect("unbound sender");
        sender.set_nonblocking(true).expect("nonblocking sender");
        let address = NotificationAddress {
            bytes: EnvironmentSelection::denied().value(path.clone().into_os_string().into_encoded_bytes()),
            environment: EnvironmentSelection::denied(),
        };
        let validity = address.validity();
        assert!(validity.form_valid && validity.is_socket && !validity.final_symlink);
        assert!(notification_sent(
            &address.send_once(address.environment.value(&sender), b"READY=1")
        ));
        let mut datagram = [0_u8; 16];
        let count = receiver.recv(&mut datagram).expect("queued datagram");
        assert_eq!(&datagram[..count], b"READY=1");
        let calls = Cell::new(0);
        for outcome in [
            Ok(6),
            Err(io::Error::from(io::ErrorKind::Interrupted)),
            Err(io::Error::from(io::ErrorKind::WouldBlock)),
        ] {
            let result = address.send_once_with(b"READY=1", |_, _| {
                calls.set(calls.get() + 1);
                outcome
            });
            assert!(!notification_sent(&result));
        }
        assert_eq!(calls.get(), 3);
        let setup_calls = Cell::new(0);
        let failed_setup = setup_endpoint_with(
            7,
            cli_common::observation::EnvironmentSelection::denied(),
            || {
                setup_calls.set(setup_calls.get() + 1);
                UnixDatagram::unbound()
            },
            |_| {
                setup_calls.set(setup_calls.get() + 1);
                Err(io::Error::from(io::ErrorKind::PermissionDenied))
            },
        );
        assert!(matches!(failed_setup, Err(Event::EndpointSetupFailed { at: 7 })));
        assert_eq!(cause_name(Cause::NotificationFailed), "NotificationFailed");
        assert_eq!(setup_calls.get(), 2);
        assert_eq!(calls.get(), 3);
        drop(receiver);
        fs::remove_file(&path).expect("remove test socket");
        fs::remove_dir(&directory).expect("remove test directory");
    }

    /// Claim: Orderly stop and closed failure completions retain the decided stdout and exit classes without installing a process-global runner.
    /// ´claim:lifecycle:adapter-command-statuses´
    /// ´test:unit:adapter-command-statuses´
    #[test]
    fn adapter_command_statuses() {
        let stopped = classify_complete(
            0,
            Some(PublicOutput::Stopped {
                edition: "public".to_owned(),
            }),
            Some(Cause::AfterReadyStop),
        )
        .expect("orderly stop output");
        assert_eq!(stopped, json!({"edition":"public","outcome":"stopped"}));
        for cause in [Cause::BeforeReadyStop, Cause::StartupTimeout, Cause::NotificationFailed] {
            assert_eq!(
                classify_complete(1, None, Some(cause))
                    .expect_err("failure has no stdout")
                    .to_string(),
                cause_name(cause)
            );
        }
        assert_eq!(
            classify_complete(1, None, None)
                .expect_err("closed configuration")
                .to_string(),
            "Configuration"
        );
        assert_eq!(
            classify_complete(
                1,
                None,
                Some(Cause::PreDispatchFailure {
                    class: "Unsupported",
                    ceiling: Some("source_nesting"),
                }),
            )
            .expect_err("bounded refusal")
            .to_string(),
            "Unsupported ceiling=source_nesting"
        );
        assert_eq!(
            classify_complete(
                1,
                None,
                Some(Cause::PreDispatchFailure {
                    class: "Unsupported",
                    ceiling: None,
                }),
            )
            .expect_err("unbounded refusal")
            .to_string(),
            "Unsupported ceiling=null"
        );
    }

    /// Claim: Production public formatting retains test-written selector values and closed errors, while a private notification sentinel appears only as its role and marker in debug and error paths.
    /// ´claim:lifecycle:adapter-output-classification´
    /// ´test:unit:adapter-output-classification´
    #[test]
    fn adapter_output_classification() {
        let planted = b"/tmp/planted-notification-sentinel";
        let address = NotificationAddress {
            bytes: EnvironmentSelection::denied().value(planted.to_vec()),
            environment: EnvironmentSelection::denied(),
        };
        let debug = format!("{address:?}");
        assert!(debug.contains(cli_common::observation::ENVIRONMENT_WITHHELD));
        assert!(!debug.contains("planted-notification-sentinel"));
        let missing = address.validity();
        assert_eq!(missing.reason, "metadata_failed");
        assert_eq!(missing.error_kind, Some(io::ErrorKind::NotFound));
        assert!(missing.os_code.borrow_for_use().is_some());
        let detail = missing.public_detail().to_string();
        assert!(detail.contains("metadata_failed"));
        assert!(!detail.contains("planted-notification-sentinel"));
        let regular_file = std::env::temp_dir().join(format!("pa-meta-{}", std::process::id()));
        fs::write(&regular_file, b"fixture").expect("test-owned regular file");
        let file_address = NotificationAddress {
            bytes: EnvironmentSelection::denied().value(regular_file.clone().into_os_string().into_encoded_bytes()),
            environment: EnvironmentSelection::denied(),
        };
        let file_validity = file_address.validity();
        assert_eq!(file_validity.reason, "not_socket");
        assert_eq!(file_validity.error_kind, None);
        fs::remove_file(&regular_file).expect("remove test-owned regular file");
        let public = PublicInputs {
            listen_pid: EnvironmentSelection::denied().value(Some(b"42".to_vec())),
            listen_fds: EnvironmentSelection::denied().value(Some(b"0".to_vec())),
            listen_fdnames: EnvironmentSelection::denied().value(Some(Vec::new())),
            listen_pidfdid: EnvironmentSelection::denied().value(false),
            connection_input: EnvironmentSelection::denied().value(true),
            #[cfg(feature = "fixture")]
            connection_name: EnvironmentSelection::denied().value(Some(b"pn-connection-input".to_vec())),
        };
        let observed = public.observed(
            &EnvironmentSelection::denied().value(vec![b"pn".to_vec(), b"start".to_vec()]),
            cli_common::observation::EnvironmentSelection::denied(),
        );
        let rendered = observed.to_string();
        assert_eq!(observed["LISTEN_PID"], json!(cli_common::observation::ENVIRONMENT_WITHHELD));
        assert!(rendered.contains("PN_CONNECTION_INPUT"));
        assert!(!rendered.contains("planted-notification-sentinel"));
        assert_eq!(AdapterFailure::Configuration.to_string(), "Configuration");
        assert_eq!(
            AdapterFailure::Selected(Cause::NotificationFailed).to_string(),
            "NotificationFailed"
        );
    }
}
