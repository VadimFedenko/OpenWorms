// SPDX-License-Identifier: 0BSD
//! Integer operations for the radial field's binary64 and binary32 rounding.

use core::cmp::Ordering;

const FLOAT_SIGN_MASK: u64 = 1 << 63;
const FRACTION: u64 = (1 << 52) - 1;
const FLOAT_EXPONENT_MASK: u64 = 0x7ff << 52;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Binary64(u64);

impl Binary64 {
    pub const ZERO: Self = Self(0);
    pub const ONE: Self = Self(0x3ff0_0000_0000_0000);
    pub const TWO: Self = Self(0x4000_0000_0000_0000);
    pub const NAN: Self = Self(0x7ff8_0000_0000_0000);

    pub const fn from_bits(bits: u64) -> Self {
        Self(bits)
    }

    pub const fn to_bits(self) -> u64 {
        self.0
    }

    pub const fn is_zero(self) -> bool {
        self.0 & !FLOAT_SIGN_MASK == 0
    }

    pub const fn is_nan(self) -> bool {
        self.0 & FLOAT_EXPONENT_MASK == FLOAT_EXPONENT_MASK && self.0 & FRACTION != 0
    }

    pub fn from_i64(value: i64) -> Self {
        let magnitude = u128::from(value.unsigned_abs());
        let shift = (width(magnitude) - 53).max(0);
        let sign = u64::from(value < 0) << 63;
        pack(sign, round_shift(magnitude, shift), shift)
    }

    pub fn numeric_cmp(self, other: Self) -> Option<Ordering> {
        if self.is_nan() || other.is_nan() {
            return None;
        }
        if self.is_zero() && other.is_zero() {
            return Some(Ordering::Equal);
        }
        let order_key = |bits: u64| {
            if bits & FLOAT_SIGN_MASK == 0 {
                bits ^ FLOAT_SIGN_MASK
            } else {
                !bits
            }
        };
        Some(order_key(self.0).cmp(&order_key(other.0)))
    }

    fn significand_and_exponent(self) -> (u64, i32) {
        let exponent =
            i32::try_from((self.0 & FLOAT_EXPONENT_MASK) >> 52).expect("11-bit exponent");
        let significand = self.0 & FRACTION;
        if exponent == 0 {
            (significand, -1074)
        } else {
            (significand | (1 << 52), exponent - 1075)
        }
    }

    /// Retain the rounded binary32 value in binary64 encoding.
    pub fn round_to_binary32(self) -> Self {
        if self.is_nan() {
            let payload = self.0 & (FRACTION & !((1 << 29) - 1));
            return Self((self.0 & FLOAT_SIGN_MASK) | Self::NAN.0 | payload);
        }
        if self.0 & FLOAT_EXPONENT_MASK == FLOAT_EXPONENT_MASK || self.is_zero() {
            return self;
        }
        let (significand, power) = self.significand_and_exponent();
        let top = width(u128::from(significand)) - 1 + power;
        let bit = (top - 23).max(-149);
        let rounded = round_shift(u128::from(significand), bit - power);
        let sign = self.0 & FLOAT_SIGN_MASK;
        if rounded != 0 && width(rounded) - 1 + bit > 127 {
            return Self(sign | FLOAT_EXPONENT_MASK);
        }
        pack(sign, rounded, bit)
    }

    pub fn sqrt(self) -> Self {
        if self.is_zero() || self.is_nan() || self.0 == FLOAT_EXPONENT_MASK {
            return self;
        }
        if self.0 & FLOAT_SIGN_MASK != 0 {
            return Self::NAN;
        }
        let (significand, power) = self.significand_and_exponent();
        sqrt_scaled(u128::from(significand), power)
    }
}

fn width(value: u128) -> i32 {
    i32::try_from(u128::BITS - value.leading_zeros()).expect("width at most 128")
}

fn nearest(quotient: u128, remainder: u128, divisor: u128) -> u128 {
    let complement = divisor - remainder;
    quotient + u128::from(remainder > complement || (remainder == complement && quotient & 1 != 0))
}

