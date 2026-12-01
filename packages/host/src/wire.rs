//! Wire framing and socket boundary with separate credential and ordinary exchange paths.
use crate::{
    Configuration, Refusal,
    config::{CancellationEndpoint, EndpointField, EnvironmentField},
    database_observation::{FailureKind, Place, environment, lent},
    secret::{Buffer, LIMIT},
};
use cli_common::observation::EnvironmentSelection;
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
        let transport = match &self.0 {
            Transport::Unix(_) => "unix",
            Transport::Tcp(_) => "tcp",
        };
        f.debug_struct("Socket").field("transport", &transport).finish()
    }
}
impl Socket {
    pub(crate) async fn open(config: &Configuration) -> Result<Self, Refusal> {
        Self::open_fields(
            config.environment_field(EnvironmentField::Transport),
            config.environment_field(EnvironmentField::Endpoint),
            config.environment_field(EnvironmentField::Port),
            config.selection(),
        )
        .await
    }

    pub(crate) async fn open_cancellation(endpoint: &CancellationEndpoint) -> Result<Self, Refusal> {
        Self::open_fields(
            endpoint.field(EndpointField::Transport),
            endpoint.field(EndpointField::Endpoint),
            endpoint.field(EndpointField::Port),
            endpoint.selection(),
        )
        .await
    }

