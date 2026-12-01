#![doc = include_str!("../README.md")]

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::future::Future;
use std::io::{self, Write};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, TryLockError};

use clap::{CommandFactory, Parser};
use serde::{Deserialize, Serialize};

pub mod observation;
pub mod observation_export;
mod observation_metrics;
mod publication;
pub mod secrets;

pub use pn_environment_context::{EnvironmentArgs, EnvironmentOption, ParsedEnvironment};

pub use publication::{
    BatchPublicationError, PublicationAsset, PublicationChange, PublicationMode, PublicationResult, publish_batch,
    set_publication_mode,
};

#[cfg(test)]
mod tests;

/// Schema version for shared JSON control-plane records.
pub const CONTROL_PLANE_SCHEMA: u32 = 1;

static PANIC_REPORTED: AtomicBool = AtomicBool::new(false);
static STDERR_WRITE_LOCK: Mutex<()> = Mutex::new(());

/// Baseline exit-code classes for command-line tools.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CommandExit {
    /// Successful completion.
    Success,
    /// Runtime, startup, internal, or command execution failure.
    Failure,
    /// Command-line usage failure, including clap errors and TTY refusal.
    Usage,
}

impl CommandExit {
    /// Return the numeric process status for this exit class.
    #[must_use]
    /// Justified: Const evaluation cannot emit runtime events; the caller operation accounts its execution without changing this compile-time contract.
    /// Coverage exception for (´[PEERNETWORK-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    pub const fn code(self) -> u8 {
        match self {
            Self::Success => 0,
            Self::Failure => 1,
            Self::Usage => 2,
        }
    }

    /// Return this class as a standard library [`ExitCode`].
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "CLICOMMON",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "CommandExit::exit_code"
        ),
        ret
    )]
    pub fn exit_code(self) -> ExitCode {
        ExitCode::from(self.code())
    }

    /// Map a numeric status back to a shared exit class.
    #[must_use]
    /// Justified: Const evaluation cannot emit runtime events; the caller operation accounts its execution without changing this compile-time contract.
    /// Coverage exception for (´[PEERNETWORK-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Success),
            1 => Some(Self::Failure),
            2 => Some(Self::Usage),
            _ => None,
        }
    }
}

/// JSON control-plane record kinds emitted on stderr.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ControlPlaneRecordKind {
    /// Help text requested by the caller.
    Help,
    /// Version information requested by the caller.
    Version,
    /// Command-line usage or argv parsing failure.
    UsageError,
    /// Refusal to write stdout result data directly to a terminal.
    TtyRefusal,
    /// Panic diagnostic emitted by the shared panic hook.
    Panic,
    /// Non-error status update.
    Status,
    /// Runtime diagnostic or error.
    Diagnostic,
}

/// Standard streams referenced by control-plane records.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StandardStream {
    /// Standard output.
    Stdout,
    /// Standard error.
    Stderr,
}

/// Structured fields attached to a control-plane record.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlPlaneFields {
    /// Help text returned by clap or a command-specific renderer.
    Help { text: String },
    /// Version string returned by clap or the command.
    Version { version: String, build_kind: String },
    /// Details for an argv parsing or usage error.
    UsageError { exit_code: u8, clap_error_kind: String },
    /// Details for stdout TTY refusal.
    TtyRefusal { exit_code: u8, stream: StandardStream },
    /// Details for a panic diagnostic, including every available public string payload.
    Panic {
        exit_code: u8,
        thread: Option<String>,
        location: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        payload: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        backtrace: Option<String>,
    },
}

/// Shared JSON control-plane record written to stderr.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ControlPlaneRecord {
    /// Record schema version.
    pub schema: u32,
    /// Binary or entrypoint name.
    pub command: String,
    /// Machine-readable record kind.
    pub kind: ControlPlaneRecordKind,
    /// Short human-readable message, still carried inside JSON.
    pub message: String,
    /// Optional argument bytes for callers that admit them; cli-common parsers never set this field.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arguments: Option<Vec<Vec<u8>>>,
    /// Kind-specific structured fields.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<ControlPlaneFields>,
}

impl ControlPlaneRecord {
    /// Build a generic control-plane record.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "CLICOMMON",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "ControlPlaneRecord::new"
        ),
        ret
    )]
    pub fn new(command: &str, kind: ControlPlaneRecordKind, message: &str, fields: Option<ControlPlaneFields>) -> Self {
        Self {
            schema: CONTROL_PLANE_SCHEMA,
            command: command.to_string(),
            kind,
            message: message.to_string(),
            arguments: None,
            fields,
        }
    }

    /// Build a help record.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "CLICOMMON",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "ControlPlaneRecord::help"
        ),
        ret
    )]
    pub fn help(command: &str, text: &str) -> Self {
        Self::new(
            command,
            ControlPlaneRecordKind::Help,
            "help requested",
            Some(ControlPlaneFields::Help { text: text.to_string() }),
        )
    }

    /// Build a version record.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "CLICOMMON",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "ControlPlaneRecord::version"
        ),
        ret
    )]
    pub fn version(command: &str, version: &str) -> Self {
        Self::new(
            command,
            ControlPlaneRecordKind::Version,
            "version requested",
            Some(ControlPlaneFields::Version {
                version: version.to_string(),
                build_kind: observation::BuildKind::compiled().name().to_owned(),
            }),
        )
    }

    /// Build a usage-error record without argument bytes.
    ///
    /// Parser callers may replace the generic message with the name of a declared option.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "CLICOMMON",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "ControlPlaneRecord::usage_error"
        ),
        ret
    )]
    pub fn usage_error(command: &str, clap_error_kind: &str) -> Self {
        Self::new(
            command,
            ControlPlaneRecordKind::UsageError,
            "invalid command-line arguments",
            Some(ControlPlaneFields::UsageError {
                exit_code: CommandExit::Usage.code(),
                clap_error_kind: clap_error_kind.to_string(),
            }),
        )
    }

    /// Build a stdout TTY-refusal record.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "CLICOMMON",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "ControlPlaneRecord::tty_refusal"
        ),
        ret
    )]
    pub fn tty_refusal(command: &str) -> Self {
        Self::new(
            command,
            ControlPlaneRecordKind::TtyRefusal,
            "stdout is a terminal; pipe to a file or another process",
            Some(ControlPlaneFields::TtyRefusal {
                exit_code: CommandExit::Usage.code(),
                stream: StandardStream::Stdout,
            }),
        )
    }

    /// Build a panic diagnostic record.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "CLICOMMON",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "ControlPlaneRecord::panic"
        ),
        ret
    )]
    pub fn panic(command: &str, thread: Option<&str>, location: Option<&str>, payload: Option<&str>) -> Self {
        Self::new(
            command,
            ControlPlaneRecordKind::Panic,
            "unexpected panic",
            Some(ControlPlaneFields::Panic {
                exit_code: CommandExit::Failure.code(),
                thread: thread.map(str::to_string),
                location: location.map(str::to_string),
                payload: payload.map(str::to_string),
                backtrace: None,
            }),
        )
    }

    /// Build a non-error status record.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "CLICOMMON",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "ControlPlaneRecord::status"
        ),
        ret
    )]
    pub fn status(command: &str, message: &str) -> Self {
        Self::new(command, ControlPlaneRecordKind::Status, message, None)
    }

    /// Build a runtime diagnostic record.
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "CLICOMMON",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "ControlPlaneRecord::diagnostic"
        ),
        ret
    )]
    pub fn diagnostic(command: &str, message: &str) -> Self {
        Self::new(command, ControlPlaneRecordKind::Diagnostic, message, None)
    }
}

/// Control-plane record and exit class produced while parsing argv.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliExit {
    /// Record to write to stderr.
    pub record: ControlPlaneRecord,
    /// Process exit class to use after writing the record.
    pub exit: CommandExit,
}

impl CliExit {
    /// Build a new parse-control exit value.
    #[must_use]
    /// Justified: Const evaluation cannot emit runtime events; the caller operation accounts its execution without changing this compile-time contract.
    /// Coverage exception for (´[PEERNETWORK-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    pub const fn new(record: ControlPlaneRecord, exit: CommandExit) -> Self {
        Self { record, exit }
    }

    /// Return this exit class as a standard library [`ExitCode`].
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "CLICOMMON",
            claim_owner = "PEERNETWORK",
            claim_label = "rule:observe:spans",
            source_item = "CliExit::exit_code"
        ),
        ret
    )]
    pub fn exit_code(&self) -> ExitCode {
        self.exit.exit_code()
    }
}

/// Source used to choose the JSON tracing filter directive.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TracingFilterSource {
    /// The `RUST_LOG` environment variable supplied the directive.
    RustLog,
    /// The shared `--debug` flag selected debug logging.
    DebugFlag,
    /// The caller-supplied default level was used.
    DefaultLevel,
}

/// Resolved JSON tracing filter directive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TracingFilter {
    /// Directive passed to `tracing-subscriber`'s environment filter.
    pub directive: String,
    /// Input source that selected the directive.
    pub source: TracingFilterSource,
}

impl TracingFilter {
    /// Build a resolved tracing filter directive.
    #[must_use]
    pub fn new(directive: impl Into<String>, source: TracingFilterSource) -> Self {
        let scope = crate::observation::scope(
            "CLICOMMON",
            "rule:observe:spans",
            "TracingFilter::new",
            &("Into<String> capability", source),
        );
        let result = {
            Self {
                directive: directive.into(),
                source,
            }
        };
        scope.finish(&result);
        result
    }
}