fn round_shift(value: u128, shift: i32) -> u128 {
    if shift <= 0 {
        return value << -shift;
    }
    if shift >= 128 {
        return if shift == 128 && value > (1 << 127) {
            1
        } else {
            0
        };
    }
    let divisor = 1 << shift;
    nearest(value >> shift, value & (divisor - 1), divisor)
}

// Encode a magnitude already rounded to binary64 precision.
fn pack(sign: u64, significand: u128, power: i32) -> Binary64 {
    if significand == 0 {
        return Binary64(sign);
    }
    let top = width(significand) - 1;
    let exponent = top + power;
    if exponent > 1023 {
        return Binary64(sign | FLOAT_EXPONENT_MASK);
    }
    if exponent < -1022 {
        let fraction = round_shift(significand, -1074 - power);
        return Binary64(sign | u64::try_from(fraction).expect("subnormal fraction"));
    }
    let fraction = u64::try_from(round_shift(significand, top - 52)).expect("53-bit significand");
    let biased = u64::try_from(exponent + 1023).expect("normal biased exponent");
    Binary64(sign | (biased << 52) | (fraction & FRACTION))
}

fn sqrt_scaled(value: u128, power: i32) -> Binary64 {
    let result_top = (width(value) - 1 + power).div_euclid(2);
    let bit = result_top - 52;
    let radicand = value << (power - 2 * bit);
    let root = radicand.isqrt();
    // The exact halfway square would have a fractional quarter.
    let rounded = root + u128::from(radicand - root * root > root);
    pack(0, rounded, bit)
}

/// Take the root before rounding the input to 53 significant bits.
pub fn sqrt_i64(value: i64) -> Option<Binary64> {
    let magnitude = u128::try_from(value).ok()?;
    Some(if magnitude == 0 {
        Binary64::ZERO
    } else {
        sqrt_scaled(magnitude, 0)
    })
}

/// Divide a full signed integer by a binary64 denominator and round once.
pub fn div_i64_by_binary64(numerator: i64, denominator: Binary64) -> Binary64 {
    if denominator.is_nan() {
        return denominator;
    }
    let sign = (u64::from(numerator < 0) << 63) ^ (denominator.0 & FLOAT_SIGN_MASK);
    if denominator.is_zero() {
        return if numerator == 0 {
            Binary64::NAN
        } else {
            Binary64(sign | FLOAT_EXPONENT_MASK)
        };
    }
    if numerator == 0 || denominator.0 & FLOAT_EXPONENT_MASK == FLOAT_EXPONENT_MASK {
        return Binary64(sign);
    }

    let dividend = u128::from(numerator.unsigned_abs());
    let (divisor, divisor_power) = denominator.significand_and_exponent();
    let divisor = u128::from(divisor);
    let estimate = width(dividend) - width(divisor);
    let below = if estimate >= 0 {
        dividend < divisor << estimate
    } else {
        dividend << -estimate < divisor
    };
    let top = estimate - i32::from(below) - divisor_power;
    let bit = (top - 52).max(-1074);
    let shift = -divisor_power - bit;
    let (scaled_dividend, scaled_divisor) = if shift >= 0 {
        (dividend << shift, divisor)
    } else {
        (dividend, divisor << -shift)
    };
    let quotient = nearest(
        scaled_dividend / scaled_divisor,
        scaled_dividend % scaled_divisor,
        scaled_divisor,
    );
    pack(sign, quotient, bit)
}

/// Truncate toward zero. The game uses the signed minimum for invalid conversions.
pub fn trunc_to_i64(value: Binary64) -> i64 {
    if value.0 & FLOAT_EXPONENT_MASK == FLOAT_EXPONENT_MASK {
        return i64::MIN;
    }
    let (significand, power) = value.significand_and_exponent();
    if power <= -53 {
        return 0;
    }
    if power >= 11 {
        return i64::MIN;
    }
    let magnitude = if power < 0 {
        significand >> -power
    } else {
        significand << power
    };
    let integer = i64::try_from(magnitude).expect("magnitude below 2^63");
    if value.0 & FLOAT_SIGN_MASK == 0 {
        integer
    } else {
        -integer
    }
}