    async fn open_fields(
        transport: &[u8],
        endpoint: &[u8],
        port: &[u8],
        selection: EnvironmentSelection,
    ) -> Result<Self, Refusal> {
        match transport {
            b"unix" => UnixStream::connect(std::str::from_utf8(endpoint).map_err(|error| {
                environment(selection, Place::EndpointText, FailureKind::Utf8, &error);
                Refusal::ConfigurationSyntax
            })?)
            .await
            .map(|s| Self(Transport::Unix(s)))
            .map_err(|error| {
                environment(selection, Place::Connect, FailureKind::Io(error.kind()), &error);
                Refusal::Transport
            }),
            b"tcp" => {
                // This first route accepts numeric endpoints; no resolver is called.
                let address = std::str::from_utf8(endpoint)
                    .map_err(|error| {
                        environment(selection, Place::EndpointText, FailureKind::Utf8, &error);
                        Refusal::ConfigurationSyntax
                    })?
                    .parse::<IpAddr>()
                    .map_err(|error| {
                        environment(selection, Place::EndpointParse, FailureKind::Parse, &error);
                        Refusal::NumericEndpointRequired
                    })?;
                let port = std::str::from_utf8(port)
                    .map_err(|error| {
                        environment(selection, Place::PortParse, FailureKind::Utf8, &error);
                        Refusal::ConfigurationSyntax
                    })?
                    .parse::<u16>()
                    .map_err(|error| {
                        environment(selection, Place::PortParse, FailureKind::Parse, &error);
                        Refusal::ConfigurationSyntax
                    })?;
                if port == 0 {
                    return Err(Refusal::ConfigurationSyntax);
                }
                let socket = TcpStream::connect((address, port)).await.map_err(|error| {
                    environment(selection, Place::Connect, FailureKind::Io(error.kind()), &error);
                    Refusal::Transport
                })?;
                socket.set_nodelay(true).map_err(|error| {
                    environment(selection, Place::TcpNoDelay, FailureKind::Io(error.kind()), &error);
                    Refusal::Transport
                })?;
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

#[derive(Debug)]
pub(crate) struct Frame<P = Vec<u8>> {
    pub(crate) kind: u8,
    pub(crate) payload: P,
}
pub(crate) type ExchangeFrame = Frame<Vec<u8>>;
#[cfg(test)]
pub(crate) type ProtectedFrame = Frame<Buffer>;

#[derive(Debug)]
pub(crate) enum Inbound {
    Exchange(ExchangeFrame),
    BackendKey(Buffer),
}

async fn read_header(stream: &mut (impl AsyncRead + Unpin), selection: EnvironmentSelection) -> Result<(u8, usize), Refusal> {
    let kind = stream.read_u8().await.map_err(|error| {
        environment(selection, Place::FrameKind, FailureKind::Io(error.kind()), &error);
        Refusal::Transport
    })?;
    let length = stream.read_u32().await.map_err(|error| {
        environment(selection, Place::FrameLength, FailureKind::Io(error.kind()), &error);
        Refusal::Transport
    })?;
    let length = usize::try_from(length).map_err(|_| Refusal::RepresentationLimit)?;
    if !(4..=LIMIT + 4).contains(&length) {
        return Err(Refusal::RepresentationLimit);
    }
    Ok((kind, length - 4))
}

async fn read_ordinary(
    stream: &mut (impl AsyncRead + Unpin),
    length: usize,
    selection: EnvironmentSelection,
) -> Result<Vec<u8>, Refusal> {
    let mut payload = vec![0; length];
    stream.read_exact(&mut payload).await.map_err(|error| {
        environment(selection, Place::FramePayload, FailureKind::Io(error.kind()), &error);
        Refusal::Transport
    })?;
    Ok(payload)
}

// Caveat: The destination for real BackendKeyData, or isolated protected fixture material, is lent to read_exact until its future returns or is dropped with its work ended; the reader requires mutable bytes.
// (´[PEERNETWORK-cav:observe:secret-host-wire-read-buffer-1]´)
// Justified: The byte-oriented reader cannot accept protected output storage.
#[allow(clippy::disallowed_methods)]
async fn read_buffer(stream: &mut (impl AsyncRead + Unpin), length: usize) -> Result<Buffer, Refusal> {
    let mut payload = Buffer::with_capacity(length);
    stream
        .read_exact(&mut payload.expose_storage(/* (´[PEERNETWORK-cav:observe:secret-host-wire-read-buffer-1]´) */)[..length])
        .await
        .map_err(|error| {
            lent(Place::BackendKeyRead, FailureKind::Io(error.kind()));
            Refusal::Transport
        })?;
    payload.set_length(length)?;
    Ok(payload)
}

pub(crate) async fn read(stream: &mut (impl AsyncRead + Unpin), selection: EnvironmentSelection) -> Result<Inbound, Refusal> {
    let (kind, length) = read_header(stream, selection).await?;
    if kind == b'K' {
        Ok(Inbound::BackendKey(read_buffer(stream, length).await?))
    } else {
        Ok(Inbound::Exchange(Frame {
            kind,
            payload: read_ordinary(stream, length, selection).await?,
        }))
    }
}

pub(crate) async fn read_exchange(
    stream: &mut (impl AsyncRead + Unpin),
    selection: EnvironmentSelection,
) -> Result<ExchangeFrame, Refusal> {
    let (kind, length) = read_header(stream, selection).await?;
    Ok(Frame {
        kind,
        payload: read_ordinary(stream, length, selection).await?,
    })
}

#[cfg(test)]
pub(crate) async fn read_protected(stream: &mut (impl AsyncRead + Unpin)) -> Result<ProtectedFrame, Refusal> {
    let (kind, length) = read_header(stream, EnvironmentSelection::denied()).await?;
    Ok(Frame {
        kind,
        payload: read_buffer(stream, length).await?,
    })
}

pub(crate) async fn send(
    stream: &mut (impl AsyncWrite + Unpin),
    kind: u8,
    payload: &[u8],
    selection: EnvironmentSelection,
) -> Result<(), Refusal> {
    if payload.len() > LIMIT {
        return Err(Refusal::RepresentationLimit);
    }
    let length = u32::try_from(payload.len() + 4).map_err(|_| Refusal::RepresentationLimit)?;
    let mut frame = Vec::with_capacity(payload.len() + 5);
    frame.push(kind);
    frame.extend_from_slice(&length.to_be_bytes());
    frame.extend_from_slice(payload);
    stream.write_all(&frame).await.map_err(|error| {
        environment(selection, Place::FrameWrite, FailureKind::Io(error.kind()), &error);
        Refusal::Transport
    })?;
    stream.flush().await.map_err(|error| {
        environment(selection, Place::FrameFlush, FailureKind::Io(error.kind()), &error);
        Refusal::Transport
    })
}

#[cfg(test)]
// Fixture-only secret boundary: Only this isolated provisioning fixture sends protected verifier material.
// Caveat: Isolated provisioning fixture material, including the verifier record, is lent to the protected fixture socket write until write_all returns or is cancelled with its work ended; this fixture-only wire path requires bytes.
// (´[PEERNETWORK-cav:observe:secret-host-wire-send-buffer-1]´)
// Justified: The isolated fixture transport accepts bytes and cannot accept a protected carrier.
#[allow(clippy::disallowed_methods)]
pub(crate) async fn send_protected(stream: &mut (impl AsyncWrite + Unpin), kind: u8, payload: &[u8]) -> Result<(), Refusal> {
    if payload.len() > LIMIT {
        return Err(Refusal::RepresentationLimit);
    }
    let length = u32::try_from(payload.len() + 4).map_err(|_| Refusal::RepresentationLimit)?;
    let mut frame = Buffer::with_capacity(payload.len() + 5);
    frame.append(&[kind])?;
    frame.append(&length.to_be_bytes())?;
    frame.append(payload)?;
    stream
        .write_all(frame.expose_bytes(/* (´[PEERNETWORK-cav:observe:secret-host-wire-send-buffer-1]´) */))
        .await
        .map_err(|_| Refusal::Transport)?;
    stream.flush().await.map_err(|_| Refusal::Transport)
}

fn append_startup(payload: &mut Vec<u8>, bytes: &[u8]) -> Result<(), Refusal> {
    let end = payload.len().checked_add(bytes.len()).ok_or(Refusal::RepresentationLimit)?;
    if end > LIMIT {
        return Err(Refusal::RepresentationLimit);
    }
    payload.extend_from_slice(bytes);
    Ok(())
}

pub(crate) async fn startup(stream: &mut Socket, config: &Configuration) -> Result<(), Refusal> {
    const PROTOCOL_VERSION: u32 = 196_608;
    let mut payload = Vec::new();
    append_startup(&mut payload, &PROTOCOL_VERSION.to_be_bytes())?;
    let fixed_pairs: [(&[u8], &[u8]); 6] = [
        (b"client_encoding", b"UTF8"),
        (b"TimeZone", b"UTC"),
        (b"DateStyle", b"ISO, MDY"),
        (b"IntervalStyle", b"postgres"),
        (b"application_name", b""),
        (b"search_path", b"\"$user\", public"),
    ];
    for (name, value) in [
        (
            b"user".as_slice(),
            config.environment_field(crate::config::EnvironmentField::User),
        ),
        (
            b"database",
            config.environment_field(crate::config::EnvironmentField::Database),
        ),
    ]
    .into_iter()
    .chain(fixed_pairs.iter().copied())
    {
        append_startup(&mut payload, name)?;
        append_startup(&mut payload, &[0])?;
        append_startup(&mut payload, value)?;
        append_startup(&mut payload, &[0])?;
    }
    append_startup(&mut payload, &[0])?;
    crate::database_observation::startup(
        PROTOCOL_VERSION,
        &fixed_pairs,
        config.environment_value(crate::config::EnvironmentField::User),
        config.environment_value(crate::config::EnvironmentField::Database),
    );
    stream
        .write_u32(u32::try_from(payload.len() + 4).map_err(|_| Refusal::RepresentationLimit)?)
        .await
        .map_err(|error| {
            environment(config.selection(), Place::StartupWrite, FailureKind::Io(error.kind()), &error);
            Refusal::Transport
        })?;
    stream.write_all(&payload).await.map_err(|error| {
        environment(config.selection(), Place::StartupWrite, FailureKind::Io(error.kind()), &error);
        Refusal::Transport
    })?;
    stream.flush().await.map_err(|error| {
        environment(config.selection(), Place::StartupWrite, FailureKind::Io(error.kind()), &error);
        Refusal::Transport
    })
}
