//! SCRAM-SHA-256 without channel binding on an explicitly host-secured link.
use crate::secret::LIMIT;
use crate::{
    Configuration, Refusal,
    database_observation::{Direction, FailureKind, Place, environment, exchange_bytes, inbound, lent, panic_lent},
    secret::Buffer,
    wire::{self, Socket},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use cli_common::observation::EnvironmentSelection;
use hmac::{Hmac, KeyInit, Mac};
use secrecy::{ExposeSecret, ExposeSecretMut, SecretBox};
use sha2::Sha256;
use wallet_credential_derivation::{Input, Output};

const DERIVATION_LIMIT: usize = 2;
static DERIVATIONS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(DERIVATION_LIMIT);

// SCRAM exchange values are ordinary protocol evidence. Keep the same bounded
// allocation and append points as the former protected protocol buffer.
struct Exchange {
    bytes: Vec<u8>,
}

impl Exchange {
    fn new() -> Self {
        Self { bytes: Vec::new() }
    }

    fn from_bytes(bytes: &[u8]) -> Result<Self, Refusal> {
        let mut value = Self::new();
        value.append(bytes)?;
        Ok(value)
    }

    fn append(&mut self, bytes: &[u8]) -> Result<(), Refusal> {
        let end = self
            .bytes
            .len()
            .checked_add(bytes.len())
            .ok_or(Refusal::RepresentationLimit)?;
        if end > LIMIT {
            return Err(Refusal::RepresentationLimit);
        }
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }

    fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    fn len(&self) -> usize {
        self.bytes.len()
    }
}

pub(crate) const ITERATIONS: std::ops::RangeInclusive<u32> = 4096..=600_000;

// Keep the transport admission inside the shared primitive boundary before a permit or keyed operation.
const _: () = {
    assert!(
        crate::secret::LIMIT == wallet_credential_derivation::INPUT_LIMIT,
        "host derivation input bound"
    );
    assert!(
        *ITERATIONS.start() == wallet_credential_derivation::MIN_ITERATIONS,
        "host derivation minimum work"
    );
    assert!(
        *ITERATIONS.end() == wallet_credential_derivation::MAX_ITERATIONS,
        "host derivation maximum work"
    );
};

fn encode(bytes: &[u8]) -> Result<Exchange, Refusal> {
    let mut result = vec![0; LIMIT];
    let length = STANDARD
        .encode_slice(bytes, &mut result)
        .map_err(|_| Refusal::RepresentationLimit)?;
    result.truncate(length);
    Ok(Exchange { bytes: result })
}
fn decode(bytes: &[u8]) -> Result<Exchange, Refusal> {
    let mut result = vec![0; LIMIT];
    let length = STANDARD.decode_slice(bytes, &mut result).map_err(|_| Refusal::ScramFormat)?;
    result.truncate(length);
    Ok(Exchange { bytes: result })
}
fn attribute(message: &[u8], key: u8) -> Result<&[u8], Refusal> {
    let mut found = None;
    for item in message.split(|v| *v == b',') {
        if item.len() < 3 || item[1] != b'=' || item[0] == b'm' {
            return Err(Refusal::ScramFormat);
        }
        if item[0] == key && found.replace(&item[2..]).is_some() {
            return Err(Refusal::ScramFormat);
        }
    }
    found.ok_or(Refusal::ScramFormat)
}
// Caveat: The MAC writes its derived key directly into protected output; the digest API requires a mutable byte array. The role is credential-primitive-workspace; the loan and any work using it complete under def:observe:secret-loan, and its error text is never emitted.
// (´[PEERNETWORK-cav:observe:secret-host-scram-mac-1]´)
// Justified: Each labelled borrow below serves only its stated consumer until its stated endpoint; those byte-oriented APIs cannot accept the carrier.
#[allow(clippy::disallowed_methods)]
fn mac(key: &[u8], bytes: &[u8], place: Place) -> Result<SecretBox<[u8; 32]>, Refusal> {
    let mut output = SecretBox::new(Box::new([0; 32]));
    wallet_credential_derivation::mac(
        Input(key),
        Input(bytes),
        Output(output.expose_secret_mut(/* (´[PEERNETWORK-cav:observe:secret-host-scram-mac-1]´) */)),
    )
    .map_err(|_| {
        lent(place, FailureKind::Mac);
        Refusal::ScramFormat
    })?;
    Ok(output)
}
fn authentication_payload(frame: &wire::Inbound, expected: u32) -> Result<&[u8], Refusal> {
    let wire::Inbound::Exchange(frame) = frame else {
        return Err(Refusal::Protocol);
    };
    if frame.kind != b'R' {
        return Err(if frame.kind == b'E' {
            Refusal::Server(crate::server_error(frame))
        } else {
            Refusal::Protocol
        });
    }
    let (code, rest) = frame.payload.split_at_checked(4).ok_or(Refusal::Protocol)?;
    let actual = u32::from_be_bytes(code.try_into().map_err(|_| Refusal::Protocol)?);
    if actual != expected {
        return Err(Refusal::authentication(actual));
    }
    Ok(rest)
}
// Caveat: The password buffer is lent to PBKDF2 as its password argument in the blocking job; the borrow ends when derivation returns because the admitted algorithm accepts a byte slice. The role is role-password-material; the loan and any work using it complete under def:observe:secret-loan, and its error text is never emitted.
// (´[PEERNETWORK-cav:observe:secret-host-scram-derive-buffer-3]´)
// Caveat: PBKDF2 writes the derived password key directly into protected output; its API requires a mutable byte array. The role is salted-password-key; the loan and any work using it complete under def:observe:secret-loan, and its error text is never emitted.
// (´[PEERNETWORK-cav:observe:secret-host-scram-derive-1]´)
// Justified: Each labelled borrow below serves only its stated consumer until its stated endpoint; those byte-oriented APIs cannot accept the carrier.
#[allow(clippy::disallowed_methods)]
async fn derive(
    password: Buffer,
    salt: Exchange,
    iterations: u32,
    selection: EnvironmentSelection,
) -> Result<SecretBox<[u8; 32]>, Refusal> {
    let permit = DERIVATIONS.acquire().await.map_err(|error| {
        environment(selection, Place::DerivationPermit, FailureKind::Derivation, &error);
        Refusal::ScramFormat
    })?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        // Locals drop in reverse order, so the password owner ends before its permit returns.
        let password = password;
        #[cfg(test)]
        derive_permit_probe(&password);
        #[cfg(test)]
        derive_progress_probe(&password);
        let mut salted = SecretBox::new(Box::new([0; 32]));
        wallet_credential_derivation::salted_password(
            Input(password.expose_bytes(/* (´[PEERNETWORK-cav:observe:secret-host-scram-derive-buffer-3]´) */)),
            Input(salt.as_bytes()),
            iterations,
            Output(salted.expose_secret_mut(/* (´[PEERNETWORK-cav:observe:secret-host-scram-derive-1]´) */)),
        )
        .map_err(|_| {
            lent(Place::Derivation, FailureKind::Derivation);
            Refusal::ScramFormat
        })?;
        Ok(salted)
    })
    .await
    .map_err(|error| {
        if error.is_panic() {
            panic_lent(Place::DerivationJoin);
        } else {
            lent(Place::DerivationJoin, FailureKind::Join);
        }
        Refusal::ScramFormat
    })?
}