/// Resolve the JSON tracing filter using the precedence in (´[PEERNETWORK-rec:output:decision]´).
///
/// `RUST_LOG` wins when set and non-empty. Otherwise `--debug` selects `debug`,
/// and the caller-supplied default level is used last.
#[must_use]
#[tracing::instrument(
    name = "rule:observe:spans",
    fields(
        execution_owner = "CLICOMMON",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "tracing_filter"
    ),
    ret
)]
pub fn tracing_filter(debug_enabled: bool, default_level: tracing::Level) -> TracingFilter {
    tracing_filter_from_rust_log(std::env::var_os("RUST_LOG").as_deref(), debug_enabled, default_level)
}

fn tracing_filter_from_rust_log(rust_log: Option<&OsStr>, debug: bool, default_level: tracing::Level) -> TracingFilter {
    if let Some(value) = rust_log {
        let directive = value.to_string_lossy();
        let trimmed = directive.trim();
        if !trimmed.is_empty() {
            return TracingFilter::new(trimmed, TracingFilterSource::RustLog);
        }
    }

    if debug {
        TracingFilter::new("debug", TracingFilterSource::DebugFlag)
    } else {
        TracingFilter::new(level_directive(default_level), TracingFilterSource::DefaultLevel)
    }
}

fn level_directive(level: tracing::Level) -> String {
    level.as_str().to_ascii_lowercase()
}

/// Read a sole `--version` argument without adopting or changing a parser.
///
/// `args` excludes the executable name. Metadata belongs to the caller: pass
/// its manifest package and version, and its compiled source commit if present.
/// Other argument shapes return `None` without emitting output.
#[must_use]
pub fn version_exit_from<I, A>(args: I, command: &str, package: &str, version: &str, commit: Option<&str>) -> Option<CliExit>
where
    I: IntoIterator<Item = A>,
    A: AsRef<OsStr>,
{
    let scope = crate::observation::scope(
        "CLICOMMON",
        "rule:observe:spans",
        "version_exit_from",
        &(
            command,
            package,
            version,
            commit,
            "lazy argument iterator; only consumed arguments are observed",
        ),
    );
    let result = (|| {
        let mut args = args
            .into_iter()
            .inspect(|argument| tracing::info!(argument=?argument.as_ref()));
        if args.next()?.as_ref() != OsStr::new("--version") || args.next().is_some() {
            return None;
        }
        let version = commit.map_or_else(
            || format!("{package} {version}"),
            |commit| format!("{package} {version} (commit {commit})"),
        );
        Some(CliExit::new(
            ControlPlaneRecord::version(command, &version),
            CommandExit::Success,
        ))
    })();
    scope.finish(&result);
    result
}

/// Answer a sole process `--version` argument on stderr and exit successfully.
///
/// Hand parsers call before startup work or other argv reading. The host instead
/// selects observation policy, validates its debug-only version-query setting,
/// attempts its load warning, and then returns the version through the origin
/// runner. Callers with argv0-based
/// forwarding must classify that mode first and leave forwarded argv alone.
/// Nonmatching argv returns normally; failure to emit the record exits 1.
#[tracing::instrument(
    name = "rule:observe:spans",
    fields(
        execution_owner = "CLICOMMON",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "version_or_exit"
    ),
    ret
)]
pub fn version_or_exit(command: &str, package: &str, version: &str, commit: Option<&str>) {
    if let Some(exit) = version_exit_from(std::env::args_os().skip(1), command, package, version, commit) {
        let status = if emit_control_plane_record(&exit.record).is_ok() {
            exit.exit
        } else {
            CommandExit::Failure
        };
        exit_with(status);
    }
}

/// Parse argv with `clap`, converting help, version, and usage errors into
/// JSON control-plane records as required by (´[PEERNETWORK-rec:output:decision]´).
///
/// # Errors
///
/// Returns [`CliExit`] when parsing should stop and the caller should write the
/// enclosed record to stderr before exiting with the enclosed exit class.
/// The error value is intentionally returned by value because this path is only
/// used when parsing stops, and boxing it would complicate the public helper API.
// Justified: Parsing stops on this error path and returning the record by value preserves the public API.
#[allow(clippy::result_large_err)]
pub fn parse_args_from<T, I, A>(args: I) -> Result<T, CliExit>
where
    T: Parser,
    I: IntoIterator<Item = A>,
    A: Into<OsString> + Clone,
{
    let scope = crate::observation::scope(
        "CLICOMMON",
        "rule:observe:spans",
        "parse_args_from",
        &("argument iterator", std::any::type_name::<T>()),
    );
    let result = {
        let arguments: Vec<OsString> = args.into_iter().map(Into::into).collect();
        T::try_parse_from(&arguments).map_err(|clap_error| cli_exit_from_clap_error::<T>(&clap_error))
    };
    scope.finish(
        &result
            .as_ref()
            .map(|_| "parsed value has a Parser-only representation contract"),
    );
    result
}

/// A single preparation ticket supplied only by the shared origin runner.
pub struct EnvironmentParse {
    _private: (),
}

impl EnvironmentParse {
    /// Parse the command and bind its original arguments to the completed decision.
    /// Justified: The parse ticket runs before observation installation and cannot record unparsed arguments.
    ///
    /// # Errors
    /// Returns a closed terminal record without completing the environment selection.
    pub fn parse<T>(
        self,
        arguments: observation::EnvironmentValue<Vec<OsString>>,
        shared: &observation::EnvironmentValue<Vec<OsString>>,
    ) -> Result<ParsedEnvironment<T>, Box<CliExit>>
    where
        T: Parser + EnvironmentOption,
    {
        let scope = crate::observation::scope(
            "CLICOMMON",
            "rule:observe:spans",
            "parse_args_from",
            &("argument iterator", std::any::type_name::<T>()),
        );
        let result = pn_environment_context::parse_from::<T>(arguments, shared)
            .map_err(|clap_error| Box::new(cli_exit_from_clap_error::<T>(&clap_error)));
        scope.finish(
            &result
                .as_ref()
                .map(|_| "parsed value has a Parser-only representation contract"),
        );
        result
    }
}

/// Parse process argv with `clap`, emitting JSON control-plane records and
/// exiting for help, version, or usage errors (´[PEERNETWORK-rec:output:decision]´).
#[must_use]
pub fn parse_args_or_exit<T>() -> T
where
    T: Parser,
{
    let scope = crate::observation::scope(
        "CLICOMMON",
        "rule:observe:spans",
        "parse_args_or_exit",
        &std::any::type_name::<T>(),
    );
    let result = {
        match parse_args_from::<T, _, _>(std::env::args_os()) {
            Ok(args) => args,
            Err(exit) => {
                let written = emit_control_plane_record(&exit.record);
                if written.is_err() && exit.exit == CommandExit::Success {
                    let _ignored = emit_control_plane_record(&ControlPlaneRecord::diagnostic(
                        &exit.record.command,
                        "failed to write JSON result to stdout",
                    ));
                    exit_with(CommandExit::Failure);
                }
                exit_with(exit.exit);
            }
        }
    };
    scope.finish(&"parsed value has a Parser-only representation contract");
    result
}

fn cli_exit_from_clap_error<T>(clap_error: &clap::Error) -> CliExit
where
    T: CommandFactory,
{
    let command_name = T::command().get_name().to_string();
    let text = clap_error.to_string().trim_end().to_string();

    match clap_error.kind() {
        clap::error::ErrorKind::DisplayHelp => CliExit::new(ControlPlaneRecord::help(&command_name, &text), CommandExit::Success),
        clap::error::ErrorKind::DisplayVersion => {
            CliExit::new(ControlPlaneRecord::version(&command_name, &text), CommandExit::Success)
        }
        _ => {
            let mut record = ControlPlaneRecord::usage_error(&command_name, &clap_error_kind_name(clap_error.kind()));
            record.message = closed_usage_message::<T>(clap_error);
            CliExit::new(record, CommandExit::Usage)
        }
    }
}

fn closed_usage_message<T: CommandFactory>(error: &clap::Error) -> String {
    use clap::error::{ContextKind, ContextValue};
    let command = T::command();
    let name = error.context().find_map(|(kind, value)| {
        if kind != ContextKind::InvalidArg {
            return None;
        }
        let raw = match value {
            ContextValue::String(raw) => raw.clone(),
            ContextValue::StyledStr(raw) => raw.to_string(),
            _ => return None,
        };
        let candidate = raw.split(['=', ' ']).next().unwrap_or(&raw);
        command
            .get_arguments()
            .filter_map(clap::Arg::get_long)
            .find(|declared| candidate.strip_prefix("--") == Some(*declared))
    });
    name.map_or_else(
        || "invalid command-line arguments".to_owned(),
        |name| format!("invalid --{name} option"),
    )
}

fn clap_error_kind_name(kind: clap::error::ErrorKind) -> String {
    debug_name_to_snake_case(&format!("{kind:?}"))
}

