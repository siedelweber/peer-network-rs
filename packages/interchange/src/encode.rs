//! Transport response and protected encoding adapters over canonical CBOR emission.

use pn_cbor_serde::Value;
pub(crate) use pn_cbor_serde::encode::write_head_with;
use pn_cbor_serde::encode::{Node as PublicNode, PublicOutput, WritePolicy, public_node, write_head};
pub(crate) use pn_cbor_serde::{EncodingError, EncodingUsage};
use secrecy::{ExposeSecret, ExposeSecretMut, SecretBox, SecretSlice, SecretString};

#[cfg(test)]
pub(crate) use pn_cbor_serde::test_support as budget_tests;

/// Borrowed presentation of a response value. Object entries retain caller order.
/// A typed value is checked recursively, including every map inside it.
/// (´[ROOT-amend:api:ordered-response-writer]´)
#[derive(Debug)]
pub enum ResponseView<'a> {
    /// An existing typed CBOR value.
    Value(&'a Value),
    /// Text names and values in presentation order.
    Object(&'a [(&'a str, ResponseView<'a>)]),
    /// Values in list order.
    Array(&'a [ResponseView<'a>]),
}

/// A complete transient response. Its bytes carry no canonical membership.
/// (´[ROOT-amend:api:ordered-response-writer]´)
#[derive(Debug)]
pub struct TransportMessage(Vec<u8>);

impl TransportMessage {
    /// Borrow the completed bytes for transport.
    /// (´[ROOT-amend:api:ordered-response-writer]´)
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "INTERCHANGE",
            claim_owner = "ROOT",
            claim_label = "rule:observe:spans",
            source_item = "encode::TransportMessage::as_bytes"
        ),
        ret
    )]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

/// A response refused before any message is returned.
/// (´[ROOT-amend:api:ordered-response-writer]´)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResponseWriteError {
    /// The cause distinguishes counted excess from a failed reservation or allocation.
    /// `Length` and `Limit` are counted response excess; `Reservation` and
    /// `Allocation` are failures after the response ceiling check.
    ResponseLimit(EncodingError),
    /// A response map contains one name more than once.
    DuplicateResponseName,
    /// A value lies outside the response vocabulary.
    ResponseValueUnsupported,
}

