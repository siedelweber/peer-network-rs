//! Origin-owned projection of raw database proxy failures.

use crate::{Refusal, wire};
use cli_common::observation::{EnvironmentSelection, EnvironmentValue};
use std::{fmt, io};

/// Direction of a complete exchange at the database proxy boundary.
#[derive(Clone, Copy)]
pub(crate) enum Direction {
    ToServer,
    FromServer,
}

impl Direction {
    fn name(self) -> &'static str {
        match self {
            Self::ToServer => "to_server",
            Self::FromServer => "from_server",
        }
    }
}

/// Record one complete ordinary frame at its consumer, before control filtering.
/// (´[PEERNETWORK-amend:storage:proxy-observation-records]´)
pub(crate) fn exchange(
    selection: EnvironmentSelection,
    direction: Direction,
    operation: &'static str,
    frame: &wire::ExchangeFrame,
) {
    if !cli_common::observation::trace_enabled() {
        return;
    }
    if frame.kind == b'S'
        && let Some(end) = frame.payload.iter().position(|byte| *byte == 0)
    {
        let name = &frame.payload[..end];
        if name == b"session_authorization" {
            let value = selection.value(cli_common::observation::public_bytes(&frame.payload[end + 1..]));
            tracing::trace!(
                name: "sig:design:storage",
                execution_owner = "HOST",
                claim_owner = "PEERNETWORK",
                claim_label = "sig:design:storage",
                operation,
                event_kind = "progress",
                direction = direction.name(),
                frame_kind = u64::from(frame.kind),
                parameter_name = ?cli_common::observation::public_bytes(name),
                parameter_value = ?value
            );
            return;
        }
    }
    exchange_bytes(direction, operation, frame.kind, &frame.payload);
}

/// Record a complete ordinary client authentication or outbound frame.
/// (´[PEERNETWORK-amend:storage:proxy-observation-records]´)
pub(crate) fn exchange_bytes(direction: Direction, operation: &'static str, kind: u8, payload: &[u8]) {
    if !cli_common::observation::trace_enabled() {
        return;
    }
    tracing::trace!(
        name: "sig:design:storage",
        execution_owner = "HOST",
        claim_owner = "PEERNETWORK",
        claim_label = "sig:design:storage",
        operation,
        event_kind = "progress",
        direction = direction.name(),
        frame_kind = u64::from(kind),
        payload = ?cli_common::observation::public_bytes(payload)
    );
}

/// A cancellation capability contributes no bytes or length to observation.
/// (´[PEERNETWORK-amend:storage:proxy-observation-records]´)
pub(crate) fn backend_key_received() {
    tracing::trace!(
        name: "sig:design:storage",
        execution_owner = "HOST",
        claim_owner = "PEERNETWORK",
        claim_label = "sig:design:storage",
        operation = "backend_key",
        event_kind = "progress",
        direction = "from_server",
        frame_kind = u64::from(b'K'),
        role = "postgres-cancellation",
        marker = "[REDACTED]"
    );
}

/// A cancellation request records its fixed exchange fields without borrowing the capability.
/// (´[PEERNETWORK-amend:storage:server-trust]´)
pub(crate) fn cancel_request() {
    tracing::trace!(
        name: "sig:design:storage",
        execution_owner = "HOST",
        claim_owner = "PEERNETWORK",
        claim_label = "sig:design:storage",
        operation = "cancel_request",
        event_kind = "progress",
        direction = "to_server",
        code = 80_877_102_u64,
        role = "postgres-cancellation",
        marker = "[REDACTED]"
    );
}

/// Dispatch an already completed inbound frame before its consumer filters it.
pub(crate) fn inbound(selection: EnvironmentSelection, operation: &'static str, frame: &wire::Inbound) {
    match frame {
        wire::Inbound::Exchange(value) => exchange(selection, Direction::FromServer, operation, value),
        wire::Inbound::BackendKey(_) => backend_key_received(),
    }
}

/// Record the public startup declarations and separately guarded accounts.
/// (´[PEERNETWORK-amend:storage:proxy-observation-records]´)
pub(crate) fn startup(
    protocol_version: u32,
    fixed_pairs: &[(&[u8], &[u8])],
    user: &EnvironmentValue<Vec<u8>>,
    database: &EnvironmentValue<Vec<u8>>,
) {
    if !cli_common::observation::trace_enabled() {
        return;
    }
    let pairs: Vec<_> = fixed_pairs
        .iter()
        .map(|(name, value)| {
            (
                cli_common::observation::public_bytes(name),
                cli_common::observation::public_bytes(value),
            )
        })
        .collect();
    tracing::trace!(
        name: "sig:design:storage",
        execution_owner = "HOST",
        claim_owner = "PEERNETWORK",
        claim_label = "sig:design:storage",
        operation = "startup",
        event_kind = "progress",
        direction = "to_server",
        protocol_version = u64::from(protocol_version),
        fixed_pairs = ?pairs,
        user = ?user,
        database = ?database
    );
}

pub(crate) struct ErrorDebug<'a>(pub(crate) &'a dyn fmt::Debug);

impl fmt::Debug for ErrorDebug<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

#[derive(Clone, Copy)]
pub(crate) enum FailureKind {
    Io(std::io::ErrorKind),
    Utf8,
    Parse,
    Entropy,
    Derivation,
    Mac,
    Driver,
    Join,
    Ownership,
}