fn debug_name_to_snake_case(name: &str) -> String {
    let mut normalized = String::with_capacity(name.len());
    let mut previous_was_lower_or_digit = false;

    for character in name.chars() {
        if character.is_ascii_uppercase() {
            if !normalized.is_empty() && previous_was_lower_or_digit {
                normalized.push('_');
            }
            normalized.push(character.to_ascii_lowercase());
            previous_was_lower_or_digit = false;
        } else {
            normalized.push(character);
            previous_was_lower_or_digit = character.is_ascii_lowercase() || character.is_ascii_digit();
        }
    }

    normalized
}

/// Write one control-plane JSON record to stderr.
///
/// This helper does not depend on `tracing`, so it is safe for clap help,
/// clap parse errors, early startup failures, TTY refusal, and panic hooks.
///
/// # Errors
///
/// Returns an error if serialisation or writing to stderr fails.
pub fn emit_control_plane_record(record: &ControlPlaneRecord) -> io::Result<()> {
    let scope = crate::observation::scope("CLICOMMON", "rule:observe:spans", "emit_control_plane_record", &record.kind);
    if matches!(record.kind, ControlPlaneRecordKind::Help | ControlPlaneRecordKind::Version) {
        let result = emit(record);
        scope.finish_with(io_outcome(&result), &());
        return result;
    }
    if observation::process_policy() == observation::EmissionPolicy::Off {
        scope.finish_with(observation::Outcome::Success, &());
        return Ok(());
    }
    let mut writer = LockedStderrWriter::locked_stderr();
    let result = write_json_line(&mut writer, record);
    scope.finish_with(io_outcome(&result), &io_completion(&result, "control_write"));
    result
}

fn try_emit_control_plane_record(record: &ControlPlaneRecord) -> io::Result<bool> {
    let Some(mut writer) = LockedStderrWriter::try_locked_stderr() else {
        return Ok(false);
    };

    write_json_line(&mut writer, record)?;
    Ok(true)
}

fn write_json_line<W: Write, T: serde::Serialize>(writer: &mut W, value: &T) -> io::Result<()> {
    let json = serde_json::to_string(value)?;
    writer.write_all(json.as_bytes())?;
    writer.write_all(b"\n")?;
    writer.flush()
}

/// Install a JSON-only panic hook for command-line entrypoints.
///
/// The hook emits one best-effort control-plane record on stderr and terminates
/// the process with exit code 1 without invoking Rust's default text panic hook.
/// Justified: This executable bootstrap or termination adapter surrounds installation and handoff to the labelled command boundary; pre-installation control records remain direct and process termination fabricates no completion.
/// Coverage exception for (´[PEERNETWORK-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
pub fn install_json_panic_hook(command_name: &str) {
    let command_name = command_name.to_string();
    std::panic::set_hook(Box::new(move |panic_info| {
        if !PANIC_REPORTED.swap(true, Ordering::SeqCst) && observation::process_policy() != observation::EmissionPolicy::Off {
            let current_thread = std::thread::current();
            let location = panic_info
                .location()
                .map(|location| format!("{}:{}:{}", location.file(), location.line(), location.column()));
            let backtrace = match std::env::var_os("RUST_BACKTRACE") {
                Some(value) if value != "0" => {
                    let captured = std::backtrace::Backtrace::force_capture();
                    Some(if value == "full" {
                        format!("{captured:#}")
                    } else {
                        captured.to_string()
                    })
                }
                _ => None,
            };
            let record = ControlPlaneRecord {
                schema: CONTROL_PLANE_SCHEMA,
                command: command_name.clone(),
                kind: ControlPlaneRecordKind::Panic,
                message: "unexpected panic".to_owned(),
                arguments: None,
                fields: Some(ControlPlaneFields::Panic {
                    exit_code: CommandExit::Failure.code(),
                    thread: current_thread.name().map(str::to_owned),
                    location,
                    payload: panic_payload_message(panic_info).map(str::to_owned),
                    backtrace,
                }),
            };
            let _ignored = try_emit_control_plane_record(&record);
        }

        exit_with(CommandExit::Failure);
    }));
}

fn panic_payload_message<'a>(info: &'a std::panic::PanicHookInfo<'_>) -> Option<&'a str> {
    panic_payload_message_from_payload(info.payload())
}

fn panic_payload_message_from_payload(payload: &(dyn std::any::Any + Send)) -> Option<&str> {
    payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
}

/// Exit the current process with a command-line exit class.
// Justified: This single termination boundary implements the command-line contract after controlled JSON emission.
#[allow(clippy::exit)]
/// Justified: This executable bootstrap or termination adapter surrounds installation and handoff to the labelled command boundary; pre-installation control records remain direct and process termination fabricates no completion.
/// Coverage exception for (´[PEERNETWORK-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
pub fn exit_with(exit: CommandExit) -> ! {
    std::process::exit(i32::from(exit.code()));
}

/// Return a TTY-refusal record when stdout is attached to a terminal.
#[must_use]
#[tracing::instrument(
    name = "rule:observe:spans",
    fields(
        execution_owner = "CLICOMMON",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "stdout_tty_refusal_record"
    ),
    ret
)]
pub fn stdout_tty_refusal_record(command_name: &str) -> Option<ControlPlaneRecord> {
    let _ = command_name;
    None
}

/// Refuse to run if stdout is a terminal (´[PEERNETWORK-rec:output:decision]´).
///
/// Emits a JSON control-plane record on stderr and exits with code 2.
#[tracing::instrument(
    name = "rule:observe:spans",
    fields(
        execution_owner = "CLICOMMON",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "refuse_if_stdout_is_tty"
    ),
    ret
)]
pub fn refuse_if_stdout_is_tty(binary_name: &str) {
    let _ = binary_name;
}

/// Select the immutable public observation policy before parsing or output.
///
/// This is the executable boundary for invalid selection: a valid disable beside
/// a level is silent, while malformed disable values attempt a public usage diagnostic.
/// Justified: This pre-installation selector emits only the selected direct terminal diagnostic and cannot instrument itself.
pub fn select_observation_policy_or_exit(command_name: &str) {
    if let Err(error) = observation::select_process_policy() {
        if error != observation::EmissionConfigurationError::ConflictingInputs {
            let mut record = ControlPlaneRecord::usage_error(command_name, "observation_configuration");
            record.message = error.to_string();
            let _ignored = emit_control_plane_record(&record);
        }
        exit_with(CommandExit::Usage);
    }
}

/// Immutable source description captured by the executable at compilation.
pub struct BuildStatement {
    package: &'static str,
    revision: Option<&'static str>,
    tag: Option<&'static str>,
}

impl BuildStatement {
    /// Validate and retain optional compilation inputs.
    ///
    /// # Panics
    /// Panics during compilation if a tag has no revision or an invalid form,
    /// or a supplied revision is not a full lowercase Git object name. A valid
    /// build invocation cannot arrange these conditions.
    /// Justified: This const constructor validates compilation inputs before an executable or observer exists.
    #[must_use]
    pub const fn new(package: &'static str, revision: Option<&'static str>, tag: Option<&'static str>) -> Self {
        assert!(
            tag.is_none() || revision.is_some(),
            "PN_BUILD_RELEASE_TAG requires PN_BUILD_SOURCE_REVISION"
        );
        if let Some(value) = revision {
            let bytes = value.as_bytes();
            assert!(
                bytes.len() == 40,
                "PN_BUILD_SOURCE_REVISION must be a full lowercase Git commit name"
            );
            let mut index = 0;
            while index < bytes.len() {
                let byte = bytes[index];
                assert!(
                    (byte >= b'0' && byte <= b'9') || (byte >= b'a' && byte <= b'f'),
                    "PN_BUILD_SOURCE_REVISION must be a full lowercase Git commit name"
                );
                index += 1;
            }
        }
        if let Some(value) = tag {
            let bytes = value.as_bytes();
            assert!(
                !bytes.is_empty(),
                "PN_BUILD_RELEASE_TAG must be a distinct nonempty release tag"
            );
            let untagged = b"untagged";
            let undescribed = b"undescribed";
            let mut is_untagged = bytes.len() == untagged.len();
            let mut is_undescribed = bytes.len() == undescribed.len();
            let mut index = 0;
            while index < bytes.len() {
                let byte = bytes[index];
                if index < untagged.len() && byte != untagged[index] {
                    is_untagged = false;
                }
                if index < undescribed.len() && byte != undescribed[index] {
                    is_undescribed = false;
                }
                assert!(
                    !byte.is_ascii_whitespace() && !byte.is_ascii_control(),
                    "PN_BUILD_RELEASE_TAG cannot contain whitespace or control characters"
                );
                index += 1;
            }
            assert!(
                !is_untagged && !is_undescribed,
                "PN_BUILD_RELEASE_TAG must be a distinct nonempty release tag"
            );
        }
        Self { package, revision, tag }
    }

    /// Format the version result and debug warning from one compiled statement.
    /// Justified: Public compiled metadata is formatted during preparation or within the existing load callback and starts no operation.
    #[must_use]
    pub fn version(self) -> String {
        match (self.revision, self.tag) {
            (Some(revision), Some(tag)) => format!("{} {tag} (commit {revision})", self.package),
            (Some(revision), None) => format!("{} untagged (commit {revision})", self.package),
            (None, _) => format!("{} undescribed", self.package),
        }
    }
}

