//! One bounded HTTP/1.1 exchange on a pn-wallet-owned connection through the shared HTTP stack.
//!
//! hyper parses the response; the connection adapter keeps the raw-wire predicates a parser
//! does not keep: CRLF-only lines without folds, the head's byte and field bounds on every
//! status, an exact HTTP/1.1 status line, refused interim responses and no body byte read
//! before the head is admitted.
use crate::{
    rpc::{RpcLimits, RpcRefusal},
    rpc_observation::{RpcFailureKind, RpcFailurePlace, observe_environment, observe_lent},
    rpc_secret::Buffer,
};
use http_body_util::{BodyExt as _, Full, Limited};
use hyper::{
    Request, Response, Version,
    body::{Bytes, Incoming},
    client::conn::http1,
    header,
};
use hyper_util::rt::TokioIo;
use pn_environment_context::EnvironmentSelection;
use std::{
    cell::Cell,
    fmt,
    future::{Future, poll_fn},
    io,
    pin::{Pin, pin},
    rc::Rc,
    task::{Context, Poll, Waker, ready},
    time::{Duration, Instant},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// Owns the credential-bearing request until the scoped exchange has joined.
pub(crate) struct CredentialRequest {
    request: Request<Full<Bytes>>,
    #[cfg(test)]
    guard: Option<TestLoanGuard>,
}

#[cfg(test)]
struct TestLoanGuard(std::sync::Arc<std::sync::Mutex<Vec<&'static str>>>);

#[cfg(test)]
impl Drop for TestLoanGuard {
    fn drop(&mut self) {
        self.0.lock().unwrap().push("loan-drop");
    }
}

impl CredentialRequest {
    pub(crate) fn new(credential: &Buffer, body: Vec<u8>) -> Result<Self, RpcRefusal> {
        let length = body.len().to_string();
        let request = Request::builder()
            .method(hyper::Method::POST)
            .uri("/")
            .header(header::HOST, "localhost")
            .header(header::CONNECTION, "close")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, credential.header()?)
            .header(header::CONTENT_LENGTH, length)
            .body(Full::new(Bytes::from(body)))
            .map_err(|_| {
                observe_lent(RpcFailureKind::HttpBuilder, RpcFailurePlace::RequestConstruction);
                RpcRefusal::Http
            })?;
        Ok(Self {
            request,
            #[cfg(test)]
            guard: None,
        })
    }
}

impl fmt::Debug for CredentialRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("CredentialRequest")
    }
}

/// The reader's clock. Only the monotonic variant is present outside crate tests.
#[derive(Clone)]
pub(crate) enum Source {
    Monotonic,
    #[cfg(test)]
    Controlled(std::sync::Arc<std::sync::Mutex<clock::State>>),
}

/// One deadline fixed at admission; progress never replaces its instant.
#[derive(Clone)]
pub(crate) struct Deadline {
    source: Source,
    at: Instant,
}

impl Source {
    pub(crate) fn admission(&self) -> (Instant, Instant) {
        let observed = Instant::now();
        match self {
            Self::Monotonic => (observed, observed),
            #[cfg(test)]
            Self::Controlled(state) => (state.lock().unwrap().now, observed),
        }
    }

    pub(crate) fn fixed(&self, start: Instant, budget: Duration) -> Result<Deadline, RpcRefusal> {
        let at = start.checked_add(budget).ok_or(RpcRefusal::Configuration)?;
        #[cfg(test)]
        self.reach(clock::Stage::Admission);
        Ok(Deadline {
            source: self.clone(),
            at,
        })
    }
}

impl Deadline {
    pub(crate) fn remaining(&self) -> Result<Duration, RpcRefusal> {
        let now = match &self.source {
            Source::Monotonic => Instant::now(),
            #[cfg(test)]
            Source::Controlled(state) => state.lock().unwrap().now,
        };
        self.at
            .checked_duration_since(now)
            .filter(|duration| !duration.is_zero())
            .ok_or(RpcRefusal::Deadline)
    }

    pub(crate) fn nested(&self) -> Result<Duration, RpcRefusal> {
        let remaining = self.remaining()?;
        match self.source {
            Source::Monotonic => Ok(remaining),
            #[cfg(test)]
            Source::Controlled(_) => Ok(clock::CONTAINMENT),
        }
    }

    pub(crate) fn connect_error(&self, error: &io::Error) -> RpcRefusal {
        match &self.source {
            Source::Monotonic => {}
            #[cfg(test)]
            Source::Controlled(_) => assert!(
                error.kind() != io::ErrorKind::TimedOut,
                "HANG awaiting controlled RPC connection"
            ),
        }
        let _ = error;
        RpcRefusal::Transport
    }

    async fn enclose<T>(&self, future: impl Future<Output = Result<T, RpcRefusal>>) -> Result<T, RpcRefusal> {
        match &self.source {
            Source::Monotonic => tokio::time::timeout_at(tokio::time::Instant::from_std(self.at), future)
                .await
                .unwrap_or(Err(RpcRefusal::Deadline)),
            #[cfg(test)]
            Source::Controlled(state) => {
                let mut future = pin!(future);
                let enclosed = poll_fn(|cx| {
                    // Like Tokio's timeout, a ready inner future wins. The virtual check does
                    // not consume cooperative budget, including after the inner poll exhausts it.
                    if let Poll::Ready(result) = future.as_mut().poll(cx) {
                        return Poll::Ready(result);
                    }
                    let mut state = state.lock().unwrap();
                    if state.now >= self.at {
                        Poll::Ready(Err(RpcRefusal::Deadline))
                    } else {
                        state.waker = Some(cx.waker().clone());
                        let checked = state.now;
                        drop(state);
                        // Signal the checked instant, not a later clock read. Hooks never wait.
                        self.source.reach(clock::Stage::Pending(checked));
                        Poll::Pending
                    }
                });
                tokio::time::timeout(clock::CONTAINMENT, enclosed)
                    .await
                    .expect("HANG awaiting controlled RPC exchange or virtual deadline")
            }
        }
    }
}

/// Scripted time and exchange events, shared with the exchange thread only in crate tests.
#[cfg(test)]
pub(crate) mod clock {
    use super::{Duration, Instant, Source, Waker};
    use std::sync::{Arc, Mutex};

