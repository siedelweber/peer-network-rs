//! Database proxy transport under (´[PEERNETWORK-dec:storage:secret-shim]´).
//! Persistence remains disabled pending independent integration review.

#[cfg(test)]
#[path = "storage/admitted_tests.rs"]
mod admitted_carrier_tests;
#[cfg(test)]
#[path = "../../../ci/generated/records_operations.rs"]
mod compiled_records_operations;
#[cfg(test)]
const RECORDS_CATALOGUE: cli_common::observation::OperationCatalogue =
    cli_common::observation::OperationCatalogue::new(&compiled_records_operations::RECORDS_OPERATIONS);
mod admitted_result;
/// Explicit binary64 fragments, without publication or admission integration.
/// (´[PEERNETWORK-rule:design:binary64-evidence]´)
pub mod binary64;
/// Budgeted positions computed only from borrowed admitted packages.
/// (´[PEERNETWORK-amend:identity:result-position-recipe]´)
pub use admitted_result::position;
/// Conditional supplied-layout authority reconstruction for the development network.
#[cfg(feature = "development-network")]
pub mod authority;
/// Caller-selected, standalone successor component fragments.
/// (´[PEERNETWORK-amend:identity:paper-case-declaration]´)
pub mod boundary_components;
mod config;
#[cfg(test)]
mod credential_fixture;
mod database_observation;
/// Pure preparation of a supplied key-document opening for a witnessed act.
pub mod key_authority;
pub mod publication;
mod scram;
mod secret;
pub mod storage;
mod storage_payload;
mod wire;

use cli_common::observation::EnvironmentSelection;
use config::CancellationEndpoint;
pub use config::Configuration;
use database_observation::{Direction, FailureKind, Place, environment, exchange_bytes, join, lent, map_lent};

use secret::Buffer;
use std::{
    fmt,
    sync::{Arc, Mutex},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::watch;

// A bridge owns its forwarding task even when the bridge future is cancelled.
struct ForwardingTask(tokio::task::JoinHandle<Result<(), Refusal>>);
impl Drop for ForwardingTask {
    /// Justified: Protocol and secret-carrier trait plumbing inherits the enclosing host operation; re-observation would duplicate content or format secret state.
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum EndState {
    Live,
    Ended(Option<Refusal>),
}

// Publishing in Drop also covers cancellation of a spawned task. The first
// ending wins, so a later driver end cannot erase the relay's bounded cause.
struct TaskEnd {
    sender: watch::Sender<EndState>,
    cause: Option<Refusal>,
    refusal: Arc<Mutex<Option<Refusal>>>,
}

impl TaskEnd {
    fn new(sender: watch::Sender<EndState>, refusal: Arc<Mutex<Option<Refusal>>>) -> Self {
        Self {
            sender,
            cause: None,
            refusal,
        }
    }
}

impl Drop for TaskEnd {
    /// Justified: Task-end publication inherits the connecting session's owned task lifetime; a separate drop span would report teardown outside its owner.
    fn drop(&mut self) {
        let cause = self
            .cause
            .or_else(|| *self.refusal.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        self.sender.send_if_modified(|state| {
            if *state == EndState::Live {
                *state = EndState::Ended(cause);
                true
            } else {
                false
            }
        });
    }
}

/// An owned observation of the first end of a host store session.
///
/// A handle may outlive its `ServerTree`; dropping the tree closes its session
/// and wakes a waiter with only a cause the relay had already recorded.
/// Registration after an end and repeated waits retain the first result.
/// Waiting or dropping this handle neither queries nor cancels the session.
/// A dropped wait records cancellation; a later wait can observe the retained end.
/// Only transport-reported loss is observable; no keepalive or probe is used.
/// (´[PEERNETWORK-amend:storage:relay-termination]´)
#[derive(Clone, Debug)]
pub struct SessionEnd {
    receiver: watch::Receiver<EndState>,
}

impl SessionEnd {
    /// Wait for session termination and return its bounded relay cause, if any.
    /// An ordinary refused read whose session remains live does not wake this wait.
    /// An end may have no cause if neither task has observed a relay refusal yet.
    /// On a multi-thread runtime, cancelling a session task may carry the
    /// transport refusal the relay records as the driver's stream closes.
    #[tracing::instrument(
        name = "sig:design:storage",
        fields(
            execution_owner = "HOST",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:storage",
            source_item = "SessionEnd::wait",
            asynchronous = true
        ),
        ret
    )]
    pub async fn wait(&mut self) -> Option<Refusal> {
        loop {
            if let EndState::Ended(cause) = *self.receiver.borrow_and_update() {
                break cause;
            }
            if self.receiver.changed().await.is_err() {
                break None;
            }
        }
    }
}

/// A server answer contains only a form and a closed cause, with no diagnostic content.
/// (´def:host:server-error´)
/// Failed means the failing transaction's changes were not committed; it excludes non-transactional effects and earlier statements of one simple-query string committed before the failing statement.
/// Uncertain requires an equality-checked operation before repetition. The translator is implemented; the store mapping remains designed work.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServerError {
    /// The server reported that the failing transaction's changes were not committed.
    Failed(Cause),
    /// The request may have taken effect.
    Uncertain(Cause),
}

/// Closed meanings of server failures under (´def:host:server-error´).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cause {
    /// A rule declared on the store (no duplicate, every reference present, every value within its declared check, no required value missing) refused a change.
    ConstraintViolation,
    /// The request collided with other sessions' work at the same moment (a serialization failure or a deadlock).
    Conflict,
    /// A cancellation, or a time limit set on the server for a statement, a lock wait, an idle session or a transaction, stopped it.
    Cancelled,
    /// An administrator ended the session, shut the server down, or dropped the database.
    Terminated,
    /// The server is starting, stopping or recovering from a crash, or the connection to it failed.
    Unavailable,
    /// The server ran out of disk space, memory or connections, or hit a configured limit.
    Resources,
    /// The server is a standby, or set to accept only reads.
    ReadOnly,
    /// The server refused the login: wrong password, or its access rules do not admit the role from this host.
    LoginRejected,
    /// The role lacks a privilege the request needs.
    PermissionDenied,
    /// A database, schema or role the configuration names is missing, or the server is not in the state the request needs.
    Misconfigured,
    /// The server refused the host's own statement or a value it carried (a syntax, type, object, state or value error).
    StatementRejected,
    /// The server reported an internal or system failure, such as a disk read or write error.
    ServerFault,
    /// The server found the stored data or an index physically damaged.
    StorageDamaged,
    /// The server reported something this host does not know; every documented error class is mapped, while non-error classes 00, 01 and 02 also take this cause.
    Unrecognized,
}

/// When repeating can help under (´def:host:server-error´), not permission to repeat an uncertain operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Retry {
    /// Repeating the whole transaction can succeed at once.
    Immediately,
    /// A wait may allow the condition to pass.
    AfterWait,
    /// A configuration, input, implementation or data change is needed.
    AfterChange,
}

/// The owner of a condition under (´def:host:server-error´).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Concern {
    /// Retained data or the validation that admitted it.
    StoredData,
    /// The host's implementation.
    Host,
    /// Concurrent sessions.
    OtherSessions,
    /// The server operator.
    Operator,
    /// Deployment configuration.
    Deployment,
    /// Resources available to the server.
    ServerResources,
    /// The server itself.
    Server,
    /// No recognized owner.
    Unknown,
}

impl ServerError {
    /// Return the closed cause under (´def:host:server-error´).
    #[must_use]
    pub fn cause(self) -> Cause {
        let operation = cli_common::observation::scope("HOST", "sig:design:storage", "ServerError::cause", &self);
        let result = match self {
            Self::Failed(cause) | Self::Uncertain(cause) => cause,
        };
        operation.finish(&result);
        result
    }

    /// Whether the failing transaction's changes were not committed, under (´def:host:server-error´).
    #[must_use]
    pub fn took_no_effect(self) -> bool {
        let operation = cli_common::observation::scope("HOST", "sig:design:storage", "ServerError::took_no_effect", &self);
        let result = matches!(self, Self::Failed(_));
        operation.finish(&result);
        result
    }

