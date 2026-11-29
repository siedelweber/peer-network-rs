//! mod:module:encode
//!
//! The canonical encoder — total legacy routes and additive resource-bounded encoding.
//!
//! Every `Value` is already a member of the data language, so the encoder
//! has no canonicity decision left to make: it writes heads in preferred
//! serialization, definite lengths throughout, map entries in the order
//! the map already stands in, and floats in the width their construction
//! fixed.
//!
//! The walk is iterative. A value nested deeply enough to overflow a
//! recursive encoder is a value the decoder will accept, since the data
//! language bounds nesting nowhere.

use crate::value::{Float, Simple, Value};

/// The initial byte of a head: the major type, and the additional
/// information the argument's magnitude selects.
// Justified: the narrowing branch requires the argument to be below twenty-four.
#[allow(clippy::cast_possible_truncation)]
#[must_use]
pub(crate) const fn initial_byte(major: u8, argument: u64) -> u8 {
    let additional = if argument < 24 {
        argument as u8
    } else if argument <= u8::MAX as u64 {
        24
    } else if argument <= u16::MAX as u64 {
        25
    } else if argument <= u32::MAX as u64 {
        26
    } else {
        27
    };
    (major << 5) | additional
}

/// How many bytes a head of this argument occupies, initial byte included.
#[must_use]
pub(crate) const fn head_len(argument: u64) -> usize {
    match initial_byte(0, argument) {
        24 => 2,
        25 => 3,
        26 => 5,
        27 => 9,
        _ => 1,
    }
}

// Justified: initial_byte selects each argument width only after checking its numeric bound.
#[allow(clippy::cast_possible_truncation)]
#[doc(hidden)]
pub fn write_head_with<E>(major: u8, argument: u64, write: impl FnOnce(&[u8]) -> Result<(), E>) -> Result<(), E> {
    let initial = initial_byte(major, argument);
    let mut head = [0_u8; 9];
    head[0] = initial;
    let length = head_len(argument);
    match initial & 0x1f {
        24 => head[1] = argument as u8,
        25 => head[1..3].copy_from_slice(&(argument as u16).to_be_bytes()),
        26 => head[1..5].copy_from_slice(&(argument as u32).to_be_bytes()),
        27 => head[1..9].copy_from_slice(&argument.to_be_bytes()),
        _ => {}
    }
    write(&head[..length])
}

/// Write a canonical head into a caller's buffer.
#[doc(hidden)]
pub fn write_head(out: &mut Vec<u8>, major: u8, argument: u64) {
    let result = write_head_with(major, argument, |head| {
        out.extend_from_slice(head);
        Ok::<(), std::convert::Infallible>(())
    });
    if let Err(never) = result {
        match never {}
    }
}

// Both counting and writing use these scalar writers; no parallel width formula.
enum ScalarSink<'a> {
    Bytes(&'a mut Vec<u8>),
    Count(&'a mut ScalarCount),
}

impl ScalarSink<'_> {
    fn octet(&mut self, byte: u8) {
        match self {
            Self::Bytes(bytes) => bytes.push(byte),
            Self::Count(count) => count.0 += 1,
        }
    }
    fn octets(&mut self, bytes: &[u8]) {
        match self {
            Self::Bytes(output) => output.extend_from_slice(bytes),
            Self::Count(count) => count.0 += bytes.len(),
        }
    }
}

// Each scalar writer emits at most nine bytes into this fresh counter.
#[derive(Default)]
struct ScalarCount(usize);

fn write_simple(out: &mut ScalarSink<'_>, simple: Simple) {
    if simple.get() < 24 {
        out.octet(0xe0 | simple.get());
    } else {
        out.octet(0xf8);
        out.octet(simple.get());
    }
}

fn write_float(out: &mut ScalarSink<'_>, float: Float) {
    out.octet(float.width().initial_byte());
    let argument_len = float.width().argument_len();
    out.octets(&float.bits().to_be_bytes()[8 - argument_len..]);
}