enum ResponseNode<'a> {
    Object(&'a [(&'a str, ResponseView<'a>)]),
    Array(&'a [ResponseView<'a>]),
    Value(&'a Value),
    Name(&'a str),
}

fn response_node<'a>(view: &'a ResponseView<'a>) -> ResponseNode<'a> {
    match view {
        ResponseView::Value(value) => ResponseNode::Value(value),
        ResponseView::Object(fields) => ResponseNode::Object(fields),
        ResponseView::Array(items) => ResponseNode::Array(items),
    }
}

fn response_name(value: &Value) -> Result<&str, ResponseWriteError> {
    match value {
        Value::Text(text) => Ok(text.as_str()),
        _ => Err(ResponseWriteError::ResponseValueUnsupported),
    }
}

fn response_walk<'a>(
    fields: &'a [(&'a str, ResponseView<'a>)],
    output: &mut PublicOutput<'_>,
    work: &mut Vec<ResponseNode<'a>>,
    policy: &mut WritePolicy<'_>,
) -> Result<(), ResponseWriteError> {
    output
        .head(5, fields.len() as u64)
        .map_err(ResponseWriteError::ResponseLimit)?;
    push_response_fields(fields, work, policy)?;
    while let Some(node) = work.pop() {
        match node {
            ResponseNode::Name(name) => write_response_name(name, output)?,
            ResponseNode::Object(fields) => {
                output
                    .head(5, fields.len() as u64)
                    .map_err(ResponseWriteError::ResponseLimit)?;
                push_response_fields(fields, work, policy)?;
            }
            ResponseNode::Array(items) => {
                output
                    .head(4, items.len() as u64)
                    .map_err(ResponseWriteError::ResponseLimit)?;
                for item in items.iter().rev() {
                    policy.reserve(work, 1).map_err(ResponseWriteError::ResponseLimit)?;
                    work.push(response_node(item));
                }
            }
            ResponseNode::Value(value) => {
                match value {
                    Value::Array(items) => {
                        output
                            .head(4, items.len() as u64)
                            .map_err(ResponseWriteError::ResponseLimit)?;
                        for item in items.as_slice().iter().rev() {
                            policy.reserve(work, 1).map_err(ResponseWriteError::ResponseLimit)?;
                            work.push(ResponseNode::Value(item));
                        }
                    }
                    Value::Map(map) => {
                        output.head(5, map.len() as u64).map_err(ResponseWriteError::ResponseLimit)?;
                        // Map construction already makes each key distinct; text keys
                        // therefore need no second repeated-name comparison here.
                        for (key, item) in map.entries().iter().rev() {
                            policy.reserve(work, 2).map_err(ResponseWriteError::ResponseLimit)?;
                            let name = response_name(key)?;
                            work.push(ResponseNode::Value(item));
                            work.push(ResponseNode::Name(name));
                        }
                    }
                    Value::Tag(_) | Value::Simple(_) => return Err(ResponseWriteError::ResponseValueUnsupported),
                    Value::Float(float) => {
                        if !float.to_f64().is_finite() {
                            return Err(ResponseWriteError::ResponseValueUnsupported);
                        }
                        public_node(value, output, &mut Vec::<PublicNode<'_>>::new(), policy)
                            .map_err(ResponseWriteError::ResponseLimit)?;
                    }
                    Value::Unsigned(_) | Value::Negative(_) | Value::Bytes(_) | Value::Text(_) | Value::Bool(_) | Value::Null => {
                        // The shared typed writer remains the sole scalar implementation.
                        public_node(value, output, &mut Vec::<PublicNode<'_>>::new(), policy)
                            .map_err(ResponseWriteError::ResponseLimit)?;
                    }
                }
            }
        }
    }
    Ok(())
}

fn push_response_fields<'a>(
    fields: &'a [(&'a str, ResponseView<'a>)],
    work: &mut Vec<ResponseNode<'a>>,
    policy: &mut WritePolicy<'_>,
) -> Result<(), ResponseWriteError> {
    for (index, (name, value)) in fields.iter().enumerate().rev() {
        policy.reserve(work, 2).map_err(ResponseWriteError::ResponseLimit)?;
        if fields[..index].iter().any(|(prior, _)| prior == name) {
            return Err(ResponseWriteError::DuplicateResponseName);
        }
        work.push(response_node(value));
        work.push(ResponseNode::Name(name));
    }
    Ok(())
}

fn write_response_name(name: &str, output: &mut PublicOutput<'_>) -> Result<(), ResponseWriteError> {
    output.head(3, name.len() as u64).map_err(ResponseWriteError::ResponseLimit)?;
    output.bytes(name.as_bytes()).map_err(ResponseWriteError::ResponseLimit)
}

/// Write one response map with an explicit positive byte ceiling.
/// Both encoded length and cumulative workspace and output reservations obey it.
/// Usage is reset at entry and retains admitted requests on refusal.
/// (´[ROOT-amend:api:ordered-response-writer]´)
///
/// # Errors
/// Returns `ResponseLimit` with its `EncodingError` cause for an invalid or
/// exhausted ceiling, failed callback reservation or failed allocation,
/// `DuplicateResponseName` for a repeated map name, and
/// `ResponseValueUnsupported` for a value outside the response vocabulary.
///
/// # Panics
/// A panicking reservation callback propagates after earlier admitted requests.
pub fn write_transport_response<'a>(
    fields: &'a [(&'a str, ResponseView<'a>)],
    ceiling: usize,
    usage: &mut EncodingUsage,
    mut reservation: impl FnMut(usize) -> Result<(), ()>,
) -> Result<TransportMessage, ResponseWriteError> {
    let scope = crate::observe::scope(
        "INTERCHANGE",
        "rule:observe:spans",
        "encode::write_transport_response",
        &(fields, ceiling, "reservation callback is an executable capability"),
    );
    *usage = EncodingUsage::default();
    let result = (|| {
        if ceiling == 0 {
            return Err(ResponseWriteError::ResponseLimit(EncodingError::Limit));
        }
        let mut policy = WritePolicy::Budget {
            limit: ceiling,
            usage,
            reservation: &mut reservation,
        };
        let mut work = Vec::new();
        let mut count = PublicOutput::Count { length: 0, ceiling };
        response_walk(fields, &mut count, &mut work, &mut policy)?;
        let length = match count {
            PublicOutput::Count { length, .. } => length,
            PublicOutput::Bytes(_) => return Err(ResponseWriteError::ResponseLimit(EncodingError::Length)),
        };
        let mut bytes = Vec::new();
        policy
            .reserve(&mut bytes, length)
            .map_err(ResponseWriteError::ResponseLimit)?;
        response_walk(fields, &mut PublicOutput::Bytes(&mut bytes), &mut work, &mut policy)?;
        Ok(TransportMessage(bytes))
    })();
    tracing::event!(tracing::Level::TRACE, encoding_usage = ?usage);
    let result = result.inspect_err(|_| tracing::event!(tracing::Level::TRACE, outcome = "refusal"));
    scope.finish(&result);
    result
}