    /// When repeating can help under (´def:host:server-error´); uncertainty still requires equality-checked repetition.
    #[must_use]
    pub fn retry(self) -> Retry {
        let operation = cli_common::observation::scope("HOST", "sig:design:storage", "ServerError::retry", &self);
        let cause = match self {
            Self::Failed(cause) | Self::Uncertain(cause) => cause,
        };
        let result = match cause {
            Cause::Conflict => Retry::Immediately,
            Cause::Cancelled | Cause::Terminated | Cause::Unavailable | Cause::Resources | Cause::ServerFault => Retry::AfterWait,
            Cause::ConstraintViolation
            | Cause::ReadOnly
            | Cause::LoginRejected
            | Cause::PermissionDenied
            | Cause::Misconfigured
            | Cause::StatementRejected
            | Cause::StorageDamaged
            | Cause::Unrecognized => Retry::AfterChange,
        };
        operation.finish(&result);
        result
    }

    /// The concern owner under (´def:host:server-error´).
    #[must_use]
    pub fn concern(self) -> Concern {
        let operation = cli_common::observation::scope("HOST", "sig:design:storage", "ServerError::concern", &self);
        let cause = match self {
            Self::Failed(cause) | Self::Uncertain(cause) => cause,
        };
        let result = match cause {
            Cause::ConstraintViolation | Cause::StorageDamaged => Concern::StoredData,
            Cause::Conflict => Concern::OtherSessions,
            Cause::Cancelled | Cause::Terminated => Concern::Operator,
            Cause::Unavailable | Cause::ServerFault => Concern::Server,
            Cause::Resources => Concern::ServerResources,
            Cause::ReadOnly | Cause::LoginRejected | Cause::PermissionDenied | Cause::Misconfigured => Concern::Deployment,
            Cause::StatementRejected => Concern::Host,
            Cause::Unrecognized => Concern::Unknown,
        };
        operation.finish(&result);
        result
    }
}

impl fmt::Display for ServerError {
    /// Justified: Protocol and secret-carrier trait plumbing inherits the enclosing host operation; re-observation would duplicate content or format secret state.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (form, cause) = match self {
            Self::Failed(cause) => (
                "The request failed; the failing transaction's changes were not committed.",
                cause,
            ),
            Self::Uncertain(cause) => (
                "The request may have taken effect: the server ended the session or did not report the outcome.",
                cause,
            ),
        };
        let sentence = match cause {
            Cause::ConstraintViolation => {
                "A constraint declared on the store refused the change; the stored data or the host's own validation is in question."
            }
            Cause::Conflict => {
                "It conflicted with another session's concurrent work; repeating the whole transaction can succeed."
            }
            Cause::Cancelled => "A cancellation or a time limit configured on the server stopped it.",
            Cause::Terminated => "An administrator ended the session or is shutting the server down.",
            Cause::Unavailable => "The server is starting, stopping or recovering from a failure, or its connection failed.",
            Cause::Resources => "The server ran short of a resource such as disk space, memory or connections.",
            Cause::ReadOnly => "The server accepts only reads: it is a standby or set read-only.",
            Cause::LoginRejected => "The server did not admit the login under its credentials or access rules.",
            Cause::PermissionDenied => "The role lacks a privilege the request needs.",
            Cause::Misconfigured => {
                "The server is not set up as the host's configuration declares: a database, schema, role or state it needs is missing or not ready."
            }
            Cause::StatementRejected => {
                "The server rejected the host's statement or a value it carried; the host's statements are fixed, so this is a defect of the host or a change to the store's schema made outside it."
            }
            Cause::ServerFault => "The server reported an internal or system failure, such as an input or output error.",
            Cause::StorageDamaged => "The server found its stored data or an index damaged.",
            Cause::Unrecognized => "The server reported a condition this host does not recognize.",
        };
        write!(f, "{form} {sentence} The server's own log holds the detail.")
    }
}

/// Bounded refusal causes contain no service-supplied strings or source errors.
/// (´def:host:refusal´)
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Refusal {
    /// No public store-link case was declared.
    MissingCase,
    /// The public case vocabulary does not contain this declaration.
    UnknownCase,
    /// Guarded transport remains held.
    HeldCase,
    /// Connection-input acquisition failed.
    ConfigurationIo,
    /// The connection-only JSON did not satisfy its schema.
    ConfigurationSyntax,
    /// A fixed protocol representation bound was exceeded.
    RepresentationLimit,
    /// This first route accepts only numeric TCP endpoints.
    NumericEndpointRequired,
    /// Transport failure; the operating-system error is not retained.
    Transport,
    /// Invalid framing or message order.
    Protocol,
    /// The server answered with a closed value translated by the database proxy.
    /// During login before proof verification, the value is the configured peer's claim, not an authenticated server's fact.
    Server(ServerError),
    /// Cleartext password requests are forbidden.
    Cleartext,
    /// MD5 authentication is forbidden.
    Md5,
    /// GSS authentication is forbidden.
    Gss,
    /// SSPI authentication is forbidden.
    Sspi,
    /// Kerberos authentication is forbidden.
    Kerberos,
    /// `AuthenticationOk` preceded a verified SCRAM server signature.
    PrematureAuthenticationOk,
    /// No supported authentication mechanism was offered.
    UnsupportedAuthentication,
    /// Invalid SCRAM attribute encoding.
    ScramFormat,
    /// The declared iteration count is outside the reviewed security and work bounds.
    ScramIterations,
    /// The server did not extend the client nonce.
    ServerNonce,
    /// The server proof does not authenticate the transcript.
    ServerSignature,
    /// The operating system could not supply a fresh nonce.
    Entropy,
    /// The public placeholder driver handoff failed.
    DriverHandoff,
    /// A diagnostic or diagnostic-ownership failure terminates the driver stream.
    PrivateDiagnostic,
    /// A server parameter is outside the declared public configuration.
    UnclassifiedParameter,
    /// Cancellation lacks an authenticated backend capability.
    Cancellation,
}

/// Emit the single normal-return completion consumed by the common operation account.
/// The explicit outcome preserves the distinction between a required refusal and a failure.
/// (´[PEERNETWORK-conv:observe:names]´), (´[PEERNETWORK-rule:observe:spans]´),
/// (´[PEERNETWORK-amend:observe:refusal-outcomes]´)
pub(crate) fn record_completion<T: fmt::Debug>(
    operation: &'static str,
    result: &Result<T, Refusal>,
    error_outcome: fn(Refusal) -> &'static str,
    warning: Option<&'static str>,
    store_link_case: Option<&'static str>,
) {
    match result {
        Ok(_) => {
            if let Some(store_link_case) = store_link_case {
                tracing::info!(
                    name: "sig:design:storage",
                    execution_owner = "HOST", claim_owner = "PEERNETWORK", claim_label = "sig:design:storage",
                    operation, event_kind = "completion", outcome = "success", store_link_case,
                    "return" = ?result
                );
            } else {
                tracing::info!(
                    name: "sig:design:storage",
                    execution_owner = "HOST", claim_owner = "PEERNETWORK", claim_label = "sig:design:storage",
                    operation, event_kind = "completion", outcome = "success", "return" = ?result
                );
            }
        }
        Err(cause) => {
            if let Some(warning) = warning {
                tracing::warn!(
                    name: "sig:design:storage",
                    execution_owner = "HOST", claim_owner = "PEERNETWORK", claim_label = "sig:design:storage",
                    operation, event_kind = "completion", outcome = error_outcome(*cause),
                    "return" = ?result, "{warning}"
                );
            } else {
                tracing::warn!(
                    name: "sig:design:storage",
                    execution_owner = "HOST", claim_owner = "PEERNETWORK", claim_label = "sig:design:storage",
                    operation, event_kind = "completion", outcome = error_outcome(*cause),
                    "return" = ?result
                );
            }
        }
    }
}

fn connect_outcome(cause: Refusal) -> &'static str {
    if matches!(cause, Refusal::Transport | Refusal::Entropy) {
        "error"
    } else {
        "refusal"
    }
}
impl Refusal {
    fn authentication(code: u32) -> Self {
        match code {
            0 => Self::PrematureAuthenticationOk,
            2 => Self::Kerberos,
            3 => Self::Cleartext,
            5 => Self::Md5,
            7 | 8 => Self::Gss,
            9 => Self::Sspi,
            _ => Self::UnsupportedAuthentication,
        }
    }
}
impl fmt::Display for Refusal {
    /// Justified: Protocol and secret-carrier trait plumbing inherits the enclosing host operation; re-observation would duplicate content or format secret state.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "store link refused: {self:?}")
    }
}
impl std::error::Error for Refusal {}

/// A proxy-retained decoded server diagnostic with ordinary Debug and no string or serialization accessor.
/// (´def:host:private-server-diagnostic´)
pub struct PrivateDiagnostic(Vec<u8>);
impl fmt::Debug for PrivateDiagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("PrivateDiagnostic").field(&self.0).finish()
    }
}

