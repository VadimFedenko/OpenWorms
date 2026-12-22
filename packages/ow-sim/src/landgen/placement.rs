// SPDX-License-Identifier: 0BSD
//! Shared grid reservations and deterministic placement draws.
pub use super::bridges::place_map_bridges;
pub use super::decoration::{composite_map_decoration, decoration_fits_terrain, objects};
use super::generator::LandscapeGenerator;

/// Stock map decorations and bridge attempts use the same integer percentage scale.
pub fn attempt_count(percentage: i32) -> i32 {
    32i32.wrapping_mul(percentage) / 100
}

/// Draw once in all cases. A negative range leaves the full 16-bit value; a zero range returns zero.
pub fn below(g: &mut LandscapeGenerator<'_>, range: i32) -> i32 {
    let value = i32::try_from(g.roll() & 65535).unwrap_or_default();
    if range < 0 {
        value
    } else {
        value.checked_rem(range).unwrap_or(0)
    }
}

pub fn reserve(g: &mut LandscapeGenerator<'_>, x: i32, y: i32, w: i32, h: i32) {
    for row in y..y + h {
        for col in x..x + w {
            g.placement_grid_cells.set(col, row, 3);
        }
    }
}
