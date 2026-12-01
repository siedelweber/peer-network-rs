# `cli-common` · `guide:clicommon:cli-common`

`cli-common` is the shared scaffolding every command-line tool in this workspace is built on. It implements the command-line output contract (`[PEERNETWORK-rec:output:decision]`): what may appear on stdout, what must appear on stderr, which exit classes exist, and what must never be printed at all.

The host's minimal compiled version statement and three-form formatter, debug-only `PN_DEBUG_VERSION_DISABLE` setting, and debug load warning are implemented under (`[PEERNETWORK-dec:output:policy]`), (`[PEERNETWORK-amend:output:emission-setting]`) and (`[PEERNETWORK-amend:observe:emission-levels]`). Supplying and verifying a described release tag or source revision at a build invocation and the optional epoch-version query remain owed.

The API descriptions and examples below retain historical baseline cases. The shared replacement under (`[PEERNETWORK-amend:observe:emission-levels]`) and (`[PEERNETWORK-dec:output:policy]`) is implemented in the common boundary: release may disable observation, debug requires it, error delivers terminal errors only, and help/version become stdout results independent of observation, including on terminals. That replacement admits terminal stdout for every command and requires whole-result delivery only with exit zero; TTY refusal examples and status-three stdout reports below are historical baseline behavior; the documents modes and report option are implemented. Under (`[PEERNETWORK-dec:output:policy]`) check modes without --output=report return three on differences with empty stdout and policy-selected count plus fixed report-option hint. Completed writes return zero; --output=report returns the whole operation report with zero on completion, differences or changes included. The explicit roles are --report-file and --stamp-file with their existing rules. A malformed `PN_OBSERVE_DISABLE` value reports usage even beside `PN_OBSERVE_LEVEL`; only the valid disable value `1` beside a level in release is a silent conflict. Debug refuses and reports that value whether or not a level is present. The registered common-boundary controls witness policy selection, inert release off, terminal error filtering and result routing; separately compiled package-scoped recipe controls are registered and implemented.

It is infrastructure, not policy about any particular subject. A helper binary receives its subjects as explicit arguments; shared scaffolding parses argv, emits machine-readable records, publishes outputs and records the declared observation labels.

## The output contract · `sec:clicommon:the-output-contract`

Three rules govern every binary that uses this crate.

1. **Stdout carries result data only.** At most one JSON object plus a trailing newline. A side-effect command writes nothing to stdout.
2. **Everything else is JSON on stderr.** Diagnostics, status, help text, version strings, usage errors, and panic reports are all control-plane records, never prose on stdout.
3. **Three exit classes.** `0` success, `1` failure, `2` usage (including argv errors and terminal-stdout refusal).

Result data is refused when stdout is a terminal, because a JSON result is machine input:

```text
$ my-tool
{"schema":1,"command":"my-tool","kind":"tty_refusal","message":"stdout is a terminal; pipe to a file or another process","fields":{"type":"tty_refusal","exit_code":2,"stream":"stdout"}}
$ echo $?
2
```

Help and version are control-plane data too, so they land on stderr while stdout stays empty and the exit class is success:

```text
$ my-tool --help 2>help.json >result.json
$ echo $?
0
$ cat result.json    # empty
$ head -c 60 help.json
{"schema":1,"command":"my-tool","kind":"help","message":"h
```

A usage-error constructor reports the clap error class. Parser-produced errors keep the clap error class and carry a closed message that names a declared option only where clap's own context names it; they carry no argv bytes:

```text
{"schema":1,"command":"my-tool","kind":"usage_error","message":"invalid command-line arguments","fields":{"type":"usage_error","exit_code":2,"clap_error_kind":"missing_required_argument"}}
```

## Quickstart · `sec:clicommon:quickstart`

A complete helper binary. `BaseArgs` contributes the shared `--debug` flag; `run_stdout_json_command` installs the JSON panic hook, initialises level-controlled JSON stderr observation, refuses terminal stdout, writes the returned value as the single JSON result object, and maps a returned error onto exit class 1 with its full public display text.