/// An authenticated database connection owned by the closed storage vocabulary.
/// (´def:host:session´)
/// Only the storage module may select statements; no public method yields a raw client.
/// ```compile_fail
/// fn raw(session: &pn_host::Session) { let _ = session.client(); }
/// ```
/// Diagnostic handling preserves the driver's continuation and refusal behavior.
pub struct Session {
    client: storage::StatementClient,
    endpoint: CancellationEndpoint,
    backend_key: Arc<Mutex<Option<Buffer>>>,
    diagnostics: Arc<Mutex<Vec<PrivateDiagnostic>>>,
    last_refusal: Arc<Mutex<Option<Refusal>>>,
    server_error: Arc<Mutex<Option<ServerError>>>,
    store_requests: storage::RequestState,
    tasks: Vec<tokio::task::JoinHandle<()>>,
    end: watch::Sender<EndState>,
}
impl fmt::Debug for Session {
    /// Justified: Protocol and secret-carrier trait plumbing inherits the enclosing host operation; re-observation would duplicate content or format secret state.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session")
            .field("client", &self.client)
            .field("connected", &!self.client.is_closed())
            .field("endpoint", &self.endpoint)
            .field("backend_key", &self.backend_key)
            .field(
                "diagnostic_count",
                &self
                    .diagnostics
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .len(),
            )
            .field("last_refusal", &self.last_refusal)
            .field("server_error", &self.server_error)
            .field("store_requests", &self.store_requests)
            .field("tasks", &self.tasks)
            .field("end", &self.end)
            .finish()
    }
}
impl Drop for Session {
    /// Justified: Protocol and secret-carrier trait plumbing inherits the enclosing host operation; re-observation would duplicate content or format secret state.
    fn drop(&mut self) {
        let cause = *self.last_refusal.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.end.send_if_modified(|state| {
            if *state == EndState::Live {
                *state = EndState::Ended(cause);
                true
            } else {
                false
            }
        });
        let _unconsumed = self.take_server_error();
        for task in &self.tasks {
            task.abort();
        }
    }
}

impl Session {
    /// Authenticate the real service before constructing a public driver session.
    /// (´sig:host:connect´)
    /// # Errors
    /// Returns only bounded causes; authentication and transport errors retain no
    /// printable private context. Guarded transport is not implemented.
    #[tracing::instrument(
        name = "sig:design:storage",
        fields(
            execution_owner = "HOST",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:storage",
            source_item = "Session::connect",
            asynchronous = true
        )
    )]
    pub async fn connect(config: Configuration) -> Result<Self, Refusal> {
        let result = async {
            let selection = config.selection();
            let mut socket = wire::Socket::open(&config).await?;
            scram::login(&mut socket, &config).await?;
            let endpoint = config.into_cancellation_endpoint();
            let key = Arc::new(Mutex::new(None));
            let diagnostics = Arc::new(Mutex::new(Vec::new()));
            let last_refusal = Arc::new(Mutex::new(None));
            let (end, _first_waiter) = watch::channel(EndState::Live);
            let server_error = Arc::new(Mutex::new(None));
            let mut startup = Vec::new();
            loop {
                let frame = wire::read(&mut socket, selection).await?;
                database_observation::inbound(selection, "server_exchange", &frame);
                if let wire::Inbound::Exchange(exchange) = &frame {
                    if exchange.kind == b'E' {
                        return Err(Refusal::Server(crate::server_error(exchange)));
                    }
                    if exchange.kind == b'Z' {
                        if exchange.payload != b"I" {
                            return Err(Refusal::Protocol);
                        }
                        break;
                    }
                }
                if let Some(frame) = filter(frame, &key, &diagnostics, &server_error, selection)? {
                    startup.push(frame);
                }
            }
            let ownership = Place::ConnectionKeyOwnership;
            let map_ownership = map_lent(ownership, |_| FailureKind::Ownership, Refusal::Cancellation);
            if key.lock().map_err(map_ownership)?.is_none() {
                return Err(Refusal::Cancellation);
            }
            let (driver, shim) = tokio::io::duplex(65_536);
            let bridge_end = end.clone();
            let bridge_state = Relay {
                shim,
                socket,
                startup,
                key: Arc::clone(&key),
                diagnostics: Arc::clone(&diagnostics),
                refusal: Arc::clone(&last_refusal),
                server_error: Arc::clone(&server_error),
                selection,
            };
            let bridge = tokio::spawn(async move {
                let mut task_end = TaskEnd::new(bridge_end, Arc::clone(&bridge_state.refusal));
                task_end.cause = relay(bridge_state).await.err();
            });
            let mut placeholder = tokio_postgres::Config::new();
            placeholder
                .user("pn_public_placeholder")
                .dbname("pn_public_placeholder")
                .ssl_mode(tokio_postgres::config::SslMode::Disable)
                .channel_binding(tokio_postgres::config::ChannelBinding::Disable);
            let Ok((client, connection)) = placeholder
                .connect_raw(driver, tokio_postgres::NoTls)
                .await
                .inspect_err(|error| environment(selection, Place::DriverHandoff, FailureKind::Driver, error))
            else {
                bridge.abort();
                return Err(Refusal::DriverHandoff);
            };
            let driver_end = end.clone();
            let driver_refusal = Arc::clone(&last_refusal);
            let connection = tokio::spawn(async move {
                let _task_end = TaskEnd::new(driver_end, driver_refusal);
                let _result = connection
                    .await
                    .inspect_err(|error| environment(selection, Place::DriverConnection, FailureKind::Driver, error));
            });
            Ok(Self {
                client: storage::StatementClient::new(client),
                endpoint,
                backend_key: key,
                diagnostics,
                last_refusal,
                store_requests: storage::RequestState::new(server_error.clone(), selection),
                server_error,
                tasks: vec![bridge, connection],
                end,
            })
        }
        .await;
        record_completion("session_connect", &result, connect_outcome, None, None);
        result
    }

    /// Take and clear the first server answer since the preceding take.
    /// (´sig:host:take-server-error´)
    /// The storage request owner consumes answers; teardown discards an unconsumed answer.
    pub(crate) fn take_server_error(&self) -> Option<ServerError> {
        let operation = cli_common::observation::scope("HOST", "sig:design:storage", "Session::take_server_error", &self);
        let result = self
            .server_error
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        operation.finish(&result);
        result
    }

    /// Borrow the placeholder-only upstream client for public statement evidence.
    /// (´sig:host:public-client´)
    #[must_use]
    #[cfg(test)]
    pub(crate) fn client(&self) -> &tokio_postgres::Client {
        let operation = cli_common::observation::scope("HOST", "sig:design:storage", "Session::client", &self);
        let result = self.client.fixture();
        operation.finish(&"public placeholder client");
        result
    }
    /// Cancel through the real secret-owned capability on a new shim transport.
    /// (´sig:host:cancel´)
    /// # Errors
    /// Refuses an unavailable cancellation capability or failed transport.
    #[tracing::instrument(
        name = "sig:design:storage",
        fields(
            execution_owner = "HOST",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:storage",
            source_item = "Session::cancel",
            asynchronous = true
        )
    )]
    pub async fn cancel(&self) -> Result<(), Refusal> {
        let result = self.cancel_inner().await;
        record_completion(
            "session_cancel",
            &result,
            |_| "error",
            Some("store cancellation failed"),
            None,
        );
        result
    }
    // Caveat: The real BackendKeyData capability is lent to the protected cancellation packet append until copying returns; the capability is retained only in protected custody.
    // (´[PEERNETWORK-cav:observe:secret-host-lib-cancel-inner-buffer-1]´)
    // Justified: Each labelled borrow below serves only its stated consumer until its stated endpoint; those byte-oriented APIs cannot accept the carrier.
    #[allow(clippy::disallowed_methods)]
    async fn cancel_inner(&self) -> Result<(), Refusal> {
        let mut packet = Buffer::new();
        packet.append(&16_u32.to_be_bytes())?;
        packet.append(&80_877_102_u32.to_be_bytes())?;
        {
            let capability = self.backend_key.lock().map_err(|_| {
                lent(Place::CancellationKeyOwnership, FailureKind::Ownership);
                Refusal::Cancellation
            })?;
            packet.append(capability.as_ref().ok_or(Refusal::Cancellation)?.expose_bytes(/* (´[PEERNETWORK-cav:observe:secret-host-lib-cancel-inner-buffer-1]´) */))?;
        }
        let mut socket = wire::Socket::open_cancellation(&self.endpoint).await?;
        write_cancellation(&mut socket, &packet, self.endpoint.selection()).await
    }
    /// Take proxy-retained decoded service diagnostics through their retained capability.
    /// (´sig:host:private-diagnostics´)
    /// # Errors
    /// Refuses poisoned diagnostic ownership instead of formatting its contents.
    pub fn private_diagnostics(&self) -> Result<Vec<PrivateDiagnostic>, Refusal> {
        let operation = cli_common::observation::scope("HOST", "sig:design:storage", "Session::private_diagnostics", &self);
        let result = self
            .diagnostics
            .lock()
            .map(|mut values| std::mem::take(&mut *values))
            .map_err(|error| {
                environment(
                    self.endpoint.selection(),
                    Place::SessionDiagnosticOwnership,
                    FailureKind::Ownership,
                    &error,
                );
                Refusal::PrivateDiagnostic
            });
        operation.finish(&result.as_ref().map(Vec::len));
        result
    }

    /// Read the last bounded relay refusal without exposing a driver diagnostic.
    /// (´sig:host:last-refusal´)
    #[must_use]
    pub fn last_refusal(&self) -> Option<Refusal> {
        let operation = cli_common::observation::scope("HOST", "sig:design:storage", "Session::last_refusal", &self);
        let result = *self.last_refusal.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        operation.finish(&result);
        result
    }

    pub(crate) fn end_observer(&self) -> SessionEnd {
        SessionEnd {
            receiver: self.end.subscribe(),
        }
    }
}

