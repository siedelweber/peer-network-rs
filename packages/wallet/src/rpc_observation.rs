//! Call-owned projection of raw RPC failures before their closed refusal mapping.

use pn_environment_context::{EnvironmentSelection, EnvironmentValue};
use std::{error::Error, io};

#[derive(Clone, Copy, Debug)]
pub(crate) enum RpcFailureKind {
    Io(io::ErrorKind),
    Header,
    HttpBuilder,
    Hyper,
    Service,
    Thread,
    Panic,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum RpcFailurePlace {
    CookieOpen,
    CookieMetadata,
    CookieRootClone,
    CookieRead,
    RequestEncoding,
    EndpointParse,
    ResponseDecoding,
    HeaderConstruction,
    RequestConstruction,
    Connect,
    HttpExchange,
    RuntimeStart,
    WorkerStart,
    WorkerJoin,
}

enum RpcFailureObservation<'a> {
    Environment {
        place: RpcFailurePlace,
        kind: &'static str,
        error: EnvironmentValue<&'a (dyn Error + 'static)>,
    },
    Lent {
        kind: RpcFailureKind,
        place: RpcFailurePlace,
    },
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

impl RpcFailureKind {
    fn name(self) -> &'static str {
        match self {
            Self::Io(kind) => io_kind(kind),
            Self::Header => "header",
            Self::HttpBuilder => "http_builder",
            Self::Hyper => "hyper",
            Self::Service => "service",
            Self::Thread => "thread",
            Self::Panic => "panic",
        }
    }
}

impl RpcFailurePlace {
    fn name(self) -> &'static str {
        match self {
            Self::CookieOpen => "cookie_open",
            Self::CookieMetadata => "cookie_metadata",
            Self::CookieRootClone => "cookie_root_clone",
            Self::CookieRead => "cookie_read",
            Self::RequestEncoding => "request_encoding",
            Self::EndpointParse => "endpoint_parse",
            Self::ResponseDecoding => "response_decoding",
            Self::HeaderConstruction => "header_construction",
            Self::RequestConstruction => "request_construction",
            Self::Connect => "connect",
            Self::HttpExchange => "http_exchange",
            Self::RuntimeStart => "runtime_start",
            Self::WorkerStart => "worker_start",
            Self::WorkerJoin => "worker_join",
        }
    }
}

fn emit(failure: &RpcFailureObservation<'_>) {
    match failure {
        RpcFailureObservation::Environment { place, kind, error } => {
            tracing::warn!(
                name: "sig:design:devnet",
                execution_owner = "WALLET", claim_owner = "PEERNETWORK", claim_label = "sig:design:devnet",
                operation = "rpc-read", event_kind = "completion", source_item = "rpc_observation::emit",
                failure_form = "environment", failure_kind = kind, failure_place = place.name(), error = ?error,
                outcome = "refusal"
            );
        }
        RpcFailureObservation::Lent {
            kind: RpcFailureKind::Panic,
            place,
        } => {
            tracing::error!(
                name: "sig:design:devnet",
                execution_owner = "WALLET", claim_owner = "PEERNETWORK", claim_label = "sig:design:devnet",
                operation = "rpc-read", event_kind = "completion", source_item = "rpc_observation::emit",
                failure_form = "lent", failure_kind = "panic", failure_place = place.name(),
                outcome = "error"
            );
        }
        RpcFailureObservation::Lent { kind, place } => {
            tracing::warn!(
                name: "sig:design:devnet",
                execution_owner = "WALLET", claim_owner = "PEERNETWORK", claim_label = "sig:design:devnet",
                operation = "rpc-read", event_kind = "completion", source_item = "rpc_observation::emit",
                failure_form = "lent", failure_kind = kind.name(), failure_place = place.name(),
                outcome = "refusal"
            );
        }
    }
}