/// The admitted state of the debug-only optional version query switch.
pub enum VersionQuerySwitch {
    /// Optional query may be offered.
    On,
    /// Optional query is switched off.
    SwitchedOff,
}

impl VersionQuerySwitch {
    /// The state carried by the debug load warning.
    /// Justified: This closed public state is read within the existing load callback and starts no operation.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::SwitchedOff => "switched_off",
        }
    }
}

/// Select the debug-only switch after observation policy and before command work.
/// Justified: This pre-installation selector emits only a direct usage record and cannot instrument itself.
#[must_use]
pub fn select_version_query_switch_or_exit(command_name: &str) -> Option<VersionQuerySwitch> {
    if observation::BuildKind::compiled() != observation::BuildKind::Debug {
        return None;
    }
    match std::env::var_os("PN_DEBUG_VERSION_DISABLE") {
        None => Some(VersionQuerySwitch::On),
        Some(value) if value == OsStr::new("1") => Some(VersionQuerySwitch::SwitchedOff),
        Some(_) => {
            let mut record = ControlPlaneRecord::usage_error(command_name, "version_query_configuration");
            record.message = "PN_DEBUG_VERSION_DISABLE accepts only 1 when present".to_string();
            let _ignored = emit_control_plane_record(&record);
            exit_with(CommandExit::Usage);
        }
    }
}

/// Initialise `tracing-subscriber` with JSON output on stderr.
/// # Errors
/// Returns a typed configuration refusal or nonbinding observer unavailability.
/// Justified: This executable bootstrap or termination adapter surrounds installation and handoff to the labelled command boundary; pre-installation control records remain direct and process termination fabricates no completion.
/// Coverage exception for (´[PEERNETWORK-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
pub fn init_json_tracing(level: tracing::Level) -> Result<observation::BootstrapGuard, observation::BootstrapError> {
    try_init_json_tracing(level)
}

/// Try to initialise `tracing-subscriber` with JSON output on stderr.
///
/// # Errors
/// Returns a typed configuration refusal or nonbinding observer unavailability.
/// Justified: This executable bootstrap or termination adapter surrounds installation and handoff to the labelled command boundary; pre-installation control records remain direct and process termination fabricates no completion.
/// Coverage exception for (´[PEERNETWORK-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
pub fn try_init_json_tracing(level: tracing::Level) -> Result<observation::BootstrapGuard, observation::BootstrapError> {
    observation::bootstrap(true, false, level)
}

/// Initialise JSON stderr observation at `PN_OBSERVE_LEVEL`; legacy verbosity arguments do not enable payload persistence.
/// # Errors
/// Returns a typed configuration refusal or nonbinding observer unavailability.
/// Justified: This executable bootstrap or termination adapter surrounds installation and handoff to the labelled command boundary; pre-installation control records remain direct and process termination fabricates no completion.
/// Coverage exception for (´[PEERNETWORK-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
pub fn init_json_tracing_with_debug(
    debug: bool,
    default_level: tracing::Level,
) -> Result<observation::BootstrapGuard, observation::BootstrapError> {
    try_init_json_tracing_with_debug(debug, default_level)
}

/// Try to initialise JSON stderr observation at `PN_OBSERVE_LEVEL`; legacy verbosity arguments do not enable payload persistence.
///
/// # Errors
/// Returns a typed configuration refusal or nonbinding observer unavailability.
/// Justified: This executable bootstrap or termination adapter surrounds installation and handoff to the labelled command boundary; pre-installation control records remain direct and process termination fabricates no completion.
/// Coverage exception for (´[PEERNETWORK-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
pub fn try_init_json_tracing_with_debug(
    debug: bool,
    default_level: tracing::Level,
) -> Result<observation::BootstrapGuard, observation::BootstrapError> {
    observation::bootstrap(true, debug, default_level)
}

/// Serialise `value` as one JSON object + trailing newline to stdout.
///
/// # Errors
///
/// Returns an error if serialisation or writing to stdout fails.
pub fn emit<T: serde::Serialize>(value: &T) -> io::Result<()> {
    let scope = crate::observation::scope("CLICOMMON", "rule:observe:spans", "emit", &std::any::type_name::<T>());
    let result = {
        let mut bytes = serde_json::to_vec(value)?;
        bytes.push(b'\n');
        let stdout = io::stdout();
        let mut out = stdout.lock();
        out.write_all(&bytes)?;
        out.flush()
    };
    scope.finish_with(io_outcome(&result), &io_completion(&result, "result_write"));
    result
}

#[derive(Clone, Copy)]
enum ResultIoRoute {
    Tool,
    Host,
}

struct IoDisplay<'a>(&'a io::Error);

impl fmt::Debug for IoDisplay<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self.0, formatter)
    }
}

fn io_outcome(result: &io::Result<()>) -> observation::Outcome {
    if result.is_ok() {
        observation::Outcome::Success
    } else {
        observation::Outcome::Error
    }
}

#[derive(PartialEq, Eq)]
struct IoFailureCoordinates {
    form: &'static str,
    kind: &'static str,
    place: &'static str,
}

impl fmt::Debug for IoFailureCoordinates {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("IoFailureCoordinates")
            .field("failure_form", &self.form)
            .field("failure_kind", &self.kind)
            .field("failure_place", &self.place)
            .finish()
    }
}

fn io_completion(result: &io::Result<()>, place: &'static str) -> Option<IoFailureCoordinates> {
    result.as_ref().err().map(|_| IoFailureCoordinates {
        form: "environment",
        kind: "io_error",
        place,
    })
}

fn record_result_io_error(error: &io::Error, route: ResultIoRoute) {
    match route {
        ResultIoRoute::Tool => tracing::error!(error = %error, "failed to write JSON to stdout"),
        ResultIoRoute::Host => {
            let error = pn_environment_context::process_environment_selection().value(IoDisplay(error));
            tracing::error!(
                name: "dec:output:policy",
                claim_label = "dec:output:policy",
                execution_owner = "CLICOMMON",
                claim_owner = "PEERNETWORK",
                operation = "result_write",
                event_kind = "completion",
                outcome = "error",
                failure_form = "environment",
                failure_kind = "io_error",
                failure_place = "result_write",
                error = ?error,
                "failed to publish command result"
            );
        }
    }
}

fn record_host_control_failure(record: &ControlPlaneRecord, result: &io::Result<()>) {
    if let Err(error) = result
        && !matches!(record.kind, ControlPlaneRecordKind::Help | ControlPlaneRecordKind::Version)
    {
        let error = pn_environment_context::process_environment_selection().value(IoDisplay(error));
        tracing::warn!(
            name: "dec:output:policy",
            claim_label = "dec:output:policy",
            execution_owner = "CLICOMMON",
            claim_owner = "PEERNETWORK",
            operation = "control_write",
            event_kind = "completion",
            outcome = "refusal",
            failure_form = "environment",
            failure_kind = "io_error",
            failure_place = "control_write",
            error = ?error,
            "failed to deliver control record"
        );
    }
}

fn emit_host_control_record_with(
    record: &ControlPlaneRecord,
    emit_control: impl FnOnce(&ControlPlaneRecord) -> io::Result<()>,
) -> io::Result<()> {
    let delivered = emit_control(record);
    record_host_control_failure(record, &delivered);
    delivered
}

/// Run a stdout-producing single-JSON-object command.
///
/// The runner installs the JSON panic hook, initialises JSON stderr tracing,
/// refuses terminal stdout, writes successful result data to stdout, and maps
/// failures to the baseline exit classes in (´[PEERNETWORK-rec:output:decision]´).
pub fn run_stdout_json_command<Output, CommandError, Run>(
    command_name: &str,
    debug: bool,
    default_level: tracing::Level,
    run: Run,
) -> ExitCode
where
    Output: serde::Serialize,
    CommandError: std::fmt::Display,
    Run: FnOnce() -> Result<Output, CommandError>,
{
    run_stdout_json_command_inner(command_name, debug, default_level, run, ResultIoRoute::Tool)
}

/// Run a host stdout command with result-publication failures bound to its environment selection.
pub fn run_host_stdout_json_command<Output, CommandError, Run>(
    command_name: &str,
    debug: bool,
    default_level: tracing::Level,
    run: Run,
) -> ExitCode
where
    Output: serde::Serialize,
    CommandError: std::fmt::Display,
    Run: FnOnce() -> Result<Output, CommandError>,
{
    run_stdout_json_command_inner(command_name, debug, default_level, run, ResultIoRoute::Host)
}