// Caveat: The complete protected cancellation packet is lent to the cancellation socket write until write_all returns or is dropped with its work ended; the transport requires bytes.
// (´[PEERNETWORK-cav:observe:secret-host-lib-cancel-inner-buffer-2]´)
// Justified: This byte-oriented transport cannot accept the protected packet carrier.
#[allow(clippy::disallowed_methods)]
async fn write_cancellation(
    stream: &mut (impl tokio::io::AsyncWrite + Unpin),
    packet: &Buffer,
    selection: cli_common::observation::EnvironmentSelection,
) -> Result<(), Refusal> {
    database_observation::cancel_request();
    stream
        .write_all(packet.expose_bytes(/* (´[PEERNETWORK-cav:observe:secret-host-lib-cancel-inner-buffer-2]´) */))
        .await
        .map_err(|error| {
            lent(Place::CancellationWrite, FailureKind::Io(error.kind()));
            Refusal::Transport
        })?;
    stream.shutdown().await.map_err(|error| {
        environment(selection, Place::CancellationShutdown, FailureKind::Io(error.kind()), &error);
        Refusal::Transport
    })
}

async fn forward(state: Relay) -> Result<(), Refusal> {
    let Relay {
        mut shim,
        socket,
        startup,
        key: bridge_key,
        diagnostics: bridge_diagnostics,
        refusal,
        server_error,
        selection,
    } = state;
    let length = shim.read_u32().await.map_err(|error| {
        environment(selection, Place::PlaceholderRead, FailureKind::Io(error.kind()), &error);
        Refusal::DriverHandoff
    })?;
    let length = usize::try_from(length).map_err(|_| Refusal::DriverHandoff)?;
    if !(4..=1024).contains(&length) {
        return Err(Refusal::DriverHandoff);
    }
    let mut placeholder = vec![0; length - 4];
    shim.read_exact(&mut placeholder).await.map_err(|error| {
        environment(selection, Place::PlaceholderRead, FailureKind::Io(error.kind()), &error);
        Refusal::DriverHandoff
    })?;
    if placeholder != b"\0\x03\0\0client_encoding\0UTF8\0user\0pn_public_placeholder\0database\0pn_public_placeholder\0\0" {
        return Err(Refusal::DriverHandoff);
    }
    wire::send(&mut shim, b'R', &0_u32.to_be_bytes(), selection).await?;
    for frame in startup {
        wire::send(&mut shim, frame.kind, &frame.payload, selection).await?;
    }
    wire::send(&mut shim, b'Z', b"I", selection).await?;
    let (client_read, mut client_write) = tokio::io::split(shim);
    let (mut server_read, server_write) = tokio::io::split(socket);
    let mut outbound = ForwardingTask(tokio::spawn(relay_outbound(Outbound {
        client: client_read,
        server: server_write,
        refusal: Arc::clone(&refusal),
        selection,
    })));
    let inbound = async {
        loop {
            let frame = wire::read(&mut server_read, selection).await?;
            database_observation::inbound(selection, "server_exchange", &frame);
            if let Some(frame) = filter(frame, &bridge_key, &bridge_diagnostics, &server_error, selection)? {
                wire::send(&mut client_write, frame.kind, &frame.payload, selection).await?;
            }
        }
    };
    let mut inbound = std::pin::pin!(inbound);
    let mut outbound_finished = false;
    let result = std::future::poll_fn(|cx| {
        use std::future::Future as _;
        if let std::task::Poll::Ready(result) = std::pin::Pin::new(&mut outbound.0).poll(cx) {
            outbound_finished = true;
            return std::task::Poll::Ready(result.unwrap_or_else(|error| {
                join(selection, Place::RelayJoin, &error);
                Err(Refusal::Transport)
            }));
        }
        inbound.as_mut().poll(cx)
    })
    .await;
    if let Err(cause) = result {
        *refusal.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(cause);
    }
    if !outbound_finished {
        outbound.0.abort();
        let _completion = (&mut outbound.0).await;
    }
    // Both stream halves are dropped before returning. An outbound refusal
    // cannot leave the inbound half waiting on an idle server transaction.
    result
}

// Each task creates its own span when first polled, outside the connect future.
// Public frames are recorded at their checked boundary; task state is private.
struct Relay {
    shim: tokio::io::DuplexStream,
    socket: wire::Socket,
    startup: Vec<wire::ExchangeFrame>,
    key: Arc<Mutex<Option<Buffer>>>,
    diagnostics: Arc<Mutex<Vec<PrivateDiagnostic>>>,
    refusal: Arc<Mutex<Option<Refusal>>>,
    server_error: Arc<Mutex<Option<ServerError>>>,
    selection: EnvironmentSelection,
}
impl fmt::Debug for Relay {
    /// Justified: Protocol and secret-carrier trait plumbing inherits the enclosing host operation; re-observation would duplicate content or format secret state.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Relay")
            .field("shim", &self.shim)
            .field("socket", &self.socket)
            .field("startup_frame_count", &self.startup.len())
            .field("key", &self.key)
            .field(
                "diagnostic_count",
                &self
                    .diagnostics
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .len(),
            )
            .field("refusal", &self.refusal)
            .field("server_error", &self.server_error)
            .field("selection", &self.selection)
            .finish()
    }
}
struct Outbound {
    client: tokio::io::ReadHalf<tokio::io::DuplexStream>,
    server: tokio::io::WriteHalf<wire::Socket>,
    refusal: Arc<Mutex<Option<Refusal>>>,
    selection: EnvironmentSelection,
}
impl fmt::Debug for Outbound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Outbound")
            .field("client", &self.client)
            .field("server", &self.server)
            .field("refusal", &self.refusal)
            .field("selection", &self.selection)
            .finish()
    }
}

#[tracing::instrument(
    name = "sig:design:storage",
    fields(
        execution_owner = "HOST",
        claim_owner = "PEERNETWORK",
        claim_label = "sig:design:storage",
        source_item = "relay",
        operation = "relay",
        asynchronous = true
    )
)]
async fn relay(state: Relay) -> Result<(), Refusal> {
    let result = forward(state).await;
    record_completion(
        "relay",
        &result,
        |cause| {
            if matches!(cause, Refusal::Transport) {
                "error"
            } else {
                "refusal"
            }
        },
        Some("store relay refused"),
        None,
    );
    result
}

#[tracing::instrument(
    name = "sig:design:storage",
    fields(
        execution_owner = "HOST",
        claim_owner = "PEERNETWORK",
        claim_label = "sig:design:storage",
        source_item = "relay_outbound",
        operation = "relay_outbound",
        asynchronous = true
    )
)]
async fn relay_outbound(state: Outbound) -> Result<(), Refusal> {
    let Outbound {
        mut client,
        mut server,
        refusal,
        selection,
    } = state;
    let result = async {
        loop {
            let frame = wire::read_exchange(&mut client, selection).await?;
            exchange_bytes(Direction::ToServer, "client_exchange", frame.kind, &frame.payload);
            wire::send(&mut server, frame.kind, &frame.payload, selection).await?;
            if frame.kind == b'X' {
                return Ok(());
            }
        }
    }
    .await;
    if let Err(cause) = &result {
        // Publish before either outbound half is dropped and EOF becomes visible.
        *refusal.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(*cause);
    }
    record_completion(
        "relay_outbound",
        &result,
        |cause| {
            if matches!(cause, Refusal::Transport) {
                "error"
            } else {
                "refusal"
            }
        },
        Some("store outbound relay refused"),
        None,
    );
    result
}

