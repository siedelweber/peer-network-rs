//! Unserved node admission and bounded control execution boundary.
//!
//! (´def:node:scope´)

use pn_interchange as _;
use toml as _;
use tracing as _;

mod admission;
pub mod control_register;
pub mod control_schema;
mod executor;
pub mod lifecycle;

pub use executor::{EntryError, ExecutionContext, execute};