    pub(crate) const CONTAINMENT: Duration = Duration::from_secs(600);

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub(crate) enum Stage {
        Admission,
        Cookie,
        Response,
        Decoded,
        Projection,
        RequestWritten,
        HeadByte,
        HeadReleased,
        BodyFrame,
        Pending(Instant),
    }

    pub(crate) struct State {
        pub(super) now: Instant,
        pub(super) waker: Option<Waker>,
        expire: Option<Stage>,
        hook: Option<Arc<dyn Fn(Stage) + Send + Sync>>,
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub(crate) enum Script {
        Silent,
        Head,
        Body,
        FirstFrame,
        Positive,
        BeforeBudget,
        Budget,
        Quarters,
    }

    #[derive(Debug)]
    pub(crate) struct Evidence {
        pub(crate) request_bytes: usize,
        pub(crate) written: bool,
        pub(crate) head_bytes: usize,
        pub(crate) head: bool,
        pub(crate) frames: usize,
        pub(crate) offered: usize,
        pub(crate) closed: bool,
        pub(crate) before_budget: Option<Instant>,
    }

    enum Event {
        Stage(Stage),
        Finished,
    }

    /// One exchange and one peer. Every body byte follows consumption of the preceding byte
    /// and an unexpired encloser check. No frame bound is inferred from cooperative budgeting.
    pub(crate) fn scripted<T: Send>(
        listener: &std::net::TcpListener,
        source: &Source,
        script: Script,
        budget: Duration,
        body: &[u8],
        read: impl FnOnce() -> T + Send,
    ) -> (T, Evidence) {
        let (send, receive) = std::sync::mpsc::channel();
        let clock = source.clone();
        let stages = send.clone();
        source.on_stage(Arc::new(move |stage| {
            match (script, stage) {
                (Script::Head, Stage::HeadByte)
                | (Script::Body, Stage::HeadReleased)
                | (Script::FirstFrame, Stage::BodyFrame) => clock.advance(budget),
                (Script::Quarters, Stage::BodyFrame) => clock.advance(budget / 4),
                _ => {}
            }
            stages.send(Event::Stage(stage)).unwrap();
        }));
        let outcome = std::thread::scope(|scope| {
            let reader = scope.spawn(move || {
                let result = read();
                send.send(Event::Finished).unwrap();
                result
            });
            let (mut stream, request_bytes) = receive_request(listener);
            let mut evidence = drive_peer(&mut stream, source, script, budget, body, &receive);
            evidence.request_bytes = request_bytes;
            (reader.join().expect("gated reader panicked"), evidence)
        });
        // Drop the callback's source reference; one source encloses one exchange at a time.
        source.on_stage(Arc::new(|_| {}));
        outcome
    }