fn io_kind(kind: io::ErrorKind) -> &'static str {
    match kind {
        io::ErrorKind::NotFound => "io_not_found",
        io::ErrorKind::PermissionDenied => "io_permission_denied",
        io::ErrorKind::ConnectionRefused => "io_connection_refused",
        io::ErrorKind::ConnectionReset => "io_connection_reset",
        io::ErrorKind::HostUnreachable => "io_host_unreachable",
        io::ErrorKind::NetworkUnreachable => "io_network_unreachable",
        io::ErrorKind::ConnectionAborted => "io_connection_aborted",
        io::ErrorKind::NotConnected => "io_not_connected",
        io::ErrorKind::AddrInUse => "io_address_in_use",
        io::ErrorKind::AddrNotAvailable => "io_address_not_available",
        io::ErrorKind::BrokenPipe => "io_broken_pipe",
        io::ErrorKind::AlreadyExists => "io_already_exists",
        io::ErrorKind::WouldBlock => "io_would_block",
        io::ErrorKind::InvalidInput => "io_invalid_input",
        io::ErrorKind::InvalidData => "io_invalid_data",
        io::ErrorKind::TimedOut => "io_timed_out",
        io::ErrorKind::WriteZero => "io_write_zero",
        io::ErrorKind::Interrupted => "io_interrupted",
        io::ErrorKind::Unsupported => "io_unsupported",
        io::ErrorKind::UnexpectedEof => "io_unexpected_eof",
        io::ErrorKind::OutOfMemory => "io_out_of_memory",
        _ => "io_other",
    }
}

impl FailureKind {
    fn name(self) -> &'static str {
        match self {
            Self::Io(kind) => io_kind(kind),
            Self::Utf8 => "utf8",
            Self::Parse => "parse",
            Self::Entropy => "entropy",
            Self::Derivation => "derivation",
            Self::Mac => "mac",
            Self::Driver => "driver",
            Self::Join => "join",
            Self::Ownership => "ownership",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Place {
    ConfigurationRead,
    ConfigurationParse,
    SessionDiagnosticOwnership,
    FilterDiagnosticOwnership,
    EndpointText,
    EndpointParse,
    PortParse,
    Connect,
    TcpNoDelay,
    StartupWrite,
    FrameKind,
    FrameLength,
    FramePayload,
    FrameWrite,
    FrameFlush,
    PlaceholderRead,
    DriverHandoff,
    DriverConnection,
    StatementRequest,
    RelayJoin,
    LoginEntropy,
    DerivationPermit,
    Derivation,
    DerivationJoin,
    ClientKey,
    StoredKey,
    ServerKey,
    ClientSignature,
    ServerVerification,
    BackendKeyRead,
    ConnectionKeyOwnership,
    CancellationKeyOwnership,
    FilterKeyOwnership,
    CancellationWrite,
    CancellationShutdown,
}

impl Place {
    fn operation(self) -> &'static str {
        match self {
            Self::ConfigurationRead | Self::ConfigurationParse => "Configuration::read",
            Self::EndpointText | Self::EndpointParse | Self::PortParse | Self::Connect | Self::TcpNoDelay => {
                "Socket::open_fields"
            }
            Self::StartupWrite => "wire::startup",
            Self::FrameKind | Self::FrameLength | Self::FramePayload | Self::BackendKeyRead => "wire::read",
            Self::FrameWrite | Self::FrameFlush => "wire::send",
            Self::PlaceholderRead => "forward",
            Self::RelayJoin => "relay",
            Self::DriverHandoff | Self::DriverConnection | Self::ConnectionKeyOwnership => "Session::connect",
            Self::StatementRequest => "RequestState::request",
            Self::SessionDiagnosticOwnership => "Session::private_diagnostics",
            Self::FilterDiagnosticOwnership | Self::FilterKeyOwnership => "filter",
            Self::CancellationKeyOwnership => "Session::cancel_inner",
            Self::CancellationWrite | Self::CancellationShutdown => "write_cancellation",
            Self::LoginEntropy => "scram::send_initial",
            Self::DerivationPermit | Self::Derivation | Self::DerivationJoin => "scram::derive",
            Self::ClientKey | Self::StoredKey | Self::ServerKey | Self::ClientSignature | Self::ServerVerification => {
                "scram::login"
            }
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::ConfigurationRead => "configuration_read",
            Self::ConfigurationParse => "configuration_parse",
            Self::SessionDiagnosticOwnership => "session_diagnostic_ownership",
            Self::FilterDiagnosticOwnership => "filter_diagnostic_ownership",
            Self::EndpointText => "endpoint_text",
            Self::EndpointParse => "endpoint_parse",
            Self::PortParse => "port_parse",
            Self::Connect => "connect",
            Self::TcpNoDelay => "tcp_no_delay",
            Self::StartupWrite => "startup_write",
            Self::FrameKind => "frame_kind",
            Self::FrameLength => "frame_length",
            Self::FramePayload => "frame_payload",
            Self::FrameWrite => "frame_write",
            Self::FrameFlush => "frame_flush",
            Self::PlaceholderRead => "placeholder_read",
            Self::DriverHandoff => "driver_handoff",
            Self::DriverConnection => "driver_connection",
            Self::StatementRequest => "statement_request",
            Self::RelayJoin => "relay_join",
            Self::LoginEntropy => "login_entropy",
            Self::DerivationPermit => "derivation_permit",
            Self::Derivation => "derivation",
            Self::DerivationJoin => "derivation_join",
            Self::ClientKey => "client_key",
            Self::StoredKey => "stored_key",
            Self::ServerKey => "server_key",
            Self::ClientSignature => "client_signature",
            Self::ServerVerification => "server_verification",
            Self::BackendKeyRead => "backend_key_read",
            Self::ConnectionKeyOwnership => "connection_key_ownership",
            Self::CancellationKeyOwnership => "cancellation_key_ownership",
            Self::FilterKeyOwnership => "filter_key_ownership",
            Self::CancellationWrite => "cancellation_write",
            Self::CancellationShutdown => "cancellation_shutdown",
        }
    }
}

pub(crate) enum Failure<'a> {
    Environment {
        place: Place,
        kind: FailureKind,
        error: EnvironmentValue<ErrorDebug<'a>>,
    },
    Lent {
        place: Place,
        kind: FailureKind,
    },
}