fn server_error(frame: &wire::ExchangeFrame) -> ServerError {
    let operation = cli_common::observation::scope("HOST", "sig:design:storage", "server_error", &frame.kind);
    let bytes = frame.payload.as_slice();
    let mut severity = None;
    let mut code = None;
    let mut rest = bytes;
    let mut valid = false;
    while let Some((&field, tail)) = rest.split_first() {
        if field == 0 {
            valid = tail.is_empty();
            break;
        }
        let Some(end) = tail.iter().position(|byte| *byte == 0) else {
            break;
        };
        let value = &tail[..end];
        match field {
            b'V' => {
                if severity.replace(value).is_some() {
                    break;
                }
            }
            b'C' => {
                if code.replace(value).is_some() {
                    break;
                }
            }
            _ => (),
        }
        rest = &tail[end + 1..];
    }
    let code = code
        .filter(|code| valid && code.len() == 5 && code.iter().all(|byte| byte.is_ascii_digit() || byte.is_ascii_uppercase()));
    let cause = match code {
        Some(b"08P01" | b"0L000" | b"0LP01" | b"55P02" | b"55P04") => Cause::StatementRejected,
        Some(b"25006") => Cause::ReadOnly,
        Some(b"25P03" | b"25P04" | b"55P03" | b"57014" | b"57P05") => Cause::Cancelled,
        Some(b"40002") => Cause::ConstraintViolation,
        Some(b"42501") => Cause::PermissionDenied,
        Some(b"57P01" | b"57P02" | b"57P03") => Cause::Unavailable,
        Some(b"XX001" | b"XX002") => Cause::StorageDamaged,
        Some(code) => match &code[..2] {
            b"03" | b"09" | b"0A" | b"0B" | b"0F" | b"0Z" | b"10" | b"20" | b"21" | b"22" | b"24" | b"26" | b"27" | b"2B"
            | b"2D" | b"2F" | b"34" | b"38" | b"39" | b"3B" | b"44" | b"54" | b"HV" | b"P0" | b"25" | b"42" => {
                Cause::StatementRejected
            }
            b"08" => Cause::Unavailable,
            b"0L" => Cause::PermissionDenied,
            b"0P" | b"3D" | b"3F" | b"F0" | b"55" => Cause::Misconfigured,
            b"23" => Cause::ConstraintViolation,
            b"28" => Cause::LoginRejected,
            b"40" => Cause::Conflict,
            b"53" => Cause::Resources,
            b"57" => Cause::Terminated,
            b"58" | b"XX" => Cause::ServerFault,
            _ => Cause::Unrecognized,
        },
        None => Cause::Unrecognized,
    };
    let uncertain_code = code.is_some_and(|code| code == b"40003" || (code.starts_with(b"08") && code != b"08P01"));
    let result = if valid && severity == Some(b"ERROR".as_slice()) && !uncertain_code {
        ServerError::Failed(cause)
    } else {
        ServerError::Uncertain(cause)
    };
    operation.finish(&result);
    result
}

fn filter(
    frame: wire::Inbound,
    key: &Mutex<Option<Buffer>>,
    diagnostics: &Mutex<Vec<PrivateDiagnostic>>,
    answer: &Mutex<Option<ServerError>>,
    selection: EnvironmentSelection,
) -> Result<Option<wire::ExchangeFrame>, Refusal> {
    let frame = match frame {
        wire::Inbound::Exchange(frame) => frame,
        wire::Inbound::BackendKey(payload) => {
            if payload.len() != 8 {
                return Err(Refusal::Protocol);
            }
            *key.lock().map_err(|_| {
                lent(Place::FilterKeyOwnership, FailureKind::Ownership);
                Refusal::Cancellation
            })? = Some(payload);
            return Ok(Some(wire::Frame {
                kind: b'K',
                payload: vec![0, 0, 0, 1, 0, 0, 0, 2],
            }));
        }
    };
    let value = (frame.kind == b'E').then(|| server_error(&frame));
    if let Some(value) = value {
        answer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert(value);
    }
    match frame.kind {
        b'S' if frame.payload.starts_with(b"session_authorization\0") => {
            return Ok(None);
        }
        b'S' if !public_parameter(&frame.payload) => {
            diagnostics
                .lock()
                .map_err(|error| {
                    environment(selection, Place::FilterDiagnosticOwnership, FailureKind::Ownership, &error);
                    Refusal::PrivateDiagnostic
                })?
                .push(PrivateDiagnostic(frame.payload));
            return Err(Refusal::UnclassifiedParameter);
        }
        b'E' | b'N' if !public_diagnostic(&frame.payload) => {
            diagnostics
                .lock()
                .map_err(|error| {
                    environment(selection, Place::FilterDiagnosticOwnership, FailureKind::Ownership, &error);
                    Refusal::PrivateDiagnostic
                })?
                .push(PrivateDiagnostic(frame.payload));
            return Err(value.map_or(Refusal::PrivateDiagnostic, Refusal::Server));
        }
        _ => (),
    }
    Ok(Some(frame))
}

// Preserve the admitted session-parameter vocabulary at the placeholder driver.
// This continuation predicate does not classify exchange bytes for observation.
fn public_parameter(bytes: &[u8]) -> bool {
    let Some(split) = bytes.iter().position(|value| *value == 0) else {
        return false;
    };
    let Some(value) = bytes[split + 1..].strip_suffix(&[0]) else {
        return false;
    };
    match &bytes[..split] {
        b"server_version" => value == include_str!("../postgresql-target.txt").trim().as_bytes(),
        b"client_encoding" | b"server_encoding" => value == b"UTF8",
        b"application_name" => value.is_empty(),
        b"TimeZone" => matches!(value, b"UTC" | b"Etc/UTC" | b"GMT"),
        b"DateStyle" => value == b"ISO, MDY",
        b"IntervalStyle" => value == b"postgres",
        b"search_path" => value == br#""$user", public"#,
        b"scram_iterations" => {
            let Ok(text) = std::str::from_utf8(value) else {
                return false;
            };
            match text.parse::<u32>() {
                Ok(number) => scram::ITERATIONS.contains(&number),
                Err(_) => false,
            }
        }
        b"integer_datetimes"
        | b"standard_conforming_strings"
        | b"is_superuser"
        | b"in_hot_standby"
        | b"default_transaction_read_only" => matches!(value, b"on" | b"off"),
        _ => false,
    }
}

// This closed structural grammar decides placeholder-driver continuation.
// All decoded diagnostics are ordinary proxy exchange, independent of this predicate.
fn public_diagnostic(bytes: &[u8]) -> bool {
    let mut code: Option<&[u8]> = None;
    let mut message: Option<&[u8]> = None;
    let mut rest = bytes;
    while let Some((&field, tail)) = rest.split_first() {
        if field == 0 {
            return tail.is_empty()
                && matches!(
                    (code, message),
                    (Some(b"22012"), Some(b"division by zero"))
                        | (Some(b"57014"), Some(b"canceling statement due to user request"))
                        | (Some(b"40001"), Some(b"could not serialize access due to concurrent update"))
                );
        }
        let Some(end) = tail.iter().position(|v| *v == 0) else {
            return false;
        };
        let value = &tail[..end];
        match field {
            b'C' if code.is_none() => code = Some(value),
            b'M' if message.is_none() => message = Some(value),
            b'S' | b'V' if matches!(value, b"ERROR" | b"NOTICE") => (),
            b'F' | b'R' if value.iter().all(|v| v.is_ascii_alphanumeric() || *v == b'_' || *v == b'.') => (),
            b'L' if value.iter().all(u8::is_ascii_digit) => (),
            _ => return false,
        }
        rest = &tail[end + 1..];
    }
    false
}

#[cfg(test)]
mod tests {
    use super::{Buffer, EnvironmentSelection, Refusal, filter};
    use std::sync::Mutex;

