//! A validated root borrows bytes only after the existing canonical walk finishes.

use super::{CanonicalUsage, Head, Value, read_head, validated_item_end};
use crate::error::DecodeError;

/// Proof that one complete root has passed the canonical decoder.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ValidatedView<'a> {
    bytes: &'a [u8],
}

impl<'a> ValidatedView<'a> {
    pub(crate) const fn bytes(self) -> &'a [u8] {
        self.bytes
    }

    pub(crate) fn root(self) -> Result<ItemCursor<'a>, DecodeError> {
        ItemCursor::at(self.bytes, 0)
    }
}

/// A borrowed item whose boundaries come from the canonical decoder.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ItemCursor<'a> {
    input: &'a [u8],
    start: usize,
    end: usize,
}

impl<'a> ItemCursor<'a> {
    fn at(input: &'a [u8], start: usize) -> Result<Self, DecodeError> {
        let mut end = start;
        validated_item_end(input, &mut end)?;
        Ok(Self { input, start, end })
    }

    pub(crate) fn head(self) -> Result<Head, DecodeError> {
        let mut position = self.start;
        read_head(self.input, &mut position)
    }

    pub(crate) fn payload(self) -> Result<&'a [u8], DecodeError> {
        let mut position = self.start;
        let head = read_head(self.input, &mut position)?;
        if !matches!(head.major, 2 | 3) {
            return Err(DecodeError::IllFormed { offset: self.start });
        }
        Ok(&self.input[position..self.end])
    }

    pub(crate) fn children(self) -> Result<ChildCursors<'a>, DecodeError> {
        let mut position = self.start;
        let head = read_head(self.input, &mut position)?;
        let remaining = match head.major {
            4 => head.argument,
            5 => head
                .argument
                .checked_mul(2)
                .ok_or(DecodeError::IllFormed { offset: self.start })?,
            6 => 1,
            _ => return Err(DecodeError::IllFormed { offset: self.start }),
        };
        Ok(ChildCursors {
            input: self.input,
            position,
            remaining,
        })
    }

    pub(crate) const fn range(self) -> (usize, usize) {
        (self.start, self.end)
    }

    /// Include every traversed item's bytes in the work charge.
    pub(crate) fn child_at(self, index: usize) -> Result<Option<(Self, usize)>, DecodeError> {
        let mut children = self.children()?;
        let mut scanned = 0usize;
        for position in 0..=index {
            let Some(child) = children.next() else { return Ok(None) };
            let child = child?;
            scanned = scanned
                .checked_add(child.end - child.start)
                .ok_or(DecodeError::IllFormed { offset: child.start })?;
            if position == index {
                return Ok(Some((child, scanned)));
            }
        }
        Ok(None)
    }
}

/// Children are discovered only as the membership walk asks for them.
pub(crate) struct ChildCursors<'a> {
    input: &'a [u8],
    position: usize,
    remaining: u64,
}

impl<'a> Iterator for ChildCursors<'a> {
    type Item = Result<ItemCursor<'a>, DecodeError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        self.remaining -= 1;
        let item = ItemCursor::at(self.input, self.position);
        if let Ok(cursor) = item {
            self.position = cursor.end;
        }
        Some(item)
    }
}

/// Complete validation precedes construction of the view; callbacks grant no token.
pub(crate) fn validate_view<'a>(
    bytes: &'a [u8],
    allocation_limit: usize,
    usage: &mut CanonicalUsage,
) -> Result<ValidatedView<'a>, DecodeError> {
    Value::validate_canonical_bytes(bytes, allocation_limit, usage, |_| Ok(()), |_| {})?;
    Ok(ValidatedView { bytes })
}