/// Emit at the owning raw call, before mapping into the existing closed refusal.
/// (´[PEERNETWORK-rule:observe:failure-observation]´)
pub(crate) fn raw_failure(failure: Failure<'_>) {
    match failure {
        Failure::Environment { place, kind, error } => tracing::warn!(
            name: "sig:design:storage",
            execution_owner = "HOST",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:storage",
            operation = place.operation(),
            event_kind = "completion",
            failure_form = "environment",
            failure_kind = if matches!(kind, FailureKind::Io(_)) { kind.name() } else { "raw_error" },
            failure_place = place.name(),
            error = ?error,
            outcome = "refusal"
        ),
        Failure::Lent { place, kind } => tracing::warn!(
            name: "sig:design:storage",
            execution_owner = "HOST",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:storage",
            operation = place.operation(),
            event_kind = "completion",
            failure_form = "lent",
            failure_kind = kind.name(),
            failure_place = place.name(),
            outcome = "refusal"
        ),
    }
}

pub(crate) fn panic_lent(place: Place) {
    tracing::error!(
        name: "sig:design:storage",
        execution_owner = "HOST",
        claim_owner = "PEERNETWORK",
        claim_label = "sig:design:storage",
        operation = place.operation(),
        event_kind = "completion",
        failure_form = "lent",
        failure_kind = "panic",
        failure_place = place.name(),
        outcome = "error"
    );
}

pub(crate) fn environment(selection: EnvironmentSelection, place: Place, kind: FailureKind, error: &impl fmt::Debug) {
    raw_failure(Failure::Environment {
        place,
        kind,
        error: selection.value(ErrorDebug(error)),
    });
}

/// Report only the beneath-domain effect of a completed failed request.
/// (´[PEERNETWORK-req:observe:proxy-owner]´)
pub(crate) fn effect(value: &'static str) {
    tracing::warn!(
        name: "req:observe:proxy-owner",
        execution_owner = "HOST",
        claim_owner = "PEERNETWORK",
        claim_label = "req:observe:proxy-owner",
        operation = "statement_request",
        event_kind = "completion",
        outcome = "refusal",
        effect = value
    );
}

pub(crate) fn lent(place: Place, kind: FailureKind) {
    raw_failure(Failure::Lent { place, kind });
}

pub(crate) fn map_lent<E>(place: Place, kind: impl FnOnce(&E) -> FailureKind, refusal: Refusal) -> impl FnOnce(E) -> Refusal {
    move |error| {
        lent(place, kind(&error));
        refusal
    }
}

pub(crate) fn join(selection: EnvironmentSelection, place: Place, error: &tokio::task::JoinError) {
    #[derive(Debug)]
    enum JoinClass {
        Cancelled,
        Panicked,
        Other,
    }
    let class = if error.is_cancelled() {
        JoinClass::Cancelled
    } else if error.is_panic() {
        JoinClass::Panicked
    } else {
        JoinClass::Other
    };
    if error.is_panic() {
        // The panic hook owns the message and its location; the join records only completion.
        tracing::error!(
            name: "sig:design:storage",
            execution_owner = "HOST",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:storage",
            operation = place.operation(),
            event_kind = "completion",
            failure_form = "environment",
            failure_kind = "panic",
            failure_place = place.name(),
            outcome = "error"
        );
    } else {
        environment(selection, place, FailureKind::Join, &class);
    }
}