/// Protected traversal items share canonical output without copying its writer.
enum Node<'a> {
    Public(&'a Value),
    Private(&'a SecretValue),
}

fn write_nodes(root: Node<'_>, out: &mut Vec<u8>) {
    let mut work = vec![root];
    while let Some(value) = work.pop() {
        match value {
            Node::Private(private) => write_private(private, out, &mut work),
            Node::Public(value) => pn_cbor_serde::encode::write_public_unobserved(value, out),
        }
    }
}
/// A commitment input with protected leaves and public structure.
/// Public values remain fully observed; private leaves never enter `Value`.
/// (´[ROOT-amend:observe:secret-canonical-encoding]´)
#[derive(Debug)]
pub enum SecretValue {
    /// Deliberately public structure, observed by the ordinary encoder.
    Public(Value),
    /// Private byte field; its length is permitted metadata.
    Bytes(SecretSlice<u8>),
    /// Private UTF-8 field; its length is permitted metadata.
    Text(SecretString),
    /// Private unsigned integer.
    Unsigned(SecretBox<u64>),
    /// Private signed integer.
    Signed(SecretBox<i64>),
    /// Ordered tuple or list; the number and structure of fields are public.
    Array(Vec<SecretValue>),
}

impl Drop for SecretValue {
    /// Justified: Iterative destruction preserves the container's erasure without recursive tracing or a nesting-dependent stack limit.
    fn drop(&mut self) {
        let Self::Array(items) = self else {
            return;
        };
        let mut work = std::mem::take(items);
        while let Some(mut value) = work.pop() {
            if let Self::Array(items) = &mut value {
                work.append(items);
            }
        }
    }
}

impl SecretValue {
    /// The capacity pass and traversal workspace remain unbudgeted and owed to the
    /// protected encoding budget cut under (´[ROOT-open:observe:protected-encoding-budget]´).
    /// Encode through the same canonical traversal as public values.
    /// The result remains protected until an explicitly labelled consumer borrow.
    ///
    /// # Errors
    /// Refuses if the conservative allocation bound exceeds `maximum` or usize.
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "INTERCHANGE",
            claim_owner = "ROOT",
            claim_label = "rule:observe:spans",
            source_item = "encode::SecretValue::to_secret_canonical_bytes"
        ),
        ret
    )]
    pub fn to_secret_canonical_bytes(&self, maximum: usize) -> Result<SecretBox<Vec<u8>>, SecretEncodingLimit> {
        let capacity = private_capacity(self, maximum)?;
        let mut output = SecretBox::new(Box::new(Vec::with_capacity(capacity)));
        encode_protected(self, &mut output);
        Ok(output)
    }
}

/// The caller's allocation envelope cannot hold this input's conservative bound.
/// No input content is carried in the refusal.
/// (´[ROOT-amend:observe:secret-canonical-encoding]´)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SecretEncodingLimit;

// Caveat: Protected output storage is lent to the canonical traversal only until that traversal returns; its existing writer requires a mutable vector and the preallocated capacity prevents relocation of private bytes.
// (´[ROOT-cav:observe:secret-interchange-encode-output]´)
// Justified: The canonical writer borrows protected output for one traversal without exposing it to an observed ordinary argument.
#[allow(clippy::disallowed_methods)]
fn encode_protected(value: &SecretValue, output: &mut SecretBox<Vec<u8>>) {
    write_nodes(
        Node::Private(value),
        output.expose_secret_mut(/* (´[ROOT-cav:observe:secret-interchange-encode-output]´) */),
    );
}

