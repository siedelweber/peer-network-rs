//! Bounded public Elements layouts under (´[PEERNETWORK-amend:devnet:wallet-decoder]´).
//! Closed secret-owning RPC reads do not expose signing or proof verification.

#[cfg(test)]
#[path = "../../../ci/generated/records_operations.rs"]
mod compiled_records_operations;
mod decoder;
mod rpc;
mod rpc_cookie;
mod rpc_http;
mod rpc_json;
mod rpc_observation;
mod rpc_provisioning;
mod rpc_secret;
mod settlement;
pub use decoder::{
    Block, Input, Limits, Output, Refusal, Transaction, TransactionFields, decode_block, decode_transaction, evidence_amount,
};
pub use rpc::{Read, ReadResult, RpcClient, RpcConfig, RpcLimits, RpcLink, RpcRefusal};
pub use rpc_provisioning::Provisioning;
pub use settlement::{Evidence, Observation, PINNING_SUCCESSORS, Pending, Settlement, SettlementRefusal, View};

#[cfg(feature = "fuzzing")]
#[doc(hidden)]
pub use decoder::codec_verdict;
pub mod token;
