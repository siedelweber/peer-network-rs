//! Scalar bit widths and exact floating-point conversion shared by CBOR drivers.

/// The width of a floating-point name.
///
/// The declaration order is the order of the heads `0xf9`, `0xfa`, `0xfb`,
/// which is what makes the derived order on [`crate::value::Float`] the canonical one.
///
/// ```
/// use pn_cbor_serde::FloatWidth;
///
/// assert!(FloatWidth::Half < FloatWidth::Single);
/// ```
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FloatWidth {
    /// binary16, head `0xf9`.
    Half,
    /// binary32, head `0xfa`.
    Single,
    /// binary64, head `0xfb`.
    Double,
}

impl FloatWidth {
    #[cfg(feature = "value")]
    pub(crate) const fn initial_byte(self) -> u8 {
        match self {
            FloatWidth::Half => 0xf9,
            FloatWidth::Single => 0xfa,
            FloatWidth::Double => 0xfb,
        }
    }

    #[cfg(feature = "value")]
    pub(crate) const fn argument_len(self) -> usize {
        match self {
            FloatWidth::Half => 2,
            FloatWidth::Single => 4,
            FloatWidth::Double => 8,
        }
    }
}

/// The bit pattern of the one NaN the data language names, widened to
/// binary64.
const CANONICAL_NAN_F64: u64 = 0x7ff8_0000_0000_0000;

pub(crate) enum ReducedFloat {
    Half(u16),
    Single(u32),
    Double(u64),
}

impl ReducedFloat {
    pub(crate) fn parts(self) -> (FloatWidth, u64) {
        match self {
            Self::Half(bits) => (FloatWidth::Half, u64::from(bits)),
            Self::Single(bits) => (FloatWidth::Single, u64::from(bits)),
            Self::Double(bits) => (FloatWidth::Double, bits),
        }
    }
}

/// Return the shortest width and bits, or refuse a noncanonical NaN.
// Justified: narrowing is a probe whose round-trip bits are checked before accepting the shorter representation.
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn reduce_f64(v: f64) -> Option<ReducedFloat> {
    let bits = v.to_bits();
    if v.is_nan() {
        return (bits == CANONICAL_NAN_F64).then_some(ReducedFloat::Half(0x7e00));
    }
    let single = v as f32;
    if f64::from(single).to_bits() != bits {
        return Some(ReducedFloat::Double(bits));
    }
    match half_from_single(single.to_bits()) {
        Some(half) => Some(ReducedFloat::Half(half)),
        None => Some(ReducedFloat::Single(single.to_bits())),
    }
}

/// The binary16 pattern of a binary32 value, when the narrowing is exact.
///
/// NaNs never reach here: [`reduce_f64`] settles them first, so the
/// all-ones exponent means an infinity and nothing else.
///
/// A binary32 subnormal is smaller than 2^-126, far below the least binary16
/// subnormal 2^-24, so of those only zero narrows exactly. A binary16
/// subnormal is `m * 2^-24` for an integer `1 <= m <= 1023`, which the
/// significand reaches only by shifting down exactly.
// Justified: masks and exponent bounds constrain every narrowed field to the binary16 representation.
#[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap, clippy::cast_sign_loss)]
fn half_from_single(bits: u32) -> Option<u16> {
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exponent = ((bits >> 23) & 0xff) as i32;
    let mantissa = bits & 0x007f_ffff;

    if exponent == 0xff {
        return Some(sign | 0x7c00);
    }
    if exponent == 0 {
        return (mantissa == 0).then_some(sign);
    }

    let unbiased = exponent - 127;
    if unbiased > 15 {
        return None;
    }
    if unbiased >= -14 {
        if mantissa & 0x1fff != 0 {
            return None;
        }
        let biased = (unbiased + 15) as u16;
        return Some(sign | (biased << 10) | (mantissa >> 13) as u16);
    }

    let shift = (-unbiased - 1) as u32;
    if shift >= 24 {
        return None;
    }
    let significand = mantissa | 0x0080_0000;
    if significand & ((1 << shift) - 1) != 0 {
        return None;
    }
    Some(sign | (significand >> shift) as u16)
}

/// The value a width and bit pattern denote, NaN payloads preserved.
///
/// Payload preservation is what lets the decoder tell the canonical NaN
/// from every other one by round-tripping through [`crate::value::Float::from_f64`].
// Justified: the width identifies which low bits form the encoded float and higher bits carry no payload.
#[allow(clippy::cast_possible_truncation)]
#[must_use]
pub(crate) fn bits_to_f64(width: FloatWidth, bits: u64) -> f64 {
    match width {
        FloatWidth::Half => half_to_f64(bits as u16),
        FloatWidth::Single => single_to_f64(bits as u32),
        FloatWidth::Double => f64::from_bits(bits),
    }
}

// Justified: rebiasing a finite binary16 subnormal produces a positive binary64 exponent.
#[allow(clippy::cast_sign_loss)]
fn half_to_f64(bits: u16) -> f64 {
    let sign = (u64::from(bits) & 0x8000) << 48;
    let exponent = u64::from((bits >> 10) & 0x1f);
    let mantissa = u64::from(bits & 0x03ff);

    let widened = if exponent == 0x1f {
        sign | 0x7ff0_0000_0000_0000 | (mantissa << 42)
    } else if exponent == 0 {
        if mantissa == 0 {
            sign
        } else {
            let mut unbiased: i64 = -14;
            let mut significand = mantissa;
            while significand & 0x0400 == 0 {
                significand <<= 1;
                unbiased -= 1;
            }
            sign | (((unbiased + 1023) as u64) << 52) | ((significand & 0x03ff) << 42)
        }
    } else {
        sign | ((exponent + 1023 - 15) << 52) | (mantissa << 42)
    };
    f64::from_bits(widened)
}

/// A binary32 pattern as a binary64 value.
///
/// A NaN is widened by hand rather than cast, since a cast is not required to
/// carry the payload across.
fn single_to_f64(bits: u32) -> f64 {
    if bits & 0x7f80_0000 == 0x7f80_0000 && bits & 0x007f_ffff != 0 {
        let sign = (u64::from(bits) & 0x8000_0000) << 32;
        let mantissa = u64::from(bits & 0x007f_ffff) << 29;
        return f64::from_bits(sign | 0x7ff0_0000_0000_0000 | mantissa);
    }
    f64::from(f32::from_bits(bits))
}