```rust,no_run
// Compiled but not executed: `main` parses process argv and installs a
// process-wide panic hook, neither of which belongs in a test harness.
use std::process::ExitCode;

use clap::Parser;
use cli_common::{BaseArgs, parse_args_or_exit, run_stdout_json_command};
use serde::Serialize;

const COMMAND_NAME: &str = "word-count";

#[derive(Parser)]
#[command(name = "word-count", version, about = "Count words in a phrase")]
struct Args {
    #[command(flatten)]
    base: BaseArgs,

    /// The phrase to measure.
    #[arg(long, value_name = "TEXT")]
    phrase: String,
}

#[derive(Serialize)]
struct Report {
    schema: u32,
    words: usize,
}

fn main() -> ExitCode {
    // Installed before parsing: a panic anywhere in the process must
    // still fail closed with one JSON record, never Rust's text hook.
    cli_common::install_json_panic_hook(COMMAND_NAME);
    let args = parse_args_or_exit::<Args>();

    run_stdout_json_command(
        COMMAND_NAME,
        args.base.debug,
        tracing::Level::INFO,
        || -> Result<Report, std::io::Error> {
            Ok(Report {
                schema: 1,
                words: args.phrase.split_whitespace().count(),
            })
        },
    )
}
```

Records are ordinary values, so their shape can be asserted directly:

```rust
use cli_common::{CommandExit, ControlPlaneRecord, ControlPlaneRecordKind};

let record = ControlPlaneRecord::usage_error("my-tool", "missing_required_argument");

assert_eq!(record.kind, ControlPlaneRecordKind::UsageError);
assert_eq!(record.message, "invalid command-line arguments");
assert_eq!(CommandExit::Usage.code(), 2);
```

## Public API tour · `sec:clicommon:public-api-tour`

The crate is a single flat module; `publication` is private and its published items are re-exported here.

### Exit classes · `sec:clicommon:exit-classes`

- `enum CommandExit { Success, Failure, Usage }` — `code(self) -> u8` (0/1/2), `exit_code(self) -> ExitCode`, `from_code(u8) -> Option<Self>`.
- `exit_with(exit: CommandExit) -> !` — terminate with that class.

### Control-plane records · `sec:clicommon:control-plane-records`

- `struct ControlPlaneRecord { schema, command, kind, message, fields }` — `schema` is always `CONTROL_PLANE_SCHEMA` (currently `1`).
- Constructors: `new`, `help`, `version`, `usage_error`, `tty_refusal`, `panic`, `status`, `diagnostic`. `usage_error` fixes its own message; the caller supplies only the clap error class.
- `enum ControlPlaneRecordKind { Help, Version, UsageError, TtyRefusal, Panic, Status, Diagnostic }` and the matching `enum ControlPlaneFields` payloads; `enum StandardStream { Stdout, Stderr }`.
- `emit_control_plane_record(&ControlPlaneRecord) -> io::Result<()>` — one JSON line on stderr under a process-wide write lock. Does not depend on `tracing`, so it is usable before a subscriber exists.
- `struct CliExit { record, exit }` — a record paired with the class to exit under; `new`, `exit_code`.

### Argument parsing · `sec:clicommon:argument-parsing`

- `version_exit_from(args, command, package, version, commit) -> Option<CliExit>` — reads arguments excluding argv0 and returns a successful version record only for a sole `--version`. Empty argv, `-V`, prefixes, assignments, separators and additional arguments do not match; non-UTF-8 arguments are compared without conversion. The caller supplies its own `CARGO_PKG_NAME` and `CARGO_PKG_VERSION`, with an optional compiled commit. The record's `command` identifies the entrypoint and `fields.version` is `PACKAGE VERSION`, followed by ` (commit HASH)` only when a commit is supplied.
- `version_or_exit(command, package, version, commit)` — the same reading over process argv, emitting one JSON line on stderr and exiting 0, or 1 if emission fails. Nonmatching argv returns normally. Hand parsers call before other argv reading or startup work. The host selects observation policy, then its debug-only version-query setting, attempts its load warning after acceptance, and returns the version through the origin runner.
- `parse_args_from<T: Parser, I, A>(args: I) -> Result<T, CliExit>` — clap help, version, and usage failures become a `CliExit` rather than clap's own text output. The caller writes the record and returns the exit code.
- `parse_args_or_exit<T: Parser>() -> T` — the same over process argv, emitting the record and exiting directly.
- `struct BaseArgs { pub debug: bool }` — flatten into a binary's `Args` with `#[command(flatten)]` to gain `--debug`.
- `struct CheckOutputArgs { pub report: Option<PathBuf>, pub stamp: Option<PathBuf> }` — the reciprocal `--report-file` / `--stamp-file` pair for checker binaries.

### Full content and secret carriers · `sec:clicommon:redaction`

The stable section label names the historical redaction contract; public-content observation supersedes that behaviour. With `PN_OBSERVE_LEVEL=trace`, public values, including URL-shaped text, are recorded in full under (`[PEERNETWORK-rule:observe:privacy]`); the former name- and text-based redaction functions are removed. `secrets::PrivateString` and `secrets::PrivateBytes` adopt already secret-owned storage with a finite `SecretRole`, exposing only role and marker through Debug and providing neither Display nor serialization. Their `secret()` methods return the protected carrier, not a public value; each explicit exposure consumer still requires admission under (`[PEERNETWORK-inv:observe:secret-boundary]`).

