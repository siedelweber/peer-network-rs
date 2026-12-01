//! Secret-owning wire framing and socket boundary.
use crate::{
    Configuration, Refusal,
    config::{CancellationEndpoint, EndpointField, EnvironmentField},
    secret::{Buffer, LIMIT},
};
use std::{
    fmt,
    net::IpAddr,
    pin::Pin,
    task::{Context, Poll},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf},
    net::{TcpStream, UnixStream},
};

enum Transport {
    Unix(UnixStream),
    Tcp(TcpStream),
}
pub(crate) struct Socket(Transport);
#[cfg(test)]
pub(crate) fn fixture_pair() -> (Socket, UnixStream) {
    let (socket, peer) = UnixStream::pair().unwrap();
    (Socket(Transport::Unix(socket)), peer)
}
impl fmt::Debug for Socket {
    /// Justified: Protocol and secret-carrier trait plumbing inherits the enclosing host operation; re-observation would duplicate content or format secret state.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Socket { role: store-transport, value: [REDACTED] }")
    }
}
impl Socket {
    pub(crate) async fn open(config: &Configuration) -> Result<Self, Refusal> {
        Self::open_fields(
            config.environment_field(EnvironmentField::Transport),
            config.environment_field(EnvironmentField::Endpoint),
            config.environment_field(EnvironmentField::Port),
        )
        .await
    }

    pub(crate) async fn open_cancellation(endpoint: &CancellationEndpoint) -> Result<Self, Refusal> {
        Self::open_fields(
            endpoint.field(EndpointField::Transport),
            endpoint.field(EndpointField::Endpoint),
            endpoint.field(EndpointField::Port),
        )
        .await
    }

    async fn open_fields(transport: &[u8], endpoint: &[u8], port: &[u8]) -> Result<Self, Refusal> {
        match transport {
            b"unix" => UnixStream::connect(std::str::from_utf8(endpoint).map_err(|_| Refusal::ConfigurationSyntax)?)
                .await
                .map(|s| Self(Transport::Unix(s)))
                .map_err(|_| Refusal::Transport),
            b"tcp" => {
                // This first route accepts numeric endpoints; no resolver is called.
                let address = std::str::from_utf8(endpoint)
                    .map_err(|_| Refusal::ConfigurationSyntax)?
                    .parse::<IpAddr>()
                    .map_err(|_| Refusal::NumericEndpointRequired)?;
                let port = std::str::from_utf8(port)
                    .map_err(|_| Refusal::ConfigurationSyntax)?
                    .parse::<u16>()
                    .ok()
                    .filter(|port| *port != 0)
                    .ok_or(Refusal::ConfigurationSyntax)?;
                let socket = TcpStream::connect((address, port)).await.map_err(|_| Refusal::Transport)?;
                socket.set_nodelay(true).map_err(|_| Refusal::Transport)?;
                Ok(Self(Transport::Tcp(socket)))
            }
            _ => Err(Refusal::ConfigurationSyntax),
        }
    }
}
impl AsyncRead for Socket {
    /// Justified: Protocol and secret-carrier trait plumbing inherits the enclosing host operation; re-observation would duplicate content or format secret state.
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, bytes: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        match &mut self.get_mut().0 {
            Transport::Unix(s) => Pin::new(s).poll_read(cx, bytes),
            Transport::Tcp(s) => Pin::new(s).poll_read(cx, bytes),
        }
    }
}
impl AsyncWrite for Socket {
    /// Justified: Protocol and secret-carrier trait plumbing inherits the enclosing host operation; re-observation would duplicate content or format secret state.
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, bytes: &[u8]) -> Poll<std::io::Result<usize>> {
        match &mut self.get_mut().0 {
            Transport::Unix(s) => Pin::new(s).poll_write(cx, bytes),
            Transport::Tcp(s) => Pin::new(s).poll_write(cx, bytes),
        }
    }
    /// Justified: Protocol and secret-carrier trait plumbing inherits the enclosing host operation; re-observation would duplicate content or format secret state.
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match &mut self.get_mut().0 {
            Transport::Unix(s) => Pin::new(s).poll_flush(cx),
            Transport::Tcp(s) => Pin::new(s).poll_flush(cx),
        }
    }
    /// Justified: Protocol and secret-carrier trait plumbing inherits the enclosing host operation; re-observation would duplicate content or format secret state.
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match &mut self.get_mut().0 {
            Transport::Unix(s) => Pin::new(s).poll_shutdown(cx),
            Transport::Tcp(s) => Pin::new(s).poll_shutdown(cx),
        }
    }
}

