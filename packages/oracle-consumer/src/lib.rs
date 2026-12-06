//! Plain oracle-free reading and value comparison contracts.
//! (´[PEERNETWORK-def:api:mock-state-port]´) (´[PEERNETWORK-def:api:mock-value-questions]´)

mod outcome;
mod value;

pub use outcome::{NoMovement, RoutedAnswer};
pub use value::*;