impl Value {
    /// The value's canonical name. Total.
    ///
    /// ```
    /// use pn_cbor_serde::{Text, Value};
    ///
    /// let v = Value::Text(Text::from("IETF".to_owned()));
    /// assert_eq!(v.to_canonical_bytes(), [0x64, 0x49, 0x45, 0x54, 0x46]);
    /// ```
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "CBORSERDE",
            claim_owner = "ROOT",
            claim_label = "rule:observe:spans",
            source_item = "encode::Value::to_canonical_bytes"
        ),
        ret
    )]
    pub fn to_canonical_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.canonical_len());
        self.write_canonical(&mut out);
        out
    }

    /// Append the canonical name to `out`. Total.
    ///
    /// ```
    /// use pn_cbor_serde::Value;
    ///
    /// let mut out = vec![0xff];
    /// Value::Unsigned(1).write_canonical(&mut out);
    /// assert_eq!(out, [0xff, 0x01]);
    /// ```
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "CBORSERDE",
            claim_owner = "ROOT",
            claim_label = "rule:observe:spans",
            source_item = "encode::Value::write_canonical"
        ),
        ret
    )]
    pub fn write_canonical(&self, out: &mut Vec<u8>) {
        write_public_unobserved(self, out);
    }

    /// The length of the canonical name, without producing it.
    ///
    /// ```
    /// use pn_cbor_serde::{Array, Value};
    ///
    /// let v = Value::Array(Array::new([Value::Unsigned(1), Value::Unsigned(1000)]));
    /// assert_eq!(v.canonical_len(), v.to_canonical_bytes().len());
    /// ```
    #[must_use]
    #[tracing::instrument(
        name = "rule:observe:spans",
        fields(
            execution_owner = "CBORSERDE",
            claim_owner = "ROOT",
            claim_label = "rule:observe:spans",
            source_item = "encode::Value::canonical_len"
        ),
        ret
    )]
    pub fn canonical_len(&self) -> usize {
        let mut total = 0usize;
        let mut work: Vec<&Value> = vec![self];
        while let Some(value) = work.pop() {
            total += match value {
                Value::Unsigned(n) => head_len(*n),
                Value::Negative(n) => head_len(n.argument()),
                Value::Bytes(b) => {
                    let len = b.as_slice().len();
                    head_len(len as u64) + len
                }
                Value::Text(t) => {
                    let len = t.as_str().len();
                    head_len(len as u64) + len
                }
                Value::Array(a) => {
                    work.extend(a.as_slice());
                    head_len(a.len() as u64)
                }
                Value::Map(m) => {
                    for (key, item) in m.iter() {
                        work.push(key);
                        work.push(item);
                    }
                    head_len(m.len() as u64)
                }
                Value::Tag(t) => {
                    work.push(t.item());
                    head_len(t.number())
                }
                Value::Bool(_) | Value::Null => 1,
                Value::Simple(s) => {
                    if s.get() < 24 {
                        1
                    } else {
                        2
                    }
                }
                Value::Float(f) => 1 + f.width().argument_len(),
            };
        }
        total
    }
}

/// Append a public subtree inside an enclosing protected writer without observing its buffer.
#[doc(hidden)]
pub fn write_public_unobserved(value: &Value, out: &mut Vec<u8>) {
    write_nodes(Node::Public(value), out);
}

/// Work items borrow public values.
#[doc(hidden)]
#[derive(Debug)]
pub enum Node<'a> {
    /// A borrowed public value.
    Public(&'a Value),
}

fn write_nodes(root: Node<'_>, out: &mut Vec<u8>) {
    let mut work = vec![root];
    while let Some(value) = work.pop() {
        match value {
            Node::Public(value) => {
                // Legacy byte output and workspace policy cannot return a resource refusal.
                let mut policy = WritePolicy::Legacy;
                let _ = public_node(value, &mut PublicOutput::Bytes(out), &mut work, &mut policy);
            }
        }
    }
}

/// Requested storage for caller-budgeted canonical encoding, retained on refusal.
/// Observation and caller callback allocations are outside these counters.
/// (´amend:interchange:canonical-budget´)
#[derive(Debug, Default)]
pub struct EncodingUsage {
    /// Number of admitted reservation requests.
    pub allocation_calls: usize,
    /// Sum of requested bytes, including full replacement capacities.
    pub allocation_bytes: usize,
}

