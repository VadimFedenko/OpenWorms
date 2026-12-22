// SPDX-License-Identifier: 0BSD
pub use ow_types::wrapping_low_i32 as low_i32;

pub use ow_types::mul_q16_raw as mul;

/// Return the low 32 bits of the quotient, or zero when signed division is undefined.
pub fn divide(numerator: i64, denominator: i32) -> i32 {
    numerator
        .checked_div(i64::from(denominator))
        .map_or(0, low_i32)
}

pub fn divide_fixed16(numerator: i32, denominator: i32) -> i32 {
    divide(i64::from(numerator) << 16, denominator)
}

pub use ow_math::quantized_vector_length as distance;
