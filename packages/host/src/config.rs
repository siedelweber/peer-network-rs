//! Credential-bearing connection JSON is acquired in a container, with separate environment fields.
use crate::{
    Refusal,
    database_observation::{Failure, FailureKind, Place, map_lent, raw_failure},
    secret::{Buffer, LIMIT},
};
use cli_common::observation::{EnvironmentSelection, EnvironmentValue};
use secrecy::ExposeSecretMut;
use std::{fmt, io::Read, ops::Range};

/// A store configuration acquired under the public host-secured link case.
/// (´def:host:connection-configuration´)
/// The private fields have neither Display nor serialization. Parsing failures
/// contain only bounded causes, never a parser's copy of the input.
///
/// ```compile_fail
/// fn display(config: pn_host::Configuration) { let _ = format!("{config}"); }
/// ```
///
/// ```compile_fail
/// fn serialize(config: pn_host::Configuration) { let _ = serde_json::to_vec(&config); }
/// ```
pub struct Configuration {
    environment: [EnvironmentValue<Vec<u8>>; 5],
    password: Buffer,
    selection: EnvironmentSelection,
}

/// Connection fields retained for cancellation after the login password is dropped.
pub(crate) struct CancellationEndpoint {
    fields: [EnvironmentValue<Vec<u8>>; 3],
    selection: EnvironmentSelection,
}

#[derive(Clone, Copy)]
pub(crate) enum EndpointField {
    Transport,
    Endpoint,
    Port,
}

impl CancellationEndpoint {
    pub(crate) fn field(&self, field: EndpointField) -> &[u8] {
        let slot = match field {
            EndpointField::Transport => 0,
            EndpointField::Endpoint => 1,
            EndpointField::Port => 2,
        };
        self.fields[slot].borrow_for_use()
    }

    pub(crate) fn selection(&self) -> EnvironmentSelection {
        self.selection
    }
}

impl fmt::Debug for CancellationEndpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CancellationEndpoint")
            .field("transport", &self.fields[0])
            .field("endpoint", &self.fields[1])
            .field("port", &self.fields[2])
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy)]
pub(crate) enum EnvironmentField {
    Transport,
    Endpoint,
    Port,
    User,
    Database,
}

impl Configuration {
    pub(crate) fn selection(&self) -> EnvironmentSelection {
        self.selection
    }
    pub(crate) fn into_cancellation_endpoint(self) -> CancellationEndpoint {
        let Self {
            environment: [transport, endpoint, port, _user, _database],
            password,
            selection,
        } = self;
        drop(password);
        CancellationEndpoint {
            fields: [transport, endpoint, port],
            selection,
        }
    }

    /// Acquire connection-only JSON with environment fields bound to a denied selection.
    /// A command passes its completed selection to `acquire_with_environment`.
    /// (´rule:host:secret-acquisition´)
    /// # Errors
    /// Refuses an absent, unknown or held case before reading; malformed JSON,
    /// duplicate/unknown fields, unsupported endpoint forms and excessive input.
    pub fn acquire(case: Option<&str>, reader: &mut impl Read) -> Result<Self, Refusal> {
        Self::acquire_with_environment(case, reader, EnvironmentSelection::denied())
    }

