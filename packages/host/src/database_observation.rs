//! Origin-owned projection of raw database proxy failures.

use crate::Refusal;
use cli_common::observation::{EnvironmentSelection, EnvironmentValue};
use std::{fmt, io};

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
/// (´[ROOT-rule:observe:failure-observation]´)
pub(crate) fn raw_failure(failure: Failure<'_>) {
    match failure {
        Failure::Environment { place, kind, error } => tracing::warn!(
            name: "sig:design:storage",
            execution_owner = "HOST",
            claim_owner = "ROOT",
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
            claim_owner = "ROOT",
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
        claim_owner = "ROOT",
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
            claim_owner = "ROOT",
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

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
            let _guard = cli_common::init_json_tracing(tracing::Level::WARN).unwrap();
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