`observation::bootstrap(enabled, debug, default_level)` belongs to the executable and returns a guard for a bounded final snapshot/drain. `Observation::current()` retrieves its optional context without initializing anything. `Observation::operation` starts a declared context; `work_bytes`, `resources`, `progress` and `finish` account public work and terminal outcomes independently of trace filtering. Resources retain exact, estimated or unavailable accuracy, and duration is inclusive monotonic seconds. The local recorder admits finite metric names and outcomes; queue and sink loss never becomes a command failure. With `PN_OBSERVE_LEVEL` unset or `default`, only WARN/ERROR, command completion costs, metric summaries and observation status are emitted. `PN_OBSERVE_LEVEL=trace` enables full content and content-addressed artifacts; unknown values are refused by the bootstrap. Legacy verbosity arguments do not opt into payload persistence. The final status counts delivered records preceding that status and records lost, per process; stdout and exit are independent of delivery. The local export bridge and coverage are implemented; real services remain held.

The `pn` executable's `--log-environment-context` option is off by default, and executables without the option always deny environment observation. A successful command parse fixes the selection once for the process. Host environment values are bound where they are acquired, so their Debug, JSON and span representations follow that selection; without the option each shows the fixed `[environment withheld]` marker, as does every record's `process_id`. Per-process accounting in a merged stream then depends on the stream's order. The option does not change ordinary domain or exchange fields, standard output, exit status or release observation off. A value borrowed for operational use must not be copied into an ordinary observation field. The panic hook exits the process after a best-effort JSON record, with the available message and location in full inside a secret loan as outside it; it does not classify loans.

### Process scaffolding · `sec:clicommon:process-scaffolding`

- `install_json_panic_hook(command_name: &str)` — replaces Rust's text panic hook with one best-effort JSON record, then exits class 1.
- `tracing_filter(debug: bool, default_level: tracing::Level) -> TracingFilter` — resolves the directive with `RUST_LOG` first, then `--debug`, then the supplied default; the chosen `TracingFilterSource` is reported.
- `init_json_tracing`, `try_init_json_tracing`, `init_json_tracing_with_debug`, `try_init_json_tracing_with_debug` — JSON subscriber on stderr. The `try_` forms return `false` when a subscriber is already installed.
- `stdout_tty_refusal_record(&str) -> Option<ControlPlaneRecord>` and `refuse_if_stdout_is_tty(&str)` — the terminal check as a value, and as an emit-and-exit.
- `emit<T: Serialize>(&T) -> io::Result<()>` — one JSON object plus a trailing newline on stdout.

### Runners · `sec:clicommon:runners`

Each installs the panic hook and the shared observation bootstrap before running the closure; debug affects trace delivery, never public payload inclusion.

- `run_stdout_json_command(name, debug, default_level, run) -> ExitCode` — refuses terminal stdout, then emits the closure's `Ok` value.
- `run_no_stdout_command(name, debug, default_level, run) -> ExitCode` — side-effect command; deliberately performs **no** TTY refusal because it produces no stdout result data.
- `run_no_stdout_command_async(...) -> ExitCode` — the same, awaiting a returned future.
- `run_check_command(name, debug, default_level, &CheckOutputArgs, run) -> ExitCode` — the checker modes in (`sec:clicommon:output-roles-and-stamps`); the closure returns `CheckOutcome { report, clean }` so a completed check with findings exits 3, publishes its report and leaves the stamp untouched.

