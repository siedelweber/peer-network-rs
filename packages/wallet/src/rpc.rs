//! Closed reads through the node-connection proxy for the provisioned trusted Elements service.
use crate::{
    rpc_cookie, rpc_http, rpc_json,
    rpc_observation::{RpcFailurePlace, observe_environment},
    rpc_secret::Buffer,
};
use pn_environment_context::{EnvironmentSelection, EnvironmentValue};
use std::{
    collections::VecDeque,
    fmt,
    net::{IpAddr, SocketAddr, TcpStream},
    os::fd::AsRawFd as _,
    sync::Mutex,
    time::{Duration, Instant},
};

/// Positive finite resource ceilings declared before acquisition or connection.
/// (´def:wallet:rpc-limits´)
#[derive(Clone, Copy, Debug)]
pub struct RpcLimits {
    /// Complete outbound request, including authorization.
    pub request_bytes: usize,
    /// Complete response headers.
    pub header_bytes: usize,
    /// Response header fields.
    pub header_count: usize,
    /// Encoded JSON response bytes.
    pub response_bytes: usize,
    /// JSON nesting depth, counting the envelope.
    pub json_depth: usize,
    /// Aggregate JSON values and object keys.
    pub json_items: usize,
    /// Public decoded chain bytes.
    pub chain_bytes: usize,
    /// One monotonic budget from cookie acquisition through typed decoding.
    pub deadline: Duration,
}

impl Default for RpcLimits {
    /// Justified: Returning the declared finite constants is pure setup inherited by the RPC operation, which records its configured limits.
    fn default() -> Self {
        Self {
            request_bytes: 4096,
            header_bytes: 8192,
            header_count: 64,
            response_bytes: 8_001_024,
            json_depth: 16,
            json_items: 4096,
            chain_bytes: 4_000_000,
            deadline: Duration::from_secs(10),
        }
    }
}

impl RpcLimits {
    fn valid(self) -> bool {
        let cap = Self::default();
        [
            (self.request_bytes, cap.request_bytes),
            (self.header_bytes, cap.header_bytes),
            (self.header_count, cap.header_count),
            (self.response_bytes, cap.response_bytes),
            (self.json_depth, cap.json_depth),
            (self.json_items, cap.json_items),
            (self.chain_bytes, cap.chain_bytes),
        ]
        .into_iter()
        .all(|(value, max)| value > 0 && value <= max)
            && !self.deadline.is_zero()
            && self.deadline <= cap.deadline
    }
}

/// Public protocol or resource outcome; the proxy owns the separate raw-error projection.
/// (´def:wallet:rpc-refusal´)
#[derive(Clone, Debug, PartialEq)]
pub enum RpcRefusal {
    /// Invalid declared configuration or limits.
    Configuration,
    /// Invalid cookie acquisition or representation; secret-lent error text is not exposed.
    Cookie,
    /// Socket operation failed.
    Transport,
    /// The single exchange deadline expired.
    Deadline,
    /// Another call owns the single exchange slot.
    Busy,
    /// Eight attempts in the preceding sixty seconds, before cookie access.
    Attempts,
    /// Request byte ceiling.
    RequestBytes,
    /// Header byte ceiling.
    HeaderBytes,
    /// Header count ceiling.
    HeaderCount,
    /// Response byte ceiling.
    ResponseBytes,
    /// Decoded chain byte ceiling.
    ChainBytes,
    /// Strict HTTP framing failed.
    Http,
    /// Authentication refused; body unread, cookie discarded, no retry.
    Authentication,
    /// A non-admitted public HTTP status.
    Status(u16),
    /// JSON syntax, resource or schema refusal.
    Json,
    /// JSON-RPC version, result/error choice or identifier mismatch.
    Correlation,
    /// Public diagnostic from the trusted service.
    Remote {
        /// Exact integer error code.
        code: i64,
        /// Complete public diagnostic.
        message: String,
        /// Complete bounded public diagnostic data.
        data: Option<serde_json::Value>,
    },
    /// Raw chain layout was refused.
    Decode(crate::Refusal),
    /// Reader held at the named public block because a decoder limit was reached.
    Held {
        /// Public block locator.
        block: [u8; 32],
        /// Exact decoder limit.
        limit: crate::Refusal,
    },
    /// Checked provisioning declaration or raw genesis differs.
    Provisioning,
}

impl fmt::Display for RpcRefusal {
    /// Justified: Only public typed outcomes and trusted public service diagnostics are formatted.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for RpcRefusal {}

/// Host-environment bootstrap settings, separate from the acquired RPC credential.
/// (´def:wallet:rpc-config´)
pub struct RpcConfig {
    link: RpcLink,
    endpoint: EnvironmentValue<String>,
    port: EnvironmentValue<u16>,
    cookie: EnvironmentValue<String>,
    uid: EnvironmentValue<u32>,
    root: std::fs::File,
    selection: EnvironmentSelection,
}

/// The only admitted RPC path case; authentication of the peer belongs to deployment.
/// (´def:wallet:rpc-link´)
#[derive(Clone, Copy, Debug)]
pub enum RpcLink {
    /// Same-host, operator-secured path to the trusted Elements service.
    HostSecured,
}

impl RpcConfig {
    /// Transfer acquired host-environment settings into the client configuration.
    /// (´sig:wallet:rpc-config´)
    /// Justified: The settings are bound to their observation decision before the configuration can be captured.
    #[must_use]
    pub fn new(
        link: RpcLink,
        endpoint: String,
        port: u16,
        root: std::fs::File,
        cookie: String,
        uid: u32,
        selection: EnvironmentSelection,
    ) -> Self {
        Self {
            link,
            endpoint: selection.value(endpoint),
            port: selection.value(port),
            cookie: selection.value(cookie),
            uid: selection.value(uid),
            root,
            selection,
        }
    }
}

impl fmt::Debug for RpcConfig {
    /// Justified: Environment fields and the descriptor number are projected through the bound selection; the directory capability is not formatted.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.link {
            RpcLink::HostSecured => f
                .debug_struct("RpcConfig")
                .field("link", &"host-secured")
                .field("endpoint", &self.endpoint)
                .field("port", &self.port)
                .field("cookie", &self.cookie)
                .field("uid", &self.uid)
                .field("root_fd", &self.selection.value(self.root.as_raw_fd()))
                .finish(),
        }
    }
}