    fn receive_request(listener: &std::net::TcpListener) -> (std::net::TcpStream, usize) {
        use std::io::Read as _;
        listener.set_nonblocking(true).unwrap();
        let containment = Instant::now() + CONTAINMENT;
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(Instant::now() < containment, "HANG awaiting gated peer connection");
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(error) => panic!("gated peer accept: {error}"),
            }
        };
        stream.set_read_timeout(Some(CONTAINMENT)).unwrap();
        stream.set_write_timeout(Some(CONTAINMENT)).unwrap();
        stream.set_nodelay(true).unwrap();
        let mut request = Vec::new();
        let mut byte = [0];
        while !request.ends_with(b"\r\n\r\n") {
            stream
                .read_exact(&mut byte)
                .expect("HANG or I/O failure awaiting gated request head");
            request.push(byte[0]);
        }
        let request_head = String::from_utf8(request).unwrap().to_ascii_lowercase();
        let length: usize = request_head
            .lines()
            .find_map(|line| line.strip_prefix("content-length:"))
            .expect("gated request declares its body")
            .trim()
            .parse()
            .unwrap();
        stream
            .read_exact(&mut vec![0; length])
            .expect("HANG or I/O failure awaiting gated request body");
        (stream, request_head.len() + length)
    }

    fn send_head(stream: &mut std::net::TcpStream, source: &Source, script: Script, budget: Duration, length: usize) {
        use std::io::Write as _;
        if script == Script::BeforeBudget {
            source.advance(budget.checked_sub(Duration::from_nanos(1)).unwrap());
        }
        if script == Script::Silent {
            // Both complete receipt and the independently signalled flush precede expiry.
            source.advance(budget);
        } else if script == Script::Head {
            stream.write_all(b"H").expect("HANG or I/O failure writing gated head byte");
        } else {
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n")
                .expect("HANG or I/O failure writing gated response head");
        }
    }

    fn drive_peer(
        stream: &mut std::net::TcpStream,
        source: &Source,
        script: Script,
        budget: Duration,
        body: &[u8],
        receive: &std::sync::mpsc::Receiver<Event>,
    ) -> Evidence {
        use std::io::{Read as _, Write as _};
        let start = source.admission().0;
        let before = budget.checked_sub(Duration::from_nanos(1)).unwrap();
        let mut evidence = Evidence {
            request_bytes: 0,
            written: false,
            head_bytes: 0,
            head: false,
            frames: 0,
            offered: 0,
            closed: false,
            before_budget: None,
        };
        let mut boundary_started = false;
        loop {
            let event = receive
                .recv_timeout(CONTAINMENT)
                .expect("HANG awaiting gated exchange stage or completion");
            match event {
                Event::Finished => break,
                Event::Stage(Stage::RequestWritten) => {
                    evidence.written = true;
                    send_head(stream, source, script, budget, body.len());
                }
                Event::Stage(Stage::HeadByte) => evidence.head_bytes += 1,
                Event::Stage(Stage::HeadReleased) => evidence.head = true,
                Event::Stage(Stage::BodyFrame) => evidence.frames += 1,
                Event::Stage(Stage::Pending(checked)) if evidence.head => {
                    if script == Script::Budget {
                        if !boundary_started {
                            boundary_started = true;
                            source.advance(before);
                        } else if evidence.before_budget.is_none() && checked == start + before {
                            evidence.before_budget = Some(checked);
                            source.advance(Duration::from_nanos(1));
                        }
                    } else if matches!(
                        script,
                        Script::FirstFrame | Script::Positive | Script::BeforeBudget | Script::Quarters
                    ) && evidence.offered == evidence.frames
                        && evidence.offered < body.len()
                    {
                        // Only one byte is in flight. The preceding frame's deadline check
                        // returned unexpired; expiry sends no next-byte release signal.
                        stream
                            .write_all(&body[evidence.offered..=evidence.offered])
                            .expect("HANG or I/O failure writing gated body byte");
                        evidence.offered += 1;
                        if evidence.offered == body.len() {
                            stream.shutdown(std::net::Shutdown::Write).unwrap();
                        }
                    }
                }
                Event::Stage(_) => {}
            }
        }
        match stream.read(&mut [0]) {
            Ok(0) => evidence.closed = true,
            Ok(_) => panic!("unexpected bytes after complete gated request"),
            Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => evidence.closed = true,
            Err(error) => panic!("HANG or I/O failure awaiting gated peer closure: {error}"),
        }
        evidence
    }

    impl Source {
        pub(crate) fn controlled() -> Self {
            Self::Controlled(Arc::new(Mutex::new(State {
                now: Instant::now(),
                waker: None,
                expire: None,
                hook: None,
            })))
        }

        pub(crate) fn expire_at(&self, stage: Option<Stage>) {
            if let Self::Controlled(state) = self {
                state.lock().unwrap().expire = stage;
            }
        }

        pub(crate) fn advance(&self, duration: Duration) {
            if let Self::Controlled(state) = self {
                let waker = {
                    let mut state = state.lock().unwrap();
                    state.now += duration;
                    state.waker.take()
                };
                if let Some(waker) = waker {
                    waker.wake();
                }
            }
        }

        pub(crate) fn on_stage(&self, hook: Arc<dyn Fn(Stage) + Send + Sync>) {
            if let Self::Controlled(state) = self {
                state.lock().unwrap().hook = Some(hook);
            }
        }

        pub(crate) fn reach(&self, stage: Stage) {
            if let Self::Controlled(state) = self {
                let (expire, hook) = {
                    let observed = state.lock().unwrap();
                    (observed.expire == Some(stage), observed.hook.clone())
                };
                if expire {
                    self.advance(Duration::from_secs(11));
                }
                if let Some(hook) = hook {
                    hook(stage);
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Head,
    Held,
    Body,
}

/// Raw-wire state of one exchange, shared by the connection adapter and the exchange. The
/// received head is public service data under (´[PEERNETWORK-amend:devnet:rpc-bounds]´), held as
/// ordinary bytes within the head bound.
pub(crate) struct Watch {
    limits: RpcLimits,
    selection: EnvironmentSelection,
    head: Vec<u8>,
    line: usize,
    fields: usize,
    status: u16,
    shared: Rc<SharedWatch>,
}

struct SharedWatch {
    refusal: Cell<Option<RpcRefusal>>,
    refused: Cell<bool>,
    phase: Cell<Phase>,
    waker: Cell<Option<Waker>>,
    written: Cell<usize>,
}

impl SharedWatch {
    fn refuse(&self, cause: RpcRefusal) {
        self.refused.set(true);
        self.refusal.set(Some(cause));
    }

    fn release(&self) {
        self.phase.set(Phase::Body);
        if let Some(waker) = self.waker.take() {
            waker.wake();
        }
    }
}

impl Watch {
    pub(crate) fn new(limits: RpcLimits, selection: EnvironmentSelection) -> Self {
        Self {
            limits,
            selection,
            head: Vec::with_capacity(limits.header_bytes),
            line: 0,
            fields: 0,
            status: 0,
            shared: Rc::new(SharedWatch {
                refusal: Cell::new(None),
                refused: Cell::new(false),
                phase: Cell::new(Phase::Head),
                waker: Cell::new(None),
                written: Cell::new(0),
            }),
        }
    }

    /// Bytes that cannot pass the head terminator, whatever they are.
    fn want(&self) -> usize {
        let matched = [b"\r\n\r".as_slice(), b"\r\n", b"\r"]
            .iter()
            .find(|suffix| self.head.ends_with(suffix))
            .map_or(0, |suffix| suffix.len());
        4 - matched
    }

    /// Admit one head byte; returns whether the head is complete.
    pub(crate) fn admit(&mut self, byte: u8) -> Result<bool, RpcRefusal> {
        if self.head.len() >= self.limits.header_bytes {
            return Err(RpcRefusal::HeaderBytes);
        }
        let previous = self.head.last().copied();
        let start = self.head.len() == self.line;
        self.head.push(byte);
        if (byte == b'\n') != (previous == Some(b'\r')) {
            return Err(RpcRefusal::Http);
        }
        if start && self.line > 0 && byte != b'\r' {
            if byte == b' ' || byte == b'\t' {
                return Err(RpcRefusal::Http);
            }
            self.fields += 1;
            if self.fields > self.limits.header_count {
                return Err(RpcRefusal::HeaderCount);
            }
        }
        // A full head buffer that does not end here cannot finish within the bound; refusing
        // now keeps the cause ahead of the parser's own buffer ceiling.
        let full = self.head.len() == self.limits.header_bytes;
        if byte != b'\n' {
            return if full { Err(RpcRefusal::HeaderBytes) } else { Ok(false) };
        }
        let end = self.head.len();
        let line = &self.head[self.line..end - 2];
        std::str::from_utf8(line).map_err(|error| {
            observe_environment(RpcFailurePlace::HttpExchange, self.selection, &error);
            RpcRefusal::Http
        })?;
        if self.line == 0 {
            self.status = status(line)?;
        } else if overflowing_length(line) {
            // The parser would refuse this as malformed; the declared length is a
            // resource excess, so it keeps the length refusal, before any status.
            return Err(RpcRefusal::ResponseBytes);
        }
        let complete = line.is_empty();
        self.line = end;
        if complete && (100..200).contains(&self.status) {
            return Err(RpcRefusal::Status(self.status));
        }
        if full && !complete {
            return Err(RpcRefusal::HeaderBytes);
        }
        Ok(complete)
    }
}

/// A digit-only Content-Length field whose value does not fit the platform length.
fn overflowing_length(line: &[u8]) -> bool {
    let Some(colon) = line.iter().position(|byte| *byte == b':') else {
        return false;
    };
    let value = line[colon + 1..].trim_ascii();
    line[..colon].eq_ignore_ascii_case(b"content-length")
        && !value.is_empty()
        && value.iter().all(u8::is_ascii_digit)
        && value
            .iter()
            .try_fold(0_usize, |total, digit| {
                total.checked_mul(10)?.checked_add(usize::from(digit - b'0'))
            })
            .is_none()
}

/// An exact HTTP/1.1 status line: three digits, a space and a reason without controls.
fn status(line: &[u8]) -> Result<u16, RpcRefusal> {
    let rest = line.strip_prefix(b"HTTP/1.1 ").ok_or(RpcRefusal::Http)?;
    if rest.len() < 4
        || rest[3] != b' '
        || !rest[..3].iter().all(u8::is_ascii_digit)
        || rest[4..].iter().any(|byte| *byte < 32 || *byte == 127)
    {
        return Err(RpcRefusal::Http);
    }
    Ok(rest[..3].iter().fold(0, |code, digit| code * 10 + u16::from(digit - b'0')))
}

/// The connected stream as hyper sees it: head bytes pass only through the watch.
struct Wire {
    stream: tokio::net::TcpStream,
    watch: Watch,
    #[cfg(test)]
    source: Source,
    #[cfg(test)]
    request_written: bool,
}

fn refused() -> io::Error {
    io::Error::other("wire refusal")
}

impl AsyncRead for Wire {
    /// Justified: Connection plumbing inside the instrumented RPC read; per-read observation would record transport fragments rather than public outcomes.
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let watch = &mut this.watch;
        if watch.shared.refused.get() {
            return Poll::Ready(Err(refused()));
        }
        match watch.shared.phase.get() {
            Phase::Body => Pin::new(&mut this.stream).poll_read(cx, buf),
            Phase::Held => {
                watch.shared.waker.set(Some(cx.waker().clone()));
                Poll::Pending
            }
            Phase::Head if buf.remaining() == 0 => Poll::Ready(Ok(())),
            Phase::Head => {
                let mut bytes = [0; 4];
                let want = watch.want().min(buf.remaining());
                let mut head = ReadBuf::new(&mut bytes[..want]);
                ready!(Pin::new(&mut this.stream).poll_read(cx, &mut head))?;
                for byte in head.filled() {
                    match watch.admit(*byte) {
                        Ok(false) => {}
                        Ok(true) => watch.shared.phase.set(Phase::Held),
                        Err(refusal) => {
                            watch.shared.refuse(refusal);
                            return Poll::Ready(Err(refused()));
                        }
                    }
                    #[cfg(test)]
                    this.source.reach(clock::Stage::HeadByte);
                }
                buf.put_slice(head.filled());
                Poll::Ready(Ok(()))
            }
        }
    }
}

impl AsyncWrite for Wire {
    /// Justified: Connection plumbing inside the instrumented RPC read; the request byte bound is accounted here without observing request bytes.
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let watch = &this.watch;
        if watch.shared.written.get() + buf.len() > watch.limits.request_bytes {
            watch.shared.refuse(RpcRefusal::RequestBytes);
            return Poll::Ready(Err(refused()));
        }
        let count = ready!(Pin::new(&mut this.stream).poll_write(cx, buf))?;
        watch.shared.written.set(watch.shared.written.get() + count);
        Poll::Ready(Ok(count))
    }

    /// Justified: Connection plumbing inside the instrumented RPC read; flushing has no public payload.
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let result = Pin::new(&mut this.stream).poll_flush(cx);
        #[cfg(test)]
        if matches!(result, Poll::Ready(Ok(()))) && !this.request_written && this.watch.shared.written.get() > 0 {
            this.request_written = true;
            this.source.reach(clock::Stage::RequestWritten);
        }
        result
    }

    /// Justified: Connection plumbing inside the instrumented RPC read; shutdown has no public payload.
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().stream).poll_shutdown(cx)
    }
}

