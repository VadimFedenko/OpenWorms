// SPDX-License-Identifier: 0BSD

use crate::low_i32;

// The signed dividend uses 14 fractional bits, plus another 16 after scaling.
// Division truncates toward zero, including exact negative multiples.
const GRAVITY_SCALE: i64 = 3 << 14;

pub fn divide_wind_term(value: i64) -> i32 {
    low_i32(i128::from(value / GRAVITY_SCALE))
}

/// The field's high word uses a signed multiplier; the low word uses its unsigned bits.
pub fn gravity_with_multiplier(value: i64, multiplier: i32) -> i32 {
    let high = i128::from(value >> 32) * i128::from(multiplier);
    let low = i128::from(value & 0xffff_ffff) * i128::from(multiplier.cast_unsigned());
    let product = (high << 32) + low;
    low_i32(product / (3_i128 << 30))
}
