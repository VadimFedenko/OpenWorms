// SPDX-License-Identifier: 0BSD
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic, clippy::float_cmp, clippy::as_conversions)]

mod geometry;
mod random;
pub mod soft_float;
mod wind;

pub use geometry::*;
pub use random::*;
pub use wind::*;

pub const fn trunc_div(numerator: i32, denominator: i32) -> Option<i32> {
    numerator.checked_div(denominator)
}

pub const fn trunc_div_wide(numerator: i64, denominator: i64) -> Option<i64> {
    numerator.checked_div(denominator)
}

pub(crate) fn low_i32(value: i128) -> i32 {
    let bytes = value.to_le_bytes();
    i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}