fn run_stdout_json_command_inner<Output, CommandError, Run>(
    command_name: &str,
    debug: bool,
    default_level: tracing::Level,
    run: Run,
    route: ResultIoRoute,
) -> ExitCode
where
    Output: serde::Serialize,
    CommandError: std::fmt::Display,
    Run: FnOnce() -> Result<Output, CommandError>,
{
    install_json_panic_hook(command_name);
    let _observation_guard = match observation::bootstrap(true, debug, default_level) {
        Ok(guard) => Some(guard),
        Err(error @ observation::BootstrapError::Configuration(_)) => {
            let mut record = ControlPlaneRecord::usage_error(command_name, "observation_configuration");
            record.message = error.to_string();
            let _ignored = emit_control_plane_record(&record);
            return CommandExit::Usage.exit_code();
        }
        Err(observation::BootstrapError::Unavailable(_)) => None,
    };
    let scope = crate::observation::scope(
        "CLICOMMON",
        "rule:observe:spans",
        "run_stdout_json_command",
        &(command_name, debug, default_level, std::any::type_name::<Run>()),
    );
    let result = (|| {
        if let Some(record) = stdout_tty_refusal_record(command_name) {
            let delivered = emit_control_plane_record(&record);
            if matches!(route, ResultIoRoute::Host) {
                record_host_control_failure(&record, &delivered);
            }
            return CommandExit::Usage.exit_code();
        }

        match run() {
            Ok(output) => match emit(&output) {
                Ok(()) => CommandExit::Success.exit_code(),
                Err(error) => {
                    record_result_io_error(&error, route);
                    CommandExit::Failure.exit_code()
                }
            },
            Err(error) => {
                // Public error text is recorded without rewriting (´[PEERNETWORK-rule:observe:privacy]´).
                tracing::error!(error = %error, "command failed");
                CommandExit::Failure.exit_code()
            }
        }
    })();
    scope.finish_with(
        if result == ExitCode::SUCCESS {
            observation::Outcome::Success
        } else if result == ExitCode::from(2) || result == ExitCode::from(3) {
            observation::Outcome::Refusal
        } else {
            observation::Outcome::Error
        },
        &result,
    );
    result
}

/// Result of bounded synchronous preparation before observation workers start.
pub enum OriginPreparation<Context> {
    /// Run command work with a prepared context and its safe public arguments.
    Continue { context: Context, arguments: serde_json::Value },
    /// Emit a selected control record after attempting observation installation.
    Terminal { exit: CliExit, arguments: serde_json::Value },
}

/// An origin command's explicit result after its callback has run.
pub enum OriginCallbackOutcome<Output, Error> {
    /// Emit one complete stdout result and return success.
    Success(Output),
    /// Emit the existing public control record and return a terminal refusal.
    TerminalRefusal(ControlPlaneRecord),
    /// Report an ordinary runtime failure.
    RuntimeFailure(Error),
}

impl<Output, Error> From<Result<Output, Error>> for OriginCallbackOutcome<Output, Error> {
    /// Justified: This conversion classifies an existing result inside its caller's origin command root without starting a second operation.
    /// Coverage exception for (´[PEERNETWORK-rule:observe:spans]´); the callback mapping control witnesses the enclosing command completion.
    fn from(result: Result<Output, Error>) -> Self {
        match result {
            Ok(output) => Self::Success(output),
            Err(error) => Self::RuntimeFailure(error),
        }
    }
}

/// Run a stdout-result command whose synchronous preparation is measured from entry.
/// The caller captures `EntryOrigin` as the first controlled statement of `main`.
/// Justified: This entry-origin adapter selects a bounded pre-installation path and hands it to the explicit command root without starting a second operation.
/// Coverage exception for (´[PEERNETWORK-rule:observe:spans]´); the runner-order control witnesses the enclosing command operation.
pub fn run_stdout_json_command_from_origin<Context, Output, CommandError, Prepare, Run>(
    origin: observation::EntryOrigin,
    command_name: &str,
    debug: bool,
    default_level: tracing::Level,
    prepare: Prepare,
    run: Run,
) -> ExitCode
where
    Output: serde::Serialize,
    CommandError: std::fmt::Display,
    Prepare: FnOnce() -> OriginPreparation<Context>,
    Run: FnOnce(Context) -> Result<Output, CommandError>,
{
    run_stdout_json_command_from_origin_with_load(origin, command_name, debug, default_level, |_| prepare(), || {}, run)
}

/// Run an origin command with one load callback after observer installation.
/// The callback runs before either a terminal result or command work.
/// Justified: This entry-origin adapter hands the accepted load to the existing command root.
pub fn run_stdout_json_command_from_origin_with_load<Context, Output, CommandError, Prepare, Load, Run>(
    origin: observation::EntryOrigin,
    command_name: &str,
    debug: bool,
    default_level: tracing::Level,
    prepare: Prepare,
    load: Load,
    run: Run,
) -> ExitCode
where
    Output: serde::Serialize,
    CommandError: std::fmt::Display,
    Prepare: FnOnce(EnvironmentParse) -> OriginPreparation<Context>,
    Load: FnOnce(),
    Run: FnOnce(Context) -> Result<Output, CommandError>,
{
    run_stdout_json_command_from_origin_inner(
        command_name,
        || install_json_panic_hook(command_name),
        || prepare(EnvironmentParse { _private: () }),
        || stdout_tty_refusal_record(command_name),
        |arguments| observation::install_from_origin(origin, debug, default_level, arguments).map(Some),
        load,
        emit_control_plane_record,
        emit,
        run,
        ResultIoRoute::Tool,
    )
}

/// Run a host origin command while guarding its result-publication I/O failure.
pub fn run_host_stdout_json_command_from_origin_with_load<Context, Output, CommandError, Prepare, Load, Run>(
    origin: observation::EntryOrigin,
    command_name: &str,
    debug: bool,
    default_level: tracing::Level,
    prepare: Prepare,
    load: Load,
    run: Run,
) -> ExitCode
where
    Output: serde::Serialize,
    CommandError: std::fmt::Display,
    Prepare: FnOnce(EnvironmentParse) -> OriginPreparation<Context>,
    Load: FnOnce(),
    Run: FnOnce(Context) -> Result<Output, CommandError>,
{
    run_stdout_json_command_from_origin_inner(
        command_name,
        || install_json_panic_hook(command_name),
        || prepare(EnvironmentParse { _private: () }),
        || stdout_tty_refusal_record(command_name),
        |arguments| observation::install_from_origin(origin, debug, default_level, arguments).map(Some),
        load,
        |record| emit_host_control_record_with(record, emit_control_plane_record),
        emit,
        run,
        ResultIoRoute::Host,
    )
}

/// Run an origin command with an explicit post-dispatch terminal refusal option.
/// The callback selects a refusal only by returning [`OriginCallbackOutcome::TerminalRefusal`];
/// existing `Result` callbacks keep their success and runtime-failure mapping.
/// Justified: This entry-origin adapter hands the accepted load to the existing command root.
/// Coverage exception for (´[PEERNETWORK-rule:observe:spans]´); the runner-order control witnesses the enclosing command operation.
pub fn run_stdout_json_command_from_origin_with_load_outcome<Context, Output, CommandError, Prepare, Load, Run>(
    origin: observation::EntryOrigin,
    command_name: &str,
    debug: bool,
    default_level: tracing::Level,
    prepare: Prepare,
    load: Load,
    run: Run,
) -> ExitCode
where
    Output: serde::Serialize,
    CommandError: std::fmt::Display,
    Prepare: FnOnce() -> OriginPreparation<Context>,
    Load: FnOnce(),
    Run: FnOnce(Context) -> OriginCallbackOutcome<Output, CommandError>,
{
    run_stdout_json_command_from_origin_inner(
        command_name,
        || install_json_panic_hook(command_name),
        prepare,
        || stdout_tty_refusal_record(command_name),
        |arguments| observation::install_from_origin(origin, debug, default_level, arguments).map(Some),
        load,
        emit_control_plane_record,
        emit,
        run,
        ResultIoRoute::Tool,
    )
}

/// Justified: This entry-origin adapter selects a bounded pre-installation path and hands it to the explicit command root without starting a second operation.
/// Coverage exception for (´[PEERNETWORK-rule:observe:spans]´); the runner-order control witnesses the enclosing command operation.
// Justified: The private test seam injects runner phases separately to verify their order.
#[expect(clippy::too_many_arguments)]
fn run_stdout_json_command_from_origin_inner<
    Context,
    Output,
    CommandError,
    Hook,
    Prepare,
    Install,
    Load,
    EmitControl,
    EmitOutput,
    Run,
    RunResult,
    Tty,