// Caveat: Private bytes are borrowed only to measure their length for the protected output allocation; the borrow ends at len and no byte is read as a public value.
// (´[ROOT-cav:observe:secret-interchange-capacity-bytes]´)
// Caveat: Private text is borrowed only to measure its UTF-8 length for protected output allocation; the borrow ends at len and the text is never formatted.
// (´[ROOT-cav:observe:secret-interchange-capacity-text]´)
// Justified: Container length access requires these two minimal borrows; only permitted size metadata leaves the calculation.
#[allow(clippy::disallowed_methods)]
fn private_capacity(value: &SecretValue, maximum: usize) -> Result<usize, SecretEncodingLimit> {
    let mut work = vec![value];
    let mut total = 0_usize;
    while let Some(value) = work.pop() {
        let size = match value {
            SecretValue::Public(value) => value.canonical_len(),
            SecretValue::Bytes(bytes) => {
                bytes.expose_secret(/* (´[ROOT-cav:observe:secret-interchange-capacity-bytes]´) */).len().checked_add(9).ok_or(SecretEncodingLimit)?
            }
            SecretValue::Text(text) => {
                text.expose_secret(/* (´[ROOT-cav:observe:secret-interchange-capacity-text]´) */).len().checked_add(9).ok_or(SecretEncodingLimit)?
            }
            SecretValue::Unsigned(_) | SecretValue::Signed(_) => 9,
            SecretValue::Array(items) => {
                work.extend(items);
                9
            }
        };
        total = total.checked_add(size).ok_or(SecretEncodingLimit)?;
        if total > maximum {
            return Err(SecretEncodingLimit);
        }
    }
    Ok(total)
}

// Caveat: The private byte field is borrowed by canonical byte-string framing and copying into protected output; the borrow ends at extend_from_slice and no public Value is constructed.
// (´[ROOT-cav:observe:secret-interchange-write-bytes]´)
// Caveat: The private text field is borrowed by canonical UTF-8 framing and copying into protected output; the borrow ends at extend_from_slice without invoking the public Text accessor.
// (´[ROOT-cav:observe:secret-interchange-write-text]´)
// Caveat: The private unsigned integer is borrowed only for canonical head emission into protected output; the borrow ends with write_head and no instrumented integer constructor runs.
// (´[ROOT-cav:observe:secret-interchange-write-unsigned]´)
// Caveat: The private signed integer is borrowed for sign and magnitude selection and canonical head emission into protected output; the borrow ends at the signed arm and neither branch observes its numeric value.
// (´[ROOT-cav:observe:secret-interchange-write-signed]´)
// Justified: These field-specific borrows feed the existing canonical framing primitives directly and end within their match arms.
#[allow(clippy::disallowed_methods)]
fn write_private<'a>(value: &'a SecretValue, out: &mut Vec<u8>, work: &mut Vec<Node<'a>>) {
    match value {
        SecretValue::Public(value) => work.push(Node::Public(value)),
        SecretValue::Array(items) => {
            write_head(out, 4, items.len() as u64);
            work.extend(items.iter().rev().map(Node::Private));
        }
        SecretValue::Bytes(value) => {
            let bytes = value.expose_secret(/* (´[ROOT-cav:observe:secret-interchange-write-bytes]´) */);
            write_head(out, 2, bytes.len() as u64);
            out.extend_from_slice(bytes);
        }
        SecretValue::Text(value) => {
            let text = value.expose_secret(/* (´[ROOT-cav:observe:secret-interchange-write-text]´) */);
            write_head(out, 3, text.len() as u64);
            out.extend_from_slice(text.as_bytes());
        }
        SecretValue::Unsigned(value) => write_head(
            out,
            0,
            *value.expose_secret(/* (´[ROOT-cav:observe:secret-interchange-write-unsigned]´) */),
        ),
        SecretValue::Signed(value) => {
            let number = value.expose_secret(/* (´[ROOT-cav:observe:secret-interchange-write-signed]´) */);
            if *number < 0 {
                write_head(out, 1, number.unsigned_abs() - 1);
            } else {
                write_head(out, 0, number.unsigned_abs());
            }
        }
    }
}