/// Closed public read vocabulary; no arbitrary method, URL or wallet selector.
/// (´def:wallet:rpc-read´)
#[derive(Clone, Debug)]
pub enum Read {
    /// Current chain height.
    BlockCount,
    /// Locator at the given height.
    BlockHash(u64),
    /// Full raw header at the public locator.
    BlockHeader([u8; 32]),
    /// Full raw block at the public locator.
    Block([u8; 32]),
    /// Full raw transaction, located in a declared block.
    Transaction {
        /// Public transaction locator.
        transaction: [u8; 32],
        /// Public inclusion block locator.
        block: [u8; 32],
    },
}

/// Typed public read result with complete decoded layouts.
/// (´def:wallet:rpc-result´)
#[derive(Clone, Debug)]
pub enum ReadResult {
    /// Exact chain height.
    Count(u64),
    /// Display-order locator bytes.
    Hash([u8; 32]),
    /// Complete validated header encoding, without a signature verdict.
    Header(Vec<u8>),
    /// Complete block layout.
    Block(crate::Block),
    /// Complete transaction layout.
    Transaction(crate::Transaction),
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 15)]));
    }
    text
}

fn unhex(value: &serde_json::Value, maximum: usize) -> Result<Vec<u8>, RpcRefusal> {
    let text = value.as_str().ok_or(RpcRefusal::Json)?;
    if text.len() % 2 != 0 {
        return Err(RpcRefusal::Json);
    }
    if text.len() / 2 > maximum {
        return Err(RpcRefusal::ChainBytes);
    }
    text.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            let digit = |byte: u8| match byte {
                b'0'..=b'9' => Ok(byte - b'0'),
                b'a'..=b'f' => Ok(byte - b'a' + 10),
                _ => Err(RpcRefusal::Json),
            };
            Ok(digit(pair[0])? * 16 + digit(pair[1])?)
        })
        .collect()
}

impl Read {
    fn arguments(&self) -> (&'static str, serde_json::Value) {
        use serde_json::json;
        match self {
            Self::BlockCount => ("getblockcount", json!([])),
            Self::BlockHash(height) => ("getblockhash", json!([height])),
            Self::BlockHeader(hash) => ("getblockheader", json!([hex(hash), false])),
            Self::Block(hash) => ("getblock", json!([hex(hash), 0])),
            Self::Transaction { transaction, block } => ("getrawtransaction", json!([hex(transaction), false, hex(block)])),
        }
    }

    /// A block refused at the response-byte ceiling is a declared byte limit
    /// like the decoder's: the reader holds there instead of skipping it.
    fn ceiling(&self, error: RpcRefusal) -> RpcRefusal {
        match (self, error) {
            (Self::Block(block), RpcRefusal::ResponseBytes) => RpcRefusal::Held {
                block: *block,
                limit: crate::Refusal::Bytes,
            },
            (_, error) => error,
        }
    }
}

#[derive(Default)]
struct State {
    attempts: VecDeque<Instant>,
    next_id: u64,
    held: Option<([u8; 32], crate::Refusal)>,
}

impl State {
    fn admit(&mut self, now: Instant) -> Result<u64, RpcRefusal> {
        if let Some((block, limit)) = self.held {
            return Err(RpcRefusal::Held { block, limit });
        }
        while self
            .attempts
            .front()
            .is_some_and(|start| now.saturating_duration_since(*start) >= Duration::from_secs(60))
        {
            self.attempts.pop_front();
        }
        if self.attempts.len() >= 8 {
            return Err(RpcRefusal::Attempts);
        }
        self.attempts.push_back(now);
        self.next_id = self.next_id.checked_add(1).ok_or(RpcRefusal::Attempts)?;
        Ok(self.next_id)
    }
}

/// One service reader, one concurrent exchange, one shared rolling attempt budget.
/// (´def:wallet:rpc-client´)
pub struct RpcClient {
    config: RpcConfig,
    limits: RpcLimits,
    decode: crate::Limits,
    state: Mutex<State>,
    source: rpc_http::Source,
}