/// Resource refusal of canonical encoding; no input or partial output is returned.
/// (´amend:interchange:canonical-budget´)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncodingError {
    /// Checked length arithmetic overflowed or the measured length exceeded the ceiling.
    Length,
    /// A storage request would exceed the caller's ceiling or its arithmetic range.
    Limit,
    /// The caller refused a reservation before execution.
    Reservation,
    /// An admitted allocator request failed.
    Allocation,
}

impl EncodingUsage {
    /// Reserve public construction storage through the encoding admission policy.
    /// Usage is cumulative and reports full requested replacement capacities.
    /// Full public-buffer observation and callback allocations are outside the budget.
    /// An allocator may supply capacity above the request. A byte or text transfer
    /// then refuses spare capacity; callers propagate that refusal and never shrink around it.
    /// Release constructed values with `Value::dispose` on success and every refusal path.
    /// For partial `Vec<Value>` children, use `Value::Array(Array::take_reserved(&mut children)).dispose()`;
    /// ordinary destruction may allocate traversal storage outside this meter.
    /// (´amend:interchange:canonical-budget´)
    /// # Errors
    /// Returns `Limit` for checked arithmetic or ceiling refusal, `Reservation` for
    /// callback refusal, or `Allocation` for a failed admitted request; `Length` cannot arise.
    /// # Panics
    /// A panicking callback propagates with usage at the earlier admitted requests.
    pub fn reserve_value_buffer<T: std::fmt::Debug>(
        &mut self,
        buffer: &mut Vec<T>,
        additional: usize,
        ceiling: usize,
        mut reservation: impl FnMut(usize) -> Result<(), ()>,
    ) -> Result<(), EncodingError> {
        let scope = crate::observe::scope(
            "CBORSERDE",
            "rule:observe:spans",
            "encode::EncodingUsage::reserve_value_buffer",
            &(
                &*self,
                std::any::type_name::<T>(),
                &*buffer,
                buffer.len(),
                buffer.capacity(),
                additional,
                ceiling,
                "reservation callback is executable",
            ),
        );
        let result = WritePolicy::Budget {
            limit: ceiling,
            usage: self,
            reservation: &mut reservation,
        }
        .reserve(buffer, additional);
        scope.finish(&(&result, self));
        result
    }

    /// Reserve an exact requested capacity for a structural output.
    #[doc(hidden)]
    pub fn reserve_exact_buffer<T>(
        &mut self,
        buffer: &mut Vec<T>,
        additional: usize,
        ceiling: usize,
    ) -> Result<(), EncodingError> {
        let capacity = buffer.len().checked_add(additional).ok_or(EncodingError::Length)?;
        if capacity <= buffer.capacity() {
            return Ok(());
        }
        reserve_checked(buffer, capacity, ceiling, self, &mut |_| Ok(()))
    }
}

/// The internal reservation policy used by the facade's response adapter.
#[doc(hidden)]
pub enum WritePolicy<'a> {
    /// Preserve the legacy unbudgeted output route.
    Legacy,
    /// Charge every newly requested allocation before use.
    Budget {
        /// Maximum cumulative requested bytes.
        limit: usize,
        /// Cumulative usage.
        usage: &'a mut EncodingUsage,
        /// Caller reservation hook.
        reservation: &'a mut dyn FnMut(usize) -> Result<(), ()>,
    },
}

impl std::fmt::Debug for WritePolicy<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Legacy => f.write_str("Legacy"),
            Self::Budget { limit, usage, .. } => f.debug_struct("Budget").field("limit", limit).field("usage", usage).finish(),
        }
    }
}

impl WritePolicy<'_> {
    pub fn reserve<T>(&mut self, values: &mut Vec<T>, additional: usize) -> Result<(), EncodingError> {
        let Self::Budget {
            limit,
            usage,
            reservation,
        } = self
        else {
            // Legacy push/extend retains its original growth, including protected output.
            return Ok(());
        };
        let length = values.len().checked_add(additional).ok_or(EncodingError::Limit)?;
        if length <= values.capacity() {
            return Ok(());
        }
        let capacity = values.capacity().checked_mul(2).ok_or(EncodingError::Limit)?.max(length);
        reserve_checked(values, capacity, *limit, usage, reservation).map_err(|error| match error {
            EncodingError::Length => EncodingError::Limit,
            other => other,
        })
    }
}