    struct FaultWriter {
        fail_write: bool,
        fail_shutdown: bool,
        written: Vec<u8>,
    }
    impl tokio::io::AsyncWrite for FaultWriter {
        fn poll_write(
            mut self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
            bytes: &[u8],
        ) -> std::task::Poll<std::io::Result<usize>> {
            if self.fail_write {
                return std::task::Poll::Ready(Err(std::io::ErrorKind::BrokenPipe.into()));
            }
            self.written.extend_from_slice(bytes);
            std::task::Poll::Ready(Ok(bytes.len()))
        }
        fn poll_flush(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }
        fn poll_shutdown(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
            if self.fail_shutdown {
                std::task::Poll::Ready(Err(std::io::ErrorKind::BrokenPipe.into()))
            } else {
                std::task::Poll::Ready(Ok(()))
            }
        }
    }

    /// The packet write and a later shutdown retain separate failure origins and the same closed transport refusal.
    /// ´test:unit:cancellation-failure-origin´
    #[test]
    fn cancellation_failure_origin() {
        if std::env::var_os("PN_HOST_CANCEL_FAILURE_CHILD").is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "tests::cancellation_failure_origin", "--nocapture"])
                .env("PN_HOST_CANCEL_FAILURE_CHILD", "1")
                .env("PN_OBSERVE_LEVEL", "default")
                .env_remove("PN_OBSERVE_DISABLE")
                .output()
                .unwrap();
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            let emitted = String::from_utf8_lossy(&output.stderr);
            let write = emitted
                .lines()
                .find(|line| line.contains("\"failure_place\":\"cancellation_write\""))
                .unwrap();
            assert!(write.contains("\"failure_form\":\"lent\""));
            assert!(write.contains("\"failure_kind\":\"io_broken_pipe\""));
            assert!(!write.contains("\"error\":"), "a lent write recorded an error operand");
            let shutdown = emitted
                .lines()
                .find(|line| line.contains("\"failure_place\":\"cancellation_shutdown\""))
                .unwrap();
            assert!(shutdown.contains("\"failure_form\":\"environment\""));
            assert!(shutdown.contains("[environment withheld]"));
            return;
        }
        let _guard = cli_common::init_json_tracing(tracing::Level::WARN, crate::RECORDS_CATALOGUE).unwrap();
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let packet = Buffer::from_bytes(b"public-fixture-packet").unwrap();
                let mut write = FaultWriter {
                    fail_write: true,
                    fail_shutdown: false,
                    written: Vec::new(),
                };
                assert_eq!(
                    super::write_cancellation(&mut write, &packet, EnvironmentSelection::denied()).await,
                    Err(Refusal::Transport)
                );
                assert_eq!(write.written.len(), 0);
                let mut shutdown = FaultWriter {
                    fail_write: false,
                    fail_shutdown: true,
                    written: Vec::new(),
                };
                assert_eq!(
                    super::write_cancellation(&mut shutdown, &packet, EnvironmentSelection::denied()).await,
                    Err(Refusal::Transport)
                );
                assert_eq!(shutdown.written, b"public-fixture-packet");
            });
    }

    /// Backend keys retain protected payload storage, ordinary parameters do not, and a short key is refused by the filter after receipt.
    /// ´test:unit:backend-key-storage-choice´
    #[test]
    fn backend_key_storage_choice() {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let (mut writer, mut reader) = tokio::io::duplex(128);
            crate::wire::send(&mut writer, b'K', b"12345678", EnvironmentSelection::denied()).await.unwrap();
            crate::wire::send(&mut writer, b'S', b"application_name\0\0", EnvironmentSelection::denied()).await.unwrap();
            let key_frame = crate::wire::read(&mut reader, EnvironmentSelection::denied()).await.unwrap();
            assert!(matches!(key_frame, crate::wire::Inbound::BackendKey(ref key) if key.len() == 8));
            let ordinary = crate::wire::read(&mut reader, EnvironmentSelection::denied()).await.unwrap();
            assert!(matches!(ordinary, crate::wire::Inbound::Exchange(ref frame) if frame.kind == b'S' && frame.payload == b"application_name\0\0"));
            crate::wire::send(&mut writer, b'K', b"bad", EnvironmentSelection::denied()).await.unwrap();
            let short = crate::wire::read(&mut reader, EnvironmentSelection::denied()).await.unwrap();
            assert_eq!(filter(short, &Mutex::new(None), &Mutex::new(Vec::new()), &Mutex::new(None), EnvironmentSelection::denied()).err(), Some(Refusal::Protocol));
        });
    }

    /// Claim: Backend keys and session authorization are intercepted before driver allocation; unclassified parameters and diagnostics are retained whole, while fixed public diagnostics retain their exact bytes.
    /// ´claim:host:wire-filter-precedes-ordinary-driver-storage´
    /// ´test:unit:wire-filter-boundary´
    #[test]
    // Fixture-only secret boundary: Only this test constructs and consumes these fixture secrets.
    // Caveat: The retained backend-key fixture is lent to the assertion against private! while its fixture mutex guard is held; the borrow ends at that assertion because exact equality requires a slice.
    // (´[PEERNETWORK-cav:observe:secret-host-lib-wire-filter-boundary-buffer-2]´)
    // Justified: The retained backend key is protected and its fixture assertion needs bytes.
    #[allow(clippy::disallowed_methods)]
    fn wire_filter_boundary() {
        let key = Mutex::new(None);
        let diagnostics = Mutex::new(Vec::new());
        let frame = |kind, bytes: &[u8]| {
            if kind == b'K' {
                crate::wire::Inbound::BackendKey(Buffer::from_bytes(bytes).unwrap())
            } else {
                crate::wire::Inbound::Exchange(crate::wire::Frame {
                    kind,
                    payload: bytes.to_vec(),
                })
            }
        };
        let dummy = filter(
            frame(b'K', b"private!"),
            &key,
            &diagnostics,
            &Mutex::new(None),
            EnvironmentSelection::denied(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(dummy.payload, [0, 0, 0, 1, 0, 0, 0, 2]);
        assert_eq!(
            key.lock().unwrap().as_ref().unwrap().expose_bytes(/* (´[PEERNETWORK-cav:observe:secret-host-lib-wire-filter-boundary-buffer-2]´) */),
            b"private!"
        );
        assert!(
            filter(
                frame(b'S', b"session_authorization\0private_role\0"),
                &key,
                &diagnostics,
                &Mutex::new(None),
                EnvironmentSelection::denied()
            )
            .unwrap()
            .is_none()
        );
        for (kind, bytes, expected) in [
            (
                b'S',
                b"application_name\0private_application\0".as_slice(),
                Refusal::UnclassifiedParameter,
            ),
            (
                b'E',
                b"Mprivate_error\0\0",
                Refusal::Server(super::ServerError::Uncertain(super::Cause::Unrecognized)),
            ),
        ] {
            assert_eq!(
                filter(
                    frame(kind, bytes),
                    &key,
                    &diagnostics,
                    &Mutex::new(None),
                    EnvironmentSelection::denied()
                )
                .err(),
                Some(expected)
            );
        }
        let retained = diagnostics.lock().unwrap();
        assert_eq!(retained[0].0, b"application_name\0private_application\0");
        assert_eq!(retained[1].0, b"Mprivate_error\0\0");
        assert!(!format!("{retained:?}").contains("[REDACTED]"));
        drop(retained);
        let public = [b"SERROR\0VERROR\0C".as_slice(), b"22012\0Mdivision by zero\0\0"].concat();
        assert_eq!(
            filter(
                frame(b'E', &public),
                &key,
                &diagnostics,
                &Mutex::new(None),
                EnvironmentSelection::denied()
            )
            .unwrap()
            .unwrap()
            .payload,
            public
        );
    }

    pub(super) async fn relay_refusal_fixtures() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        for cause in [
            Refusal::RepresentationLimit,
            Refusal::Transport,
            Refusal::Protocol,
            Refusal::PrivateDiagnostic,
            Refusal::Server(super::ServerError::Uncertain(super::Cause::Unrecognized)),
        ] {
            let (socket, mut server) = crate::wire::fixture_pair();
            let (mut driver, shim) = tokio::io::duplex(1024);
            let key = std::sync::Arc::new(Mutex::new(None));
            let diagnostics = std::sync::Arc::new(Mutex::new(Vec::new()));
            let task = tokio::spawn(super::relay(super::Relay {
                shim,
                socket,
                startup: Vec::new(),
                key,
                diagnostics,
                refusal: std::sync::Arc::new(Mutex::new(None)),
                server_error: std::sync::Arc::new(Mutex::new(None)),
                selection: EnvironmentSelection::denied(),
            }));
            let startup = b"\0\x03\0\0client_encoding\0UTF8\0user\0pn_public_placeholder\0database\0pn_public_placeholder\0\0";
            driver.write_u32(u32::try_from(startup.len()).unwrap() + 4).await.unwrap();
            driver.write_all(startup).await.unwrap();
            assert_eq!(
                crate::wire::read_exchange(&mut driver, EnvironmentSelection::denied())
                    .await
                    .unwrap()
                    .kind,
                b'R'
            );
            assert_eq!(
                crate::wire::read_exchange(&mut driver, EnvironmentSelection::denied())
                    .await
                    .unwrap()
                    .kind,
                b'Z'
            );
            match cause {
                Refusal::RepresentationLimit => server.write_all(&[b'D', 0, 16, 0, 5]).await.unwrap(),
                Refusal::Protocol => crate::wire::send(&mut server, b'K', b"bad", EnvironmentSelection::denied())
                    .await
                    .unwrap(),
                Refusal::PrivateDiagnostic => crate::wire::send(
                    &mut server,
                    b'N',
                    b"Mprivate_relay_fixture\0\0",
                    EnvironmentSelection::denied(),
                )
                .await
                .unwrap(),
                Refusal::Server(_) => crate::wire::send(
                    &mut server,
                    b'E',
                    b"Mprivate_relay_fixture\0\0",
                    EnvironmentSelection::denied(),
                )
                .await
                .unwrap(),
                Refusal::Transport => server.shutdown().await.unwrap(),
                _ => unreachable!(),
            }
            assert_eq!(task.await.unwrap(), Err(cause));
            let mut byte = [0];
            assert_eq!(driver.read(&mut byte).await.unwrap(), 0);
        }
    }

    /// Claim: Every relay-time framing, transport and private-diagnostic refusal closes the driver with its exact bounded cause, rather than discarding the forwarding result.
    /// ´claim:host:relay-refusals-retain-their-bounded-cause´
    /// ´test:unit:relay-refusals´
    #[test]
    fn relay_refusals() {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(relay_refusal_fixtures());
    }
}