/// Decode every content field of an emitted record, including fields nested in spans.
#[cfg(test)]
pub(crate) fn append_observation_content(value: &serde_json::Value, output: &mut String) {
    use base64::Engine as _;
    match value {
        serde_json::Value::Object(fields) => {
            if let (Some("base64"), Some(data)) = (
                fields.get("encoding").and_then(serde_json::Value::as_str),
                fields.get("data").and_then(serde_json::Value::as_str),
            ) {
                let mut bytes = vec![0; data.len()];
                let count = base64::engine::general_purpose::STANDARD
                    .decode_slice(data, &mut bytes)
                    .unwrap();
                bytes.truncate(count);
                output.push_str(&String::from_utf8_lossy(&bytes));
            } else {
                for field in fields.values() {
                    append_observation_content(field, output);
                }
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                append_observation_content(item, output);
            }
        }
        serde_json::Value::String(text) => output.push_str(text),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn completion_capture(name: &str, level: Option<&str>) -> Vec<serde_json::Value> {
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command.args(["--exact", name, "--nocapture"]);
        command.env("PN_HOST_COMPLETION_CHILD", "1");
        if let Some(level) = level {
            command.env_remove("PN_OBSERVE_DISABLE");
            command.env("PN_OBSERVE_LEVEL", level);
        } else {
            command.env("PN_OBSERVE_DISABLE", "1");
        }
        let output = command.output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stderr)
            .unwrap()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    fn completions<'a>(records: &'a [serde_json::Value], operation: &str) -> Vec<&'a serde_json::Value> {
        records
            .iter()
            .filter(|record| {
                record["kind"] == "trace"
                    && record["fields"]["event_kind"] == "completion"
                    && record["fields"]["operation"] == operation
            })
            .collect()
    }

    fn return_events(records: &[serde_json::Value], source_item: &str) -> usize {
        records
            .iter()
            .filter(|record| {
                record["kind"] == "trace"
                    && record["fields"].get("return").is_some()
                    && record["spans"]
                        .as_array()
                        .and_then(|spans| spans.last())
                        .is_some_and(|span| span["fields"]["source_item"] == source_item)
            })
            .count()
    }

    fn host_metering_has(records: &[serde_json::Value], outcome: &str) -> bool {
        records.iter().any(|record| {
            record["kind"] == "metering"
                && record["operation"] == "Host"
                && record["event_kind"] == "completion"
                && record["detail"]["outcome"] == outcome
        })
    }

    async fn relay_transport_case() {
        use tokio::io::AsyncWriteExt as _;
        let (shim, mut driver) = tokio::io::duplex(128);
        let (socket, peer) = wire::fixture_pair();
        drop(peer);
        let placeholder = b"\0\x03\0\0client_encoding\0UTF8\0user\0pn_public_placeholder\0database\0pn_public_placeholder\0\0";
        driver.write_u32(u32::try_from(placeholder.len() + 4).unwrap()).await.unwrap();
        driver.write_all(placeholder).await.unwrap();
        assert_eq!(
            crate::relay(crate::Relay {
                shim,
                socket,
                startup: Vec::new(),
                key: std::sync::Arc::new(std::sync::Mutex::new(None)),
                diagnostics: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
                refusal: std::sync::Arc::new(std::sync::Mutex::new(None)),
                server_error: std::sync::Arc::new(std::sync::Mutex::new(None)),
                selection: EnvironmentSelection::denied(),
            })
            .await,
            Err(crate::Refusal::Transport)
        );
    }

    /// Real acquisition has one named, return-bearing end at its converged tail.
    /// ´test:unit:completion-ledger-acquisition´
    #[test]
    fn completion_ledger_acquisition() {
        if std::env::var_os("PN_HOST_COMPLETION_CHILD").is_some() {
            let _guard = cli_common::init_json_tracing(tracing::Level::TRACE, crate::RECORDS_CATALOGUE).unwrap();
            let valid = br#"{"transport":"unix","endpoint":"fixture","port":"1","user":"u","password":"p","database":"d"}"#;
            let mut input = valid.as_slice();
            assert!(
                crate::Configuration::acquire_with_environment(Some("host-secured"), &mut input, EnvironmentSelection::denied())
                    .is_ok()
            );
            for (case, expected) in [
                (None, crate::Refusal::MissingCase),
                (Some("guarded"), crate::Refusal::HeldCase),
                (Some("unknown"), crate::Refusal::UnknownCase),
            ] {
                let mut input = valid.as_slice();
                assert!(matches!(crate::Configuration::acquire_with_environment(
                    case, &mut input, EnvironmentSelection::denied()
                ), Err(cause) if cause == expected));
            }
            let mut malformed = b"{".as_slice();
            assert!(matches!(
                crate::Configuration::acquire_with_environment(
                    Some("host-secured"),
                    &mut malformed,
                    EnvironmentSelection::denied()
                ),
                Err(crate::Refusal::ConfigurationSyntax)
            ));
            return;
        }
        let trace = completion_capture("database_observation::tests::completion_ledger_acquisition", Some("trace"));
        let ends = completions(&trace, "configuration_acquire");
        assert_eq!(ends.len(), 5);
        assert_eq!(return_events(&trace, "config::Configuration::acquire"), 5);
        assert_eq!(
            ends.iter().filter(|record| record["fields"]["outcome"] == "success").count(),
            1
        );
        assert_eq!(
            ends.iter().filter(|record| record["fields"]["outcome"] == "refusal").count(),
            4
        );
        for end in &ends {
            assert_eq!(end["origin_name"], "sig:design:storage");
            assert_eq!(end["fields"]["claim_label"], "sig:design:storage");
            assert_eq!(end["fields"]["claim_owner"], "PEERNETWORK");
            assert_eq!(end["fields"]["execution_owner"], "HOST");
            assert!(end["fields"].get("return").is_some());
            assert_eq!(
                end["level"],
                if end["fields"]["outcome"] == "success" {
                    "INFO"
                } else {
                    "WARN"
                }
            );
        }
        assert_eq!(
            ends.iter()
                .filter(|record| record["fields"]["store_link_case"] == "host-secured")
                .count(),
            1
        );
        assert!(host_metering_has(&trace, "success"));
        assert!(host_metering_has(&trace, "refusal"));
        let default = completion_capture("database_observation::tests::completion_ledger_acquisition", Some("default"));
        assert_eq!(completions(&default, "configuration_acquire").len(), 4);
        assert_eq!(
            completions(
                &completion_capture("database_observation::tests::completion_ledger_acquisition", Some("error")),
                "configuration_acquire"
            ),
            [] as [&serde_json::Value; 0]
        );
        assert_eq!(
            completion_capture("database_observation::tests::completion_ledger_acquisition", None),
            [] as [serde_json::Value; 0]
        );
    }

    /// Relay and outbound relay keep separate ends, publish a refusal by return, and never complete a cancelled future.
    /// ´test:unit:completion-ledger-relay´
    #[test]
    fn completion_ledger_relay() {
        if std::env::var_os("PN_HOST_COMPLETION_CHILD").is_some() {
            use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
            let _guard = cli_common::init_json_tracing(tracing::Level::TRACE, crate::RECORDS_CATALOGUE).unwrap();
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(async {
                    let (shim, mut driver) = tokio::io::duplex(128);
                    let (socket, _peer) = wire::fixture_pair();
                    driver.write_all(&1_u32.to_be_bytes()).await.unwrap();
                    assert_eq!(
                        crate::relay(crate::Relay {
                            shim,
                            socket,
                            startup: Vec::new(),
                            key: std::sync::Arc::new(std::sync::Mutex::new(None)),
                            diagnostics: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
                            refusal: std::sync::Arc::new(std::sync::Mutex::new(None)),
                            server_error: std::sync::Arc::new(std::sync::Mutex::new(None)),
                            selection: EnvironmentSelection::denied(),
                        })
                        .await,
                        Err(crate::Refusal::DriverHandoff)
                    );
                    relay_transport_case().await;

                    let (client, driver) = tokio::io::duplex(128);
                    let (socket, _peer) = wire::fixture_pair();
                    let refusal = std::sync::Arc::new(std::sync::Mutex::new(None));
                    drop(driver);
                    assert_eq!(
                        crate::relay_outbound(crate::Outbound {
                            client: tokio::io::split(client).0,
                            server: tokio::io::split(socket).1,
                            refusal: std::sync::Arc::clone(&refusal),
                            selection: EnvironmentSelection::denied(),
                        })
                        .await,
                        Err(crate::Refusal::Transport)
                    );
                    assert_eq!(*refusal.lock().unwrap(), Some(crate::Refusal::Transport));

                    let (client, mut driver) = tokio::io::duplex(128);
                    let (socket, _peer) = wire::fixture_pair();
                    let refusal = std::sync::Arc::new(std::sync::Mutex::new(None));
                    driver.write_all(&[b'Q', 0, 0, 0, 3]).await.unwrap();
                    assert_eq!(
                        crate::relay_outbound(crate::Outbound {
                            client: tokio::io::split(client).0,
                            server: tokio::io::split(socket).1,
                            refusal: std::sync::Arc::clone(&refusal),
                            selection: EnvironmentSelection::denied(),
                        })
                        .await,
                        Err(crate::Refusal::RepresentationLimit)
                    );
                    assert_eq!(*refusal.lock().unwrap(), Some(crate::Refusal::RepresentationLimit));

                    let (client, mut driver) = tokio::io::duplex(128);
                    let (socket, mut peer) = wire::fixture_pair();
                    driver.write_all(&[b'X', 0, 0, 0, 4]).await.unwrap();
                    assert_eq!(
                        crate::relay_outbound(crate::Outbound {
                            client: tokio::io::split(client).0,
                            server: tokio::io::split(socket).1,
                            refusal: std::sync::Arc::new(std::sync::Mutex::new(None)),
                            selection: EnvironmentSelection::denied(),
                        })
                        .await,
                        Ok(())
                    );
                    let mut frame = [0; 5];
                    peer.read_exact(&mut frame).await.unwrap();
                    assert_eq!(frame, [b'X', 0, 0, 0, 4]);

                    let (client, _driver) = tokio::io::duplex(128);
                    let (socket, _peer) = wire::fixture_pair();
                    let pending = tokio::spawn(crate::relay_outbound(crate::Outbound {
                        client: tokio::io::split(client).0,
                        server: tokio::io::split(socket).1,
                        refusal: std::sync::Arc::new(std::sync::Mutex::new(None)),
                        selection: EnvironmentSelection::denied(),
                    }));
                    tokio::task::yield_now().await;
                    pending.abort();
                    assert!(pending.await.unwrap_err().is_cancelled());
                });
            return;
        }
        assert_relay_completion_records();
    }

    fn assert_relay_completion_records() {
        let name = "database_observation::tests::completion_ledger_relay";
        let trace = completion_capture(name, Some("trace"));
        let relay = completions(&trace, "relay");
        let outbound = completions(&trace, "relay_outbound");
        assert_eq!(return_events(&trace, "relay"), 2);
        assert_eq!(return_events(&trace, "relay_outbound"), 3);
        assert_eq!(relay.len(), 2);
        assert_eq!(
            relay.iter().filter(|record| record["fields"]["outcome"] == "refusal").count(),
            1
        );
        assert_eq!(
            relay.iter().filter(|record| record["fields"]["outcome"] == "error").count(),
            1
        );
        assert_eq!(outbound.len(), 3);
        assert_eq!(
            outbound
                .iter()
                .filter(|record| record["fields"]["outcome"] == "error")
                .count(),
            1
        );
        assert_eq!(
            outbound
                .iter()
                .filter(|record| record["fields"]["outcome"] == "refusal")
                .count(),
            1
        );
        assert_eq!(
            outbound
                .iter()
                .filter(|record| record["fields"]["outcome"] == "success")
                .count(),
            1
        );
        for end in relay.into_iter().chain(outbound) {
            assert_eq!(end["origin_name"], "sig:design:storage");
            assert!(end["fields"].get("return").is_some());
            assert_eq!(end["fields"]["claim_label"], "sig:design:storage");
            assert_eq!(end["fields"]["execution_owner"], "HOST");
        }
        let default = completion_capture(name, Some("default"));
        assert_eq!(completions(&default, "relay").len(), 2);
        assert_eq!(completions(&default, "relay_outbound").len(), 2);
        assert!(host_metering_has(&trace, "success"));
        assert!(host_metering_has(&trace, "refusal"));
        assert_eq!(
            completions(&completion_capture(name, Some("error")), "relay_outbound"),
            [] as [&serde_json::Value; 0]
        );
        assert_eq!(completion_capture(name, None), [] as [serde_json::Value; 0]);
    }

    fn capture(name: &str, off: bool) -> (String, Vec<serde_json::Value>) {
        capture_with_selection(name, off, false)
    }

    fn capture_with_selection(name: &str, off: bool, allowed: bool) -> (String, Vec<serde_json::Value>) {
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command.args(["--exact", name, "--nocapture"]);
        command.env("PN_HOST_EXCHANGE_CHILD", "1");
        if allowed {
            command.env("PN_HOST_EXCHANGE_ALLOWED", "1");
        } else {
            command.env_remove("PN_HOST_EXCHANGE_ALLOWED");
        }
        if off {
            command.env("PN_OBSERVE_DISABLE", "1");
        } else {
            command.env_remove("PN_OBSERVE_DISABLE");
            command.env("PN_OBSERVE_LEVEL", "trace");
        }
        let output = command.output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let text = String::from_utf8(output.stderr).unwrap();
        let records = text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect();
        (text, records)
    }

    fn exchange_records(records: &[serde_json::Value]) -> Vec<&serde_json::Value> {
        records
            .iter()
            .filter(|record| record["fields"]["event_kind"] == "progress" && record["fields"].get("frame_kind").is_some())
            .collect()
    }

    fn capture_scram(level: Option<&str>) -> (String, Vec<serde_json::Value>) {
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command.args(["--exact", "scram::tests::ceiling_login_progress", "--nocapture"]);
        command.env("PN_SCRAM_OBSERVATION_CHILD", "1");
        if let Some(level) = level {
            command.env_remove("PN_OBSERVE_DISABLE");
            command.env("PN_OBSERVE_LEVEL", level);
        } else {
            command.env("PN_OBSERVE_DISABLE", "1");
        }
        let output = command.output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let text = String::from_utf8(output.stderr).unwrap();
        let records = text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect();
        (text, records)
    }

    /// Actual authentication consumers record each complete external frame, without a placeholder duplicate.
    /// ´test:unit:external-exchange-once´
    #[test]
    fn external_exchange_once() {
        if std::env::var_os("PN_HOST_EXCHANGE_CHILD").is_some() {
            use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
            let _guard = cli_common::init_json_tracing(tracing::Level::TRACE, crate::RECORDS_CATALOGUE).unwrap();
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(async {
                    let (client, mut driver) = tokio::io::duplex(128);
                    let (socket, mut external) = wire::fixture_pair();
                    let (_, server) = tokio::io::split(socket);
                    driver.write_all(&[b'X', 0, 0, 0, 4]).await.unwrap();
                    drop(driver);
                    crate::relay_outbound(crate::Outbound {
                        client: tokio::io::split(client).0,
                        server,
                        refusal: std::sync::Arc::new(std::sync::Mutex::new(None)),
                        selection: EnvironmentSelection::denied(),
                    })
                    .await
                    .unwrap();
                    let mut transmitted = [0; 5];
                    external.read_exact(&mut transmitted).await.unwrap();
                    assert_eq!(transmitted, [b'X', 0, 0, 0, 4]);
                    let packet = crate::secret::Buffer::from_bytes(&[0; 16]).unwrap();
                    let (mut cancel, mut peer) = wire::fixture_pair();
                    crate::write_cancellation(&mut cancel, &packet, EnvironmentSelection::denied())
                        .await
                        .unwrap();
                    let mut received = [0; 16];
                    peer.read_exact(&mut received).await.unwrap();
                    assert_eq!(received, [0; 16]);
                });
            return;
        }
        let (text, records) = capture_scram(Some("trace"));
        let frames = exchange_records(&records);
        assert_eq!(frames.len(), 5);
        let mut distinct = std::collections::HashSet::new();
        for frame in &frames {
            let mut payload = String::new();
            append_observation_content(&frame["fields"]["payload"], &mut payload);
            assert_ne!(payload, "");
            assert!(distinct.insert(payload.clone()), "fixture frames must have distinct content");
            assert_eq!(
                records
                    .iter()
                    .filter(|record| {
                        let mut content = String::new();
                        append_observation_content(record, &mut content);
                        content.contains(&payload)
                    })
                    .count(),
                1,
                "frame content appears in one event or span"
            );
        }
        assert_eq!(
            records
                .iter()
                .filter(|record| record["fields"]["operation"] == "startup")
                .count(),
            1
        );
        assert!(!text.contains("observe_public_frame"));
        assert!(frames.iter().all(|record| record["fields"].get("payload").is_some()));
        let (_, relay_records) = capture("database_observation::tests::external_exchange_once", false);
        let outbound: Vec<_> = exchange_records(&relay_records)
            .into_iter()
            .filter(|record| record["fields"]["operation"] == "client_exchange")
            .collect();
        assert_eq!(outbound.len(), 1);
        assert_eq!(outbound[0]["fields"]["frame_kind"], u64::from(b'X'));
        let cancellation: Vec<_> = relay_records
            .iter()
            .filter(|record| record["fields"]["operation"] == "cancel_request")
            .collect();
        assert_eq!(cancellation.len(), 1);
        assert_eq!(cancellation[0]["fields"]["direction"], "to_server");
        assert_eq!(cancellation[0]["fields"]["code"], 80_877_102_u64);
        assert_eq!(cancellation[0]["fields"]["role"], "postgres-cancellation");
        assert_eq!(cancellation[0]["fields"]["marker"], "[REDACTED]");
        assert!(cancellation[0]["fields"].get("payload").is_none());
    }

    /// Interpreted SCRAM values remain at trace, beside their frame records, and observation Off stays silent.
    /// ´test:unit:scram-exchange-level´
    #[test]
    fn scram_exchange_level() {
        let (default, _) = capture_scram(Some("default"));
        assert!(!default.contains("SCRAM server exchange"));
        assert!(!default.contains("SCRAM client exchange"));
        let (trace, records) = capture_scram(Some("trace"));
        assert!(trace.contains("SCRAM server exchange"));
        assert!(trace.contains("SCRAM client exchange"));
        assert!(trace.contains("nonce"));
        assert!(trace.contains("salt"));
        assert!(trace.contains("iterations"));
        assert!(trace.contains("transcript"));
        assert!(trace.contains("proof"));
        assert!(!trace.contains("server_first"));
        assert!(!trace.contains("client_final"));
        assert!(records.iter().all(|record| record["fields"].get("payload_length").is_none()));
        let (_, off) = capture_scram(None);
        assert_eq!(off, [] as [serde_json::Value; 0]);
    }

    /// The actual startup writer keeps its packet bytes and emits fixed and guarded fields separately.
    /// ´test:unit:startup-exchange-selection´
    #[test]
    fn startup_exchange_selection() {
        if std::env::var_os("PN_HOST_EXCHANGE_CHILD").is_some() {
            use tokio::io::AsyncReadExt as _;
            let _guard = cli_common::init_json_tracing(tracing::Level::TRACE, crate::RECORDS_CATALOGUE).unwrap();
            let selection = if std::env::var_os("PN_HOST_EXCHANGE_ALLOWED").is_some() {
                EnvironmentSelection::allowed_for_test()
            } else {
                EnvironmentSelection::denied()
            };
            let mut input = br#"{"transport":"unix","endpoint":"fixture","port":"1","user":"account-user-733","password":"password-733","database":"account-database-733"}"#.as_slice();
            let config = crate::Configuration::acquire_with_environment(Some("host-secured"), &mut input, selection).unwrap();
            tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
                let (mut client, mut peer) = wire::fixture_pair();
                let send = tokio::spawn(async move { wire::startup(&mut client, &config).await });
                let length = peer.read_u32().await.unwrap();
                let mut payload = vec![0; usize::try_from(length).unwrap() - 4];
                peer.read_exact(&mut payload).await.unwrap();
                let expected = b"\0\x03\0\0user\0account-user-733\0database\0account-database-733\0client_encoding\0UTF8\0TimeZone\0UTC\0DateStyle\0ISO, MDY\0IntervalStyle\0postgres\0application_name\0\0search_path\0\"$user\", public\0\0";
                assert_eq!(payload, expected);
                send.await.unwrap().unwrap();
            });
            return;
        }
        let (denied, records) = capture("database_observation::tests::startup_exchange_selection", false);
        assert_eq!(
            records
                .iter()
                .filter(|record| record["fields"]["operation"] == "startup")
                .count(),
            1
        );
        assert!(denied.contains("client_encoding"));
        assert!(!denied.contains("account-user-733"));
        assert!(!denied.contains("account-database-733"));
        let (_, allowed) = capture_with_selection("database_observation::tests::startup_exchange_selection", false, true);
        let startup: Vec<_> = allowed
            .iter()
            .filter(|record| record["fields"]["operation"] == "startup")
            .collect();
        assert_eq!(startup.len(), 1);
        assert!(startup[0]["fields"]["user"].to_string().contains("account-user-733"));
        assert!(startup[0]["fields"]["database"].to_string().contains("account-database-733"));
        assert_eq!(
            allowed
                .iter()
                .filter(|record| record["fields"]["user"].to_string().contains("account-user-733"))
                .count(),
            1
        );
        assert_eq!(
            allowed
                .iter()
                .filter(|record| record["fields"]["database"].to_string().contains("account-database-733"))
                .count(),
            1
        );
    }

    /// An exact account parameter is guarded; other parameters and service diagnostics remain ordinary.
    /// ´test:unit:account-parameter-projection´
    #[test]
    fn account_parameter_projection() {
        if std::env::var_os("PN_HOST_EXCHANGE_CHILD").is_some() {
            let _guard = cli_common::init_json_tracing(tracing::Level::TRACE, crate::RECORDS_CATALOGUE).unwrap();
            let selection = if std::env::var_os("PN_HOST_EXCHANGE_ALLOWED").is_some() {
                EnvironmentSelection::allowed_for_test()
            } else {
                EnvironmentSelection::denied()
            };
            for (kind, payload) in [
                (b'S', b"session_authorization\0account-echo-733\0tail".as_slice()),
                (b'S', b"application_name\0account-echo-733\0"),
                (b'E', b"Maccount-echo-733\0\0"),
                (b'N', b"Maccount-echo-733\0\0"),
            ] {
                exchange(
                    selection,
                    Direction::FromServer,
                    "server_exchange",
                    &wire::Frame {
                        kind,
                        payload: payload.to_vec(),
                    },
                );
            }
            return;
        }
        let (denied, records) = capture("database_observation::tests::account_parameter_projection", false);
        let frames = exchange_records(&records);
        assert_eq!(frames.len(), 4);
        assert_eq!(
            frames
                .iter()
                .filter(|record| record["fields"].get("parameter_value").is_some())
                .count(),
            1
        );
        assert!(!frames[0].to_string().contains("account-echo-733"));
        assert!(denied.contains("account-echo-733"), "ordinary echo must remain visible");
        let (_, allowed) = capture_with_selection("database_observation::tests::account_parameter_projection", false, true);
        let frames = exchange_records(&allowed);
        assert_eq!(frames.len(), 4);
        assert!(
            frames[0]["fields"]["parameter_value"]
                .to_string()
                .contains("account-echo-733")
        );
        assert!(frames[0]["fields"].get("payload").is_none());
        assert_eq!(
            frames
                .iter()
                .filter(|frame| frame["fields"].get("parameter_value").is_some())
                .count(),
            1
        );
    }

    struct Probe<'a>(&'a AtomicUsize);
    impl fmt::Debug for Probe<'_> {
        fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            self.0.fetch_add(1, Ordering::SeqCst);
            formatter.write_str("planted-origin-731")
        }
    }

    /// A denied environment field never formats its operand; the adapter delegates Debug, and a lent failure emits kind and place without an operand.
    /// ´test:unit:database-failure-projection´
    #[test]
    fn database_failure_projection() {
        if std::env::var_os("PN_HOST_FAILURE_CHILD").is_some() {
            let _guard = cli_common::init_json_tracing(tracing::Level::WARN, crate::RECORDS_CATALOGUE).unwrap();
            // This child tests the join projection; the production hook owns the panic record.
            std::panic::set_hook(Box::new(|_| {}));
            let formatted = AtomicUsize::new(0);
            let value = Probe(&formatted);
            assert_eq!(format!("{:?}", ErrorDebug(&value)), "planted-origin-731");
            environment(
                EnvironmentSelection::denied(),
                Place::Connect,
                FailureKind::Io(std::io::ErrorKind::NotFound),
                &value,
            );
            environment(
                EnvironmentSelection::denied(),
                Place::PortParse,
                FailureKind::Parse,
                &"not-a-port",
            );
            lent(Place::BackendKeyRead, FailureKind::Io(std::io::ErrorKind::UnexpectedEof));
            panic_lent(Place::DerivationJoin);
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            let ended = runtime.block_on(async {
                tokio::spawn(async { panic!("planted-relay-join-payload-731") })
                    .await
                    .unwrap_err()
            });
            join(EnvironmentSelection::denied(), Place::RelayJoin, &ended);
            assert_eq!(formatted.load(Ordering::SeqCst), 1);
            return;
        }
        let run = |off: bool| {
            let mut command = std::process::Command::new(std::env::current_exe().unwrap());
            command.args([
                "--exact",
                "database_observation::tests::database_failure_projection",
                "--nocapture",
            ]);
            command.env("PN_HOST_FAILURE_CHILD", "1");
            if off {
                command.env("PN_OBSERVE_DISABLE", "1");
            } else {
                command.env_remove("PN_OBSERVE_DISABLE");
                command.env("PN_OBSERVE_LEVEL", "trace");
            }
            command.output().unwrap()
        };
        let on = run(false);
        assert!(on.status.success(), "{}", String::from_utf8_lossy(&on.stderr));
        let output = String::from_utf8_lossy(&on.stderr);
        assert!(!output.contains("planted-origin-731"));
        assert!(output.contains("[environment withheld]"));
        assert!(output.contains("\"origin_name\":\"sig:design:storage\""));
        assert!(output.contains("\"claim_label\":\"sig:design:storage\""));
        assert!(output.contains("\"failure_form\":\"environment\""));
        assert!(output.contains("\"failure_kind\":\"io_not_found\""));
        assert!(output.contains("\"failure_kind\":\"raw_error\""));
        assert!(output.contains("\"failure_form\":\"lent\""));
        assert!(output.contains("\"failure_place\":\"backend_key_read\""));
        assert!(output.contains("\"failure_kind\":\"panic\""));
        assert!(output.contains("\"outcome\":\"refusal\""));
        let lent_records: Vec<serde_json::Value> = output
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .filter(|record: &serde_json::Value| record["fields"]["failure_form"] == "lent")
            .collect();
        assert_ne!(lent_records.len(), 0);
        assert!(lent_records.iter().all(|record| record["fields"].get("error").is_none()));
        let relay_records: Vec<serde_json::Value> = output
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .filter(|record: &serde_json::Value| record["fields"]["failure_place"] == "relay_join")
            .collect();
        assert_eq!(relay_records.len(), 1);
        assert_eq!(relay_records[0]["fields"]["failure_form"], "environment");
        assert_eq!(relay_records[0]["fields"]["failure_kind"], "panic");
        assert_eq!(relay_records[0]["fields"]["outcome"], "error");
        assert!(relay_records[0]["fields"].get("error").is_none());
        assert!(!relay_records[0].to_string().contains("planted-relay-join-payload-731"));
        let off = run(true);
        assert!(off.status.success(), "{}", String::from_utf8_lossy(&off.stderr));
        assert!(off.stderr.is_empty(), "observation Off emitted a record");
    }
}