#[cfg(test)]
// Fixture-only secret boundary: Only this fixed password predicate opens the test carrier.
// Caveat: Outside production classification: the cfg(test) hook borrows only its fixed test password, never a release credential. The test password is lent only to the public-permit-password equality control; the borrow ends at that comparison before permit coordination because the fixture predicate requires bytes
// (´[PEERNETWORK-cav:observe:secret-host-scram-derive-buffer-1]´)
// Justified: This test-only predicate borrows the fixed fixture password and returns no credential value.
#[allow(clippy::disallowed_methods)]
fn derive_permit_probe(password: &Buffer) {
    if password.expose_bytes(/* (´[PEERNETWORK-cav:observe:secret-host-scram-derive-buffer-1]´) */) == b"public-permit-password"
    {
        let hook = PERMIT_HOOK.lock().unwrap().pop().unwrap();
        let _ = hook.0.send(());
        hook.1
            .recv_timeout(std::time::Duration::from_secs(600))
            .unwrap_or_else(|error| match error {
                std::sync::mpsc::RecvTimeoutError::Timeout => panic!("HANG awaiting permit release hook; last state=held"),
                std::sync::mpsc::RecvTimeoutError::Disconnected => panic!("permit release hook disconnected"),
            });
    }
}

#[cfg(test)]
// Fixture-only secret boundary: Only this fixed password predicate opens the test carrier.
// Caveat: Outside production classification: the cfg(test) hook borrows only its fixed test password, never a release credential. The test password is lent only to the public-progress-password equality control; the borrow ends at that comparison before progress coordination because the fixture predicate requires bytes
// (´[PEERNETWORK-cav:observe:secret-host-scram-derive-buffer-2]´)
// Justified: This test-only predicate borrows the fixed fixture password and returns no credential value.
#[allow(clippy::disallowed_methods)]
fn derive_progress_probe(password: &Buffer) {
    if password.expose_bytes(/* (´[PEERNETWORK-cav:observe:secret-host-scram-derive-buffer-2]´) */) == b"public-progress-password"
    {
        let hook = PROGRESS_HOOK.lock().unwrap().take();
        if let Some((started, progress)) = hook {
            let _ = started.send(());
            progress
                .recv_timeout(std::time::Duration::from_secs(600))
                .unwrap_or_else(|error| match error {
                    std::sync::mpsc::RecvTimeoutError::Timeout => panic!("HANG awaiting progress release hook; last state=held"),
                    std::sync::mpsc::RecvTimeoutError::Disconnected => panic!("progress release hook disconnected"),
                });
        }
    }
}
async fn send_initial(socket: &mut Socket, config: &Configuration) -> Result<(Exchange, Exchange), Refusal> {
    let selection = config.selection();
    wire::startup(socket, config).await?;
    let mechanisms = wire::read(socket, selection).await?;
    inbound(selection, "authentication", &mechanisms);
    let offered = authentication_payload(&mechanisms, 10)?;
    if !offered.ends_with(&[0, 0]) || !offered.split(|v| *v == 0).any(|v| v == b"SCRAM-SHA-256") {
        return Err(Refusal::UnsupportedAuthentication);
    }
    let mut random = [0; 32];
    getrandom::fill(&mut random).map_err(|error| {
        environment(selection, Place::LoginEntropy, FailureKind::Entropy, &error);
        Refusal::Entropy
    })?;
    let nonce = encode(&random)?;
    let mut bare = Exchange::from_bytes(b"n=,r=")?;
    bare.append(nonce.as_bytes())?;
    let mut initial = Exchange::from_bytes(b"SCRAM-SHA-256\0")?;
    initial.append(
        &u32::try_from(bare.len() + 3)
            .map_err(|_| Refusal::RepresentationLimit)?
            .to_be_bytes(),
    )?;
    initial.append(b"n,,")?;
    initial.append(bare.as_bytes())?;
    exchange_bytes(Direction::ToServer, "authentication", b'p', initial.as_bytes());
    wire::send(socket, b'p', initial.as_bytes(), selection).await?;
    Ok((nonce, bare))
}

