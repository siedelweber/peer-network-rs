#![doc = include_str!("../README.md")]

use std::fmt;
use std::sync::OnceLock;

use serde_core::Serialize;

#[cfg(feature = "parse")]
mod parse;

#[cfg(feature = "parse")]
pub use parse::{EnvironmentArgs, EnvironmentOption, ParsedEnvironment, parse_from};

static PROCESS_ENVIRONMENT: OnceLock<EnvironmentSelection> = OnceLock::new();

/// A fixed marker for environment content that was not admitted to observation.
pub const ENVIRONMENT_WITHHELD: &str = "[environment withheld]";

/// The environment decision of one successfully parsed command.
#[derive(Clone, Copy, Debug)]
pub struct EnvironmentSelection {
    allowed: bool,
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

    /// Construct a local observation witness without changing the process decision.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub const fn allowed_for_test() -> Self {
        Self { allowed: true }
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
    fn serialize<S: serde_core::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.allowed {
            self.value.serialize(serializer)
        } else {
            serializer.serialize_str(ENVIRONMENT_WITHHELD)
        }
    }
}

/// Return the completed process selection, or denial before completion.
/// Justified: This getter reads inside its caller's operation and cannot independently observe the decision.
#[must_use]
pub fn process_environment_selection() -> EnvironmentSelection {
    PROCESS_ENVIRONMENT.get().copied().unwrap_or(EnvironmentSelection::denied())
}

#[cfg(feature = "parse")]
fn complete_environment_selection(requested: bool) -> EnvironmentSelection {
    *PROCESS_ENVIRONMENT.get_or_init(|| EnvironmentSelection { allowed: requested })
}

#[cfg(test)]
mod tests;