#[cfg(test)]
mod postgresql;
#[cfg(test)]
mod transport_evidence;

#[cfg(test)]
mod server_error_value_tests {
    use super::{Cause, Concern, Retry, ServerError};
    const TABLE: [(Cause, Retry, Concern, &str); 14] = [
        (
            Cause::ConstraintViolation,
            Retry::AfterChange,
            Concern::StoredData,
            "A constraint declared on the store refused the change; the stored data or the host's own validation is in question.",
        ),
        (
            Cause::Conflict,
            Retry::Immediately,
            Concern::OtherSessions,
            "It conflicted with another session's concurrent work; repeating the whole transaction can succeed.",
        ),
        (
            Cause::Cancelled,
            Retry::AfterWait,
            Concern::Operator,
            "A cancellation or a time limit configured on the server stopped it.",
        ),
        (
            Cause::Terminated,
            Retry::AfterWait,
            Concern::Operator,
            "An administrator ended the session or is shutting the server down.",
        ),
        (
            Cause::Unavailable,
            Retry::AfterWait,
            Concern::Server,
            "The server is starting, stopping or recovering from a failure, or its connection failed.",
        ),
        (
            Cause::Resources,
            Retry::AfterWait,
            Concern::ServerResources,
            "The server ran short of a resource such as disk space, memory or connections.",
        ),
        (
            Cause::ReadOnly,
            Retry::AfterChange,
            Concern::Deployment,
            "The server accepts only reads: it is a standby or set read-only.",
        ),
        (
            Cause::LoginRejected,
            Retry::AfterChange,
            Concern::Deployment,
            "The server did not admit the login under its credentials or access rules.",
        ),
        (
            Cause::PermissionDenied,
            Retry::AfterChange,
            Concern::Deployment,
            "The role lacks a privilege the request needs.",
        ),
        (
            Cause::Misconfigured,
            Retry::AfterChange,
            Concern::Deployment,
            "The server is not set up as the host's configuration declares: a database, schema, role or state it needs is missing or not ready.",
        ),
        (
            Cause::StatementRejected,
            Retry::AfterChange,
            Concern::Host,
            "The server rejected the host's statement or a value it carried; the host's statements are fixed, so this is a defect of the host or a change to the store's schema made outside it.",
        ),
        (
            Cause::ServerFault,
            Retry::AfterWait,
            Concern::Server,
            "The server reported an internal or system failure, such as an input or output error.",
        ),
        (
            Cause::StorageDamaged,
            Retry::AfterChange,
            Concern::StoredData,
            "The server found its stored data or an index damaged.",
        ),
        (
            Cause::Unrecognized,
            Retry::AfterChange,
            Concern::Unknown,
            "The server reported a condition this host does not recognize.",
        ),
    ];

    /// Claim: Both forms return each of fourteen constructed causes unchanged.
    /// ´claim:host:server-error-cause´
    /// ´test:unit:server-error-cause´
    #[test]
    fn server_error_cause() {
        for (cause, _, _, _) in TABLE {
            assert_eq!(ServerError::Failed(cause).cause(), cause, "failed preserves cause");
            assert_eq!(ServerError::Uncertain(cause).cause(), cause, "uncertain preserves cause");
        }
    }

    /// Claim: Across all fourteen causes only Failed reports that the failing transaction's changes were not committed.
    /// ´claim:host:server-error-effect´
    /// ´test:unit:server-error-effect´
    #[test]
    fn server_error_effect() {
        for (cause, _, _, _) in TABLE {
            assert!(
                ServerError::Failed(cause).took_no_effect(),
                "failed reports transaction changes not committed"
            );
            assert!(
                !ServerError::Uncertain(cause).took_no_effect(),
                "uncertain never reports transaction changes not committed"
            );
        }
    }

    /// Claim: The retry answer for each of fourteen causes agrees with the timing table in both forms.
    /// ´claim:host:server-error-retry´
    /// ´test:unit:server-error-retry´
    #[test]
    fn server_error_retry() {
        for (cause, expected, _, _) in TABLE {
            for value in [ServerError::Uncertain(cause), ServerError::Failed(cause)] {
                assert_eq!(value.retry(), expected, "cause fixes retry timing independently of form");
            }
        }
    }

    /// Claim: Each of fourteen causes names the approved concern owner in both forms.
    /// ´claim:host:server-error-concern´
    /// ´test:unit:server-error-concern´
    #[test]
    fn server_error_concern() {
        for (cause, _, expected, _) in TABLE {
            for value in [ServerError::Uncertain(cause), ServerError::Failed(cause)] {
                assert_eq!(value.concern(), expected, "cause fixes concern independently of form");
            }
        }
    }

    /// Claim: All twenty-eight server-error values display exactly their fixed form sentence, approved cause sentence and fixed log sentence, without a diagnostic payload.
    /// ´claim:host:server-error-sentences´
    /// ´test:unit:server-error-sentences´
    #[test]
    fn server_error_sentences() {
        for (cause, _, _, sentence) in TABLE {
            for (value, form) in [
                (
                    ServerError::Failed(cause),
                    "The request failed; the failing transaction's changes were not committed.",
                ),
                (
                    ServerError::Uncertain(cause),
                    "The request may have taken effect: the server ended the session or did not report the outcome.",
                ),
            ] {
                assert_eq!(
                    value.to_string(),
                    format!("{form} {sentence} The server's own log holds the detail."),
                    "exact three-part operator sentence"
                );
            }
        }
    }
}

#[cfg(test)]
mod server_error_classification_tests {
    use super::{Cause, EnvironmentSelection, Refusal, ServerError, filter, server_error};
    use std::sync::Mutex;

    fn frame(severity: Option<&str>, code: Option<&str>, message: &str) -> crate::wire::Frame {
        let mut bytes = Vec::new();
        for (tag, value) in [(b'V', severity), (b'C', code), (b'M', Some(message))] {
            if let Some(value) = value {
                bytes.push(tag);
                bytes.extend_from_slice(value.as_bytes());
                bytes.push(0);
            }
        }
        bytes.push(0);
        crate::wire::Frame {
            kind: b'E',
            payload: bytes,
        }
    }