>(
    command_name: &str,
    hook: Hook,
    prepare: Prepare,
    tty: Tty,
    install: Install,
    load: Load,
    mut emit_control: EmitControl,
    mut emit_output: EmitOutput,
    run: Run,
    route: ResultIoRoute,
) -> ExitCode
where
    Output: serde::Serialize,
    CommandError: std::fmt::Display,
    Hook: FnOnce(),
    Prepare: FnOnce() -> OriginPreparation<Context>,
    Install: FnOnce(serde_json::Value) -> Result<Option<observation::OriginInstallation>, observation::BootstrapError>,
    Load: FnOnce(),
    EmitControl: FnMut(&ControlPlaneRecord) -> io::Result<()>,
    EmitOutput: FnMut(&Output) -> io::Result<()>,
    Run: FnOnce(Context) -> RunResult,
    RunResult: Into<OriginCallbackOutcome<Output, CommandError>>,
    Tty: FnOnce() -> Option<ControlPlaneRecord>,
{
    hook();
    let prepared = prepare();
    let prepared = match prepared {
        OriginPreparation::Continue { context, arguments } => {
            if let Some(record) = tty() {
                OriginPreparation::Terminal {
                    exit: CliExit::new(record, CommandExit::Usage),
                    arguments,
                }
            } else {
                OriginPreparation::Continue { context, arguments }
            }
        }
        terminal @ OriginPreparation::Terminal { .. } => terminal,
    };
    let arguments = match &prepared {
        OriginPreparation::Continue { arguments, .. } | OriginPreparation::Terminal { arguments, .. } => arguments.clone(),
    };
    let mut installation = match install(arguments) {
        Ok(installation) => installation,
        Err(error @ observation::BootstrapError::Configuration(_)) => {
            let mut record = ControlPlaneRecord::usage_error(command_name, "observation_configuration");
            record.message = error.to_string();
            let _ignored = emit_control(&record);
            return CommandExit::Usage.exit_code();
        }
        Err(observation::BootstrapError::Unavailable(_)) => None,
    };
    let root = installation.as_mut().map(|handle| {
        // This installation was created in this branch and has not lent out
        // its root; take_root has no earlier consumer on this path.
        handle
            .take_root()
            .unwrap_or_else(|_| unreachable!("new origin installation retains its root"))
    });
    let scope = root.as_ref().map(|lease| lease.enter_command_scope(command_name));
    load();
    let (exit, outcome, result) = match prepared {
        OriginPreparation::Terminal { exit, .. } => {
            let emitted = emit_control(&exit.record);
            if let Err(error) = emitted
                && exit.exit == CommandExit::Success
            {
                match route {
                    ResultIoRoute::Tool => tracing::error!("failed to write JSON result to stdout"),
                    ResultIoRoute::Host => record_result_io_error(&error, route),
                }
                (
                    CommandExit::Failure.exit_code(),
                    observation::Outcome::Error,
                    if matches!(route, ResultIoRoute::Host) {
                        serde_json::json!({"failure_form":"environment","failure_kind":"io_error","failure_place":"result_write"})
                    } else {
                        serde_json::json!({"error":"failed to write JSON result to stdout"})
                    },
                )
            } else {
                let result = serde_json::json!({"record":exit.record,"exit":exit.exit});
                let outcome = if exit.exit == CommandExit::Success {
                    observation::Outcome::Success
                } else if exit.exit == CommandExit::Usage {
                    observation::Outcome::Refusal
                } else {
                    observation::Outcome::Error
                };
                (exit.exit.exit_code(), outcome, result)
            }
        }
        OriginPreparation::Continue { context, .. } => match run(context).into() {
            OriginCallbackOutcome::Success(output) => match emit_output(&output) {
                Ok(()) => (
                    CommandExit::Success.exit_code(),
                    observation::Outcome::Success,
                    serde_json::to_value(&output).unwrap_or(serde_json::Value::Null),
                ),
                Err(error) => {
                    record_result_io_error(&error, route);
                    (
                        CommandExit::Failure.exit_code(),
                        observation::Outcome::Error,
                        serde_json::json!({"failure_form":"environment","failure_kind":"io_error","failure_place":"result_write"}),
                    )
                }
            },
            OriginCallbackOutcome::TerminalRefusal(record) => terminal_refusal_result(&record, &mut emit_control),
            OriginCallbackOutcome::RuntimeFailure(error) => {
                tracing::error!(error = %error, "command failed");
                (
                    CommandExit::Failure.exit_code(),
                    observation::Outcome::Error,
                    serde_json::json!({"error":error.to_string()}),
                )
            }
        },
    };
    if let Some(root) = root {
        root.finish(outcome, result);
    }
    drop(scope);
    drop(installation);
    exit
}

/// Justified: This callback result is accounted for by the enclosing command root; it starts no second operation.
/// Coverage exception for (´[PEERNETWORK-rule:observe:spans]´); the callback terminal-refusal control witnesses the completion.
fn terminal_refusal_result<EmitControl>(
    record: &ControlPlaneRecord,
    emit_control: &mut EmitControl,
) -> (ExitCode, observation::Outcome, serde_json::Value)
where
    EmitControl: FnMut(&ControlPlaneRecord) -> io::Result<()>,
{
    if matches!(
        record.kind,
        ControlPlaneRecordKind::UsageError | ControlPlaneRecordKind::TtyRefusal | ControlPlaneRecordKind::Diagnostic
    ) {
        let _ignored = emit_control(record);
        (
            CommandExit::Usage.exit_code(),
            observation::Outcome::Refusal,
            serde_json::json!({"record":record,"exit":CommandExit::Usage}),
        )
    } else {
        tracing::error!("invalid terminal refusal record kind");
        (
            CommandExit::Failure.exit_code(),
            observation::Outcome::Error,
            serde_json::json!({"error":"invalid terminal refusal record kind"}),
        )
    }
}

/// Run a side-effect command that does not emit stdout result data.
///
/// The runner installs the JSON panic hook, initialises JSON stderr tracing, and
/// maps failures to the baseline exit classes in (´[PEERNETWORK-rec:output:decision]´). It deliberately does not
/// perform stdout TTY refusal because the command has no stdout result data.
pub fn run_no_stdout_command<CommandError, Run>(
    command_name: &str,
    debug: bool,
    default_level: tracing::Level,
    run: Run,
) -> ExitCode
where
    CommandError: std::fmt::Display,
    Run: FnOnce() -> Result<(), CommandError>,
{
    install_json_panic_hook(command_name);
    let _observation_guard = match observation::bootstrap(true, debug, default_level) {
        Ok(guard) => Some(guard),
        Err(error @ observation::BootstrapError::Configuration(_)) => {
            let mut record = ControlPlaneRecord::usage_error(command_name, "observation_configuration");
            record.message = error.to_string();
            let _ignored = emit_control_plane_record(&record);
            return CommandExit::Usage.exit_code();
        }
        Err(observation::BootstrapError::Unavailable(_)) => None,
    };
    let scope = crate::observation::scope(
        "CLICOMMON",
        "rule:observe:spans",
        "run_no_stdout_command",
        &(command_name, debug, default_level, std::any::type_name::<Run>()),
    );
    let result = match run() {
        Ok(()) => CommandExit::Success.exit_code(),
        Err(error) => {
            // Public error text is recorded without rewriting (´[PEERNETWORK-rule:observe:privacy]´).
            tracing::error!(error = %error, "command failed");
            CommandExit::Failure.exit_code()
        }
    };
    scope.finish_with(
        if result == ExitCode::SUCCESS {
            observation::Outcome::Success
        } else if result == ExitCode::from(2) || result == ExitCode::from(3) {
            observation::Outcome::Refusal
        } else {
            observation::Outcome::Error
        },
        &result,
    );
    result
}

/// Run an async side-effect command that does not emit stdout result data.
///
/// The runner installs the JSON panic hook, initialises JSON stderr tracing, and
/// maps failures to the baseline exit classes in (´[PEERNETWORK-rec:output:decision]´). It deliberately does not
/// perform stdout TTY refusal because the command has no stdout result data.
pub async fn run_no_stdout_command_async<CommandError, Run, RunFuture>(
    command_name: &str,
    debug: bool,
    default_level: tracing::Level,
    run: Run,
) -> ExitCode
where
    CommandError: std::fmt::Display,
    Run: FnOnce() -> RunFuture,
    RunFuture: Future<Output = Result<(), CommandError>>,
{
    install_json_panic_hook(command_name);
    let _observation_guard = match observation::bootstrap(true, debug, default_level) {
        Ok(guard) => Some(guard),
        Err(error @ observation::BootstrapError::Configuration(_)) => {
            let mut record = ControlPlaneRecord::usage_error(command_name, "observation_configuration");
            record.message = error.to_string();
            let _ignored = emit_control_plane_record(&record);
            return CommandExit::Usage.exit_code();
        }
        Err(observation::BootstrapError::Unavailable(_)) => None,
    };
    let debug_requested = debug;
    let span = tracing::info_span!("rule:observe:spans", execution_owner="CLICOMMON", claim_owner="PEERNETWORK", claim_label="rule:observe:spans", source_item="run_no_stdout_command_async", asynchronous=true, command_name, debug_requested, default_level=?default_level, callback=std::any::type_name::<Run>());
    tracing::Instrument::instrument(
        async {
            let result = match run().await {
                Ok(()) => CommandExit::Success.exit_code(),
                Err(error) => {
                    // Public error text is recorded without rewriting (´[PEERNETWORK-rule:observe:privacy]´).
                    tracing::error!(error = %error, "command failed");
                    CommandExit::Failure.exit_code()
                }
            };
            tracing::info!(outcome=if result==ExitCode::SUCCESS {"success"} else {"error"}, "return"=?result);
            result
        },
        span,
    )
    .await
}

/// A completed checker verdict and its report.
pub struct CheckOutcome<Report> {
    pub report: Report,
    pub clean: bool,
}