The opt-in executable entry-origin route under (`[PEERNETWORK-amend:observe:entry-origin]`) is implemented in this package. Capture `observation::EntryOrigin::capture()` as the first executable-controlled statement of `main`, before parsing or hook installation; it reads only the monotonic clock and is same-thread, noncopyable and inert until consumed. `run_stdout_json_command_from_origin(origin, name, debug, default_level, prepare, run) -> ExitCode` installs the existing panic hook, calls bounded synchronous `prepare` once, checks terminal stdout only for `OriginPreparation::Continue { context, arguments }`, and then attempts installation. `run_stdout_json_command_from_origin_with_load(origin, name, debug, default_level, prepare, load, run) -> ExitCode` uses that route and calls `load` once after accepted installation, before a terminal result or command work; `prepare` receives a single `EnvironmentParse` ticket; `EnvironmentParse::parse::<T>(arguments, shared)`, where `shared` is the executable's bound parse view of the same argv, for example without executable-private options, and is the view that determines the decision; the original `arguments` return bound to that decision, for a parser that flattens `EnvironmentArgs` and implements `EnvironmentOption`, parses the whole command and returns the original guarded argv bound to the completed process selection; the plain runner supplies an empty callback. `OriginPreparation::Terminal { exit, arguments }` retains an existing `CliExit` and skips command work and the terminal check. The caller supplies the safe public root arguments and retains private state in its context. `BuildStatement::new(package, revision, tag)` validates the optional compile-time inputs and retains an immutable source statement; `BuildStatement::version()` formats the exact-tagged, untagged or undescribed form. `select_version_query_switch_or_exit(command_name)` returns `None` without reading the setting in release, or `Some(VersionQuerySwitch)` after closed debug-only validation; `VersionQuerySwitch::name()` supplies `on` or `switched_off` for the debug warning. `observation::install_from_origin(origin, debug, default_level, arguments) -> Result<OriginInstallation, BootstrapError>` consumes the origin on one attempt; a successful handle transfers its precreated Command root through `take_root() -> Result<RootLease, RootAlreadyTaken>`, and the lease owns completion before guard drain. Bootstrap and Command include the prefix from zero while their UTC emission remains current. The runner's adopted command span lends that root's ID and start to child spans without another operation. The stdout-terminal refusal check is prefix time rather than a child operation, and the adopted account forwards no work increments: command work records bytes in its own operations. Invalid observation configuration replaces even pending help or version with usage and exit 2; unavailability keeps the selected result without an origin root. Existing runners, their records and no-stdout behavior remain unchanged, and no executable opts in in this package cut. The focused shared-path comparison uses fixed expected records written in the test from the existing paths' output under matching controlled clocks, identifiers and sink outcomes, not two new runs as each other's reference. It does not execute the old public runners; their pinned bodies and existing subprocess output controls retain that evidence. The node lifecycle, its startup barrier and process-level controls remain for the node cut; the eight focused unit controls here do not establish those process claims. The scoped follow-up under (`[PEERNETWORK-amend:observe:entry-origin]`) is implemented: it adds an exact-instant installation-seam control and a private-adoption control, extends the ordinary-span compatibility case, and removes the `adopted_root_id` field in favor of a private hand-off. The adopted span has only `execution_owner`, `claim_owner`, `claim_label`, `source_item` and `command_name` under the existing level rules; public span fields cannot authorize adoption. Eight one-process controls witness the shared decisions, including exact instant transfer and root creation through the private installation seam, with public delegation and the bootstrap body's clock construction and zero start still checked by source reading and pinned bodies, not claimed as executed by the injected seam.

`OriginCallbackOutcome<Output, Error>` is the opt-in callback result with `Success(Output)`, `TerminalRefusal(ControlPlaneRecord)` and `RuntimeFailure(Error)` alternatives. `run_stdout_json_command_from_origin_with_load_outcome(origin, name, debug, default_level, prepare, load, run) -> ExitCode` shares the existing origin root and order. Its explicit refusal emits the supplied public control record under the selected observation policy, produces no stdout result, completes the root as Refusal and returns status two. Help, version, status and panic records cannot serve as callback refusals: supplying one fails the callback route with status one and no stdout result. Existing `Result` callback runners keep their mapping.

### Output roles and stamps · `sec:clicommon:output-roles-and-stamps`

- `destination_identity(&Path) -> DestinationIdentity` — lexical normalisation to an absolute path (relative paths resolve against the process working directory). Not canonicalisation: no symlink resolution, no device or inode comparison.
- `ensure_distinct_outputs(&[(&str, &Path)]) -> Result<(), AliasedOutputs>` — refuses two output roles naming one destination, before any semantic work or file mutation.
- `struct AliasedOutputs { first, second }` — the offending role pair.
- `touch_stamp(&Path) -> io::Result<()>` — create an empty stamp, or re-date an existing empty one. An existing **nonempty** stamp is refused rather than truncated.
- `finish_check_command(name, &CheckOutputArgs, &report) -> Result<(), CheckResultError>` — publishes a successful check result under the active mode.
- `enum CheckResultError { TtyRefusal, InvalidMode, Io, AliasedOutputs }`.

A checker runs in one of exactly two modes:

- **direct** (neither `--report-file` nor `--stamp-file`): the JSON report goes to stdout, refused on a terminal, and no stamp is touched;
- **build** (both): the report is published compare-if-changed to its explicit path and only then is the stamp touched, so a failed report write never leaves a fresh success stamp. Stdout stays empty.

