//! Borrowed scalar checks shared by generated construction and reading.

use crate::binding::{FieldError, FieldKind, FieldValue, ShapeCause, ShapeKind};
use pn_cbor_serde::decode::{Head, view::ItemCursor};

fn shape(field: usize, offset: Option<usize>, kind: ShapeKind) -> FieldError {
    FieldError::Shape(ShapeCause {
        field: Some(field),
        offset,
        kind,
    })
}

/// Validate a typed scalar under its finite field rule.
#[doc(hidden)]
pub fn validate_field(value: FieldValue<'_>, kind: FieldKind, field: usize, offset: Option<usize>) -> Result<(), FieldError> {
    let failed = match (value, kind) {
        (FieldValue::Unsigned(value), FieldKind::Unsigned { min, max }) => {
            (value < min || value > max).then_some(ShapeKind::Range)
        }
        (FieldValue::Boolean(_), FieldKind::Boolean) | (FieldValue::Reference(_), FieldKind::Reference) => None,
        (FieldValue::Bytes(bytes), FieldKind::Bytes { width }) => (bytes.len() != width).then_some(ShapeKind::ByteWidth),
        (FieldValue::Text(text), FieldKind::Text { max_bytes }) => (text.len() > max_bytes).then_some(ShapeKind::TextLength),
        _ => Some(ShapeKind::Type),
    };
    failed.map_or(Ok(()), |kind| Err(shape(field, offset, kind)))
}

fn head(cursor: ItemCursor<'_>) -> Head {
    // A cursor minted from a complete, immutable validated view has a complete head.
    cursor
        .head()
        .unwrap_or_else(|_| unreachable!("validated cursor has a complete head"))
}

fn payload(cursor: ItemCursor<'_>) -> &[u8] {
    // The validator has already checked the complete payload range.
    cursor
        .payload()
        .unwrap_or_else(|_| unreachable!("validated cursor has a complete payload"))
}

/// Read a bounded unsigned scalar from validated input.
#[doc(hidden)]
pub fn borrow_unsigned(cursor: ItemCursor<'_>, field: usize, min: u64, max: u64) -> Result<u64, FieldError> {
    let offset = Some(cursor.range().0);
    let head = head(cursor);
    if head.major != 0 {
        return Err(shape(field, offset, ShapeKind::Type));
    }
    validate_field(
        FieldValue::Unsigned(head.argument),
        FieldKind::Unsigned { min, max },
        field,
        offset,
    )?;
    Ok(head.argument)
}

/// Read a boolean scalar from validated input.
#[doc(hidden)]
pub fn borrow_boolean(cursor: ItemCursor<'_>, field: usize) -> Result<bool, FieldError> {
    let offset = Some(cursor.range().0);
    let head = head(cursor);
    let value = match (head.major, head.additional) {
        (7, 20) => false,
        (7, 21) => true,
        _ => return Err(shape(field, offset, ShapeKind::Type)),
    };
    Ok(value)
}

/// Read a fixed-width byte string from validated input.
#[doc(hidden)]
pub fn borrow_bytes<const N: usize>(cursor: ItemCursor<'_>, field: usize) -> Result<&[u8; N], FieldError> {
    let offset = Some(cursor.range().0);
    if head(cursor).major != 2 {
        return Err(shape(field, offset, ShapeKind::Type));
    }
    payload(cursor)
        .try_into()
        .map_err(|_| shape(field, offset, ShapeKind::ByteWidth))
}

/// Read bounded UTF-8 text from validated input.
#[doc(hidden)]
pub fn borrow_text(cursor: ItemCursor<'_>, field: usize, max_bytes: usize) -> Result<&str, FieldError> {
    let offset = Some(cursor.range().0);
    if head(cursor).major != 3 {
        return Err(shape(field, offset, ShapeKind::Type));
    }
    let bytes = payload(cursor);
    if bytes.len() > max_bytes {
        return Err(shape(field, offset, ShapeKind::TextLength));
    }
    // Complete canonical validation has already checked this same immutable UTF-8 slice.
    Ok(std::str::from_utf8(bytes).unwrap_or_else(|_| unreachable!("validated text is UTF-8")))
}

/// Read a known reference word from validated input.
#[doc(hidden)]
pub fn borrow_reference(cursor: ItemCursor<'_>, field: usize) -> Result<&[u8; 32], FieldError> {
    borrow_bytes::<32>(cursor, field)
}