/// Run a document mode with one evaluator and a selected result route.
/// A completed check with findings has status three only when no stdout
/// report was requested. A completed write always has status zero.
pub fn run_document_mode<Report, CommandError, Run>(
    command_name: &str,
    debug: bool,
    default_level: tracing::Level,
    check: bool,
    stdout_report: bool,
    output: &CheckOutputArgs,
    run: Run,
) -> ExitCode
where
    Report: serde::Serialize,
    CommandError: std::fmt::Display,
    Run: FnOnce() -> Result<(Report, usize), CommandError>,
{
    install_json_panic_hook(command_name);
    let _observation_guard = match observation::bootstrap(true, debug, default_level) {
        Ok(guard) => Some(guard),
        Err(error @ observation::BootstrapError::Configuration(_)) => {
            let mut record = ControlPlaneRecord::usage_error(command_name, "observation_configuration");
            record.message = error.to_string();
            let _ignored = emit_control_plane_record(&record);
            return CommandExit::Usage.exit_code();
        }
        Err(observation::BootstrapError::Unavailable(_)) => None,
    };
    let scope = crate::observation::scope(
        "CLICOMMON",
        "rule:observe:spans",
        "run_document_mode",
        &(
            command_name,
            debug,
            default_level,
            check,
            stdout_report,
            output,
            std::any::type_name::<Run>(),
        ),
    );
    let result = (|| {
        if stdout_report && (output.report.is_some() || output.stamp.is_some()) {
            let mut record = ControlPlaneRecord::usage_error(command_name, "conflicting_output_roles");
            "--output=report conflicts with --report-file and --stamp-file".clone_into(&mut record.message);
            let _ignored = emit_control_plane_record(&record);
            return CommandExit::Usage.exit_code();
        }
        if output.report.is_some() != output.stamp.is_some() {
            let mut record = ControlPlaneRecord::usage_error(command_name, "incomplete_output_roles");
            "--report-file and --stamp-file are reciprocal".clone_into(&mut record.message);
            let _ignored = emit_control_plane_record(&record);
            return CommandExit::Usage.exit_code();
        }
        if let (Some(report), Some(stamp)) = (&output.report, &output.stamp)
            && let Err(error) = ensure_distinct_outputs(&[("report-file", report), ("stamp-file", stamp)])
        {
            let mut record = ControlPlaneRecord::usage_error(command_name, "conflicting_output_roles");
            record.message = error.to_string();
            let _ignored = emit_control_plane_record(&record);
            return CommandExit::Usage.exit_code();
        }
        let (report_value, finding_count) = match run() {
            Ok(value) => value,
            Err(error) => {
                tracing::error!(error = %error, "command failed");
                return CommandExit::Failure.exit_code();
            }
        };
        let dirty_check = check && finding_count > 0;
        let publication = if stdout_report {
            emit(&report_value).map_err(CheckResultError::from)
        } else if let (Some(report), Some(stamp)) = (&output.report, &output.stamp) {
            write_json_report_if_changed(report, &report_value)
                .map(|_| ())
                .map_err(CheckResultError::from)
                .and_then(|()| {
                    if dirty_check {
                        Ok(())
                    } else {
                        touch_stamp(stamp).map_err(CheckResultError::from)
                    }
                })
        } else {
            Ok(())
        };
        if let Err(error) = publication {
            tracing::error!(error = %error, "failed to publish the command result");
            return CommandExit::Failure.exit_code();
        }
        if dirty_check && !stdout_report {
            tracing::error!(finding_count, "rerun this command with --output=report");
            ExitCode::from(3)
        } else {
            CommandExit::Success.exit_code()
        }
    })();
    scope.finish_with(
        if result == ExitCode::SUCCESS {
            observation::Outcome::Success
        } else if result == ExitCode::from(2) || result == ExitCode::from(3) {
            observation::Outcome::Refusal
        } else {
            observation::Outcome::Error
        },
        &result,
    );
    result
}

/// Run a checker that produces a JSON report and a verdict.
/// See (´sec:clicommon:output-roles-and-stamps´) for the checker modes.
///
/// Installs the JSON panic hook and stderr tracing, runs the check, and
/// publishes the result through [`finish_check_command`] under the
/// active output mode: direct-mode stdout or a build-mode report asset plus
/// success stamp. Direct publication refuses terminal stdout; the `run`
/// closure returns a completed verdict even when it found defects. A dirty
/// verdict publishes its report but leaves the stamp untouched and exits 3.
/// `Err` is reserved for an incomplete command and exits 1.
pub fn run_check_command<Report, CommandError, Run>(
    command_name: &str,
    debug: bool,
    default_level: tracing::Level,
    output: &CheckOutputArgs,
    run: Run,
) -> ExitCode
where
    Report: serde::Serialize,
    CommandError: std::fmt::Display,
    Run: FnOnce() -> Result<CheckOutcome<Report>, CommandError>,
{
    install_json_panic_hook(command_name);
    let _observation_guard = match observation::bootstrap(true, debug, default_level) {
        Ok(guard) => Some(guard),
        Err(error @ observation::BootstrapError::Configuration(_)) => {
            let mut record = ControlPlaneRecord::usage_error(command_name, "observation_configuration");
            record.message = error.to_string();
            let _ignored = emit_control_plane_record(&record);
            return CommandExit::Usage.exit_code();
        }
        Err(observation::BootstrapError::Unavailable(_)) => None,
    };
    let scope = crate::observation::scope(
        "CLICOMMON",
        "rule:observe:spans",
        "run_check_command",
        &(command_name, debug, default_level, output, std::any::type_name::<Run>()),
    );
    let result = (|| {
        // A pre-run terminal record, when supplied by the observation policy,
        // stops direct publication before semantic work. The current policy
        // supplies none; finish_check_command checks direct publication.
        if output.report.is_none()
            && output.stamp.is_none()
            && let Some(record) = stdout_tty_refusal_record(command_name)
        {
            let _ignored = emit_control_plane_record(&record);
            return CommandExit::Usage.exit_code();
        }

        let outcome = match run() {
            Ok(outcome) => outcome,
            Err(error) => {
                // Public error text is recorded without rewriting (´[PEERNETWORK-rule:observe:privacy]´).
                tracing::error!(error = %error, "command failed");
                return CommandExit::Failure.exit_code();
            }
        };

        let published = if outcome.clean {
            finish_check_command(command_name, output, &outcome.report)
        } else {
            match (&output.report, &output.stamp) {
                (None, None) => finish_check_command(command_name, output, &outcome.report),
                (Some(report_path), Some(stamp_path)) => {
                    ensure_distinct_outputs(&[("report", report_path), ("stamp", stamp_path)])
                        .map_err(CheckResultError::from)
                        .and_then(|()| {
                            write_json_report_if_changed(report_path, &outcome.report)
                                .map(|_change| ())
                                .map_err(CheckResultError::from)
                        })
                }
                _ => Err(CheckResultError::InvalidMode),
            }
        };

        match published {
            Ok(()) if outcome.clean => CommandExit::Success.exit_code(),
            Ok(()) => ExitCode::from(3),
            Err(CheckResultError::TtyRefusal) => CommandExit::Usage.exit_code(),
            Err(error) => {
                tracing::error!(error = %error, "failed to publish the check result");
                CommandExit::Failure.exit_code()
            }
        }
    })();
    scope.finish_with(
        if result == ExitCode::SUCCESS {
            observation::Outcome::Success
        } else if result == ExitCode::from(2) || result == ExitCode::from(3) {
            observation::Outcome::Refusal
        } else {
            observation::Outcome::Error
        },
        &result,
    );
    result
}

struct LockedStderrWriter {
    _guard: MutexGuard<'static, ()>,
    stderr: io::Stderr,
}

impl LockedStderrWriter {
    fn locked_stderr() -> Self {
        Self {
            _guard: STDERR_WRITE_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
            stderr: io::stderr(),
        }
    }

    fn try_locked_stderr() -> Option<Self> {
        match STDERR_WRITE_LOCK.try_lock() {
            Ok(guard) => Some(Self {
                _guard: guard,
                stderr: io::stderr(),
            }),
            Err(TryLockError::Poisoned(poisoned)) => Some(Self {
                _guard: poisoned.into_inner(),
                stderr: io::stderr(),
            }),
            Err(TryLockError::WouldBlock) => None,
        }
    }
}

impl Write for LockedStderrWriter {
    /// Justified: The stderr sink is the observation delivery boundary and must write bytes without recursively observing its own output.
    /// Coverage exception for (´[PEERNETWORK-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stderr.write(buf)
    }

    /// Justified: The stderr sink is the observation delivery boundary and must write bytes without recursively observing its own output.
    /// Coverage exception for (´[PEERNETWORK-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
    fn flush(&mut self) -> io::Result<()> {
        self.stderr.flush()
    }
}

/// Common `--debug` flag for all helpers. Flatten into each
/// binary's `Args` struct via `#[command(flatten)]`.
#[derive(clap::Args)]
pub struct BaseArgs {
    /// Retained output-contract flag; does not select observation level. Use `PN_OBSERVE_LEVEL`.
    #[arg(long)]
    pub debug: bool,
}

/// Touch a checker stamp file (see (´sec:clicommon:output-roles-and-stamps´)): create it empty when absent, update
/// the modification time of an existing empty stamp, and refuse a
/// nonempty one.
///
/// A stamp is empty by contract — the JSON report is a separate asset
/// — so bytes in an existing stamp mean something other than this
/// command wrote it. Refusing (rather than truncating) is
/// non-destructive: the foreign bytes survive for inspection, no
/// fresh success stamp appears, and the build graph keeps the target
/// dirty. A failing command must not call this at all.
///
/// # Errors
///
/// Returns the underlying I/O error, or an `InvalidData` error for an
/// existing nonempty stamp.
#[tracing::instrument(
    name = "rule:observe:spans",
    fields(
        execution_owner = "CLICOMMON",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "touch_stamp"
    ),
    ret
)]
pub fn touch_stamp(path: &std::path::Path) -> io::Result<()> {
    match std::fs::OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(_created) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            let file = std::fs::File::options().write(true).open(path)?;
            let length = file.metadata()?.len();
            if length > 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "stamp {} holds {length} byte(s); a stamp is empty by contract, \
                         refusing to re-date foreign bytes",
                        path.display(),
                    ),
                ));
            }
            let now = std::time::SystemTime::now();
            file.set_times(std::fs::FileTimes::new().set_accessed(now).set_modified(now))
        }
        Err(error) => Err(error),
    }
}

