//! Compare map-key meaning through the shared head grammar without owning a Value.

use crate::DecodeError;
use crate::frame::{Account, Frame};
use crate::grammar::{ItemHead, MajorSeven, item_head, read_head_with, read_major_seven};
use crate::profile::{Error, ErrorKind};

fn lower(account: &mut Account, cause: DecodeError) -> Error {
    let error = Error::lower(cause);
    account.failure.get_or_insert(error.kind());
    error
}

fn head(input: &[u8], position: &mut usize, account: &mut Account) -> Result<ItemHead, Error> {
    let start = *position;
    let value = read_head_with(input, position, true, |amount, offset| {
        account.count(amount, Some(offset)).map_err(|_| DecodeError::TransportLimit {
            resource: "work",
            limit: account.limits.work,
            offset,
        })
    })
    .map_err(|cause| lower(account, cause))?;
    item_head(&value, true, start).map_err(|cause| lower(account, cause))
}

fn inspected_break(input: &[u8], position: usize, account: &mut Account) -> Result<bool, Error> {
    account.count(1, Some(position))?;
    Ok(input.get(position) == Some(&0xff))
}

struct StringCursor<'a> {
    input: &'a [u8],
    position: usize,
    remaining: usize,
    indefinite: bool,
    major: u8,
}

impl StringCursor<'_> {
    fn from_head<'a>(
        input: &'a [u8],
        position: usize,
        count: u64,
        indefinite: bool,
        major: u8,
        account: &mut Account,
    ) -> Result<StringCursor<'a>, Error> {
        Ok(StringCursor {
            input,
            position,
            remaining: usize::try_from(count).map_err(|_| account.fail(ErrorKind::Overflow, Some(position)))?,
            indefinite,
            major,
        })
    }

    fn next(&mut self, account: &mut Account) -> Result<Option<u8>, Error> {
        loop {
            if self.remaining != 0 {
                account.count(1, Some(self.position))?;
                let byte = *self.input.get(self.position).ok_or_else(|| {
                    lower(
                        account,
                        DecodeError::Truncated {
                            offset: self.input.len(),
                        },
                    )
                })?;
                self.position = self
                    .position
                    .checked_add(1)
                    .ok_or_else(|| account.fail(ErrorKind::Overflow, None))?;
                self.remaining = self
                    .remaining
                    .checked_sub(1)
                    .ok_or_else(|| account.fail(ErrorKind::Overflow, None))?;
                return Ok(Some(byte));
            }
            if !self.indefinite {
                return Ok(None);
            }
            if inspected_break(self.input, self.position, account)? {
                self.position = self
                    .position
                    .checked_add(1)
                    .ok_or_else(|| account.fail(ErrorKind::Overflow, None))?;
                self.indefinite = false;
                return Ok(None);
            }
            let start = self.position;
            let chunk = head(self.input, &mut self.position, account)?;
            let ((2, ItemHead::Bytes(count)) | (3, ItemHead::Text(count))) = (self.major, chunk) else {
                return Err(lower(account, DecodeError::IllFormed { offset: start }));
            };
            if self.input[start] & 0x1f == 31 {
                return Err(lower(account, DecodeError::IllFormed { offset: start }));
            }
            self.remaining = usize::try_from(count).map_err(|_| account.fail(ErrorKind::Overflow, Some(start)))?;
        }
    }
}

fn string_equal(
    mut left: StringCursor<'_>,
    mut right: StringCursor<'_>,
    account: &mut Account,
) -> Result<(bool, usize, usize), Error> {
    let mut equal = true;
    loop {
        match (left.next(account)?, right.next(account)?) {
            (None, None) => break,
            (Some(x), Some(y)) => equal &= x == y,
            (Some(_), None) | (None, Some(_)) => equal = false,
        }
    }
    Ok((equal, left.position, right.position))
}

#[derive(PartialEq, Eq)]
enum ScalarKey {
    Bool(bool),
    Null,
    Float(u64),
}

fn scalar(additional: u8, argument: u64, offset: usize, account: &mut Account) -> Result<ScalarKey, Error> {
    let value = read_major_seven(additional, argument, offset, true, |number| {
        let (width, bits) = crate::scalar::reduce_f64(number)
            .ok_or(DecodeError::TransportValue { offset })?
            .parts();
        Ok((number, width, bits))
    })
    .map_err(|cause| lower(account, cause))?;
    Ok(match value {
        MajorSeven::Bool(value) => ScalarKey::Bool(value),
        MajorSeven::Null => ScalarKey::Null,
        MajorSeven::Float(number) => ScalarKey::Float(number.to_bits()),
        MajorSeven::Simple(_) => return Err(account.fail(ErrorKind::Unsupported, Some(offset))),
    })
}

fn push_compound(
    frames: &mut [Frame],
    depth: &mut usize,
    base_slots: usize,
    account: &mut Account,
    left: (u64, bool, usize),
    right: (u64, bool, usize),
    multiplier: u64,
) -> Result<(), Error> {
    let x = left
        .0
        .checked_mul(multiplier)
        .ok_or_else(|| account.fail(ErrorKind::Overflow, Some(left.2)))?;
    let y = right
        .0
        .checked_mul(multiplier)
        .ok_or_else(|| account.fail(ErrorKind::Overflow, Some(right.2)))?;
    let next_depth = depth.checked_add(1).ok_or_else(|| account.fail(ErrorKind::Overflow, None))?;
    let total = base_slots
        .checked_add(next_depth)
        .ok_or_else(|| account.fail(ErrorKind::Overflow, None))?;
    if *depth == frames.len() || total > account.limits.scratch {
        return Err(account.fail(ErrorKind::Scratch, None));
    }
    frames[*depth] = Frame::empty();
    frames[*depth].expected = if left.1 {
        None
    } else {
        Some(usize::try_from(x).map_err(|_| account.fail(ErrorKind::Overflow, Some(left.2)))?)
    };
    frames[*depth].seen = usize::try_from(y).map_err(|_| account.fail(ErrorKind::Overflow, Some(right.2)))?;
    frames[*depth].pending = right.1;
    *depth += 1;
    Ok(())
}