fn reserve_checked<T>(
    values: &mut Vec<T>,
    capacity: usize,
    limit: usize,
    usage: &mut EncodingUsage,
    reservation: &mut dyn FnMut(usize) -> Result<(), ()>,
) -> Result<(), EncodingError> {
    let amount = capacity.checked_mul(std::mem::size_of::<T>()).ok_or(EncodingError::Length)?;
    let next = usage.allocation_bytes.checked_add(amount).ok_or(EncodingError::Length)?;
    let calls = usage.allocation_calls.checked_add(1).ok_or(EncodingError::Length)?;
    if next > limit {
        return Err(EncodingError::Limit);
    }
    reservation(amount).map_err(|()| EncodingError::Reservation)?;
    usage.allocation_bytes = next;
    usage.allocation_calls = calls;
    encoding_reserve(values, capacity, usage)
}

fn encoding_reserve<T>(values: &mut Vec<T>, capacity: usize, usage: &EncodingUsage) -> Result<(), EncodingError> {
    // Site observation cannot see allocations bypassing this site.
    #[cfg(any(test, feature = "test-support"))]
    crate::test_support::requested(capacity * std::mem::size_of::<T>(), usage).map_err(|()| EncodingError::Allocation)?;
    let _ = usage;
    values
        .try_reserve_exact(capacity - values.len())
        .map_err(|_| EncodingError::Allocation)
}

/// The internal count-or-write sink used by the facade's response adapter.
#[doc(hidden)]
#[derive(Debug)]
pub enum PublicOutput<'a> {
    /// Count output bytes before reserving storage.
    Count {
        /// Counted output bytes.
        length: usize,
        /// Maximum output length.
        ceiling: usize,
    },
    /// Write into reserved output.
    Bytes(&'a mut Vec<u8>),
}

impl PublicOutput<'_> {
    fn count(&mut self, amount: usize) -> Result<(), EncodingError> {
        if let Self::Count { length, ceiling } = self {
            let next = length.checked_add(amount).ok_or(EncodingError::Length)?;
            if next > *ceiling {
                return Err(EncodingError::Length);
            }
            *length = next;
        }
        Ok(())
    }

    pub fn head(&mut self, major: u8, argument: u64) -> Result<(), EncodingError> {
        self.count(head_len(argument))?;
        if let Self::Bytes(out) = self {
            write_head(out, major, argument);
        }
        Ok(())
    }

    pub fn bytes(&mut self, bytes: &[u8]) -> Result<(), EncodingError> {
        self.count(bytes.len())?;
        if let Self::Bytes(out) = self {
            out.extend_from_slice(bytes);
        }
        Ok(())
    }
}

