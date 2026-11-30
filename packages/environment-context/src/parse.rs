//! Full command parsing owns the sole production completion route.

use std::ffi::OsString;

use clap::Parser;

use crate::{EnvironmentSelection, EnvironmentValue, complete_environment_selection};

/// The only accepted environment option; its value is read after the full command grammar succeeds.
#[derive(clap::Args)]
pub struct EnvironmentArgs {
    /// Include host environment in operations observation for this invocation.
    #[arg(long, global = true)]
    log_environment_context: bool,
}

/// A command that offers the shared environment option through its own parser.
pub trait EnvironmentOption {
    /// Return the successfully parsed shared option.
    fn environment_args(&self) -> &EnvironmentArgs;
}

/// A parsed command, its completed environment decision and its guarded original arguments.
pub type ParsedEnvironment<T> = (T, EnvironmentSelection, EnvironmentValue<Vec<Vec<u8>>>);

/// Parse the full command grammar before completing the process decision.
///
/// # Errors
/// Returns the parser's original error without completing the decision.
/// Justified: This parser runs inside cli-common's command parse scope before observation installation.
pub fn parse_from<T: Parser + EnvironmentOption>(
    arguments: EnvironmentValue<Vec<OsString>>,
    shared: &EnvironmentValue<Vec<OsString>>,
) -> Result<ParsedEnvironment<T>, clap::Error> {
    let parsed = T::try_parse_from(shared.borrow_for_use())?;
    let selection = complete_environment_selection(parsed.environment_args().log_environment_context);
    let original = arguments.value.into_iter().map(OsString::into_encoded_bytes).collect();
    Ok((parsed, selection, selection.value(original)))
}

#[cfg(test)]
mod tests;