/// Compare two already emitted or visited keys, charging every inspected head
/// and payload byte. Temporary stack frames come from the caller's unused slots.
pub(crate) fn equal(
    input: &[u8],
    first: (usize, usize),
    second: (usize, usize),
    frames: &mut [Frame],
    base_slots: usize,
    account: &mut Account,
) -> Result<bool, Error> {
    let a = &input[first.0..first.1];
    let b = &input[second.0..second.1];
    let mut pa = 0;
    let mut pb = 0;
    let mut depth = 0;
    let mut started = false;
    let mut equal = true;
    loop {
        if started && depth == 0 {
            return Ok(equal && pa == a.len() && pb == b.len());
        }
        if depth != 0 {
            let frame = &mut frames[depth - 1];
            let a_end = frame.expected == Some(0) || (frame.expected.is_none() && inspected_break(a, pa, account)?);
            let b_end = (frame.seen == 0 && !frame.pending) || (frame.pending && inspected_break(b, pb, account)?);
            if a_end || b_end {
                if !a_end || !b_end {
                    return Ok(false);
                }
                if frame.expected.is_none() {
                    pa = pa.checked_add(1).ok_or_else(|| account.fail(ErrorKind::Overflow, None))?;
                }
                if frame.pending {
                    pb = pb.checked_add(1).ok_or_else(|| account.fail(ErrorKind::Overflow, None))?;
                }
                depth = depth.checked_sub(1).ok_or_else(|| account.fail(ErrorKind::Overflow, None))?;
                continue;
            }
            if let Some(remaining) = &mut frame.expected {
                *remaining = remaining
                    .checked_sub(1)
                    .ok_or_else(|| account.fail(ErrorKind::Overflow, None))?;
            }
            if !frame.pending {
                frame.seen = frame
                    .seen
                    .checked_sub(1)
                    .ok_or_else(|| account.fail(ErrorKind::Overflow, None))?;
            }
        }
        let (start_a, start_b) = (pa, pb);
        let (x, y) = (head(a, &mut pa, account)?, head(b, &mut pb, account)?);
        started = true;
        match (x, y) {
            (ItemHead::Unsigned(x), ItemHead::Unsigned(y)) | (ItemHead::Negative(x), ItemHead::Negative(y)) => equal &= x == y,
            (ItemHead::Bytes(x), ItemHead::Bytes(y)) | (ItemHead::Text(x), ItemHead::Text(y)) => {
                let major = a[start_a] >> 5;
                let left = StringCursor::from_head(a, pa, x, a[start_a] & 0x1f == 31, major, account)?;
                let right = StringCursor::from_head(b, pb, y, b[start_b] & 0x1f == 31, major, account)?;
                let (same, next_a, next_b) = string_equal(left, right, account)?;
                equal &= same;
                pa = next_a;
                pb = next_b;
            }
            (
                ItemHead::Array {
                    count: x,
                    indefinite: ia,
                },
                ItemHead::Array {
                    count: y,
                    indefinite: ib,
                },
            )
            | (
                ItemHead::Map {
                    count: x,
                    indefinite: ia,
                },
                ItemHead::Map {
                    count: y,
                    indefinite: ib,
                },
            ) => {
                let multiplier = if a[start_a] >> 5 == 5 { 2 } else { 1 };
                push_compound(
                    frames,
                    &mut depth,
                    base_slots,
                    account,
                    (x, ia, start_a),
                    (y, ib, start_b),
                    multiplier,
                )?;
            }
            (
                ItemHead::Scalar {
                    additional: ax,
                    argument: vx,
                },
                ItemHead::Scalar {
                    additional: ay,
                    argument: vy,
                },
            ) => {
                equal &= scalar(ax, vx, start_a, account)? == scalar(ay, vy, start_b, account)?;
            }
            _ => return Ok(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::Limits;

    /// A differently chunked key retains the same meaning for duplicate checks.
    /// ´test:unit:semantic-key-comparison´
    #[test]
    fn semantic_key_comparison() {
        let bytes = [0x62, b'a', b'b', 0x7f, 0x61, b'a', 0x61, b'b', 0xff];
        let limits = Limits {
            bytes: 32,
            items: 16,
            depth: 8,
            scratch: 512,
            work: 128,
        };
        let mut account = Account::new(limits);
        let mut frames = [Frame::empty(); 8];
        assert!(equal(&bytes, (0, 3), (3, 9), &mut frames, 0, &mut account).expect("same text"));
        let arrays = [0x82, 0x01, 0x02, 0x9f, 0x18, 0x01, 0x02, 0xff];
        let mut account = Account::new(limits);
        assert!(equal(&arrays, (0, 3), (3, 8), &mut frames, 0, &mut account).expect("same array"));
        let different = [0xf4, 0xf9, 0x00, 0x00];
        let mut account = Account::new(limits);
        assert!(!equal(&different, (0, 1), (1, 4), &mut frames, 0, &mut account).expect("different scalar types"));
    }
}