    /// Acquire with the command's completed environment observation decision.
    /// # Errors
    /// Returns the same closed configuration refusals as `acquire`.
    pub fn acquire_with_environment(
        case: Option<&str>,
        reader: &mut impl Read,
        selection: EnvironmentSelection,
    ) -> Result<Self, Refusal> {
        let operation = crate::observation_scope::scope(
            "HOST",
            "sig:design:storage",
            "config::Configuration::acquire",
            &"credential-bearing connection input",
        );
        let result = Self::read(case, reader, selection);
        crate::record_completion(
            "configuration_acquire",
            &result,
            |_| "refusal",
            Some("store configuration refused"),
            Some("host-secured"),
        );
        drop(operation);
        result
    }
    // Caveat: The connection input storage is lent to Read::read for the current bounded acquisition call; the mutable borrow ends when that call returns because Read requires a byte slice.
    // (´[PEERNETWORK-cav:observe:secret-host-config-read-buffer-1]´)
    // Caveat: The acquired connection JSON is lent to the Json cursor for field parsing; the borrow ends after the final cursor check before input is dropped because the parser requires a byte slice.
    // (´[PEERNETWORK-cav:observe:secret-host-config-read-buffer-2]´)
    // Caveat: The parsed password value is lent to the NUL-byte predicate; the borrow ends when contains returns because slice validation cannot inspect a carrier.
    // (´[PEERNETWORK-cav:observe:secret-host-config-read-buffer-4]´)
    // Caveat: The parsed password value is lent to data.append for copying into protected configuration storage; the borrow ends when append returns because bounded append accepts a byte slice.
    // (´[PEERNETWORK-cav:observe:secret-host-config-read-buffer-6]´)

    // Caveat: The password-bearing parsed aggregate is lent for final validation and separation; its borrow ends before the aggregate is dropped.
    // (´[PEERNETWORK-cav:observe:secret-host-config-read-field-4]´)

    // Justified: Each labelled borrow below serves only its stated consumer until its stated endpoint; those byte-oriented APIs cannot accept the carrier.
    #[allow(clippy::disallowed_methods)]
    fn read(case: Option<&str>, reader: &mut impl Read, selection: EnvironmentSelection) -> Result<Self, Refusal> {
        match case {
            Some("host-secured") => (),
            None => return Err(Refusal::MissingCase),
            Some("guarded") => return Err(Refusal::HeldCase),
            Some(_) => return Err(Refusal::UnknownCase),
        }
        let mut input = Buffer::new();
        let mut length = 0;
        loop {
            if length == LIMIT {
                return Err(Refusal::RepresentationLimit);
            }
            let io_failure_kind = |error: &std::io::Error| FailureKind::Io(error.kind());
            let read = map_lent(Place::ConfigurationRead, io_failure_kind, Refusal::ConfigurationIo);
            let count = reader
                .read(&mut input.expose_storage(/* (´[PEERNETWORK-cav:observe:secret-host-config-read-buffer-1]´) */)[length..])
                .map_err(read)?;
            if count == 0 {
                break;
            }
            length += count;
        }
        input.set_length(length)?;
        let mut cursor = Json {
            bytes: input.expose_bytes(/* (´[PEERNETWORK-cav:observe:secret-host-config-read-buffer-2]´) */),
            at: 0,
        };
        let mut data = Buffer::new();
        let mut fields: [Option<Range<usize>>; 6] = std::array::from_fn(|_| None);
        cursor.token(b'{')?;
        loop {
            let (key, key_length) = cursor.key()?;
            let index = match &key[..key_length] {
                b"transport" => 0,
                b"endpoint" => 1,
                b"port" => 2,
                b"user" => 3,
                b"password" => 4,
                b"database" => 5,
                _ => return Err(Refusal::ConfigurationSyntax),
            };
            if fields[index].is_some() {
                return Err(Refusal::ConfigurationSyntax);
            }
            cursor.token(b':')?;
            let start = data.len();
            if index == 4 {
                let value = cursor.string()?;
                if value.expose_bytes(/* (´[PEERNETWORK-cav:observe:secret-host-config-read-buffer-4]´) */).contains(&0) {
                    return Err(Refusal::ConfigurationSyntax);
                }
                data.append(value.expose_bytes(/* (´[PEERNETWORK-cav:observe:secret-host-config-read-buffer-6]´) */))?;
            } else {
                let value = cursor.ordinary_string()?;
                if value.contains(&0) {
                    return Err(Refusal::ConfigurationSyntax);
                }
                data.append(&value)?;
            }
            fields[index] = Some(start..data.len());
            cursor.space();
            if cursor.bytes.get(cursor.at) == Some(&b'}') {
                cursor.at += 1;
                break;
            }
            cursor.token(b',')?;
        }
        cursor.space();
        if cursor.at != cursor.bytes.len() || fields.iter().any(Option::is_none) {
            return Err(Refusal::ConfigurationSyntax);
        }
        let fields = fields.map(Option::unwrap);
        let parsed = data.expose_bytes(/* (´[PEERNETWORK-cav:observe:secret-host-config-read-field-4]´) */);
        let field = |index: usize| &parsed[fields[index].clone()];
        if !matches!(field(0), b"unix" | b"tcp")
            || field(1).is_empty()
            || field(3).is_empty()
            || field(5).is_empty()
            || !field(4).iter().all(|value| (0x20..=0x7e).contains(value))
        {
            return Err(Refusal::ConfigurationSyntax);
        }
        let syntax = Refusal::ConfigurationSyntax;
        let place = Place::ConfigurationParse;
        let utf8 = map_lent(place, |_| FailureKind::Utf8, syntax);
        let port = std::str::from_utf8(field(2)).map_err(utf8)?;
        let parse = map_lent(place, |_| FailureKind::Parse, syntax);
        let parsed = port.parse::<u16>().map_err(parse)?;
        if parsed == 0 {
            return Err(Refusal::ConfigurationSyntax);
        }
        let password = Buffer::from_bytes(field(4))?;
        let environment = [0, 1, 2, 3, 5].map(|index| selection.value(field(index).to_vec()));
        Ok(Self {
            environment,
            password,
            selection,
        })
    }
    // Caveat: The password is borrowed from its protected buffer only for authentication; the borrow ends with the caller's use.
    // (´[PEERNETWORK-cav:observe:secret-host-config-field-buffer-1]´)
    // Justified: Each labelled borrow below serves only its stated consumer until its stated endpoint; those byte-oriented APIs cannot accept the carrier.
    #[allow(clippy::disallowed_methods)]
    pub(crate) fn expose_field(&self) -> &[u8] {
        self.password.expose_bytes(/* (´[PEERNETWORK-cav:observe:secret-host-config-field-buffer-1]´) */)
    }
    pub(crate) fn environment_field(&self, field: EnvironmentField) -> &[u8] {
        self.environment_value(field).borrow_for_use()
    }
    pub(crate) fn environment_value(&self, field: EnvironmentField) -> &EnvironmentValue<Vec<u8>> {
        let slot = match field {
            EnvironmentField::Transport => 0,
            EnvironmentField::Endpoint => 1,
            EnvironmentField::Port => 2,
            EnvironmentField::User => 3,
            EnvironmentField::Database => 4,
        };
        &self.environment[slot]
    }
}
impl fmt::Debug for Configuration {
    /// Justified: Protocol and secret-carrier trait plumbing inherits the enclosing host operation; re-observation would duplicate content or format secret state.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Configuration")
            .field("transport", &self.environment[0])
            .field("endpoint", &self.environment[1])
            .field("port", &self.environment[2])
            .field("user", &self.environment[3])
            .field("password", &"[REDACTED]")
            .field("database", &self.environment[4])
            .finish_non_exhaustive()
    }
}