impl RpcClient {
    /// Bind finite bounds and bootstrap settings before any file or socket acquisition.
    /// (´sig:wallet:rpc-client´)
    /// # Errors
    /// Refuses invalid limits, nonnumeric endpoints or a zero port.
    #[tracing::instrument(
        name = "sig:design:devnet",
        fields(
            execution_owner = "WALLET",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:devnet",
            operation = "rpc-provisioning",
            rpc_link_case = "host-secured",
            source_item = "rpc::RpcClient::new"
        ),
        ret
    )]
    pub fn new(
        config: RpcConfig,
        limits: RpcLimits,
        decode: crate::Limits,
        provisioning: &crate::Provisioning,
        run: &str,
    ) -> Result<Self, RpcRefusal> {
        if !limits.valid()
            || config.endpoint.borrow_for_use().len() > 64
            || config.endpoint.borrow_for_use().parse::<IpAddr>().is_err()
            || *config.port.borrow_for_use() == 0
            || config.cookie.borrow_for_use().len() > 4096
            || !crate::decoder::valid_limits(decode)
        {
            return Err(RpcRefusal::Configuration);
        }
        provisioning.check(run, decode)?;
        let client = Self {
            config,
            limits,
            decode,
            state: Mutex::new(State::default()),
            source: rpc_http::Source::Monotonic,
        };
        if !provisioning.matches_hash(&client.read(Read::BlockHash(0))?) {
            return Err(RpcRefusal::Provisioning);
        }
        if !matches!(client.read(Read::BlockHeader(provisioning.genesis))?, ReadResult::Header(bytes) if bytes == provisioning.header)
        {
            return Err(RpcRefusal::Provisioning);
        }
        Ok(client)
    }

    /// Perform one closed read; refusals never trigger a retry or password fallback.
    /// (´sig:wallet:rpc-call´)
    /// # Errors
    /// Returns a typed protocol, service or limit refusal; held block readers remain held.
    #[tracing::instrument(
        name = "sig:design:devnet",
        fields(
            execution_owner = "WALLET",
            claim_owner = "PEERNETWORK",
            claim_label = "sig:design:devnet",
            operation = "rpc-read",
            source_item = "rpc::RpcClient::read"
        ),
        ret
    )]
    pub fn read(&self, request: Read) -> Result<ReadResult, RpcRefusal> {
        let (start, observed) = self.source.admission();
        let (method, params) = request.arguments();
        let mut status = None;
        let mut result_bytes = 0;
        let result = (|| {
            let mut state = self.state.try_lock().map_err(|_| RpcRefusal::Busy)?;
            let id = state.admit(start)?;
            let deadline = self.source.fixed(start, self.limits.deadline)?;
            let value = self
                .exchange(method, &params, id, &deadline, &mut status, &mut result_bytes)
                .map_err(|error| request.ceiling(error));
            let result = match value {
                Ok(value) => self.project(&request, &value),
                Err(error @ RpcRefusal::Held { .. }) => Err(error),
                Err(error) => return Err(error),
            };
            if let Err(RpcRefusal::Held { block, limit }) = &result {
                state.held = Some((*block, *limit));
            }
            deadline.remaining()?;
            result
        })();
        tracing::info!(method, status = ?status, elapsed_ns = observed.elapsed().as_nanos(), result_bytes,
            outcome = if result.is_ok() { "success" } else { "refusal" });
        if let Err(cause) = &result {
            tracing::warn!(method, status=?status, elapsed_ns=observed.elapsed().as_nanos(), result_bytes, cause=?cause, outcome="refusal");
        }
        result
    }

    fn exchange(
        &self,
        method: &str,
        params: &serde_json::Value,
        id: u64,
        deadline: &rpc_http::Deadline,
        status: &mut Option<u16>,
        result_bytes: &mut usize,
    ) -> Result<serde_json::Value, RpcRefusal> {
        // The read's one deadline brackets each synchronous phase: it is checked on entry,
        // after cookie acquisition whatever its outcome, before decoding and on every decoding
        // outcome, so a late success or refusal becomes Deadline. The network phase between
        // them runs on that same instant through the connect budget and the exchange's tokio
        // deadline, and its refusals keep their own causes.
        deadline.remaining()?;
        let cookie = rpc_cookie::acquire(
            &self.config.root,
            self.config.cookie.borrow_for_use().as_bytes(),
            *self.config.uid.borrow_for_use(),
            self.config.selection,
        );
        #[cfg(test)]
        self.source.reach(rpc_http::clock::Stage::Cookie);
        deadline.remaining()?;
        let cookie = cookie?;
        let body = serde_json::to_vec(&serde_json::json!({"jsonrpc":"2.0", "id":id, "method":method, "params":params})).map_err(
            |error| {
                observe_environment(RpcFailurePlace::RequestEncoding, self.config.selection, &error);
                RpcRefusal::Json
            },
        )?;
        let mut credential = Buffer::new(self.limits.request_bytes);
        credential.append(b"Basic ")?;
        cookie.encode_basic(&mut credential)?;
        drop(cookie);
        let length = body.len().to_string();
        // Account the exact serialized request before connecting: the request line,
        // five lowercase `name: value` fields, the blank line and the body.
        let fields = [
            ("host", "localhost".len()),
            ("connection", "close".len()),
            ("content-type", "application/json".len()),
            ("authorization", credential.len()),
            ("content-length", length.len()),
        ];
        let size = "POST / HTTP/1.1\r\n".len()
            + fields.iter().map(|(name, value)| name.len() + value + 4).sum::<usize>()
            + 2
            + body.len();
        if size > self.limits.request_bytes {
            return Err(RpcRefusal::RequestBytes);
        }
        let request = rpc_http::CredentialRequest::new(&credential, body)?;
        drop(credential);
        let endpoint = self.config.endpoint.borrow_for_use().parse::<IpAddr>().map_err(|error| {
            observe_environment(RpcFailurePlace::EndpointParse, self.config.selection, &error);
            RpcRefusal::Configuration
        })?;
        let stream = TcpStream::connect_timeout(
            &SocketAddr::new(endpoint, *self.config.port.borrow_for_use()),
            deadline.nested()?,
        )
        .map_err(|error| {
            observe_environment(RpcFailurePlace::Connect, self.config.selection, &error);
            deadline.connect_error(&error)
        })?;
        let (code, response) = rpc_http::exchange(stream, request, self.limits, deadline.clone(), self.config.selection, status)?;
        *status = Some(code);
        #[cfg(test)]
        self.source.reach(rpc_http::clock::Stage::Response);
        deadline.remaining()?;
        let decoded = rpc_json::parse_with_environment(
            &response,
            self.limits.json_depth,
            self.limits.json_items,
            self.config.selection,
        )
        .and_then(|value| {
            *result_bytes = value
                .get("result")
                .or_else(|| value.get("error"))
                .map_or(0, |value| value.to_string().len());
            rpc_json::envelope(value, code, id)
        });
        #[cfg(test)]
        self.source.reach(rpc_http::clock::Stage::Decoded);
        deadline.remaining().and(decoded)
    }

    /// Typed projection starts within the read's deadline, checked as the exchange returns;
    /// the reader checks it again on every projection outcome, after recording any hold.
    fn project(&self, request: &Read, value: &serde_json::Value) -> Result<ReadResult, RpcRefusal> {
        #[cfg(test)]
        self.source.reach(rpc_http::clock::Stage::Projection);
        match request {
            Read::BlockCount => value.as_u64().map(ReadResult::Count).ok_or(RpcRefusal::Json),
            Read::BlockHash(_) => Ok(ReadResult::Hash(unhex(value, 32)?.try_into().map_err(|_| RpcRefusal::Json)?)),
            Read::BlockHeader(_) => {
                let bytes = unhex(value, self.limits.chain_bytes)?;
                crate::decoder::decode_header(&bytes, self.decode).map_err(RpcRefusal::Decode)?;
                Ok(ReadResult::Header(bytes))
            }
            Read::Block(block) => {
                let bytes = unhex(value, self.limits.chain_bytes).map_err(|error| {
                    if error == RpcRefusal::ChainBytes {
                        RpcRefusal::Held {
                            block: *block,
                            limit: crate::Refusal::Bytes,
                        }
                    } else {
                        error
                    }
                })?;
                crate::decode_block(&bytes, self.decode)
                    .map(ReadResult::Block)
                    .map_err(|limit| {
                        if matches!(
                            limit,
                            crate::Refusal::Bytes
                                | crate::Refusal::Items
                                | crate::Refusal::Allocation
                                | crate::Refusal::Script
                                | crate::Refusal::Witness
                        ) {
                            RpcRefusal::Held { block: *block, limit }
                        } else {
                            RpcRefusal::Decode(limit)
                        }
                    })
            }
            Read::Transaction { .. } => crate::decode_transaction(&unhex(value, self.limits.chain_bytes)?, self.decode)
                .map(ReadResult::Transaction)
                .map_err(RpcRefusal::Decode),
        }
    }
}