#[cfg(test)]
mod secret_tests {
    use super::*;
    use crate::{Array, Bytes, Text};
    // Fixture-only secret boundary: The caller owns these fixed test values; only equality with expected public vector bytes is returned.
    // Caveat: The fixed-vector encoded result is borrowed solely for equality with the fixture's public expected encoding; the borrow ends at the comparison and no borrowed bytes enter tracing.
    // (´[ROOT-cav:observe:secret-interchange-fixture-equality]´)
    // Justified: The fixture must compare the protected output with its independently specified expected bytes without logging the borrow.
    #[allow(clippy::disallowed_methods)]
    fn fixture_equal(value: &SecretBox<Vec<u8>>, expected: &[u8]) -> bool {
        value.expose_secret(/* (´[ROOT-cav:observe:secret-interchange-fixture-equality]´) */).as_slice() == expected
    }

    /// Claim: Protected encoding retains its legacy policy for public children, including the existing output bound and exact bytes, without a new secret loan.
    /// ´claim:encoding:protected-encoding-retains-legacy-policy´
    /// ´test:unit:protected-encoding-retains-legacy-policy´
    #[test]
    fn protected_encoding_retains_legacy_policy() {
        let public = Value::Array(Array::new([Value::Unsigned(24), Value::Null]));
        let expected = [0x82, 0x18, 0x18, 0xf6];
        let protected = SecretValue::Public(public);
        let output = protected.to_secret_canonical_bytes(expected.len()).unwrap();
        assert!(
            fixture_equal(&output, &expected),
            "protected public child keeps legacy policy"
        );
        assert!(
            protected.to_secret_canonical_bytes(expected.len() - 1).is_err(),
            "protected ceiling unchanged"
        );
    }

    fn fixture() -> (SecretValue, Value) {
        let words = [
            "nonce-private-000",
            "salt-private-111",
            "payload-private-222",
            "dependency-private-333",
            "predigest-private-444",
        ];
        let mut values: Vec<_> = words
            .iter()
            .map(|word| SecretValue::Bytes(SecretSlice::from(word.as_bytes().to_vec())))
            .collect();
        values.push(SecretValue::Text(SecretString::from("private-author-name".to_owned())));
        values.push(SecretValue::Unsigned(SecretBox::new(Box::new(u64::MAX))));
        values.push(SecretValue::Signed(SecretBox::new(Box::new(i64::MIN))));
        let mut public: Vec<_> = words
            .iter()
            .map(|word| Value::Bytes(Bytes::from(word.as_bytes().to_vec())))
            .collect();
        public.push(Value::Text(Text::from("private-author-name".to_owned())));
        public.push(Value::Unsigned(u64::MAX));
        public.push(Value::integer(i128::from(i64::MIN)).unwrap());
        (SecretValue::Array(values), Value::Array(Array::new(public)))
    }