struct Json<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl Json<'_> {
    fn space(&mut self) {
        while self.bytes.get(self.at).is_some_and(|v| b" \t\r\n".contains(v)) {
            self.at += 1;
        }
    }
    fn token(&mut self, byte: u8) -> Result<(), Refusal> {
        self.space();
        if self.bytes.get(self.at) != Some(&byte) {
            return Err(Refusal::ConfigurationSyntax);
        }
        self.at += 1;
        Ok(())
    }
    fn hex(&mut self) -> Result<u32, Refusal> {
        let mut value = 0;
        for _ in 0..4 {
            let digit = *self.bytes.get(self.at).ok_or(Refusal::ConfigurationSyntax)?;
            self.at += 1;
            value = value * 16 + char::from(digit).to_digit(16).ok_or(Refusal::ConfigurationSyntax)?;
        }
        Ok(value)
    }
    // Caveat: Decoded password text is borrowed only for UTF-8 validation before returning its carrier; the validator requires a slice.
    // (´[PEERNETWORK-cav:observe:secret-host-config-string-buffer-1]´)
    // Justified: The validator accepts bytes, not a protected carrier.
    #[allow(clippy::disallowed_methods)]
    fn string(&mut self) -> Result<Buffer, Refusal> {
        let mut value = Buffer::new();
        self.string_into(|bytes| value.append(bytes), true)?;
        std::str::from_utf8(value.expose_bytes(/* (´[PEERNETWORK-cav:observe:secret-host-config-string-buffer-1]´) */)).map_err(
            |_| {
                raw_failure(Failure::Lent {
                    place: Place::ConfigurationParse,
                    kind: FailureKind::Utf8,
                });
                Refusal::ConfigurationSyntax
            },
        )?;
        Ok(value)
    }
    fn key(&mut self) -> Result<([u8; 9], usize), Refusal> {
        let mut value = [0; 9];
        let mut length: usize = 0;
        self.string_into(
            |bytes| {
                let end = length.checked_add(bytes.len()).ok_or(Refusal::ConfigurationSyntax)?;
                let slot = value.get_mut(length..end).ok_or(Refusal::ConfigurationSyntax)?;
                slot.copy_from_slice(bytes);
                length = end;
                Ok(())
            },
            false,
        )?;
        std::str::from_utf8(&value[..length]).map_err(|_| {
            raw_failure(Failure::Lent {
                place: Place::ConfigurationParse,
                kind: FailureKind::Utf8,
            });
            Refusal::ConfigurationSyntax
        })?;
        Ok((value, length))
    }
    fn ordinary_string(&mut self) -> Result<Vec<u8>, Refusal> {
        let mut value = Vec::new();
        self.string_into(
            |bytes| {
                let end = value.len().checked_add(bytes.len()).ok_or(Refusal::RepresentationLimit)?;
                if end > LIMIT {
                    return Err(Refusal::RepresentationLimit);
                }
                value.extend_from_slice(bytes);
                Ok(())
            },
            false,
        )?;
        std::str::from_utf8(&value).map_err(|_| {
            raw_failure(Failure::Lent {
                place: Place::ConfigurationParse,
                kind: FailureKind::Utf8,
            });
            Refusal::ConfigurationSyntax
        })?;
        Ok(value)
    }
    // Caveat: The Unicode encoder writes password-bearing configuration text into protected storage; its API requires a mutable byte array.
    // (´[PEERNETWORK-cav:observe:secret-host-config-string-1]´)
    // Justified: The password-bearing decoder's Unicode buffer must remain protected until append completes.
    #[allow(clippy::disallowed_methods)]
    fn string_into(&mut self, mut append: impl FnMut(&[u8]) -> Result<(), Refusal>, secret: bool) -> Result<(), Refusal> {
        self.token(b'"')?;
        loop {
            let byte = *self.bytes.get(self.at).ok_or(Refusal::ConfigurationSyntax)?;
            self.at += 1;
            match byte {
                b'"' => {
                    return Ok(());
                }
                b'\\' => {
                    let escaped = *self.bytes.get(self.at).ok_or(Refusal::ConfigurationSyntax)?;
                    self.at += 1;
                    let decoded = match escaped {
                        b'"' | b'\\' | b'/' => escaped,
                        b'b' => 8,
                        b'f' => 12,
                        b'n' => 10,
                        b'r' => 13,
                        b't' => 9,
                        b'u' => {
                            let mut code = self.hex()?;
                            if (0xd800..=0xdbff).contains(&code) {
                                if self.bytes.get(self.at..self.at + 2) != Some(b"\\u") {
                                    return Err(Refusal::ConfigurationSyntax);
                                }
                                self.at += 2;
                                let low = self.hex()?;
                                if !(0xdc00..=0xdfff).contains(&low) {
                                    return Err(Refusal::ConfigurationSyntax);
                                }
                                code = 0x10000 + ((code - 0xd800) << 10) + low - 0xdc00;
                            }
                            let scalar = char::from_u32(code).ok_or(Refusal::ConfigurationSyntax)?;
                            if secret {
                                let mut encoded = secrecy::SecretBox::new(Box::new([0_u8; 4]));
                                append(
                                    scalar
                                        .encode_utf8(
                                            encoded.expose_secret_mut(/* (´[PEERNETWORK-cav:observe:secret-host-config-string-1]´) */),
                                        )
                                        .as_bytes(),
                                )?;
                            } else {
                                let mut encoded = [0_u8; 4];
                                append(scalar.encode_utf8(&mut encoded).as_bytes())?;
                            }
                            continue;
                        }
                        _ => return Err(Refusal::ConfigurationSyntax),
                    };
                    append(&[decoded])?;
                }
                0..=31 => return Err(Refusal::ConfigurationSyntax),
                _ => append(&[byte])?,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Configuration, Refusal};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    /// Claim: Consuming a successful login configuration drops its original password before the cancellation endpoint can be retained, while preserving only the three connection fields.
    /// ´test:unit:configuration-password-ends-at-login´
    #[test]
    fn configuration_password_ends_at_login() {
        let input = br#"{"transport":"unix","endpoint":"/socket","port":"42100","user":"person","password":"planted-password","database":"db"}"#;
        let mut config = Configuration::acquire(Some("host-secured"), &mut input.as_slice()).unwrap();
        let dropped = Arc::new(AtomicUsize::new(0));
        config.password.count_drop(Arc::clone(&dropped));
        assert_eq!(dropped.load(Ordering::SeqCst), 0);
        let endpoint = config.into_cancellation_endpoint();
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
        assert_eq!(endpoint.field(super::EndpointField::Transport), b"unix");
        assert_eq!(endpoint.field(super::EndpointField::Endpoint), b"/socket");
        assert_eq!(endpoint.field(super::EndpointField::Port), b"42100");
        assert!(!format!("{endpoint:?}").contains("planted-password"));
        let super::CancellationEndpoint {
            fields: [transport, endpoint, port],
            selection: _,
        } = endpoint;
        assert_eq!(transport.borrow_for_use().as_slice(), b"unix");
        assert_eq!(endpoint.borrow_for_use().as_slice(), b"/socket");
        assert_eq!(port.borrow_for_use().as_slice(), b"42100");
    }

    /// Claim: Direct secret parsing gives JSON escapes their Unicode scalar meaning while refusing isolated surrogates, repeated fields and trailing input, so malformed private configuration cannot acquire a different interpretation.
    /// ´claim:host:secret-json-has-one-field-interpretation´
    /// ´test:unit:secret-json-grammar´
    #[test]
    fn secret_json_grammar() {
        let input = br#"{"transport":"unix","endpoint":"/socket","port":"42100","user":"a\u0062\uD83D\uDE00","password":"safe","database":"db"}"#;
        let config = Configuration::acquire(Some("host-secured"), &mut input.as_slice()).unwrap();
        let debug = format!("{config:?}");
        assert!(debug.contains("[environment withheld]"));
        assert!(!debug.contains("/socket"));
        assert!(!debug.contains("safe"));
        let escaped_key =
            br#"{"tran\u0073port":"unix","endpoint":"/socket","port":"42100","user":"a","password":"safe","database":"db"}"#;
        assert!(Configuration::acquire(Some("host-secured"), &mut escaped_key.as_slice()).is_ok());
        assert_eq!(config.environment_field(super::EnvironmentField::User), "ab😀".as_bytes());
        for invalid in [
            br#"{"transport":"unix","endpoint":"/socket","port":"42100","user":"\uD800","password":"safe","database":"db"}"#.as_slice(),
            br#"{"transport":"unix","endpoint":"/socket","port":"42100","user":"a","user":"b","password":"safe","database":"db"}"#,
            br#"{"transport":"unix","endpoint":"/socket","port":"42100","user":"a","password":"safe","database":"db"} true"#,
            br#"{"transportx":"unix","endpoint":"/socket","port":"42100","user":"a","password":"safe","database":"db"}"#,
        ] {
            assert_eq!(Configuration::acquire(Some("host-secured"), &mut &*invalid).unwrap_err(), Refusal::ConfigurationSyntax);
        }
    }
}