fn record_server_exchange(nonce: &Exchange, salt: &Exchange, iterations: u32) {
    if !cli_common::observation::trace_enabled() {
        return;
    }
    tracing::trace!(
        name: "sig:design:storage",
        execution_owner = "HOST",
        claim_owner = "PEERNETWORK",
        claim_label = "sig:design:storage",
        operation = "authentication",
        event_kind = "progress",
        nonce = ?cli_common::observation::public_bytes(nonce.as_bytes()),
        salt = ?cli_common::observation::public_bytes(salt.as_bytes()),
        iterations = u64::from(iterations),
        "SCRAM server exchange"
    );
}

fn record_client_exchange(transcript: &Exchange, proof: &[u8; 32]) {
    if !cli_common::observation::trace_enabled() {
        return;
    }
    tracing::trace!(
        name: "sig:design:storage",
        execution_owner = "HOST",
        claim_owner = "PEERNETWORK",
        claim_label = "sig:design:storage",
        operation = "authentication",
        event_kind = "progress",
        transcript = ?cli_common::observation::public_bytes(transcript.as_bytes()),
        proof = ?cli_common::observation::public_bytes(proof),
        "SCRAM client exchange"
    );
}

fn record_server_signature(signature: &Exchange) {
    if !cli_common::observation::trace_enabled() {
        return;
    }
    tracing::trace!(
        name: "sig:design:storage",
        execution_owner = "HOST",
        claim_owner = "PEERNETWORK",
        claim_label = "sig:design:storage",
        operation = "authentication",
        event_kind = "progress",
        server_signature = ?cli_common::observation::public_bytes(signature.as_bytes()),
        "SCRAM server signature"
    );
}
// Caveat: The configured password is lent to Buffer::from_bytes for the owned derivation input; the borrow ends when that protected copy is constructed because the buffer constructor accepts bytes. The role is role-password-material; the loan and any work using it complete under def:observe:secret-loan, and its error text is never emitted.
// (´[PEERNETWORK-cav:observe:secret-host-password]´)
// Caveat: The salted password is borrowed by the Client Key MAC; the MAC API requires bytes and its ordinary keyed state lasts until finalization. The role is salted-password-key; the loan and any work using it complete under def:observe:secret-loan, and its error text is never emitted.
// (´[PEERNETWORK-cav:observe:secret-host-scram-login-3]´)
// Caveat: The client key enters ordinary SHA-256 state until finalization into protected output; the digest API cannot consume the carrier. The role is credential-client-key; the loan and any work using it complete under def:observe:secret-loan, and its error text is never emitted.
// (´[PEERNETWORK-cav:observe:secret-host-scram-login-4]´)
// Caveat: The stored-key output lends its protected array to digest finalization for that call; the digest API requires mutable bytes. The role is credential-stored-key; the loan and any work using it complete under def:observe:secret-loan, and its error text is never emitted.
// (´[PEERNETWORK-cav:observe:secret-host-scram-login-5]´)
// Caveat: The salted password is borrowed by the Server Key MAC until finalization; its keyed state cannot be represented by the carrier API. The role is salted-password-key; the loan and any work using it complete under def:observe:secret-loan, and its error text is never emitted.
// (´[PEERNETWORK-cav:observe:secret-host-scram-login-6]´)
// Caveat: The stored key is borrowed by the transcript MAC until finalization into protected output; the MAC API requires key bytes. The role is credential-stored-key; the loan and any work using it complete under def:observe:secret-loan, and its error text is never emitted.
// (´[PEERNETWORK-cav:observe:secret-host-scram-login-7]´)
// Caveat: The client key lends bytes to the proof XOR loop, including ordinary copied byte operands until each iteration ends; the arithmetic requires ordinary bytes. The role is credential-client-key; the loan and any work using it complete under def:observe:secret-loan, and its error text is never emitted.
// (´[PEERNETWORK-cav:observe:secret-host-scram-login-9]´)
// Caveat: The signature lends bytes to the proof XOR loop, including ordinary copied byte operands until each iteration ends; the arithmetic requires ordinary bytes. The role is scram-client-signature; the loan and any work using it complete under def:observe:secret-loan, and its error text is never emitted.
// (´[PEERNETWORK-cav:observe:secret-host-scram-login-10]´)
// Caveat: The server key enters the verifier's ordinary MAC state until server-signature verification returns; the MAC API cannot accept or retain the carrier. The role is credential-server-key; the loan and any work using it complete under def:observe:secret-loan, and its error text is never emitted.
// (´[PEERNETWORK-cav:observe:secret-host-scram-login-12]´)
// Justified: Each labelled borrow below serves only its stated consumer until its stated endpoint; those byte-oriented APIs cannot accept the carrier.
#[allow(clippy::disallowed_methods)]
pub(crate) async fn login(socket: &mut Socket, config: &Configuration) -> Result<(), Refusal> {
    let selection = config.selection();
    let (nonce, bare) = send_initial(socket, config).await?;
    let continuation = wire::read(socket, selection).await?;
    inbound(selection, "authentication", &continuation);
    let server_first = authentication_payload(&continuation, 11)?;
    let server_nonce = attribute(server_first, b'r')?;
    if !server_nonce.starts_with(nonce.as_bytes()) || server_nonce.len() <= nonce.len() {
        return Err(Refusal::ServerNonce);
    }
    let salt = decode(attribute(server_first, b's')?)?;
    let iteration_bytes = attribute(server_first, b'i')?;
    let iteration_text = std::str::from_utf8(iteration_bytes).map_err(|_| Refusal::ScramIterations)?;
    let iterations = iteration_text.parse::<u32>().map_err(|_| Refusal::ScramIterations)?;
    if !ITERATIONS.contains(&iterations) {
        return Err(Refusal::ScramIterations);
    }
    record_server_exchange(&nonce, &salt, iterations);
    let password = Buffer::from_bytes(config.expose_field(/* (´[PEERNETWORK-cav:observe:secret-host-password]´) */))?;
    let salted = derive(password, salt, iterations, selection).await?;
    let client_key = mac(
        salted.expose_secret(/* (´[PEERNETWORK-cav:observe:secret-host-scram-login-3]´) */),
        b"Client Key",
        Place::ClientKey,
    )?;
    let mut stored = SecretBox::new(Box::new([0; 32]));
    wallet_credential_derivation::stored_key(
        Input(client_key.expose_secret(/* (´[PEERNETWORK-cav:observe:secret-host-scram-login-4]´) */)),
        Output(stored.expose_secret_mut(/* (´[PEERNETWORK-cav:observe:secret-host-scram-login-5]´) */)),
    )
    .map_err(|_| {
        lent(Place::StoredKey, FailureKind::Mac);
        Refusal::ScramFormat
    })?;
    let server_key = mac(
        salted.expose_secret(/* (´[PEERNETWORK-cav:observe:secret-host-scram-login-6]´) */),
        b"Server Key",
        Place::ServerKey,
    )?;
    let mut final_without_proof = Exchange::from_bytes(b"c=biws,r=")?;
    final_without_proof.append(server_nonce)?;
    let mut transcript = Exchange::new();
    transcript.append(bare.as_bytes())?;
    transcript.append(b",")?;
    transcript.append(server_first)?;
    transcript.append(b",")?;
    transcript.append(final_without_proof.as_bytes())?;
    let signature = mac(
        stored.expose_secret(/* (´[PEERNETWORK-cav:observe:secret-host-scram-login-7]´) */),
        transcript.as_bytes(),
        Place::ClientSignature,
    )?;
    let mut proof = [0; 32];
    for ((output, key), sig) in proof
        .iter_mut()
        .zip(client_key.expose_secret(/* (´[PEERNETWORK-cav:observe:secret-host-scram-login-9]´) */))
        .zip(signature.expose_secret(/* (´[PEERNETWORK-cav:observe:secret-host-scram-login-10]´) */))
    {
        *output = key ^ sig;
    }
    let encoded_proof = encode(&proof)?;
    let mut final_message = final_without_proof;
    final_message.append(b",p=")?;
    final_message.append(encoded_proof.as_bytes())?;
    let final_bytes = final_message.as_bytes();
    record_client_exchange(&transcript, &proof);
    exchange_bytes(Direction::ToServer, "authentication", b'p', final_bytes);
    wire::send(socket, b'p', final_bytes, selection).await?;
    let server_final = wire::read(socket, selection).await?;
    inbound(selection, "authentication", &server_final);
    let payload = authentication_payload(&server_final, 12)?;
    let signature = decode(attribute(payload, b'v')?)?;
    record_server_signature(&signature);
    let mut verifier =
        Hmac::<Sha256>::new_from_slice(server_key.expose_secret(/* (´[PEERNETWORK-cav:observe:secret-host-scram-login-12]´) */))
            .map_err(|_| {
                lent(Place::ServerVerification, FailureKind::Mac);
                Refusal::ScramFormat
            })?;
    verifier.update(transcript.as_bytes());
    verifier.verify_slice(signature.as_bytes()).map_err(|_| {
        lent(Place::ServerVerification, FailureKind::Mac);
        Refusal::ServerSignature
    })?;
    let success = wire::read(socket, selection).await?;
    inbound(selection, "authentication", &success);
    if !authentication_payload(&success, 0)?.is_empty() {
        return Err(Refusal::Protocol);
    }
    Ok(())
}