    fn await_capture(mut child: std::process::Child, identity: &str) -> std::process::Output {
        use std::io::Read;
        let stdout = child.stdout.take().map(|mut stream| {
            std::thread::spawn(move || {
                let mut bytes = Vec::new();
                stream.read_to_end(&mut bytes).unwrap();
                bytes
            })
        });
        let stderr = child.stderr.take().map(|mut stream| {
            std::thread::spawn(move || {
                let mut bytes = Vec::new();
                stream.read_to_end(&mut bytes).unwrap();
                bytes
            })
        });
        let started = std::time::Instant::now();
        let mut hung = false;
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            // Hang containment only: the child exit and capture contents decide.
            if started.elapsed() >= std::time::Duration::from_secs(600) {
                hung = true;
                child.kill().unwrap();
                break child.wait().unwrap();
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        let output = std::process::Output {
            status,
            stdout: stdout.map_or_else(Vec::new, |reader| reader.join().unwrap()),
            stderr: stderr.map_or_else(Vec::new, |reader| reader.join().unwrap()),
        };
        assert!(
            !hung,
            "HANG awaiting capture child {identity}; last state=running; output={output:?}"
        );
        output
    }

    /// Claim: Secrecy-typed protected tuples and output match the public canonical bytes under traced execution whose child status confirms the complete-evidence route, with the private allocation bound enforced and public content still observed. Privacy rests on typed carriage and labelled census-counted exits, not trace absence searches.
    /// ´claim:encoding:protected-and-public-canonical-bytes-agree´
    /// ´test:unit:protected-canonical-bytes´
    #[test]
    fn protected_canonical_bytes() {
        if let Ok(mode) = std::env::var("PN_ENCODING_FIXTURE_CHILD") {
            let (value, public) = fixture();
            let expected = public.to_canonical_bytes();
            let _guard = cli_common::init_json_tracing(tracing::Level::TRACE).unwrap();
            if mode == "private" {
                let encoded = value.to_secret_canonical_bytes(4096).unwrap();
                assert!(fixture_equal(&encoded, &expected));
                assert!(value.to_secret_canonical_bytes(1).is_err());
            } else {
                assert_eq!(public.to_canonical_bytes(), expected);
            }
            return;
        }
        for mode in ["private", "public"] {
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "encode::secret_tests::protected_canonical_bytes", "--nocapture"])
                .env("PN_ENCODING_FIXTURE_CHILD", mode)
                .env("PN_OBSERVE_COMPLETE_EVIDENCE", "1")
                .env("PN_OBSERVE_LEVEL", "trace")
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            let output = await_capture(child, mode);
            assert!(output.status.success(), "{mode}: {output:?}");
            let records: Vec<serde_json::Value> = String::from_utf8(output.stderr)
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            let status: Vec<_> = records.iter().filter(|row| row["kind"] == "observation_status").collect();
            assert_eq!(status.len(), 1, "{mode}: exit={} records={records:?}", output.status);
            let evidence = format!("{mode}: exit={} status={}", output.status, status[0]);
            assert_eq!(
                status[0]["drain_route"], "complete-evidence",
                "complete evidence selected: {evidence}"
            );
            assert_eq!(status[0]["lost_records"], 0, "{evidence}");
            assert_eq!(status[0]["undelivered_records"], 0, "{evidence}");
            assert!(status[0]["delivered_records"].as_u64().unwrap() > 0, "{evidence}");
            assert_eq!(
                status[0]["in_flight_records"], 0,
                "OBSERVATION-CAPTURE-INCOMPLETE: in flight; {evidence}"
            );
            assert_eq!(
                status[0]["drain_timeouts"], 0,
                "OBSERVATION-CAPTURE-INCOMPLETE: drain timeout; {evidence}"
            );
            assert_eq!(
                status[0]["delivered_records"].as_u64().unwrap(),
                u64::try_from(records.len() - 1).unwrap(),
                "OBSERVATION-CAPTURE-INCOMPLETE: captured records; {evidence}"
            );
            let delivered = serde_json::to_string(&records).unwrap();
            if mode == "public" {
                assert!(delivered.contains("private-author-name"));
            }
        }
    }
}

#[cfg(test)]
mod response_tests {
    use super::*;
    use crate::{Array, Bytes, Map, Tag, Text, TransportLimits, TransportUsage};