pub(crate) fn observe_environment(place: RpcFailurePlace, selection: EnvironmentSelection, error: &(dyn Error + 'static)) {
    emit(&RpcFailureObservation::Environment {
        place,
        kind: error
            .downcast_ref::<io::Error>()
            .map_or("raw_error", |error| io_kind(error.kind())),
        error: selection.value(error),
    });
}

pub(crate) fn observe_lent(kind: RpcFailureKind, place: RpcFailurePlace) {
    emit(&RpcFailureObservation::Lent { kind, place });
}

#[cfg(test)]
const RECORDS_CATALOGUE: cli_common::observation::OperationCatalogue =
    cli_common::observation::OperationCatalogue::new(&crate::compiled_records_operations::RECORDS_OPERATIONS);
#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt;

    struct Hostile;

    impl fmt::Debug for Hostile {
        fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
            panic!("a lent error was formatted")
        }
    }

    impl fmt::Display for Hostile {
        fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
            panic!("a lent error was displayed")
        }
    }

    impl Error for Hostile {}

    #[derive(Debug)]
    struct Planted;

    impl fmt::Display for Planted {
        fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("planted-rpc-error")
        }
    }

    impl Error for Planted {}

    fn child(case: &str, test: &str) -> String {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test, "--nocapture"])
            .env("PN_WALLET_FAILURE_CASE", case)
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stderr).unwrap()
    }

    /// A lent failure reaches observation with only its fixed kind and place.
    /// ´test:unit:lent-failure-has-only-kind-and-place´
    #[test]
    fn lent_failure_has_only_kind_and_place() {
        if std::env::var_os("PN_WALLET_FAILURE_CASE").is_some() {
            let guard = cli_common::observation::bootstrap(true, false, tracing::Level::TRACE, RECORDS_CATALOGUE).unwrap();
            observe_lent(
                RpcFailureKind::Io(io::ErrorKind::PermissionDenied),
                RpcFailurePlace::CookieRead,
            );
            observe_lent(RpcFailureKind::Panic, RpcFailurePlace::WorkerJoin);
            drop(guard);
            return;
        }
        let records = child("lent", "rpc_observation::tests::lent_failure_has_only_kind_and_place");
        assert!(records.contains("\"failure_form\":\"lent\""));
        assert!(records.contains("\"failure_kind\":\"io_permission_denied\""));
        assert!(records.contains("\"failure_place\":\"cookie_read\""));
        let panic = records
            .lines()
            .find(|line| line.contains("\"failure_place\":\"worker_join\""))
            .unwrap();
        assert!(panic.contains("\"level\":\"ERROR\""));
        assert!(panic.contains("\"failure_kind\":\"panic\""));
        assert!(panic.contains("\"outcome\":\"error\""));
        assert!(!panic.contains("\"error\":"));
        assert!(!records.contains("\"error\":"));
    }

    /// Denial never formats the raw error; allowance preserves its original representation.
    /// ´test:unit:environment-error-uses-bound-guard´
    #[test]
    fn environment_error_uses_bound_guard() {
        if let Some(case) = std::env::var_os("PN_WALLET_FAILURE_CASE") {
            let guard = cli_common::observation::bootstrap(true, false, tracing::Level::TRACE, RECORDS_CATALOGUE).unwrap();
            if case == "denied" {
                observe_environment(RpcFailurePlace::Connect, EnvironmentSelection::denied(), &Hostile);
            } else {
                observe_environment(RpcFailurePlace::Connect, EnvironmentSelection::allowed_for_test(), &Planted);
            }
            drop(guard);
            return;
        }
        let test = "rpc_observation::tests::environment_error_uses_bound_guard";
        let denied = child("denied", test);
        assert!(denied.contains("\"failure_place\":\"connect\""));
        assert!(denied.contains("[environment withheld]"));
        assert!(!denied.contains("Planted"));
        let allowed = child("allowed", test);
        assert!(allowed.contains("\"failure_place\":\"connect\""));
        assert!(allowed.contains("Planted"));
    }
}