#[cfg(test)]
static PROGRESS_HOOK: std::sync::Mutex<Option<(tokio::sync::oneshot::Sender<()>, std::sync::mpsc::Receiver<()>)>> =
    std::sync::Mutex::new(None);

#[cfg(test)]
static PERMIT_HOOK: std::sync::Mutex<Vec<(tokio::sync::oneshot::Sender<()>, std::sync::mpsc::Receiver<()>)>> =
    std::sync::Mutex::new(Vec::new());

#[cfg(test)]
mod tests {
    /// The observed SCRAM exchange remains present without an environment selection and absent when release observation is disabled.
    /// ´test:unit:scram-exchange-observation´
    #[test]
    fn scram_exchange_observation() {
        let exe = std::env::current_exe().unwrap();
        let run = |off: bool| {
            let mut command = std::process::Command::new(&exe);
            command.args(["--exact", "scram::tests::ceiling_login_progress", "--nocapture"]);
            command.env("PN_SCRAM_OBSERVATION_CHILD", "1");
            if off {
                command.env("PN_OBSERVE_DISABLE", "1");
                command.env_remove("PN_OBSERVE_LEVEL");
            } else {
                command.env_remove("PN_OBSERVE_DISABLE");
                command.env("PN_OBSERVE_LEVEL", "trace");
            }
            command.output().unwrap()
        };
        let on = run(false);
        assert!(on.status.success(), "fixture login: {}", String::from_utf8_lossy(&on.stderr));
        let recorded = String::from_utf8_lossy(&on.stderr);
        assert!(recorded.contains("SCRAM server exchange"));
        assert!(recorded.contains("SCRAM client exchange"));
        assert!(recorded.contains("salt"));
        assert!(recorded.contains("proof"));
        let off = run(true);
        assert!(
            off.status.success(),
            "fixture login: {}",
            String::from_utf8_lossy(&off.stderr)
        );
        assert!(!String::from_utf8_lossy(&off.stderr).contains("SCRAM server exchange"));
    }