A completed dirty verdict still publishes its report and exits 3, but never touches the stamp. This describes the implemented checker baseline. The implemented documents modes and report option under (`[PEERNETWORK-dec:output:policy]`) replace that direct findings route: check modes without the option retain three and empty stdout on differences; report requests and completed writes return zero. The explicit file pair remains reciprocal, keeps stdout empty and stamps only a clean verdict after report publication; report-request success is not a clean-verdict assertion. An incomplete command returns an error, exits 1 and publishes no verdict.

`clap` enforces the reciprocal requirement, so a lone `--report-file` or `--stamp-file` is a usage error before the command runs. The implemented spellings are --report-file and --stamp-file, with no old-name aliases; the pair conflicts with --output=report. The API fields above retain their names while the parser and its consumers use the new flags.

### Publication · `sec:clicommon:publication`

- `enum PublicationMode { Public, Executable }` — `octal(self) -> u32` yields `0o644` / `0o755`.
- `set_publication_mode(&File, PublicationMode) -> io::Result<()>` — applied exactly, not masked by the umask, before a staged file is renamed into place.
- `struct PublicationAsset<'a> { role, path, bytes }` — one output of a multi-output command; `role` is a stable diagnostic name, never file contents.
- `publish_batch(&[PublicationAsset]) -> Result<Vec<PublicationResult>, BatchPublicationError>` — derives, compares, and stages **every** member before the first rename, so a staging failure changes no destination.
- `struct PublicationChange { bytes_changed, mode_changed }` with `unchanged(self) -> bool`, and `struct PublicationResult { role, path, change }` in input order.
- `enum BatchPublicationError { AliasedOutputs, Stage, Publish }`.

Publication freshness has two components: bytes **and** mode. A destination whose bytes are current but whose mode is wrong is repaired in place, leaving the bytes and their modification time untouched, and the repair is reported separately so it is never mistaken for new content.

## Error handling · `sec:clicommon:error-handling`

Fallible entry points return `io::Result` (`emit`, `emit_control_plane_record`, `touch_stamp`, `set_publication_mode`) or a typed error: `CliExit` for parse control flow, `AliasedOutputs` for role collisions, `CheckResultError` for check publication, and `BatchPublicationError` for batch publication. The batch variants say how far the operation got: `AliasedOutputs` before any filesystem effect, `Stage` with every final destination untouched, and `Publish` after staging succeeded, where earlier members of the batch may already carry new bytes.

The tool runners retain their full error Display contract. The host adapters `run_host_stdout_json_command` and `run_host_stdout_json_command_from_origin_with_load` preserve the result and exit contract while binding result-publication I/O errors to the command’s existing environment selection before the runner’s ERROR record under (`[PEERNETWORK-amend:output:host-result-errors]`). A shared writer that completes and the control helper’s stderr branch carry outcomes and fixed failure fields without error text; a failed host control delivery without a runner error is recorded through the same selection. The current node and credential-generator callbacks return closed public causes and retain their existing renderings. A Display bound is not a classification of a new caller’s error. Secret-loan raw errors must already have their owner’s kind/place projection, and no output scrubber repairs an unprotected operand.

Atomicity limits are stated, not implied. `publish_batch` performs all staging before the first rename, but multiple renames are not one filesystem transaction: a failure partway leaves a partial publication, the command fails, and the next successful run repairs the set.

## What this crate deliberately does not do · `sec:clicommon:what-this-crate-deliberately-does-not-do`

- **No human-readable output mode.** There is no `--format=text`, no pretty printer, and no partially structured mode. Prose on stdout would break the contract even for a successful run.
- **Closed usage diagnostics.** Usage errors keep their class and exit 2 and name a declared option where clap identifies one; the supplied arguments and their values are never written. Private inputs require typed acquisition boundaries; command-line strings are launch settings, not secret carriers.
- **Panic payloads.** The hook includes string payloads even before argument parsing, inside a secret loan as outside it under (`[PEERNETWORK-rule:observe:failure-observation]`); an arbitrary non-string payload has no available Debug representation.
- **No filesystem identity claims.** `destination_identity` is lexical. It catches two roles spelled differently for one destination; it makes no claim about symlinks, hard links, mounts, or a host replacing a path between the check and the write.
- **No path discovery.** Nothing here resolves a repository path from a compiled location; subjects arrive as arguments.
- **No transactional multi-file publication.** See the atomicity limit above.

## Consumers · `sec:clicommon:consumers`

The documents command and execwrap use this package for the command-line output contract (`[PEERNETWORK-rec:output:decision]`).

## Claim areas · `sec:clicommon:areas`

**Section (cli)** · `sec:clicommon:area-cli` If shared CLI claims fail, callers can misclassify exits, expose secrets in control records, or publish incorrect report bytes, permissions and success stamps.
