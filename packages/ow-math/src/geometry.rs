// SPDX-License-Identifier: 0BSD

use ow_types::{EmulatedEngineVersion, Fix16};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(transparent)]
pub struct Angle(pub u16);

impl Angle {
    pub const ANGLE_QUARTER_ROTATION: Self = Self(16_384);
    pub const ANGLE_HALF_ROTATION: Self = Self(32_768);

    /// Wrap signed turn units into one rotation (65,536 units).
    pub const fn from_wrapping_units(units: i32) -> Self {
        let [lo, hi, ..] = units.to_le_bytes();
        Self(u16::from_le_bytes([lo, hi]))
    }
}

/// W:A takes the square root after keeping a 15-bit mantissa.
pub fn integer_square_root(value: u64) -> u32 {
    if value == 0 {
        return 0;
    }
    let top = 63 - i32::try_from(value.leading_zeros()).expect("leading zeros fit");
    let shift = top - 14;
    let normalized = if shift < 0 {
        value << -shift
    } else {
        value >> shift
    };
    let mantissa = u32::try_from(normalized).expect("15-bit mantissa");
    let root = (mantissa << shift.rem_euclid(2)).isqrt();
    let scale = shift.div_euclid(2);
    if scale < 0 {
        root >> -scale
    } else {
        root << scale
    }
}

/// Vector length in the units of the input, including W:A's quantization
/// and signed interpretation of the resulting 32-bit word.
pub fn quantized_vector_length(dx: i32, dy: i32) -> i32 {
    let x = u64::from(dx.unsigned_abs());
    let y = u64::from(dy.unsigned_abs());
    integer_square_root(x * x + y * y).cast_signed()
}

pub fn distance(dx: Fix16, dy: Fix16) -> Fix16 {
    Fix16::from_raw(quantized_vector_length(dx.raw(), dy.raw()))
}

pub fn normalize(dx: &mut Fix16, dy: &mut Fix16, version: EmulatedEngineVersion) -> Option<Fix16> {
    let length = distance(*dx, *dy);
    if length == Fix16::ZERO {
        return Some(length);
    }
    let halved = version.0 >= 153 && length < Fix16::ZERO;
    let length_bits = u32::from_ne_bytes(length.raw().to_ne_bytes());
    let divisor = if halved {
        Fix16::from_raw(i32::try_from(length_bits >> 1).expect("31-bit divisor"))
    } else {
        length
    };
    let x = dx.checked_div(divisor)?;
    let y = dy.checked_div(divisor)?;
    if halved {
        *dx = Fix16::from_raw(x.raw() / 2);
        *dy = Fix16::from_raw(y.raw() / 2);
        Some(Fix16::from_raw(i32::MAX))
    } else {
        *dx = x;
        *dy = y;
        Some(length)
    }
}

const QUARTER_SINE: [i32; 257] = include!("quarter_sine.in");

fn sample(index: usize) -> i32 {
    let offset = index & 255;
    let reflected = if index & 256 == 0 {
        offset
    } else {
        256 - offset
    };
    let value = QUARTER_SINE[reflected];
    if index & 512 == 0 { value } else { -value }
}

pub fn sine(angle: Angle) -> Fix16 {
    let index = usize::from(angle.0 >> 6);
    let fraction = i32::from(angle.0 & 63);
    let base = sample(index);
    Fix16::from_raw(base + (((sample(index + 1) - base) * fraction) >> 6))
}

pub fn cosine(angle: Angle) -> Fix16 {
    sine(Angle(angle.0.wrapping_add(Angle::ANGLE_QUARTER_ROTATION.0)))
}

fn atan_unit(slope: Fix16) -> i32 {
    let square = slope * slope;
    // Horner evaluation rounds after every fixed-point product.
    let mut polynomial = Fix16::from_raw(0x555);
    for coefficient in [-0x15cb, 0x2e1d, -0x548e, 0xfff7] {
        polynomial = polynomial * square + Fix16::from_raw(coefficient);
    }
    (polynomial * slope)
        .checked_div(Fix16::from_raw(0x6487e))
        .expect("bounded arctangent")
        .raw()
}

pub fn atan(slope: Fix16) -> Angle {
    if slope > Fix16::ONE || slope < -Fix16::ONE {
        let reciprocal = Fix16::ONE.checked_div(slope).expect("bounded reciprocal");
        let axis = i32::from(Angle::ANGLE_QUARTER_ROTATION.0) * slope.raw().signum();
        return Angle::from_wrapping_units(axis - atan_unit(reciprocal));
    }
    Angle::from_wrapping_units(atan_unit(slope))
}

/// In screen coordinates Y grows down; a heading starts at up and turns clockwise.
pub fn screen_heading(dx: Fix16, dy: Fix16) -> Angle {
    atan2(dx, -dy)
}

pub fn atan2(y: Fix16, x: Fix16) -> Angle {
    let x_abs = x.raw().wrapping_abs();
    let y_abs = y.raw().wrapping_abs();
    if x_abs.wrapping_add(y_abs) < 6 {
        return Angle(0);
    }
    if x_abs < y_abs {
        let axis = i32::from(Angle::ANGLE_QUARTER_ROTATION.0) * y.raw().signum();
        let angle = atan(x.checked_div(y).expect("steep slope"));
        return Angle::from_wrapping_units(axis - i32::from(angle.0));
    }
    let mut angle = atan(y.checked_div(x).expect("shallow slope"));
    if x < Fix16::ZERO {
        angle.0 = angle.0.wrapping_add(Angle::ANGLE_HALF_ROTATION.0);
    }
    angle
}