impl fmt::Debug for RpcClient {
    /// Justified: Client formatting exposes a role marker, never bootstrap or socket state.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RpcClient { role: chain-reader }")
    }
}

pub(crate) fn basic(bytes: &[u8], target: &mut Buffer) -> Result<(), RpcRefusal> {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    for part in bytes.chunks(3) {
        let a = part[0];
        let b = part.get(1).copied().unwrap_or(0);
        let c = part.get(2).copied().unwrap_or(0);
        // Encoded credentials go directly into the erasing carrier.
        target.append(&[DIGITS[usize::from(a >> 2)]])?;
        target.append(&[DIGITS[usize::from(((a & 3) << 4) | (b >> 4))]])?;
        target.append(&[if part.len() > 1 {
            DIGITS[usize::from(((b & 15) << 2) | (c >> 6))]
        } else {
            b'='
        }])?;
        target.append(&[if part.len() > 2 { DIGITS[usize::from(c & 63)] } else { b'=' }])?;
    }
    Ok(())
}

#[cfg(test)]
const RECORDS_CATALOGUE: cli_common::observation::OperationCatalogue =
    cli_common::observation::OperationCatalogue::new(&crate::compiled_records_operations::RECORDS_OPERATIONS);
#[cfg(test)]
mod tests {
    use super::*;
    fn decoder_limits() -> crate::Limits {
        crate::Limits {
            bytes: 4_000_000,
            items: 4096,
            script: 10_000,
            witness: 65_536,
            allocation: 134_217_728,
        }
    }
    fn client() -> RpcClient {
        RpcClient {
            config: RpcConfig::new(
                RpcLink::HostSecured,
                "127.0.0.1".into(),
                1,
                std::fs::File::open("/").unwrap(),
                "absent-private-cookie".into(),
                0,
                EnvironmentSelection::denied(),
            ),
            limits: RpcLimits::default(),
            decode: decoder_limits(),
            state: Mutex::new(State::default()),
            source: rpc_http::Source::Monotonic,
        }
    }

    /// An accepted fixture cookie and a local listener that answers each connection with the
    /// next scripted response; it records how many connections it served.
    struct Fixture {
        root: std::path::PathBuf,
        listener: std::net::TcpListener,
        source: rpc_http::Source,
    }