    /// Claim: The forty-three documented PostgreSQL 19rc1 classes and the twenty-one explicit member entries map to their closed causes; the declared version is pinned, and unknown, missing and malformed codes map to Unrecognized.
    /// ´claim:host:server-error-table´
    /// ´test:unit:server-error-table´
    #[test]
    fn server_error_table() {
        use Cause::*;
        assert_eq!(
            include_str!("../postgresql-target.txt").trim(),
            "19rc1",
            "review the documented class roster when the declared version changes"
        );
        let groups = [
            ("00 01 02", Unrecognized),
            (
                "03 09 0A 0B 0F 0Z 10 20 21 22 24 26 27 2B 2D 2F 34 38 39 3B 44 54 HV P0",
                StatementRejected,
            ),
            ("08", Unavailable),
            ("0L", PermissionDenied),
            ("0P 3D 3F F0 55", Misconfigured),
            ("23", ConstraintViolation),
            ("25 42", StatementRejected),
            ("28", LoginRejected),
            ("40", Conflict),
            ("53", Resources),
            ("57", Terminated),
            ("58 XX", ServerFault),
        ];
        let mut count = 0;
        for (classes, cause) in groups {
            for class in classes.split_whitespace() {
                // A new member inherits its class; explicit members are checked separately.
                let code = format!("{class}ZZZ");
                assert_eq!(
                    server_error(&frame(Some("ERROR"), Some(&code), "public fixture")).cause(),
                    cause,
                    "documented class {class}"
                );
                count += 1;
            }
        }
        assert_eq!(count, 43);
        let exceptions = [
            ("08P01", StatementRejected),
            ("0L000", StatementRejected),
            ("0LP01", StatementRejected),
            ("25006", ReadOnly),
            ("25P03", Cancelled),
            ("25P04", Cancelled),
            ("40002", ConstraintViolation),
            ("40003", Conflict),
            ("42501", PermissionDenied),
            ("53400", Resources),
            ("55P03", Cancelled),
            ("55006", Misconfigured),
            ("55P02", StatementRejected),
            ("55P04", StatementRejected),
            ("57014", Cancelled),
            ("57P01", Unavailable),
            ("57P02", Unavailable),
            ("57P03", Unavailable),
            ("57P05", Cancelled),
            ("XX001", StorageDamaged),
            ("XX002", StorageDamaged),
        ];
        for (code, cause) in exceptions {
            assert_eq!(
                server_error(&frame(Some("ERROR"), Some(code), "public fixture")).cause(),
                cause,
                "member exception {code}"
            );
        }
        for code in [None, Some("72000"), Some("YY000"), Some("bad00"), Some("23"), Some("23!00")] {
            assert_eq!(
                server_error(&frame(Some("ERROR"), code, "public fixture")).cause(),
                Unrecognized,
                "unknown or malformed code"
            );
        }
    }

    /// Claim: Error severity alone permits the Failed form, with uncertain forms for fatal, panic, absent or unknown severity, malformed framing and the documented uncertain-outcome code exceptions.
    /// ´claim:host:server-error-forms´
    /// ´test:unit:server-error-forms´
    #[test]
    fn server_error_forms() {
        for severity in [Some("ERROR"), Some("FATAL"), Some("PANIC"), None, Some("UNKNOWN")] {
            let expected = if severity == Some("ERROR") {
                ServerError::Failed(Cause::ConstraintViolation)
            } else {
                ServerError::Uncertain(Cause::ConstraintViolation)
            };
            assert_eq!(
                server_error(&frame(severity, Some("23505"), "public fixture")),
                expected,
                "severity determines effect {severity:?}"
            );
        }
        for code in ["40003", "08000", "08006"] {
            assert!(
                !server_error(&frame(Some("ERROR"), Some(code), "public fixture")).took_no_effect(),
                "uncertain answer {code}"
            );
        }
        assert_eq!(
            server_error(&frame(Some("ERROR"), Some("08P01"), "public fixture")),
            ServerError::Failed(Cause::StatementRejected)
        );
        let mut fields = Vec::from(b"VERROR\0".as_slice());
        fields.push(b'C');
        fields.extend_from_slice(b"23505\0");
        let malformed = crate::wire::Frame {
            kind: b'E',
            payload: fields,
        };
        assert_eq!(
            server_error(&malformed),
            ServerError::Uncertain(Cause::Unrecognized),
            "malformed frame cannot assert no effect"
        );
        let code = "23505";
        for (name, fields, expected) in [
            (
                "repeated severity",
                format!("VERROR\0VERROR\0C{code}\0\0"),
                ServerError::Uncertain(Cause::Unrecognized),
            ),
            (
                "repeated code",
                format!("VERROR\0C{code}\0C{code}\0\0"),
                ServerError::Uncertain(Cause::Unrecognized),
            ),
            (
                "bytes after terminator",
                format!("VERROR\0C{code}\0\0x"),
                ServerError::Uncertain(Cause::Unrecognized),
            ),
            (
                "unterminated value",
                format!("VERROR\0C{code}"),
                ServerError::Uncertain(Cause::Unrecognized),
            ),
            (
                "localized severity only",
                format!("SERROR\0C{code}\0\0"),
                ServerError::Uncertain(Cause::ConstraintViolation),
            ),
        ] {
            let input = crate::wire::Frame {
                kind: b'E',
                payload: fields.into_bytes(),
            };
            assert_eq!(server_error(&input), expected, "diagnostic shape: {name}");
        }
    }

    /// Claim: Distinct diagnostic message, detail and object-field sentinels change no closed value, fixed Display or role-only Debug output of the private classifier.
    /// ´claim:host:server-error-content-independent´
    /// ´test:unit:server-error-content-independent´
    #[test]
    fn server_error_content_independent() {
        let mut values = Vec::new();
        for sentinel in ["constraint_sentinel_937", "relation_sentinel_684", "detail_sentinel_291"] {
            let input = crate::wire::Frame {
                kind: b'E',
                payload: Vec::from(
                    format!(
                        "VERROR\0C{code}\0M{sentinel}\0D{sentinel}\0s{sentinel}\0t{sentinel}\0n{sentinel}\0\0",
                        code = "23505"
                    )
                    .as_bytes(),
                ),
            };
            let value = server_error(&input);
            assert!(
                !format!("{value} {value:?}").contains(sentinel),
                "value contains no diagnostic content"
            );
            values.push(value);
        }
        assert!(
            values
                .iter()
                .all(|value| *value == ServerError::Failed(Cause::ConstraintViolation))
        );
    }

    /// Claim: The filter publishes the first error value before returning a public frame or a private-error refusal, preserves that first value across a later fatal error and records no value for a private notice.
    /// ´claim:host:server-error-recording´
    /// ´test:unit:server-error-recording´
    #[test]
    fn server_error_recording() {
        let key = Mutex::new(None);
        let diagnostics = Mutex::new(Vec::new());
        let answer = Mutex::new(None);
        let first = ServerError::Failed(Cause::StatementRejected);
        let public = frame(Some("ERROR"), Some("22012"), "division by zero");
        assert!(
            filter(
                crate::wire::Inbound::Exchange(public),
                &key,
                &diagnostics,
                &answer,
                EnvironmentSelection::denied()
            )
            .unwrap()
            .is_some()
        );
        assert_eq!(*answer.lock().unwrap(), Some(first), "answer recorded before forwarding");
        let second = ServerError::Uncertain(Cause::Unavailable);
        assert_eq!(
            filter(
                crate::wire::Inbound::Exchange(frame(Some("FATAL"), Some("57P01"), "private later error")),
                &key,
                &diagnostics,
                &answer,
                EnvironmentSelection::denied()
            )
            .err(),
            Some(Refusal::Server(second))
        );
        assert_eq!(*answer.lock().unwrap(), Some(first), "first answer wins over later fatal");
        answer.lock().unwrap().take();
        let private = ServerError::Failed(Cause::ConstraintViolation);
        assert_eq!(
            filter(
                crate::wire::Inbound::Exchange(frame(Some("ERROR"), Some("23505"), "private constraint")),
                &key,
                &diagnostics,
                &answer,
                EnvironmentSelection::denied()
            )
            .err(),
            Some(Refusal::Server(private))
        );
        assert_eq!(
            *answer.lock().unwrap(),
            Some(private),
            "answer recorded before private refusal"
        );
        answer.lock().unwrap().take();
        let mut notice = frame(Some("NOTICE"), Some("23505"), "private notice");
        notice.kind = b'N';
        assert_eq!(
            filter(
                crate::wire::Inbound::Exchange(notice),
                &key,
                &diagnostics,
                &answer,
                EnvironmentSelection::denied()
            )
            .err(),
            Some(Refusal::PrivateDiagnostic)
        );
        assert_eq!(*answer.lock().unwrap(), None, "notice is not an error answer");
    }
}