/// Emit one public value node through the shared canonical writer.
#[doc(hidden)]
pub fn public_node<'a>(
    value: &'a Value,
    out: &mut PublicOutput<'_>,
    work: &mut Vec<Node<'a>>,
    policy: &mut WritePolicy<'_>,
) -> Result<(), EncodingError> {
    // Borrowed payloads and children need no owned copies or finalization buffer.
    // Reintroducing one bypasses every reservation-site control and needs re-review.
    match value {
        Value::Unsigned(n) => out.head(0, *n)?,
        Value::Negative(n) => out.head(1, n.argument())?,
        Value::Bytes(b) => {
            out.head(2, b.as_slice().len() as u64)?;
            out.bytes(b.as_slice())?;
        }
        Value::Text(t) => {
            out.head(3, t.as_str().len() as u64)?;
            out.bytes(t.as_str().as_bytes())?;
        }
        Value::Array(a) => {
            let length = a.len();
            out.head(4, length as u64)?;
            policy.reserve(work, length)?;
            work.extend(a.as_slice().iter().rev().map(Node::Public));
        }
        Value::Map(m) => {
            out.head(5, m.len() as u64)?;
            // Keep legacy pairwise pushes, rather than replacing its growth with extend.
            for (key, item) in m.entries().iter().rev() {
                policy.reserve(work, 2)?;
                work.push(Node::Public(item));
                work.push(Node::Public(key));
            }
        }
        Value::Tag(t) => {
            out.head(6, t.number())?;
            policy.reserve(work, 1)?;
            work.push(Node::Public(t.item()));
        }
        Value::Bool(false) => out.bytes(&[0xf4])?,
        Value::Bool(true) => out.bytes(&[0xf5])?,
        Value::Null => out.bytes(&[0xf6])?,
        Value::Simple(s) => match out {
            PublicOutput::Count { .. } => {
                // Count through the writer; a separate formula would reopen sufficiency review.
                let mut count = ScalarCount::default();
                write_simple(&mut ScalarSink::Count(&mut count), *s);
                out.count(count.0)?;
            }
            PublicOutput::Bytes(bytes) => write_simple(&mut ScalarSink::Bytes(bytes), *s),
        },
        Value::Float(f) => match out {
            PublicOutput::Count { .. } => {
                // Count through the writer; a separate formula would reopen sufficiency review.
                let mut count = ScalarCount::default();
                write_float(&mut ScalarSink::Count(&mut count), *f);
                out.count(count.0)?;
            }
            PublicOutput::Bytes(bytes) => write_float(&mut ScalarSink::Bytes(bytes), *f),
        },
    }
    Ok(())
}

fn public_walk<'a>(
    value: &'a Value,
    output: &mut PublicOutput<'_>,
    work: &mut Vec<Node<'a>>,
    policy: &mut WritePolicy<'_>,
) -> Result<(), EncodingError> {
    policy.reserve(work, 1)?;
    work.push(Node::Public(value));
    while let Some(node) = work.pop() {
        let Node::Public(value) = node;
        public_node(value, output, work, policy)?;
    }
    Ok(())
}

impl Value {
    /// Encode the same canonical name with charged workspace and output.
    /// Usage resets at entry and records admitted requests even on refusal.
    /// (´amend:interchange:canonical-budget´)
    /// # Errors
    /// `Length` refuses checked length overflow or a measured name above the ceiling;
    /// `Limit` refuses a reservation ceiling or arithmetic overflow; `Reservation`
    /// is the caller's refusal; `Allocation` is a failed admitted allocator request.
    /// # Panics
    /// A panicking callback propagates with usage at the earlier admitted requests.
    pub fn to_canonical_bytes_budgeted(
        &self,
        allocation_bytes: usize,
        usage: &mut EncodingUsage,
        mut reservation: impl FnMut(usize) -> Result<(), ()>,
    ) -> Result<Vec<u8>, EncodingError> {
        let scope = crate::observe::scope(
            "CBORSERDE",
            "rule:observe:spans",
            "encode::Value::to_canonical_bytes_budgeted",
            &(self, allocation_bytes, "reservation callback is an executable capability"),
        );
        *usage = EncodingUsage::default();
        let result = (|| {
            let mut policy = WritePolicy::Budget {
                limit: allocation_bytes,
                usage,
                reservation: &mut reservation,
            };
            let mut work = Vec::new();
            let mut count = PublicOutput::Count {
                length: 0,
                ceiling: allocation_bytes,
            };
            public_walk(self, &mut count, &mut work, &mut policy)?;
            let PublicOutput::Count { length, .. } = count else {
                return Err(EncodingError::Length);
            };
            let mut output = Vec::new();
            policy.reserve(&mut output, length)?;
            // The exact count and identical walk keep output and reused workspace from growing.
            // An owned copy or alternate growth path would evade site controls and needs re-review.
            public_walk(self, &mut PublicOutput::Bytes(&mut output), &mut work, &mut policy)?;
            Ok(output)
        })();
        tracing::event!(tracing::Level::TRACE, encoding_usage = ?usage);
        let result = result.inspect_err(|_| tracing::event!(tracing::Level::TRACE, outcome = "refusal"));
        scope.finish(&result);
        result
    }
}

#[cfg(test)]
pub(crate) mod budget_tests;