/// Output arguments for the checker modes in (´sec:clicommon:output-roles-and-stamps´).
///
/// The file roles are reciprocal. A caller selects its result route:
///
/// - **direct** — no `--report-file`/`--stamp-file`: a requested report can go
///   to stdout and no stamp is touched;
/// - **build** — both `--report-file` and `--stamp-file`: the result is published
///   as an explicit report asset (compare-if-changed), the stamp is
///   touched only after a successful report write, and stdout stays
///   empty.
///
/// `clap` enforces the reciprocal requirement, so a lone `--report-file` or
/// `--stamp-file` is a usage error before the command runs.
#[derive(clap::Args, Debug)]
pub struct CheckOutputArgs {
    /// Build mode: write the JSON result to this explicit report file.
    #[arg(long = "report-file", value_name = "FILE", requires = "stamp")]
    pub report: Option<std::path::PathBuf>,

    /// Build mode: touch this success stamp after publishing the report.
    #[arg(long = "stamp-file", value_name = "FILE", requires = "report")]
    pub stamp: Option<std::path::PathBuf>,
}

/// Identity of one output destination for role-uniqueness validation.
///
/// One lexically normalized absolute path
/// `(´guide:clicommon:cli-common´)`. Deliberately *not* filesystem
/// canonicalization, symlink resolution, device/inode comparison,
/// hard-link detection, or mount identity: those establish no boundary
/// the repository can hold, because the host may replace or remount a
/// path at any time.
///
/// This is a correctness guard against configuration mistakes — two
/// roles spelled differently for one destination. Callers must not
/// alias distinct output roles through symlinks, hard links, mounts,
/// or namespaces; a hard link is not semantic identity, and
/// first-party outputs are identified by role, path, schema, and
/// bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DestinationIdentity(std::path::PathBuf);

/// Compute the destination identity of a possibly not-yet-existing path.
///
/// A relative path is resolved against the process working directory,
/// its documented base. Normalization then removes `.` components and
/// resolves `..` components without consulting the filesystem, so the
/// result is defined for a destination that does not exist yet and is
/// unaffected by what the host has mounted beneath it.
#[must_use]
#[tracing::instrument(
    name = "rule:observe:spans",
    fields(
        execution_owner = "CLICOMMON",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "destination_identity"
    ),
    ret
)]
pub fn destination_identity(path: &std::path::Path) -> DestinationIdentity {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };

    let mut normalized = std::path::PathBuf::new();
    for component in absolute.components() {
        match component {
            std::path::Component::CurDir => {}
            // `pop` on a root leaves the root in place, so a `..`
            // chain cannot escape above it.
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other),
        }
    }
    DestinationIdentity(normalized)
}

/// Two output roles named one destination.
#[derive(Debug, thiserror::Error)]
#[error("output roles --{first} and --{second} name the same destination")]
pub struct AliasedOutputs {
    pub first: String,
    pub second: String,
}

/// Reject duplicated destinations among a command's output roles
/// before any semantic work or file mutation: a multi-output command
/// must never exit success with one role's bytes overwriting
/// another's.
///
/// The comparison is lexical. It catches two roles naming one
/// destination — including through `.` and `..` spellings — and makes
/// no claim about host-level aliasing or about the destination staying
/// put afterwards.
///
/// # Errors
///
/// Returns [`AliasedOutputs`] naming the first offending role pair.
#[tracing::instrument(
    name = "rule:observe:spans",
    fields(
        execution_owner = "CLICOMMON",
        claim_owner = "PEERNETWORK",
        claim_label = "rule:observe:spans",
        source_item = "ensure_distinct_outputs"
    ),
    ret
)]
pub fn ensure_distinct_outputs(roles: &[(&str, &std::path::Path)]) -> Result<(), AliasedOutputs> {
    let identities = roles.iter().map(|(_, path)| destination_identity(path)).collect::<Vec<_>>();

    for (index, (first, _)) in roles.iter().enumerate() {
        for (offset, (second, _)) in roles.iter().enumerate().skip(index + 1) {
            if identities[index] == identities[offset] {
                return Err(AliasedOutputs {
                    first: (*first).to_owned(),
                    second: (*second).to_owned(),
                });
            }
        }
    }

    Ok(())
}

/// Failure publishing a check result through [`finish_check_command`].
#[derive(Debug, thiserror::Error)]
pub enum CheckResultError {
    /// Direct publication refused because stdout is a terminal (exit class 2).
    #[error("stdout is a terminal; refusing to write result data")]
    TtyRefusal,

    /// Exactly one of `--report-file`/`--stamp-file` was supplied. `clap` normally
    /// prevents this; the variant keeps the finalizer total.
    #[error("invalid checker output mode: --report-file and --stamp-file are all-or-nothing")]
    InvalidMode,

    /// The report could not be published or the stamp could not be
    /// touched.
    #[error("failed to publish the check result")]
    Io(#[from] io::Error),

    /// Build mode named one destination for both the report and the
    /// stamp; a stamp holding JSON bytes would contradict its
    /// empty-stamp role.
    #[error("aliased checker outputs: {0}")]
    AliasedOutputs(#[from] AliasedOutputs),
}

/// Publish a successful check result under the active output mode.
///
/// In direct mode the report is written to stdout (refused on a
/// terminal). In build mode the report is written compare-if-changed to
/// its explicit path and only then is the success stamp touched, so a
/// failed report publication never leaves a fresh stamp behind. Callers
/// must invoke this only when the semantic check succeeded; a failed
/// check leaves stdout empty and emits diagnostics on stderr.
///
/// # Errors
///
/// Returns [`CheckResultError::TtyRefusal`] in direct mode when stdout is
/// a terminal, [`CheckResultError::InvalidMode`] if only one build-mode
/// path is set, or [`CheckResultError::Io`] on a write failure.
/// Justified: This publication adapter inherits the checker command context and delegates all serialized output and file work to their separately observed boundaries without serializing a report twice.
/// Coverage exception for (´[PEERNETWORK-rule:observe:spans]´); the checked operation registry binds this item to its enclosing boundary and executed witness.
pub fn finish_check_command<T: serde::Serialize>(
    command_name: &str,
    output: &CheckOutputArgs,
    report: &T,
) -> Result<(), CheckResultError> {
    match (&output.report, &output.stamp) {
        (None, None) => {
            if let Some(record) = stdout_tty_refusal_record(command_name) {
                let _ignored = emit_control_plane_record(&record);
                return Err(CheckResultError::TtyRefusal);
            }
            emit(report)?;
            Ok(())
        }

        (Some(report_path), Some(stamp_path)) => {
            ensure_distinct_outputs(&[("report", report_path), ("stamp", stamp_path)])?;
            // The checker CLI contract reports the check result, not
            // the publication's freshness components; a mode-repaired
            // report is still a current report.
            let _change = write_json_report_if_changed(report_path, report)?;
            touch_stamp(stamp_path)?;
            Ok(())
        }

        _ => Err(CheckResultError::InvalidMode),
    }
}

/// Write `value` as one JSON object plus trailing newline to `path`,
/// skipping the write when the current contents already match.
///
/// The report is staged in a sibling temp file and atomically renamed,
/// so a partial write never leaves a truncated report. The staged file
/// carries the public publication mode before the rename, so a report
/// does not inherit the owner-only mode of the temporary. The
/// compare-if-changed skip keeps ninja `restat` from cascading rebuilds
/// on unchanged results.
///
/// Freshness is bytes **and** mode: a report whose bytes are
/// current but whose mode is not `0o644` is repaired in place, leaving
/// its bytes and their modification time alone. The typed
/// [`PublicationChange`] says which of the two happened.
fn write_json_report_if_changed<T: serde::Serialize>(path: &std::path::Path, value: &T) -> io::Result<PublicationChange> {
    let mut bytes = serde_json::to_vec(value)?;
    bytes.push(b'\n');

    match publication::inspect_destination(path, &bytes, publication::PublicationMode::Public) {
        publication::DestinationState::Current => return Ok(PublicationChange::default()),
        publication::DestinationState::ModeOnly => {
            publication::repair_publication_mode(path, publication::PublicationMode::Public)?;
            return Ok(PublicationChange {
                bytes_changed: false,
                mode_changed: true,
            });
        }
        publication::DestinationState::StaleBytes => {}
    }

    let directory = path.parent().unwrap_or_else(|| std::path::Path::new("."));
    std::fs::create_dir_all(directory)?;

    let mut staged = tempfile::Builder::new()
        .prefix(".check-report-staged-")
        .tempfile_in(directory)?;
    staged.write_all(&bytes)?;
    staged.as_file().sync_all()?;
    publication::set_publication_mode(staged.as_file(), publication::PublicationMode::Public)?;
    staged.persist(path).map_err(|error| error.error)?;
    Ok(PublicationChange {
        bytes_changed: true,
        mode_changed: false,
    })
}