type Connection = http1::Connection<TokioIo<Wire>, Full<Bytes>>;
type Reply = Pin<Box<dyn Future<Output = Result<Response<Incoming>, hyper::Error>>>>;

/// The one connection as a tower service, so timeout and concurrency limit compose around it.
struct Exchange(http1::SendRequest<Full<Bytes>>);

impl tower::Service<Request<Full<Bytes>>> for Exchange {
    type Response = Response<Incoming>;
    type Error = hyper::Error;
    type Future = Reply;

    /// Justified: Service plumbing inside the instrumented RPC read; readiness has no public payload.
    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), hyper::Error>> {
        self.0.poll_ready(cx)
    }

    /// Justified: Service plumbing inside the instrumented RPC read, which records the public outcome.
    fn call(&mut self, request: Request<Full<Bytes>>) -> Reply {
        Box::pin(self.0.send_request(request))
    }
}

/// A refusal recorded at the wire wins; otherwise hyper's error maps to a typed cause.
fn cause(
    watch: &SharedWatch,
    deadline: &Deadline,
    error: &(dyn std::error::Error + 'static),
    kind: RpcFailureKind,
) -> RpcRefusal {
    let _ = deadline;
    if let Some(refusal) = watch.refusal.take() {
        return refusal;
    }
    observe_lent(kind, RpcFailurePlace::HttpExchange);
    if error.is::<tower::timeout::error::Elapsed>() {
        #[cfg(test)]
        if matches!(deadline.source, Source::Controlled(_)) {
            panic!("HANG awaiting controlled RPC response head");
        }
        return RpcRefusal::Deadline;
    }
    let mut source = Some(error);
    while let Some(error) = source {
        if let Some(error) = error.downcast_ref::<hyper::Error>()
            && (error.is_parse() || error.is_incomplete_message())
        {
            return RpcRefusal::Http;
        }
        if let Some(error) = error.downcast_ref::<io::Error>() {
            return if error.kind() == io::ErrorKind::UnexpectedEof {
                RpcRefusal::Http
            } else {
                RpcRefusal::Transport
            };
        }
        source = error.source();
    }
    RpcRefusal::Http
}

/// Poll the connection while the exchange waits on one of its futures.
async fn drive<T>(connection: &mut Connection, done: &mut bool, future: impl Future<Output = T>) -> Result<T, hyper::Error> {
    let mut future = pin!(future);
    poll_fn(|cx| {
        if let Poll::Ready(output) = future.as_mut().poll(cx) {
            return Poll::Ready(Ok(output));
        }
        if !*done {
            match connection.poll_without_shutdown(cx) {
                Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
                Poll::Ready(Ok(())) => *done = true,
                Poll::Pending => {}
            }
        }
        Poll::Pending
    })
    .await
}

/// Admit the parsed head: framing fields, then status, then the declared length.
fn admit_head<B>(response: &Response<B>, limits: RpcLimits) -> Result<(u16, usize), RpcRefusal> {
    let headers = response.headers();
    if response.version() != Version::HTTP_11
        || [header::TRANSFER_ENCODING, header::CONTENT_ENCODING, header::LOCATION]
            .iter()
            .any(|name| headers.contains_key(name))
    {
        return Err(RpcRefusal::Http);
    }
    let mut lengths = headers.get_all(header::CONTENT_LENGTH).iter();
    let length = lengths.next().map(header::HeaderValue::as_bytes);
    if lengths.next().is_some() || length.is_some_and(|value| value.is_empty() || !value.iter().all(u8::is_ascii_digit)) {
        return Err(RpcRefusal::Http);
    }
    let length = length
        .map(|value| {
            value.iter().try_fold(0_usize, |total, digit| {
                total.checked_mul(10)?.checked_add(usize::from(digit - b'0'))
            })
        })
        .map(|value| value.ok_or(RpcRefusal::ResponseBytes))
        .transpose()?;
    let status = response.status().as_u16();
    if status == 401 {
        return Err(RpcRefusal::Authentication);
    }
    if !matches!(status, 200 | 400 | 404 | 500) {
        return Err(RpcRefusal::Status(status));
    }
    let length = length.ok_or(RpcRefusal::Http)?;
    if length > limits.response_bytes {
        return Err(RpcRefusal::ResponseBytes);
    }
    Ok((status, length))
}

async fn run(
    stream: std::net::TcpStream,
    request: Request<Full<Bytes>>,
    limits: RpcLimits,
    deadline: &Deadline,
    selection: EnvironmentSelection,
    observed_status: &mut Option<u16>,
    #[cfg(test)] _guard: Option<TestLoanGuard>,
) -> Result<(u16, Vec<u8>), RpcRefusal> {
    stream.set_nonblocking(true).map_err(|error| {
        observe_environment(RpcFailurePlace::HttpExchange, selection, &error);
        RpcRefusal::Transport
    })?;
    let stream = tokio::net::TcpStream::from_std(stream).map_err(|error| {
        observe_environment(RpcFailurePlace::HttpExchange, selection, &error);
        RpcRefusal::Transport
    })?;
    let watch = Watch::new(limits, selection);
    let shared = Rc::clone(&watch.shared);
    let wire = Wire {
        stream,
        watch,
        #[cfg(test)]
        source: deadline.source.clone(),
        #[cfg(test)]
        request_written: false,
    };
    let (sender, mut connection) = http1::Builder::new()
        .max_headers(limits.header_count)
        .max_header_size(limits.header_bytes)
        .max_buf_size(8192)
        .handshake(TokioIo::new(wire))
        .await
        .map_err(|error| cause(&shared, deadline, &error, RpcFailureKind::Hyper))?;
    let mut done = false;
    let mut service = tower::limit::ConcurrencyLimit::new(tower::timeout::Timeout::new(Exchange(sender), deadline.nested()?), 1);
    drive(
        &mut connection,
        &mut done,
        poll_fn(|cx| tower::Service::poll_ready(&mut service, cx)),
    )
    .await
    .map_err(|error| cause(&shared, deadline, &error, RpcFailureKind::Hyper))?
    .map_err(|error| cause(&shared, deadline, &*error, RpcFailureKind::Service))?;
    let reply = tower::Service::call(&mut service, request);
    let response = drive(&mut connection, &mut done, reply)
        .await
        .map_err(|error| cause(&shared, deadline, &error, RpcFailureKind::Hyper))?
        .map_err(|error| cause(&shared, deadline, &*error, RpcFailureKind::Service))?;
    let (status, length) = admit_head(&response, limits).inspect_err(|error| match error {
        RpcRefusal::Authentication => *observed_status = Some(401),
        RpcRefusal::Status(code) => *observed_status = Some(*code),
        _ => {}
    })?;
    *observed_status = Some(status);
    shared.release();
    #[cfg(test)]
    deadline.source.reach(clock::Stage::HeadReleased);
    let mut body = Limited::new(response.into_body(), length);
    // The body is public service data under (´[PEERNETWORK-amend:devnet:rpc-bounds]´), collected as
    // ordinary bytes within its declared, admitted length.
    let mut buffer = Vec::with_capacity(length);
    while let Some(frame) = drive(&mut connection, &mut done, body.frame())
        .await
        .map_err(|error| cause(&shared, deadline, &error, RpcFailureKind::Hyper))?
    {
        let frame = frame.map_err(|error| cause(&shared, deadline, &*error, RpcFailureKind::Service))?;
        if let Ok(data) = frame.into_data() {
            #[cfg(test)]
            deadline.source.reach(clock::Stage::BodyFrame);
            if data.len() > length - buffer.len() {
                return Err(RpcRefusal::ResponseBytes);
            }
            buffer.extend_from_slice(&data);
        }
    }
    drop(body);
    drop(service);
    if buffer.len() != length {
        return Err(RpcRefusal::Http);
    }
    let parts = connection.into_parts();
    if !parts.read_buf.is_empty() {
        return Err(RpcRefusal::Http);
    }
    let mut wire = parts.io.into_inner();
    let extra = poll_fn(|cx| {
        let mut byte = [0; 1];
        let mut read = ReadBuf::new(&mut byte);
        ready!(Pin::new(&mut wire.stream).poll_read(cx, &mut read))?;
        Poll::Ready(Ok::<_, io::Error>(read.filled().len()))
    })
    .await
    .map_err(|error| {
        observe_environment(RpcFailurePlace::HttpExchange, selection, &error);
        RpcRefusal::Transport
    })?;
    if extra != 0 {
        return Err(RpcRefusal::Http);
    }
    Ok((status, buffer))
}

/// One exchange on a wallet-owned thread and current-thread runtime, so a caller inside a
/// Tokio context never nests a runtime. The connection future is driven with the request and
/// never spawned; the one deadline encloses request write, head, whole body and the trailing
/// check, and the scoped thread joins after the runtime drops, so neither outlives the call.
pub(crate) fn exchange(
    stream: std::net::TcpStream,
    request: CredentialRequest,
    limits: RpcLimits,
    deadline: Deadline,
    selection: EnvironmentSelection,
    observed_status: &mut Option<u16>,
) -> Result<(u16, Vec<u8>), RpcRefusal> {
    std::thread::scope(|scope| {
        #[cfg(test)]
        let controlled = matches!(deadline.source, Source::Controlled(_));
        #[cfg(test)]
        let events = request.guard.as_ref().map(|guard| std::sync::Arc::clone(&guard.0));
        #[cfg(test)]
        let worker_events = events.clone();
        let joined = std::thread::Builder::new()
            .name("pn-wallet-rpc".into())
            .spawn_scoped(scope, move || {
                let CredentialRequest {
                    request,
                    #[cfg(test)]
                    guard,
                } = request;
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_io()
                    .enable_time()
                    .build()
                    .map_err(|error| {
                        observe_environment(RpcFailurePlace::RuntimeStart, selection, &error);
                        RpcRefusal::Transport
                    })?;
                #[cfg(test)]
                let future = run(stream, request, limits, &deadline, selection, observed_status, guard);
                #[cfg(not(test))]
                let future = run(stream, request, limits, &deadline, selection, observed_status);
                let result = runtime.block_on(async { deadline.enclose(future).await });
                drop(runtime);
                #[cfg(test)]
                if let Some(events) = worker_events {
                    events.lock().unwrap().push("runtime-drop");
                }
                result
            })
            .map_err(|_| {
                observe_lent(RpcFailureKind::Thread, RpcFailurePlace::WorkerStart);
                RpcRefusal::Transport
            })?
            .join();
        #[cfg(test)]
        if let Some(events) = events {
            events.lock().unwrap().push("worker-join");
        }
        #[cfg(test)]
        if controlled {
            return joined.unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        }
        joined.unwrap_or_else(|_| {
            observe_lent(RpcFailureKind::Panic, RpcFailurePlace::WorkerJoin);
            Err(RpcRefusal::Transport)
        })
    })
}

/// The status of a complete raw head, or the wire refusal it meets first.
#[cfg(test)]
pub(crate) fn head(wire: &[u8], limits: RpcLimits) -> Result<u16, RpcRefusal> {
    let mut watch = Watch::new(limits, EnvironmentSelection::denied());
    for byte in wire {
        if watch.admit(*byte)? {
            return Ok(watch.status);
        }
    }
    Err(RpcRefusal::Http)
}

#[cfg(test)]
const RECORDS_CATALOGUE: cli_common::observation::OperationCatalogue =
    cli_common::observation::OperationCatalogue::new(&crate::compiled_records_operations::RECORDS_OPERATIONS);
#[cfg(test)]
mod tests {
    use super::*;

    /// The request state drops before runtime teardown and the scoped worker joins on success, malformed head, incomplete body, authentication refusal and deadline.
    /// ´test:unit:loan-ends-after-worker-join´
    #[test]
    fn loan_ends_after_worker_join() {
        use std::io::{Read as _, Write as _};
        #[derive(Clone, Copy)]
        enum Outcome {
            Success,
            Malformed,
            IncompleteBody,
            Authentication,
            Deadline,
        }
        for (wire, delay, outcome) in [
            (
                b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}".as_slice(),
                Duration::ZERO,
                Outcome::Success,
            ),
            (b"HTTP/1.1 malformed\r\n\r\n".as_slice(), Duration::ZERO, Outcome::Malformed),
            (
                b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nx".as_slice(),
                Duration::ZERO,
                Outcome::IncompleteBody,
            ),
            (
                b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 10\r\n\r\n".as_slice(),
                Duration::ZERO,
                Outcome::Authentication,
            ),
            (
                b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}".as_slice(),
                Duration::from_millis(200),
                Outcome::Deadline,
            ),
        ] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let peer = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let mut request = [0; 1024];
                let count = stream.read(&mut request).unwrap();
                assert!(count > 0);
                std::thread::sleep(delay);
                drop(stream.write_all(wire));
            });
            let stream = std::net::TcpStream::connect(address).unwrap();
            let events = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let request = Request::builder()
                .method("POST")
                .uri("/")
                .header(header::HOST, "localhost")
                .header(header::CONNECTION, "close")
                .body(Full::new(Bytes::from_static(b"{}")))
                .unwrap();
            let request = CredentialRequest {
                request,
                guard: Some(TestLoanGuard(std::sync::Arc::clone(&events))),
            };
            let budget = if delay.is_zero() {
                Duration::from_secs(2)
            } else {
                Duration::from_millis(20)
            };
            let deadline = Source::Monotonic.fixed(Instant::now(), budget).unwrap();
            let result = exchange(
                stream,
                request,
                RpcLimits::default(),
                deadline,
                EnvironmentSelection::denied(),
                &mut None,
            );
            peer.join().unwrap();
            match outcome {
                Outcome::Success => assert_eq!(result, Ok((200, b"{}".to_vec()))),
                Outcome::Malformed | Outcome::IncompleteBody => assert_eq!(result, Err(RpcRefusal::Http)),
                Outcome::Authentication => assert_eq!(result, Err(RpcRefusal::Authentication)),
                Outcome::Deadline => assert_eq!(result, Err(RpcRefusal::Deadline)),
            }
            assert_eq!(*events.lock().unwrap(), ["loan-drop", "runtime-drop", "worker-join"]);
        }
    }

    /// Classification inspects a lent error's type and source without invoking a hostile Debug or Display implementation.
    /// ´test:unit:raw-lent-cause-does-not-format-error´
    #[test]
    fn raw_lent_cause_does_not_format_error() {
        struct Hostile;
        impl std::fmt::Debug for Hostile {
            fn fmt(&self, _: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                panic!("a lent error was formatted")
            }
        }
        impl std::fmt::Display for Hostile {
            fn fmt(&self, _: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                panic!("a lent error was displayed")
            }
        }
        impl std::error::Error for Hostile {}
        if std::env::var_os("PN_WALLET_RAW_LENT_CHILD").is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "rpc_http::tests::raw_lent_cause_does_not_format_error",
                    "--nocapture",
                ])
                .env("PN_WALLET_RAW_LENT_CHILD", "1")
                .output()
                .unwrap();
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            let records = String::from_utf8(output.stderr).unwrap();
            assert!(records.contains("\"failure_form\":\"lent\""));
            assert!(records.contains("\"failure_kind\":\"service\""));
            assert!(!records.contains("\"error\":"));
            return;
        }
        let guard = cli_common::observation::bootstrap(true, false, tracing::Level::TRACE, RECORDS_CATALOGUE).unwrap();
        let watch = Watch::new(RpcLimits::default(), EnvironmentSelection::denied());
        let deadline = Source::Monotonic.fixed(Instant::now(), Duration::from_secs(1)).unwrap();
        assert_eq!(
            cause(&watch.shared, &deadline, &Hostile, RpcFailureKind::Service),
            RpcRefusal::Http
        );
        drop(guard);
    }
    use std::io::{Read as _, Write as _};

    /// Claim: The test-only deadline source supplies 600-second containment to nested bounds while virtual budget remains, refuses them once it expires, preserves inner-ready priority, checks expiry after a pending inner poll, and wakes a registered encloser across threads; its stage callback receives the named event. This unit control claims no transport phase, frame count or real-time envelope.
    /// ´claim:wallet:rpc-controlled-deadline-source´
    /// ´test:unit:deadline-source´
    #[test]
    fn deadline_source() {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };
        struct Wake(AtomicBool);
        impl std::task::Wake for Wake {
            fn wake(self: Arc<Self>) {
                self.0.store(true, Ordering::Release);
            }
        }
        let source = Source::controlled();
        let stage_seen = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&stage_seen);
        source.on_stage(Arc::new(move |stage| {
            seen.store(stage == clock::Stage::BodyFrame, Ordering::Release);
        }));
        source.reach(clock::Stage::BodyFrame);
        assert!(stage_seen.load(Ordering::Acquire), "source forwards the named stage");
        let deadline = source.fixed(source.admission().0, Duration::from_secs(2)).unwrap();
        assert_eq!(deadline.nested(), Ok(Duration::from_secs(600)), "nested bound is containment");
        source.advance(Duration::from_secs(1));
        assert_eq!(
            deadline.nested(),
            Ok(Duration::from_secs(600)),
            "progress does not shrink containment"
        );
        let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        let _entered = runtime.enter();
        let wake = Arc::new(Wake(AtomicBool::new(false)));
        let waker = Waker::from(Arc::clone(&wake));
        let mut cx = Context::from_waker(&waker);
        let mut enclosed = pin!(deadline.enclose(std::future::pending::<Result<(), RpcRefusal>>()));
        assert_eq!(
            enclosed.as_mut().poll(&mut cx),
            Poll::Pending,
            "unexpired encloser registers its wake"
        );
        std::thread::scope(|scope| scope.spawn(|| source.advance(Duration::from_secs(1))).join().unwrap());
        assert!(wake.0.load(Ordering::Acquire), "virtual expiry wakes across threads");
        assert_eq!(
            enclosed.as_mut().poll(&mut cx),
            Poll::Ready(Err(RpcRefusal::Deadline)),
            "pending inner exposes expiry"
        );
        assert_eq!(
            deadline.nested(),
            Err(RpcRefusal::Deadline),
            "expired budget refuses before a nested wait"
        );
        let mut ready = pin!(deadline.enclose(std::future::ready(Ok(7))));
        assert_eq!(ready.as_mut().poll(&mut cx), Poll::Ready(Ok(7)), "inner-ready wins at expiry");
    }

    fn exchange_bytes(bytes: &'static [u8]) -> Result<(u16, Vec<u8>), RpcRefusal> {
        exchange_contained(bytes, Duration::from_secs(600))
    }

    fn exchange_contained(bytes: &'static [u8], containment: Duration) -> Result<(u16, Vec<u8>), RpcRefusal> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(600))).unwrap();
            stream.set_write_timeout(Some(Duration::from_secs(600))).unwrap();
            let mut request = [0; 1024];
            let count = stream.read(&mut request).unwrap_or_else(|error| {
                assert!(
                    !matches!(error.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock),
                    "HANG awaiting acquisition request; last state=request-incomplete"
                );
                0
            });
            assert!(count <= request.len());
            if count != 0 {
                stream.write_all(bytes).unwrap();
                stream.shutdown(std::net::Shutdown::Write).ok();
            }
        });
        let stream = std::net::TcpStream::connect(address).unwrap();
        let request = Request::builder()
            .method("POST")
            .uri("/")
            .header(header::HOST, "localhost")
            .header(header::CONNECTION, "close")
            .body(Full::new(Bytes::from_static(b"{}")))
            .unwrap();
        let result = exchange(
            stream,
            CredentialRequest { request, guard: None },
            RpcLimits::default(),
            Source::Monotonic.fixed(Instant::now(), containment).unwrap(),
            EnvironmentSelection::denied(),
            &mut None,
        );
        let peer = server.join();
        assert!(result != Err(RpcRefusal::Deadline), "HANG awaiting acquisition exchange");
        peer.expect("controlled acquisition peer failed; its panic names the event");
        result
    }

    /// Claim: Response acquisition refuses truncation and trailing bytes and closes a 401 before its body. On the controlled source, expiry at the first gated body frame refuses with the deadline class after the complete request reached the peer and the head was admitted, and closes that peer with exactly one body frame consumed and its response incomplete. Each next byte requires consumption and an unexpired enclosing check, so no later frame is released. Real time only contains hangs; no real-network wall-time envelope is claimed. A zero containment injected into the non-drip helper names its hang instead of returning Deadline as a case result.
    /// ´claim:wallet:rpc-http-acquisition-is-bounded´
    /// ´test:unit:acquisition-cases´
    #[test]
    fn acquisition_cases() {
        let trip = std::panic::catch_unwind(|| exchange_contained(b"", Duration::ZERO));
        let error = trip.expect_err("acquisition containment must report its named hang");
        let message = error
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| error.downcast_ref::<String>().map(String::as_str))
            .unwrap();
        assert!(
            message.contains("HANG awaiting acquisition exchange"),
            "acquisition containment names its event: {message}"
        );
        assert_eq!(
            exchange_bytes(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nnull").unwrap().1,
            b"null"
        );
        for bytes in [
            b"HTTP/1.1 200 OK\r\n".as_slice(),
            b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nnul",
            b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nnullx",
        ] {
            assert!(matches!(exchange_bytes(bytes), Err(RpcRefusal::Http)));
        }
        assert!(matches!(
            exchange_bytes(b"HTTP/1.1 401 no\r\nContent-Length: 999999999\r\n\r\n"),
            Err(RpcRefusal::Authentication)
        ));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let source = Source::controlled();
        let budget = Duration::from_secs(4);
        let (result, evidence) = clock::scripted(&listener, &source, clock::Script::FirstFrame, budget, b"null", || {
            let stream = std::net::TcpStream::connect(address).unwrap();
            let request = Request::builder()
                .method("POST")
                .uri("/")
                .header(header::HOST, "localhost")
                .header(header::CONNECTION, "close")
                .body(Full::new(Bytes::from_static(b"{}")))
                .unwrap();
            exchange(
                stream,
                CredentialRequest { request, guard: None },
                RpcLimits::default(),
                source.fixed(source.admission().0, budget).unwrap(),
                EnvironmentSelection::denied(),
                &mut None,
            )
        });
        assert_eq!(
            result,
            Err(RpcRefusal::Deadline),
            "first body frame reaches the fixed deadline"
        );
        assert!(
            evidence.request_bytes > 0 && evidence.written && evidence.head && evidence.closed && evidence.offered < 4,
            "received request, admitted head, incomplete peer closed: {evidence:?}"
        );
        assert_eq!(evidence.frames, 1, "first frame expires before any next byte is released");
    }

    /// Claim: Strict HTTP framing accepts the four admitted status classes and refuses malformed lines, missing or duplicate lengths, transfer encodings, compression, redirects and declared header or body excesses.
    /// ´claim:wallet:rpc-http-framing-is-bounded´
    /// ´test:unit:framing-cases´
    #[test]
    fn framing_cases() {
        let limits = RpcLimits::default();
        for status in [200, 400, 401, 404, 500, 503] {
            assert_eq!(
                head(
                    format!("HTTP/1.1 {status} OK\r\nContent-Length: 4\r\n\r\n").as_bytes(),
                    limits
                ),
                Ok(status)
            );
        }
        for wire in [
            "HTTP/1.1 200 OK\nContent-Length: 4\n\n",
            "HTTP/1.1 200 OK\r\n X: y\r\nContent-Length: 4\r\n\r\n",
            "HTTP/1.1 200 OK\r\nX: a\rb\r\n\r\n",
            "HTTP/1.0 200 OK\r\nContent-Length: 4\r\n\r\n",
            "HTTP/1.1 20 OK\r\n\r\n",
            "HTTP/1.1 200\r\n\r\n",
        ] {
            assert_eq!(head(wire.as_bytes(), limits), Err(RpcRefusal::Http), "{wire:?}");
        }
        assert_eq!(head(b"HTTP/1.1 200 OK\r\nX: \xff\r\n\r\n", limits), Err(RpcRefusal::Http));
        for status in [200, 401] {
            assert_eq!(
                head(
                    format!("HTTP/1.1 {status} no\r\ncontent-length: 99999999999999999999999\r\n\r\n").as_bytes(),
                    limits
                ),
                Err(RpcRefusal::ResponseBytes)
            );
        }
        for code in [100, 101, 103] {
            assert_eq!(
                head(format!("HTTP/1.1 {code} no\r\n\r\n").as_bytes(), limits),
                Err(RpcRefusal::Status(code))
            );
        }
        let few = RpcLimits {
            header_count: 1,
            ..limits
        };
        for status in [100, 401, 503] {
            assert_eq!(
                head(format!("HTTP/1.1 {status} no\r\nX: a\r\nY: b\r\n\r\n").as_bytes(), few),
                Err(RpcRefusal::HeaderCount)
            );
        }
        let valid = b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nX: y\r\n\r\n";
        assert_eq!(
            head(
                valid,
                RpcLimits {
                    header_bytes: valid.len(),
                    ..limits
                }
            ),
            Ok(200)
        );
        assert_eq!(
            head(
                valid,
                RpcLimits {
                    header_bytes: valid.len() - 1,
                    ..limits
                }
            ),
            Err(RpcRefusal::HeaderBytes)
        );
        let mut watch = Watch::new(limits, EnvironmentSelection::denied());
        assert_eq!(watch.want(), 4);
        for byte in b"HTTP/1.1 200 OK\r\n\r" {
            watch.admit(*byte).unwrap();
        }
        assert_eq!(watch.want(), 1);
        admission_cases(limits);
    }

    /// The parsed-head admission: framing fields, then status, then the declared length.
    fn admission_cases(limits: RpcLimits) {
        let parsed = |status: u16, fields: &[(&str, &str)]| {
            let mut builder = Response::builder().status(status);
            for (name, value) in fields {
                builder = builder.header(*name, *value);
            }
            admit_head(&builder.body(()).unwrap(), limits)
        };
        assert_eq!(parsed(200, &[("content-length", "4")]), Ok((200, 4)));
        let refused: [&[(&str, &str)]; 7] = [
            &[],
            &[("content-length", "4"), ("content-length", "4")],
            &[("content-length", "4, 4")],
            &[("content-length", "+4")],
            &[("content-length", "4"), ("transfer-encoding", "chunked")],
            &[("content-length", "4"), ("content-encoding", "gzip")],
            &[("content-length", "4"), ("location", "/")],
        ];
        for fields in refused {
            assert_eq!(parsed(200, fields), Err(RpcRefusal::Http), "{fields:?}");
        }
        assert_eq!(
            parsed(401, &[("content-length", "999999999")]),
            Err(RpcRefusal::Authentication)
        );
        assert_eq!(parsed(503, &[]), Err(RpcRefusal::Status(503)));
        assert_eq!(parsed(302, &[("location", "/")]), Err(RpcRefusal::Http));
        assert_eq!(parsed(200, &[("content-length", "8001025")]), Err(RpcRefusal::ResponseBytes));
        assert_eq!(
            parsed(200, &[("content-length", "99999999999999999999999")]),
            Err(RpcRefusal::ResponseBytes)
        );
    }
}