pub(crate) struct Frame {
    pub(crate) kind: u8,
    pub(crate) payload: Buffer,
}
// Caveat: Incoming private frame bytes are acquired directly into protected storage until the socket read completes; the read API requires a mutable slice.
// (´[ROOT-cav:observe:secret-host-wire-read-buffer-1]´)
// Justified: Each labelled borrow below serves only its stated consumer until its stated endpoint; those byte-oriented APIs cannot accept the carrier.
#[allow(clippy::disallowed_methods)]
pub(crate) async fn read(stream: &mut (impl AsyncRead + Unpin)) -> Result<Frame, Refusal> {
    let kind = stream.read_u8().await.map_err(|_| Refusal::Transport)?;
    let length = stream.read_u32().await.map_err(|_| Refusal::Transport)?;
    let length = usize::try_from(length).map_err(|_| Refusal::RepresentationLimit)?;
    if !(4..=LIMIT + 4).contains(&length) {
        return Err(Refusal::RepresentationLimit);
    }
    let mut payload = Buffer::with_capacity(length - 4);
    stream
        .read_exact(&mut payload.expose_storage(/* (´[ROOT-cav:observe:secret-host-wire-read-buffer-1]´) */)[..length - 4])
        .await
        .map_err(|_| Refusal::Transport)?;
    payload.set_length(length - 4)?;
    Ok(Frame { kind, payload })
}
// Caveat: Private encoded frame bytes are borrowed only for the socket write until it completes; the socket API requires a slice.
// (´[ROOT-cav:observe:secret-host-wire-send-buffer-1]´)
// Justified: Each labelled borrow below serves only its stated consumer until its stated endpoint; those byte-oriented APIs cannot accept the carrier.
#[allow(clippy::disallowed_methods)]
pub(crate) async fn send(stream: &mut (impl AsyncWrite + Unpin), kind: u8, payload: &[u8]) -> Result<(), Refusal> {
    if payload.len() > LIMIT {
        return Err(Refusal::RepresentationLimit);
    }
    let length = u32::try_from(payload.len() + 4).map_err(|_| Refusal::RepresentationLimit)?;
    let mut frame = Buffer::with_capacity(payload.len() + 5);
    frame.append(&[kind])?;
    frame.append(&length.to_be_bytes())?;
    frame.append(payload)?;
    stream
        .write_all(frame.expose_bytes(/* (´[ROOT-cav:observe:secret-host-wire-send-buffer-1]´) */))
        .await
        .map_err(|_| Refusal::Transport)?;
    stream.flush().await.map_err(|_| Refusal::Transport)
}
// Caveat: The private startup packet is lent to Socket::write_all; the borrow ends when the awaited write completes because the socket API requires a byte slice.
// (´[ROOT-cav:observe:secret-host-wire-startup-buffer-2]´)
// Justified: Each labelled borrow below serves only its stated consumer until its stated endpoint; those byte-oriented APIs cannot accept the carrier.
#[allow(clippy::disallowed_methods)]
pub(crate) async fn startup(stream: &mut Socket, config: &Configuration) -> Result<(), Refusal> {
    let mut payload = Buffer::new();
    payload.append(&196_608_u32.to_be_bytes())?;
    for (name, value) in [
        (
            b"user".as_slice(),
            config.environment_field(crate::config::EnvironmentField::User),
        ),
        (
            b"database",
            config.environment_field(crate::config::EnvironmentField::Database),
        ),
        (b"client_encoding", b"UTF8"),
        (b"TimeZone", b"UTC"),
        (b"DateStyle", b"ISO, MDY"),
        (b"IntervalStyle", b"postgres"),
        (b"application_name", b""),
        (b"search_path", b"\"$user\", public"),
    ] {
        payload.append(name)?;
        payload.append(&[0])?;
        payload.append(value)?;
        payload.append(&[0])?;
    }
    payload.append(&[0])?;
    stream
        .write_u32(u32::try_from(payload.len() + 4).map_err(|_| Refusal::RepresentationLimit)?)
        .await
        .map_err(|_| Refusal::Transport)?;
    stream
        .write_all(payload.expose_bytes(/* (´[ROOT-cav:observe:secret-host-wire-startup-buffer-2]´) */))
        .await
        .map_err(|_| Refusal::Transport)?;
    stream.flush().await.map_err(|_| Refusal::Transport)
}
