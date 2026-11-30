//! CBOR heads and major-seven scalar grammar shared by byte drivers.

use crate::error::DecodeError;
use crate::scalar::{FloatWidth, bits_to_f64};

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

/// A checked major-seven scalar, with the caller's selected float representation.
pub(crate) enum MajorSeven<F> {
    Bool(bool),
    Null,
    Simple(u8),
    Float(F),
}

/// The values of major type 7: the booleans, null, the simple values, and the
/// floats.
///
/// A two-byte simple value whose second byte is below 0x20 is not well-formed
/// (RFC 8949 §3.3), the one-byte form being the only spelling of those values.
// Justified: the simple-value branch admits only an eight-bit argument from the validated CBOR head.
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn read_major_seven<F>(
    additional: u8,
    argument: u64,
    start: usize,
    transport: bool,
    normalize: impl FnOnce(f64) -> Result<(F, FloatWidth, u64), DecodeError>,
) -> Result<MajorSeven<F>, DecodeError> {
    match additional {
        20 => Ok(MajorSeven::Bool(false)),
        21 => Ok(MajorSeven::Bool(true)),
        22 => Ok(MajorSeven::Null),
        24 if argument < 32 => Err(DecodeError::IllFormed { offset: start }),
        0..=19 | 23 | 24 if transport => Err(DecodeError::TransportValue { offset: start }),
        0..=19 | 23 => Ok(MajorSeven::Simple(additional)),
        24 => {
            if argument < 32 {
                return Err(DecodeError::IllFormed { offset: start });
            }
            Ok(MajorSeven::Simple(argument as u8))
        }
        _ => {
            let width = match additional {
                25 => FloatWidth::Half,
                26 => FloatWidth::Single,
                _ => FloatWidth::Double,
            };
            let number = bits_to_f64(width, argument);
            if transport && !number.is_finite() {
                return Err(DecodeError::TransportValue { offset: start });
            }
            let (canonical, canonical_width, canonical_bits) = normalize(number)?;
            if !transport && (canonical_width != width || canonical_bits != argument) {
                return Err(DecodeError::NonShortestFloat { offset: start });
            }
            Ok(MajorSeven::Float(canonical))
        }
    }
}

/// A head, read and checked. The envelope's prefix path reads heads
/// without decoding the items under them, which is what keeps it inside
/// its bound over a map of any size.
#[derive(Debug)]
pub struct Head {
    /// CBOR major type.
    pub major: u8,
    /// Additional information from the head.
    pub additional: u8,
    /// Decoded argument.
    pub argument: u64,
}

/// Item interpretation shared by the owned and slice readers.
pub(crate) enum ItemHead {
    Unsigned(u64),
    Negative(u64),
    Bytes(u64),
    Text(u64),
    Array {
        count: u64,
        indefinite: bool,
    },
    Map {
        count: u64,
        indefinite: bool,
    },
    #[cfg(feature = "value")]
    Tag(u64),
    Scalar {
        additional: u8,
        argument: u64,
    },
}

pub(crate) fn item_head(head: &Head, transport: bool, offset: usize) -> Result<ItemHead, DecodeError> {
    Ok(match head.major {
        0 => ItemHead::Unsigned(head.argument),
        1 => ItemHead::Negative(head.argument),
        2 => ItemHead::Bytes(head.argument),
        3 => ItemHead::Text(head.argument),
        4 => ItemHead::Array {
            count: head.argument,
            indefinite: head.additional == 31,
        },
        5 => ItemHead::Map {
            count: head.argument,
            indefinite: head.additional == 31,
        },
        6 if transport => return Err(DecodeError::TransportValue { offset }),
        #[cfg(feature = "value")]
        6 => ItemHead::Tag(head.argument),
        #[cfg(not(feature = "value"))]
        6 => return Err(DecodeError::TransportValue { offset }),
        _ => ItemHead::Scalar {
            additional: head.additional,
            argument: head.argument,
        },
    })
}

/// How many bytes the head beginning with this initial byte occupies. The
/// forms no well-formed encoding produces are one byte, since reading that
/// byte is what refuses them.
#[must_use]
pub const fn head_span(initial: u8) -> usize {
    match initial & 0x1f {
        24 => 2,
        25 => 3,
        26 => 5,
        27 => 9,
        _ => 1,
    }
}