    fn write<'a>(
        fields: &'a [(&'a str, ResponseView<'a>)],
        ceiling: usize,
        usage: &mut EncodingUsage,
    ) -> Result<TransportMessage, ResponseWriteError> {
        write_transport_response(fields, ceiling, usage, |_| Ok(()))
    }

    /// Claim: Nested response objects retain caller order and preferred heads while typed scalar and byte-string leaves keep their existing encodings.
    /// ´claim:encoding:response-order-preserved´
    /// ´test:unit:response-order-preserved´
    #[test]
    fn response_order_preserved() {
        let bytes = Value::Bytes(Bytes::from(vec![0, 255]));
        let integer = Value::Unsigned(24);
        let nested = [("z", ResponseView::Value(&bytes)), ("a", ResponseView::Value(&integer))];
        let fields = [("data", ResponseView::Object(&nested))];
        let mut usage = EncodingUsage::default();
        let message = write(&fields, 1024, &mut usage).unwrap();
        assert_eq!(
            message.as_bytes(),
            &[
                0xa1, 0x64, b'd', b'a', b't', b'a', 0xa2, 0x61, b'z', 0x42, 0, 255, 0x61, b'a', 0x18, 24
            ]
        );
        let limits = TransportLimits {
            input_bytes: 1024,
            allocation_bytes: 1024,
            items: 1024,
            depth: 16,
            nesting: 16,
            work: 1024,
        };
        let mut read_usage = TransportUsage::default();
        assert!(Value::from_transport_bytes(message.as_bytes(), limits, &mut read_usage).is_ok());
    }

    /// Claim: A repeated name inside a nested presentation object refuses with no completed transport message.
    /// ´claim:encoding:response-duplicate-refuses´
    /// ´test:unit:response-duplicate-refuses´
    #[test]
    fn response_duplicate_refuses() {
        let nested = [
            ("same", ResponseView::Value(&Value::Null)),
            ("same", ResponseView::Value(&Value::Null)),
        ];
        let fields = [("data", ResponseView::Object(&nested))];
        let mut usage = EncodingUsage::default();
        assert!(matches!(
            write(&fields, 1024, &mut usage),
            Err(ResponseWriteError::DuplicateResponseName)
        ));
    }

    /// Claim: An exact reservation ceiling admits a message, while one byte less refuses before its next reservation and returns no message.
    /// ´claim:encoding:response-budget-precedes-reservation´
    /// ´test:unit:response-budget-precedes-reservation´
    #[test]
    fn response_budget_precedes_reservation() {
        let value = Value::Bytes(Bytes::from(vec![7; 64]));
        let fields = [("data", ResponseView::Value(&value))];
        let mut usage = EncodingUsage::default();
        let mut requests = Vec::new();
        budget_tests::clear();
        let complete = write_transport_response(&fields, 1024, &mut usage, |amount| {
            requests.push(amount);
            Ok(())
        })
        .unwrap();
        let exact = usage.allocation_bytes;
        assert!(exact >= complete.as_bytes().len());
        assert_eq!(requests.iter().sum::<usize>(), exact);
        assert_eq!(budget_tests::calls().iter().map(|call| call.0).collect::<Vec<_>>(), requests);
        budget_tests::accounted(&usage);
        budget_tests::clear();
        assert!(write(&fields, exact, &mut usage).is_ok());
        budget_tests::accounted(&usage);
        let mut offered = Vec::new();
        budget_tests::clear();
        assert!(matches!(
            write_transport_response(&fields, exact - 1, &mut usage, |amount| {
                offered.push(amount);
                Ok(())
            }),
            Err(ResponseWriteError::ResponseLimit(EncodingError::Limit))
        ));
        assert!(offered.iter().sum::<usize>() < exact);
        assert_eq!(usage.allocation_bytes, offered.iter().sum::<usize>());
        budget_tests::accounted(&usage);
        budget_tests::clear();
        assert!(matches!(
            write_transport_response(&fields, exact, &mut usage, |_| Err(())),
            Err(ResponseWriteError::ResponseLimit(EncodingError::Reservation))
        ));
        assert_eq!(usage.allocation_calls, 0);
        assert_eq!(budget_tests::calls(), []);
    }

    /// Claim: Excluded leaves and non-text maps refuse even inside typed arrays, while adjacent admitted values still write.
    /// ´claim:encoding:response-vocabulary-refuses´
    /// ´test:unit:response-vocabulary-refuses´
    #[test]
    fn response_vocabulary_refuses() {
        let excluded = [
            Value::Tag(Tag::new(1, Value::Null)),
            Value::Simple(crate::Simple::UNDEFINED),
            Value::Float(crate::Float::from_f64(f64::INFINITY).unwrap()),
            Value::Float(crate::Float::CANONICAL_NAN),
            Value::Map(Map::new([(Value::Unsigned(1), Value::Null)]).unwrap()),
        ];
        let mut usage = EncodingUsage::default();
        for value in &excluded {
            let wrapped = Value::Array(Array::new([value.clone()]));
            let fields = [("data", ResponseView::Value(&wrapped))];
            assert!(matches!(
                write(&fields, 1024, &mut usage),
                Err(ResponseWriteError::ResponseValueUnsupported)
            ));
        }
        let accepted = Value::Array(Array::new([
            Value::Text(Text::from("ok".to_owned())),
            Value::Null,
            Value::Unsigned(24),
            Value::Negative(crate::Negative::from_argument(1)),
            Value::Float(crate::Float::from_f64(1.5).unwrap()),
            Value::Bool(true),
            Value::Bytes(Bytes::from(vec![0, 255])),
            Value::Map(Map::new([(Value::Text(Text::from("key".to_owned())), Value::Null)]).unwrap()),
        ]));
        let fields = [("data", ResponseView::Value(&accepted))];
        assert!(write(&fields, 1024, &mut usage).is_ok());
    }
}