    impl Fixture {
        fn new() -> Self {
            use std::{
                io::Write as _,
                os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _},
            };
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let root = std::env::temp_dir().join(format!(
                "pn-wallet-deadline-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            std::fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(root.join("cookie"))
                .unwrap()
                .write_all(format!("__cookie__:{}", "5e".repeat(32)).as_bytes())
                .unwrap();
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            Self {
                root,
                listener,
                source: rpc_http::Source::controlled(),
            }
        }

        fn reader(&self) -> RpcClient {
            use std::os::unix::fs::MetadataExt as _;
            RpcClient {
                config: RpcConfig::new(
                    RpcLink::HostSecured,
                    "127.0.0.1".into(),
                    self.listener.local_addr().unwrap().port(),
                    std::fs::File::open(&self.root).unwrap(),
                    "cookie".into(),
                    std::fs::metadata(&self.root).unwrap().uid(),
                    EnvironmentSelection::denied(),
                ),
                limits: RpcLimits::default(),
                decode: decoder_limits(),
                state: Mutex::new(State::default()),
                source: self.source.clone(),
            }
        }

        /// One read whose deadline expires when it reaches `stage`, on the controlled clock.
        fn read(
            &self,
            reader: &RpcClient,
            stage: Option<Stage>,
            responses: &[String],
            request: Read,
        ) -> (Result<ReadResult, RpcRefusal>, usize) {
            self.source.expire_at(stage);
            let finished = std::sync::atomic::AtomicBool::new(false);
            let outcome = std::thread::scope(|scope| {
                let server = scope.spawn(|| self.serve(responses, &finished));
                let result = reader.read(request);
                finished.store(true, std::sync::atomic::Ordering::Release);
                (result, server.join().unwrap())
            });
            self.source.expire_at(None);
            outcome
        }

        fn serve(&self, responses: &[String], finished: &std::sync::atomic::AtomicBool) -> usize {
            self.serve_contained(responses, finished, Duration::from_secs(600))
        }

        fn serve_contained(
            &self,
            responses: &[String],
            finished: &std::sync::atomic::AtomicBool,
            containment: Duration,
        ) -> usize {
            use std::io::{Read as _, Write as _};
            let mut served = 0;
            for response in responses {
                let deadline = Instant::now() + containment;
                let mut stream = loop {
                    // Read completion before polling: a connect completed by the reader is already queued, so a poll after completion drains it before stopping.
                    let done = finished.load(std::sync::atomic::Ordering::Acquire);
                    match self.listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            if done {
                                return served;
                            }
                            assert!(
                                Instant::now() < deadline,
                                "HANG awaiting fixture connection or reader completion"
                            );
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        Err(error) => panic!("fixture accept failed: {error}"),
                    }
                };
                stream.set_nonblocking(false).unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(600))).unwrap();
                stream.set_write_timeout(Some(Duration::from_secs(600))).unwrap();
                let mut request = Vec::new();
                let mut byte = [0; 1];
                while !request.ends_with(b"\r\n\r\n")
                    && stream
                        .read(&mut byte)
                        .expect("HANG or I/O failure reading fixture request head")
                        == 1
                {
                    request.push(byte[0]);
                }
                let text = String::from_utf8_lossy(&request).to_ascii_lowercase();
                let length = text
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length:"))
                    .map_or(0, |value| value.trim().parse().unwrap());
                let mut body = vec![0; length];
                stream
                    .read_exact(&mut body)
                    .expect("HANG or I/O failure reading fixture request body");
                if let Err(error) = stream.write_all(response.as_bytes()) {
                    assert!(
                        !matches!(error.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock),
                        "HANG awaiting test response write; last state=response-incomplete"
                    );
                }
                stream.shutdown(std::net::Shutdown::Write).ok();
                while stream.read(&mut byte).unwrap_or_else(|error| {
                    if matches!(error.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) {
                        panic!("HANG awaiting fixture client closure");
                    }
                    0
                }) == 1
                {}
                served += 1;
            }
            served
        }

        /// No connection reached the listener.
        fn untouched(&self) -> bool {
            self.listener
                .accept()
                .is_err_and(|error| error.kind() == std::io::ErrorKind::WouldBlock)
        }
    }

    /// A real connect refusal is logged through the allowed environment projection after a credential request exists, while its caller still sees Transport.
    /// ´test:unit:connect-error-is-environment´
    #[test]
    fn connect_error_is_environment() {
        if std::env::var_os("PN_WALLET_CONNECT_CHILD").is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "rpc::tests::connect_error_is_environment", "--nocapture"])
                .env("PN_WALLET_CONNECT_CHILD", "1")
                .output()
                .unwrap();
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            let records = String::from_utf8(output.stderr).unwrap();
            assert!(records.contains("\"failure_form\":\"environment\""));
            assert!(records.contains("\"failure_place\":\"connect\""));
            let event = records
                .lines()
                .find(|line| line.contains("\"failure_form\":\"environment\""))
                .unwrap();
            let event: serde_json::Value = serde_json::from_str(event).unwrap();
            let error = event["fields"]["error"].to_string();
            assert!(error.contains("ConnectionRefused"));
            assert!(!error.contains("[environment withheld]"));
            return;
        }
        let guard = cli_common::observation::bootstrap(true, false, tracing::Level::TRACE, RECORDS_CATALOGUE).unwrap();
        let fixture = Fixture::new();
        let mut reader = fixture.reader();
        let unused = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = unused.local_addr().unwrap().port();
        drop(unused);
        reader.config.port = EnvironmentSelection::allowed_for_test().value(port);
        reader.config.selection = EnvironmentSelection::allowed_for_test();
        reader.source = rpc_http::Source::Monotonic;
        assert_eq!(reader.read(Read::BlockCount).unwrap_err(), RpcRefusal::Transport);
        drop(guard);
    }

    /// A joined HTTP response decodes the service's complete code, message and data as a Remote answer.
    /// ´test:unit:decoded-remote-after-join-is-exchange´
    #[test]
    fn decoded_remote_after_join_is_exchange() {
        let fixture = Fixture::new();
        let response = answer(
            1,
            "\"error\":{\"code\":-8,\"message\":\"ordinary-service-sentinel\",\"data\":{\"detail\":7}}",
        );
        let (result, served) = fixture.read(&fixture.reader(), None, &[response], Read::BlockCount);
        assert_eq!(served, 1);
        assert_eq!(
            result.unwrap_err(),
            RpcRefusal::Remote {
                code: -8,
                message: "ordinary-service-sentinel".into(),
                data: Some(serde_json::json!({"detail": 7})),
            }
        );
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.root).unwrap();
        }
    }

    use crate::rpc_http::clock::Stage;

    fn answer(id: u64, member: &str) -> String {
        let body = format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},{member}}}");
        format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len())
    }

    /// Claim: On one controlled source per exchange, the admission deadline refuses with the deadline class after a complete request reaches a silent peer, after one head byte, and after head admission before any body byte, closing each incomplete peer. A gated complete response succeeds both without virtual advancement and at the configured budget minus one nanosecond. A pending body read remains admitted at the configured budget minus one nanosecond and refuses at the budget. Advancing a quarter budget at each individually gated body byte refuses on frame four with no later frame; the positive script completes the same response. Each next byte waits for consumption and an unexpired enclosing check, so the count is pinned by the peer rather than the cooperative budget. Real time only contains hangs; no real-network wall-time envelope is claimed.
    /// ´claim:wallet:rpc-deadline-is-fixed-across-phases´
    /// ´test:unit:deadline-phases´
    #[test]
    fn deadline_phases() {
        use crate::rpc_http::clock::{self, Script};
        let body = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":7}";
        for script in [
            Script::Silent,
            Script::Head,
            Script::Body,
            Script::Positive,
            Script::BeforeBudget,
            Script::Budget,
            Script::Quarters,
        ] {
            let fixture = Fixture::new();
            let mut reader = fixture.reader();
            reader.limits.deadline = Duration::from_secs(4);
            let start = fixture.source.admission().0;
            let (result, evidence) = clock::scripted(
                &fixture.listener,
                &fixture.source,
                script,
                reader.limits.deadline,
                body,
                || reader.read(Read::BlockCount),
            );
            assert!(
                evidence.request_bytes > 0 && evidence.written && evidence.closed,
                "{script:?}: {evidence:?}"
            );
            if matches!(script, Script::Positive | Script::BeforeBudget) {
                assert!(matches!(result, Ok(ReadResult::Count(7))), "positive read: {result:?}");
                assert!(
                    evidence.offered == body.len() && evidence.head,
                    "positive response: {evidence:?}"
                );
                assert_eq!(evidence.frames, body.len(), "one frame per released byte");
            } else {
                assert_eq!(result.map(drop), Err(RpcRefusal::Deadline), "{script:?}: {evidence:?}");
                assert!(
                    evidence.offered < body.len(),
                    "refusal precedes peer completion: {script:?}: {evidence:?}"
                );
                match script {
                    Script::Silent => assert_eq!(evidence.head_bytes, 0, "silent peer sends no head"),
                    Script::Head => assert_eq!(evidence.head_bytes, 1, "one admitted head byte"),
                    Script::Body | Script::Budget => assert!(
                        evidence.head && evidence.frames == 0,
                        "body entered without a body byte: {evidence:?}"
                    ),
                    Script::Quarters => assert_eq!(evidence.frames, 4, "fixed deadline at fourth frame; no later frame released"),
                    _ => unreachable!(),
                }
            }
            if script == Script::Budget {
                assert!(
                    evidence.before_budget == Some(start + reader.limits.deadline.checked_sub(Duration::from_nanos(1)).unwrap()),
                    "unexpired enclosing check at budget minus one nanosecond"
                );
                assert_eq!(
                    fixture.source.admission().0,
                    start + reader.limits.deadline,
                    "refusal at exactly configured budget"
                );
            }
            if script == Script::BeforeBudget {
                assert_eq!(
                    fixture.source.admission().0,
                    start + reader.limits.deadline.checked_sub(Duration::from_nanos(1)).unwrap(),
                    "complete read succeeds one nanosecond before the configured budget"
                );
            }
        }
    }

    /// Each synchronous phase is bracketed by the one deadline, on success and refusal alike.
    fn phase_brackets() {
        let fixture = Fixture::new();
        let client = || {
            let mut reader = client();
            reader.source = fixture.source.clone();
            reader
        };
        let trip = std::panic::catch_unwind(|| {
            fixture.serve_contained(&[String::new()], &std::sync::atomic::AtomicBool::new(false), Duration::ZERO)
        });
        let error = trip.expect_err("accept containment must report its named hang");
        let message = error
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| error.downcast_ref::<String>().map(String::as_str))
            .unwrap();
        assert!(
            message.contains("HANG awaiting fixture connection or reader completion"),
            "accept containment names its event: {message}"
        );
        let count = [answer(1, "\"result\":7")];
        let deadline = Err(RpcRefusal::Deadline);
        assert!(matches!(
            fixture.read(&fixture.reader(), None, &count, Read::BlockCount),
            (Ok(ReadResult::Count(7)), 1)
        ));
        // Expired on entry: refused before cookie access, and no connection is opened.
        fixture.source.expire_at(Some(Stage::Admission));
        assert_eq!(fixture.reader().read(Read::BlockCount).map(drop), deadline);
        fixture.source.expire_at(None);
        // Cookie acquisition that ends after expiry, whether it succeeds or fails.
        assert_eq!(
            fixture
                .read(&fixture.reader(), Some(Stage::Cookie), &[], Read::BlockCount)
                .0
                .map(drop),
            deadline
        );
        assert!(fixture.untouched());
        assert_eq!(client().read(Read::BlockCount).unwrap_err(), RpcRefusal::Cookie);
        fixture.source.expire_at(Some(Stage::Cookie));
        assert_eq!(client().read(Read::BlockCount).map(drop), deadline);
        fixture.source.expire_at(None);
        // Decoding that starts after expiry, and decoding outcomes that end after it.
        let remote = answer(1, "\"error\":{\"code\":-8,\"message\":\"m\"}");
        let correlation = answer(9, "\"result\":7");
        let malformed = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{]".to_owned();
        for (stage, response) in [
            (Stage::Response, &count[0]),
            (Stage::Response, &malformed),
            (Stage::Decoded, &count[0]),
            (Stage::Decoded, &malformed),
            (Stage::Decoded, &remote),
            (Stage::Decoded, &correlation),
            (Stage::Projection, &count[0]),
        ] {
            let (result, served) = fixture.read(
                &fixture.reader(),
                Some(stage),
                std::slice::from_ref(response),
                Read::BlockCount,
            );
            assert_eq!((result.map(drop), served), (deadline.clone(), 1), "{stage:?}");
        }
        // The same refusals without advancing the controlled clock keep their own causes.
        for (response, cause) in [(&remote, "Remote"), (&correlation, "Correlation"), (&malformed, "Json")] {
            let (result, _) = fixture.read(&fixture.reader(), None, std::slice::from_ref(response), Read::BlockCount);
            assert!(format!("{:?}", result.unwrap_err()).starts_with(cause));
        }
    }

    /// A block hold is recorded before the closing deadline check and stays sticky after it.
    fn hold_brackets() {
        let fixture = Fixture::new();
        let block = include_bytes!("../fuzz/seeds/dynafed-block");
        let raw = [answer(1, &format!("\"result\":\"{}\"", hex(block)))];
        let held = Err(RpcRefusal::Held {
            block: [1; 32],
            limit: crate::Refusal::Bytes,
        });
        let mut reader = fixture.reader();
        reader.decode.bytes = 1;
        assert_eq!(
            fixture
                .read(&reader, Some(Stage::Projection), &raw, Read::Block([1; 32]))
                .0
                .map(drop),
            Err(RpcRefusal::Deadline)
        );
        assert_eq!(fixture.read(&reader, None, &[], Read::BlockCount).0.map(drop), held);
        // A response-byte refusal belongs to the network phase: it keeps its cause and, for a
        // block, its hold, and the decoding stage after it is never reached.
        let mut reader = fixture.reader();
        reader.limits.response_bytes = 64;
        assert_eq!(
            fixture
                .read(&reader, Some(Stage::Decoded), &raw, Read::Block([1; 32]))
                .0
                .map(drop),
            held
        );
        assert_eq!(fixture.read(&reader, None, &[], Read::BlockCount).0.map(drop), held);
        let mut reader = fixture.reader();
        reader.limits.response_bytes = 16;
        let count = [answer(1, "\"result\":7")];
        assert_eq!(
            fixture
                .read(&reader, Some(Stage::Decoded), &count, Read::BlockCount)
                .0
                .map(drop),
            Err(RpcRefusal::ResponseBytes)
        );
        assert!(fixture.untouched());
    }

    /// Claim: A shared rolling budget permits exactly eight attempts before any cookie access, refuses simultaneous callers, expires at sixty seconds, and retains the named decoder-limit hold; on a controlled clock the read's one deadline refuses on entry, after cookie acquisition whether it succeeds or fails, before decoding, after decoding or a decoding refusal and after projection, while a block's decoder-limit hold is still recorded and stays sticky and network-phase refusals and holds keep their own causes. An injected zero containment names the test server's missing-connection hang. Each fixture read is served only after its declared request body arrives.
    /// ´claim:wallet:rpc-attempts-and-holds-are-shared´
    /// ´test:unit:attempts-and-holds´
    #[test]
    fn attempts_and_holds() {
        let now = Instant::now();
        let mut state = State::default();
        for id in 1..=8 {
            assert_eq!(state.admit(now), Ok(id));
        }
        assert_eq!(state.admit(now + Duration::from_secs(59)), Err(RpcRefusal::Attempts));
        assert_eq!(state.admit(now + Duration::from_secs(60)), Ok(9));
        let reader = client();
        for _ in 0..8 {
            reader.state.lock().unwrap().admit(now).unwrap();
        }
        assert!(matches!(reader.read(Read::BlockCount), Err(RpcRefusal::Attempts)));
        let locked = reader.state.lock().unwrap();
        assert!(matches!(reader.read(Read::BlockCount), Err(RpcRefusal::Busy)));
        drop(locked);
        let mut state = reader.state.lock().unwrap();
        state.held = Some(([3; 32], crate::Refusal::Items));
        drop(state);
        assert_eq!(
            reader.read(Read::BlockCount).unwrap_err(),
            RpcRefusal::Held {
                block: [3; 32],
                limit: crate::Refusal::Items
            }
        );
        phase_brackets();
        hold_brackets();
    }

    /// Claim: Closed read operations select only the five declared raw-mode methods; typed projections refuse null and malformed hex, preserve decoded transactions and blocks, and identify a limiting block, including a block refused at the response-byte ceiling, without accepting unsupported routes.
    /// ´claim:wallet:rpc-reads-have-closed-typed-projections´
    /// ´test:unit:projections´
    #[test]
    fn projections() {
        let mut reader = client();
        let reads = [
            Read::BlockCount,
            Read::BlockHash(0),
            Read::BlockHeader([1; 32]),
            Read::Block([1; 32]),
            Read::Transaction {
                transaction: [2; 32],
                block: [1; 32],
            },
        ];
        assert_eq!(
            reads.iter().map(|read| read.arguments().0).collect::<Vec<_>>(),
            vec![
                "getblockcount",
                "getblockhash",
                "getblockheader",
                "getblock",
                "getrawtransaction"
            ]
        );
        for read in &reads {
            assert_eq!(reader.project(read, &serde_json::Value::Null).unwrap_err(), RpcRefusal::Json);
        }
        assert_eq!(reads[2].arguments().1[1], false);
        assert_eq!(reads[3].arguments().1[1], 0);
        assert_eq!(reads[4].arguments().1[1], false);
        for bad in ["a", "AA", "xx"] {
            assert_eq!(unhex(&serde_json::json!(bad), 32), Err(RpcRefusal::Json));
        }
        assert_eq!(unhex(&serde_json::json!("0011"), 1), Err(RpcRefusal::ChainBytes));
        let tx = include_bytes!("../fuzz/seeds/explicit-nonce");
        assert!(matches!(
            reader.project(&reads[4], &serde_json::json!(hex(tx))),
            Ok(ReadResult::Transaction(_))
        ));
        let block = include_bytes!("../fuzz/seeds/dynafed-block");
        assert!(matches!(
            reader.project(&reads[3], &serde_json::json!(hex(block))),
            Ok(ReadResult::Block(_))
        ));
        reader.decode.bytes = 1;
        assert_eq!(
            reader.project(&reads[3], &serde_json::json!(hex(block))).unwrap_err(),
            RpcRefusal::Held {
                block: [1; 32],
                limit: crate::Refusal::Bytes
            }
        );
        reader.limits.chain_bytes = 1;
        assert_eq!(
            reader.project(&reads[3], &serde_json::json!(hex(block))).unwrap_err(),
            RpcRefusal::Held {
                block: [1; 32],
                limit: crate::Refusal::Bytes
            }
        );
        assert_eq!(
            reads[3].ceiling(RpcRefusal::ResponseBytes),
            RpcRefusal::Held {
                block: [1; 32],
                limit: crate::Refusal::Bytes
            }
        );
        assert_eq!(reads[3].ceiling(RpcRefusal::Transport), RpcRefusal::Transport);
        for read in [&reads[0], &reads[1], &reads[2], &reads[4]] {
            assert_eq!(read.ceiling(RpcRefusal::ResponseBytes), RpcRefusal::ResponseBytes);
        }
        let limits = RpcLimits::default();
        assert!(limits.valid());
        assert!(!RpcLimits { json_items: 0, ..limits }.valid());
        assert!(
            !RpcLimits {
                deadline: Duration::ZERO,
                ..limits
            }
            .valid()
        );
        assert!(
            !RpcLimits {
                response_bytes: usize::MAX,
                ..limits
            }
            .valid()
        );
    }

    /// Claim: Basic encoding writes directly into an erasing buffer and leaves it only as a sensitive header value whose request formats a placeholder; settings use their bound environment formatter, client Debug retains its role, and header, wire and parser refusals retain typed causes without credential bytes.
    /// ´claim:wallet:rpc-secret-carriers-do-not-format-inputs´
    /// ´test:unit:secret-carriers´
    #[test]
    fn secret_carriers() {
        for (bytes, expected) in [
            (b"f".as_slice(), "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foobar", "Zm9vYmFy"),
        ] {
            let mut encoded = Buffer::new(32);
            basic(bytes, &mut encoded).unwrap();
            assert!(encoded.equals(expected.as_bytes()));
        }
        let mut encoded = Buffer::new(1);
        assert_eq!(basic(b"foo", &mut encoded), Err(RpcRefusal::RequestBytes));
        let reader = client();
        assert_eq!(format!("{reader:?}"), "RpcClient { role: chain-reader }");
        assert_eq!(
            format!("{:?}", reader.config),
            "RpcConfig { link: \"host-secured\", endpoint: [environment withheld], port: [environment withheld], cookie: [environment withheld], uid: [environment withheld], root_fd: [environment withheld] }"
        );
        assert_eq!(format!("{encoded:?}"), "SecretRpcBuffer");
        // The Basic exit of (´[PEERNETWORK-cav:devnet:basic-header-exposure]´): the header value is
        // sensitive before any request holds it, the request formats only a placeholder, and
        // a credential the header grammar refuses leaves a typed cause without its bytes.
        let mut credential = Buffer::new(64);
        credential.append(b"Basic ").unwrap();
        basic(b"__cookie__:private", &mut credential).unwrap();
        assert!(credential.equals(b"Basic X19jb29raWVfXzpwcml2YXRl"));
        let header = credential.header().unwrap();
        assert!(header.is_sensitive());
        assert_eq!(format!("{header:?}"), "Sensitive");
        let request = hyper::Request::builder()
            .header(hyper::header::AUTHORIZATION, header)
            .body(())
            .unwrap();
        assert!(!format!("{request:?}").contains("X19jb29raWVfXzpwcml2YXRl"));
        let mut refused = Buffer::new(64);
        refused.append(b"Basic X19jb29r\n").unwrap();
        assert_eq!(refused.header().unwrap_err(), RpcRefusal::Cookie);
        assert_eq!(format!("{}", RpcRefusal::Cookie), "Cookie");
        assert!(std::error::Error::source(&RpcRefusal::Cookie).is_none());
        let private = b"HTTP/1.1 200 private_endpoint_sentinel\r\nprivate_cookie_sentinel\n\r\n";
        assert_eq!(crate::rpc_http::head(private, RpcLimits::default()), Err(RpcRefusal::Http));
        assert_eq!(
            crate::rpc_json::parse(b"{\"private_path_sentinel\":", 16, 4096),
            Err(RpcRefusal::Json)
        );
    }

    /// Settings are bound to the caller's selection, including the directory descriptor number; credential bytes are never stored in the configuration.
    /// ´test:unit:settings-follow-bound-selection´
    #[test]
    fn settings_follow_bound_selection() {
        use std::os::fd::AsRawFd as _;
        use std::os::unix::fs::MetadataExt as _;
        let allowed = EnvironmentSelection::allowed_for_test();
        let fixture = Fixture::new();
        let root = std::fs::File::open(&fixture.root).unwrap();
        let descriptor = root.as_raw_fd();
        let uid = std::fs::metadata(&fixture.root).unwrap().uid();
        let config = RpcConfig::new(
            RpcLink::HostSecured,
            "127.0.0.91".into(),
            42110,
            root,
            "cookie".into(),
            uid,
            allowed,
        );
        let credential = rpc_cookie::acquire(
            &config.root,
            config.cookie.borrow_for_use().as_bytes(),
            *config.uid.borrow_for_use(),
            config.selection,
        )
        .unwrap();
        assert_eq!(credential.len(), 75);
        let observed = format!("{config:?}");
        assert!(observed.contains("endpoint: \"127.0.0.91\""));
        assert!(observed.contains("port: 42110"));
        assert!(observed.contains("cookie: \"cookie\""));
        assert!(observed.contains(&format!("uid: {uid}")));
        assert!(observed.contains(&format!("root_fd: {descriptor}")));
        let denied = RpcConfig::new(
            RpcLink::HostSecured,
            "127.0.0.91".into(),
            42110,
            std::fs::File::open(&fixture.root).unwrap(),
            "cookie".into(),
            uid,
            EnvironmentSelection::denied(),
        );
        let hidden = format!("{denied:?}");
        assert_eq!(hidden.matches("[environment withheld]").count(), 5);
        assert!(!hidden.contains("127.0.0.91"));
    }

    /// Invalid settings and finite limits retain their closed configuration refusal before any acquisition.
    /// ´test:unit:settings-preserve-validation´
    #[test]
    fn settings_preserve_validation() {
        let provisioning = crate::Provisioning {
            binary: String::new(),
            chain: String::new(),
            run: String::new(),
            parameters: std::collections::BTreeMap::new(),
            challenge: Vec::new(),
            genesis: [0; 32],
            header: Vec::new(),
        };
        let cases = [
            (
                "127.0.0.1".to_owned(),
                0,
                "cookie".to_owned(),
                RpcLimits::default(),
                decoder_limits(),
            ),
            (
                "invalid".to_owned(),
                1,
                "cookie".to_owned(),
                RpcLimits::default(),
                decoder_limits(),
            ),
            ("1".repeat(65), 1, "cookie".to_owned(), RpcLimits::default(), decoder_limits()),
            (
                "127.0.0.1".to_owned(),
                1,
                "x".repeat(4097),
                RpcLimits::default(),
                decoder_limits(),
            ),
            (
                "127.0.0.1".to_owned(),
                1,
                "cookie".to_owned(),
                RpcLimits {
                    request_bytes: 0,
                    ..RpcLimits::default()
                },
                decoder_limits(),
            ),
            (
                "127.0.0.1".to_owned(),
                1,
                "cookie".to_owned(),
                RpcLimits::default(),
                crate::Limits {
                    bytes: 0,
                    ..decoder_limits()
                },
            ),
        ];
        for (endpoint, port, cookie, limits, decode) in cases {
            let config = RpcConfig::new(
                RpcLink::HostSecured,
                endpoint,
                port,
                std::fs::File::open("/").unwrap(),
                cookie,
                0,
                EnvironmentSelection::denied(),
            );
            assert!(matches!(
                RpcClient::new(config, limits, decode, &provisioning, "test"),
                Err(RpcRefusal::Configuration)
            ));
        }
    }
}