/// One head, read and checked against preferred serialization.
///
/// Additional information 31 is the indefinite-length marker for major types
/// 2 through 5 and the break stop code under major type 7; major types 0, 1,
/// and 6 have no indefinite form, and no definite-length item admits the
/// break, so both of those are ill-formed rather than indefinite.
///
/// Preferred serialization governs the arguments of major types 0 through 6
/// only: major type 7's additional information is not an argument magnitude,
/// and §3.3 rules it instead.
///
/// # Errors
/// Refuses truncated heads, invalid additional information and nonpreferred arguments.
#[cfg(feature = "value")]
pub fn read_head(input: &[u8], position: &mut usize) -> Result<Head, DecodeError> {
    read_head_with(input, position, false, |_, _| Ok(()))
}

/// Find the end of one already validated item using the decoder's head grammar.
/// The canonical walk has already checked every child and the whole root.
#[cfg(feature = "value")]
pub(crate) fn validated_item_end(input: &[u8], position: &mut usize) -> Result<(), DecodeError> {
    let mut pending = 1u64;
    while pending != 0 {
        pending -= 1;
        let head = read_head(input, position)?;
        match head.major {
            2 | 3 => {
                read_payload(input, position, head.argument)?;
            }
            4 => {
                pending = pending
                    .checked_add(head.argument)
                    .ok_or(DecodeError::Truncated { offset: input.len() })?;
            }
            5 => {
                let children = head
                    .argument
                    .checked_mul(2)
                    .ok_or(DecodeError::Truncated { offset: input.len() })?;
                pending = pending
                    .checked_add(children)
                    .ok_or(DecodeError::Truncated { offset: input.len() })?;
            }
            6 => pending = pending.checked_add(1).ok_or(DecodeError::Truncated { offset: input.len() })?,
            _ => {}
        }
    }
    Ok(())
}

pub(crate) fn read_head_with(
    input: &[u8],
    position: &mut usize,
    transport: bool,
    mut work: impl FnMut(usize, usize) -> Result<(), DecodeError>,
) -> Result<Head, DecodeError> {
    let start = *position;
    let &initial = input.get(start).ok_or(DecodeError::Truncated { offset: input.len() })?;
    let major = initial >> 5;
    let additional = initial & 0x1f;
    work(head_span(initial), start)?;
    *position = start + 1;

    let argument = match additional {
        0..=23 => u64::from(additional),
        24 => u64::from(read_payload(input, position, 1)?[0]),
        25 => read_argument::<2>(input, position)?,
        26 => read_argument::<4>(input, position)?,
        27 => read_argument::<8>(input, position)?,
        28..=30 => return Err(DecodeError::IllFormed { offset: start }),
        _ if transport && (2..=5).contains(&major) => 0,
        _ => {
            return Err(if (2..=5).contains(&major) {
                DecodeError::IndefiniteLength { offset: start }
            } else {
                DecodeError::IllFormed { offset: start }
            });
        }
    };

    if !transport && major != 7 && additional >= 24 && initial_byte(0, argument) & 0x1f != additional {
        return Err(DecodeError::NonPreferredHead { offset: start });
    }

    Ok(Head {
        major,
        additional,
        argument,
    })
}

fn read_argument<const N: usize>(input: &[u8], position: &mut usize) -> Result<u64, DecodeError> {
    let bytes = read_payload(input, position, N as u64)?;
    let mut buffer = [0u8; 8];
    buffer[8 - N..].copy_from_slice(bytes);
    Ok(u64::from_be_bytes(buffer))
}

// Justified: the length is first bounded by the remaining slice length, which fits usize.
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn read_payload<'a>(input: &'a [u8], position: &mut usize, len: u64) -> Result<&'a [u8], DecodeError> {
    if len > remaining_bytes(input, *position) {
        return Err(DecodeError::Truncated { offset: input.len() });
    }
    let start = *position;
    let end = start + len as usize;
    *position = end;
    Ok(&input[start..end])
}

pub(crate) fn remaining_bytes(input: &[u8], position: usize) -> u64 {
    (input.len() - position) as u64
}