    /// Claim: Two blocking derivations hold the process permits even after their logins are cancelled; an excess login remains outside the blocking pool until a job finishes, and all permits return after completion.
    /// ´claim:host:cancelled-logins-retain-derivation-permits´
    /// ´test:unit:derivation-permits´
    #[test]
    fn derivation_permits() {
        use super::*;
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let completed = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let mut releases = Vec::new();
            let mut jobs = Vec::new();
            for _ in 0..2 {
                let (started, ready) = tokio::sync::oneshot::channel();
                let (release, receive) = std::sync::mpsc::channel();
                PERMIT_HOOK.lock().unwrap().push((started, receive));
                let mut password = Buffer::from_bytes(b"public-permit-password").unwrap();
                password.count_drop(std::sync::Arc::clone(&completed));
                jobs.push(tokio::spawn(derive(password, Exchange::from_bytes(b"salt").unwrap(), 4096, EnvironmentSelection::denied())));
                tokio::time::timeout(std::time::Duration::from_secs(600), ready).await.expect("HANG awaiting initial derivation hook acknowledgement; last state=permit acquired, hook pending").unwrap();
                releases.push(release);
            }
            assert_eq!(DERIVATIONS.available_permits(), 0);
            let (started, mut ready) = tokio::sync::oneshot::channel();
            let (release_excess, receive) = std::sync::mpsc::channel();
            PERMIT_HOOK.lock().unwrap().push((started, receive));
            let mut excess = Box::pin(derive(Buffer::from_bytes(b"public-permit-password").unwrap(), Exchange::from_bytes(b"salt").unwrap(), 4096, EnvironmentSelection::denied()));
            assert!(matches!(ready.try_recv(), Err(tokio::sync::oneshot::error::TryRecvError::Empty)));
            std::future::poll_fn(|cx| {
                assert!(std::future::Future::poll(excess.as_mut(), cx).is_pending(), "excess derivation remains pending before a permit is released");
                assert!(matches!(ready.try_recv(), Err(tokio::sync::oneshot::error::TryRecvError::Empty)), "excess blocking job has not started");
                assert_eq!(PERMIT_HOOK.lock().unwrap().len(), 1, "excess hook stays queued outside the blocking pool");
                std::task::Poll::Ready(())
            }).await;
            for job in jobs { job.abort(); assert!(job.await.unwrap_err().is_cancelled()); }
            assert_eq!(completed.load(std::sync::atomic::Ordering::SeqCst), 0, "cancelling the waiter cannot end the job-owned password");
            assert!(matches!(ready.try_recv(), Err(tokio::sync::oneshot::error::TryRecvError::Empty)), "cancellation does not start excess blocking work");
            assert_eq!(PERMIT_HOOK.lock().unwrap().len(), 1, "cancellation leaves the excess hook queued");
            assert_eq!(DERIVATIONS.available_permits(), 0);
            std::future::poll_fn(|cx| {
                assert!(std::future::Future::poll(excess.as_mut(), cx).is_pending(), "excess derivation remains pending before a permit is released");
                assert!(matches!(ready.try_recv(), Err(tokio::sync::oneshot::error::TryRecvError::Empty)), "excess blocking job has not started");
                assert_eq!(PERMIT_HOOK.lock().unwrap().len(), 1, "excess hook stays queued outside the blocking pool");
                std::task::Poll::Ready(())
            }).await;
            drop(excess);
            assert!(matches!(ready.try_recv(), Err(tokio::sync::oneshot::error::TryRecvError::Empty)), "cancelled excess never enters the blocking pool");
            assert_eq!(PERMIT_HOOK.lock().unwrap().len(), 1, "cancelled excess leaves its hook queued");
            let excess = tokio::spawn(derive(Buffer::from_bytes(b"public-permit-password").unwrap(), Exchange::from_bytes(b"salt").unwrap(), 4096, EnvironmentSelection::denied()));
            for release in releases { release.send(()).unwrap(); }
            tokio::time::timeout(std::time::Duration::from_secs(600), ready).await.expect("HANG awaiting excess derivation hook acknowledgement; last state=hook queued").unwrap();
            release_excess.send(()).unwrap();
            tokio::time::timeout(std::time::Duration::from_secs(600), excess).await.expect("HANG awaiting excess derivation completion; last state=hook released").unwrap().unwrap();
            tokio::time::timeout(std::time::Duration::from_secs(600), async {
                while DERIVATIONS.available_permits() != 2 { tokio::task::yield_now().await; }
            }).await.expect("HANG awaiting derivation permit restoration; last state=waiting for two permits");
            assert_eq!(completed.load(std::sync::atomic::Ordering::SeqCst), 2, "both job-owned passwords end with their blocking work");
            cli_common::emit(&serde_json::json!({"kind":"derivation_permits","limit":2,"cancelled_jobs_retain_permits":true,"excess_waits":true})).unwrap();
        });
    }

    /// Claim: A current-thread executor forwards a public relay frame while a ceiling login is inside its blocking derivation job; a bounded rendezvous fails if that job is moved back onto the executor.
    /// ´claim:host:ceiling-login-leaves-relay-progress-independent´
    /// ´test:unit:ceiling-login-progress´
    #[test]
    fn ceiling_login_progress() {
        use super::*;
        use tokio::io::AsyncReadExt;
        let _observer = if std::env::var_os("PN_SCRAM_OBSERVATION_CHILD").is_some() {
            Some(cli_common::init_json_tracing(tracing::Level::INFO, crate::RECORDS_CATALOGUE).unwrap())
        } else {
            None
        };
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let config = Configuration::acquire(Some("host-secured"), &mut br#"{"transport":"unix","endpoint":"public-fixture","port":"1","user":"public-user","password":"public-progress-password","database":"public-database"}"#.as_slice()).unwrap();
            let (mut socket, mut server) = wire::fixture_pair();
            let (started, ready) = tokio::sync::oneshot::channel();
            let (progress, receive) = std::sync::mpsc::channel();
            *PROGRESS_HOOK.lock().unwrap() = Some((started, receive));
            let login = tokio::spawn(async move { super::login(&mut socket, &config).await });
            let peer = tokio::spawn(async move {
                let size = server.read_u32().await.unwrap();
                let mut startup = vec![0; usize::try_from(size).unwrap()-4];
                server.read_exact(&mut startup).await.unwrap();
                wire::send(&mut server, b'R', b"\0\0\0\x0aSCRAM-SHA-256\0\0", EnvironmentSelection::denied()).await.unwrap();
                let initial = wire::read_exchange(&mut server, EnvironmentSelection::denied()).await.unwrap();
                let offset = initial.payload.windows(2).position(|v| v == b"r=").unwrap()+2;
                let mut first = Vec::from(b"\0\0\0\x0br=".as_slice());
                first.extend_from_slice(&initial.payload[offset..]);
                first.extend_from_slice(b"-server,s=c2FsdA==,i=600000");
                wire::send(&mut server, b'R', &first, EnvironmentSelection::denied()).await.unwrap();
                let proof = wire::read_exchange(&mut server, EnvironmentSelection::denied()).await.unwrap();
                assert_eq!(proof.kind,b'p');
                wire::send(&mut server,b'E',b"public fixture ends after proof", EnvironmentSelection::denied()).await.unwrap();
            });
            ready.await.unwrap();
            let (mut sending, mut receiving) = tokio::io::duplex(64);
            let relay = tokio::spawn(async move { wire::send(&mut sending,b'D',b"public-progress", EnvironmentSelection::denied()).await.unwrap(); });
            assert_eq!(wire::read_exchange(&mut receiving, EnvironmentSelection::denied()).await.unwrap().payload,b"public-progress");
            progress.send(()).unwrap();
            relay.await.unwrap();
            assert_eq!(login.await.unwrap(),Err(Refusal::Server(crate::ServerError::Uncertain(crate::Cause::Unrecognized))));
            peer.await.unwrap();
        });
        if std::env::var_os("PN_SCRAM_OBSERVATION_CHILD").is_some()
            && std::env::var("PN_OBSERVE_LEVEL").ok().as_deref() != Some("trace")
        {
            assert_eq!(cli_common::observation::payload_builds_for_test(), 0);
        }
    }

    /// Claim: The SCRAM derivation at 600,000 rounds matches an independently computed Python hashlib known answer; the cost campaign derives the same public fixture key twice at each declared work factor, with timing reported without changing authentication or a test verdict.
    /// ´claim:host:scram-work-factor-cost-is-nonbinding´
    /// ´test:unit:derivation-cost´
    #[test]
    // Fixture-only secret boundary: No deployment secret is accepted by this test fixture route.
    // Caveat: Outside production classification; retain only the isolated fixture permission while this test still opens a surviving carrier. It admits no deployment secret or production role. The known-answer assertion borrows the derived public fixture key until comparison returns; equality requires its ordinary byte array
    // (´[PEERNETWORK-cav:observe:secret-host-scram-derivation-cost-1]´)
    // Caveat: Outside production classification; retain only the isolated fixture permission while this test still opens a surviving carrier. It admits no deployment secret or production role. The first public-fixture PBKDF2 run writes directly into protected output until derivation returns; the API requires mutable bytes
    // (´[PEERNETWORK-cav:observe:secret-host-scram-derivation-cost-2]´)
    // Caveat: Outside production classification; retain only the isolated fixture permission while this test still opens a surviving carrier. It admits no deployment secret or production role. The second public-fixture PBKDF2 run writes directly into protected output until derivation returns; the API requires mutable bytes
    // (´[PEERNETWORK-cav:observe:secret-host-scram-derivation-cost-3]´)
    // Caveat: Outside production classification; retain only the isolated fixture permission while this test still opens a surviving carrier. It admits no deployment secret or production role. The repeated-run assertion borrows the first public fixture key until comparison returns; equality requires ordinary byte arrays
    // (´[PEERNETWORK-cav:observe:secret-host-scram-derivation-cost-4]´)
    // Caveat: Outside production classification; retain only the isolated fixture permission while this test still opens a surviving carrier. It admits no deployment secret or production role. The repeated-run assertion borrows the second public fixture key until comparison returns; equality requires ordinary byte arrays
    // (´[PEERNETWORK-cav:observe:secret-host-scram-derivation-cost-5]´)
    // Justified: Each labelled borrow below serves only its stated consumer until its stated endpoint; those byte-oriented APIs cannot accept the carrier.
    #[allow(clippy::disallowed_methods)]
    fn derivation_cost() {
        use secrecy::{ExposeSecret as _, ExposeSecretMut as _, SecretBox};
        // Independently computed with Python 3 hashlib (OpenSSL), not the Rust PBKDF2:
        // list(hashlib.pbkdf2_hmac("sha256", b"public-fixture-password",
        //                         b"public-fixture-salt", 600000, 32))
        let expected = [
            49, 138, 104, 75, 137, 204, 90, 99, 159, 151, 219, 158, 182, 75, 167, 227, 2, 57, 205, 198, 229, 149, 66, 33, 229,
            101, 90, 249, 131, 231, 124, 187,
        ];
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let actual = super::derive(
                    crate::secret::Buffer::from_bytes(b"public-fixture-password").unwrap(),
                    super::Exchange::from_bytes(b"public-fixture-salt").unwrap(),
                    600_000,
                    super::EnvironmentSelection::denied(),
                )
                .await
                .unwrap();
                assert_eq!(
                    actual.expose_secret(/* (´[PEERNETWORK-cav:observe:secret-host-scram-derivation-cost-1]´) */),
                    &expected
                );
            });
        for iterations in [4096, 100_000, 600_000] {
            let mut first = SecretBox::new(Box::new([0_u8; 32]));
            let mut second = SecretBox::new(Box::new([0_u8; 32]));
            let started = std::time::Instant::now();
            pbkdf2::pbkdf2::<hmac::Hmac<sha2::Sha256>>(
                b"public-fixture-password",
                b"public-fixture-salt",
                iterations,
                first.expose_secret_mut(/* (´[PEERNETWORK-cav:observe:secret-host-scram-derivation-cost-2]´) */),
            )
            .unwrap();
            let elapsed = started.elapsed().as_secs_f64();
            pbkdf2::pbkdf2::<hmac::Hmac<sha2::Sha256>>(
                b"public-fixture-password",
                b"public-fixture-salt",
                iterations,
                second.expose_secret_mut(/* (´[PEERNETWORK-cav:observe:secret-host-scram-derivation-cost-3]´) */),
            )
            .unwrap();
            assert_eq!(
                first.expose_secret(/* (´[PEERNETWORK-cav:observe:secret-host-scram-derivation-cost-4]´) */),
                second.expose_secret(/* (´[PEERNETWORK-cav:observe:secret-host-scram-derivation-cost-5]´) */)
            );
            cli_common::emit(&serde_json::json!({"kind":"scram_cost", "iterations":iterations, "wall_seconds":elapsed})).unwrap();
        }
    }
}
