//! Bounded public Elements layouts under (´[PEERNETWORK-amend:devnet:wallet-decoder]´).
//! Decoding exposes no signing, proof verification or connection to a node.

mod decoder;
pub use decoder::{Block, Input, Limits, Output, Refusal, Transaction, TransactionFields, decode_block, decode_transaction};

#[cfg(feature = "fuzzing")]
#[doc(hidden)]
pub use decoder::codec_verdict;
pub mod token;
