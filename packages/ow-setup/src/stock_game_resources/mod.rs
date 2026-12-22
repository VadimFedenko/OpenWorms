// SPDX-License-Identifier: 0BSD
//! Stock gameplay footprints and clocks for an installation-free simulation.
//!
//! The archive loader stays separate: modded or alternative Gfx sets need their
//! own geometry. These tables contain no sprite frames, palette or texture.
mod geometry;
mod timings;

use crate::RoundSetupError;
use ow_sim::{
    landgen::SolidPixelMask,
    round_game_resources::{CollisionShapeMask, GameResources, SpriteTiming},
};

const GIRDER_CURSOR_COMPATIBILITY_LOGIC: i32 = 44;
pub(crate) const DEBRIS_CLOCK: SpriteTiming = SpriteTiming {
    playback_rate_fixed: 0,
    wraps: true,
    divisor: 128,
};

/// Resolve the stock simulation profile; alternative sprite archives are not interchangeable.
pub fn stock_game_resources(logic: i32) -> Result<GameResources, RoundSetupError> {
    if !(-1..=500).contains(&logic) {
        return Err(RoundSetupError::InvalidResource(format!(
            "no bundled simulation data for Logic {logic}"
        )));
    }
    Ok(GameResources {
        sprite_timings: timings::clocks(logic),
        collision_shapes: std::array::from_fn(stock_collision_shape),
        terrain_eraser_shapes: std::array::from_fn(cutter),
        placement_cursor_masks: std::array::from_fn(|id| {
            if id == 0 {
                placement_target()
            } else {
                girder(id, logic)
            }
        }),
        longbow_arrow_terrain_masks: std::array::from_fn(|direction| arrow(direction, 60)),
    })
}

fn span(mask: &mut SolidPixelMask, y: i32, left: i32, right: i32) {
    for x in left..right {
        mask.set(x, y, true);
    }
}

fn rectangle(width: u16, height: u16, filled_width: u16) -> SolidPixelMask {
    let mut mask = SolidPixelMask::new(width, height);
    for y in 0..i32::from(height) {
        span(&mut mask, y, 0, i32::from(filled_width));
    }
    mask
}

fn words(mask: &mut SolidPixelMask, left: i32, top: i32, rows: &[u32]) {
    for (y, &word) in (top..).zip(rows) {
        let mut occupied = word;
        while occupied != 0 {
            mask.set(left + occupied.trailing_zeros() as i32, y, true);
            occupied &= occupied - 1;
        }
    }
}

fn arrow(direction: usize, side: u16) -> SolidPixelMask {
    let mut mask = SolidPixelMask::new(side, side);
    let margin = (i32::from(side) - 20) / 2;
    let (top, rows) = geometry::ARROWS[direction];
    words(&mut mask, margin, margin + top, rows);
    mask
}

fn stock_collision_shape(slot: usize) -> Option<CollisionShapeMask> {
    let (mask, x, y) = match slot {
        0 | 1 => return None,
        // Shared mine and projectile footprint.
        2 => (rectangle(7, 5, 7), 3, 2),
        // Standing worm.
        3 => {
            let mut mask = SolidPixelMask::new(9, 16);
            for (y, (left, right)) in (0..16).zip(
                [(1, 8); 4]
                    .into_iter()
                    .chain([(0, 9); 6])
                    .chain([(1, 8); 3])
                    .chain([(2, 7); 3]),
            ) {
                span(&mut mask, y, left, right);
            }
            (mask, 4, 9)
        }
        // Leaping mole; its tunnel uses the same shape with a padded canvas.
        4 => {
            let mut mask = SolidPixelMask::new(19, 18);
            words(&mut mask, 0, 0, geometry::MOLE);
            (mask, 9, 9)
        }
        // Supply crate, with its four corners clear.
        5 => {
            let mut mask = rectangle(24, 29, 24);
            for y in [0, 28] {
                mask.set(0, y, false);
                mask.set(23, y, false);
            }
            (mask, 12, 19)
        }
        6 => (SolidPixelMask::new(1, 1), 0, 0),
        7 => (rectangle(1, 1, 1), 0, 0),
        // Concrete donkey.
        8 => (rectangle(101, 18, 101), 47, -6),
        // Oil drum. Four blank rows follow the tapered base.
        9 => {
            let mut mask = SolidPixelMask::new(20, 31);
            for y in 0..21 {
                span(&mut mask, y, 0, 20);
            }
            for inset in 1..=6 {
                span(&mut mask, 20 + inset, inset, 20 - inset);
            }
            (mask, 10, 15)
        }
        _ => (arrow(slot - 10, 20), 10, 10),
    };
    Some(CollisionShapeMask {
        mask,
        hotspot_x: x,
        hotspot_y: y,
    })
}

fn girder(id: usize, logic: i32) -> SolidPixelMask {
    let length = if id <= 9 { 70 } else { 140 };
    match id {
        1 | 9 | 10 | 18 => rectangle(20, length, 20),
        5 if logic < GIRDER_CURSOR_COMPATIBILITY_LOGIC => {
            // Before Logic 44 the placement test includes two cells beyond the
            // modern 70-pixel crop on the right of the short horizontal girder.
            let mut mask = rectangle(72, 20, 70);
            mask.set(70, 6, true);
            mask.set(70, 7, true);
            mask
        }
        5 | 14 => rectangle(length, 20, length),
        _ => {
            let (width, height, rows) = geometry::oblique_girder(id);
            let mut mask = SolidPixelMask::new(width, height);
            for (y, &(left, right)) in (0..).zip(rows) {
                span(&mut mask, y, i32::from(left), i32::from(right));
            }
            mask
        }
    }
}

// The placement test occupies a symmetric 58-pixel footprint in a 60-wide canvas.
fn placement_target() -> SolidPixelMask {
    const INSETS: [i32; 29] = [
        24, 20, 18, 16, 14, 12, 11, 10, 9, 8, 7, 6, 5, 5, 4, 4, 3, 3, 2, 2, 1, 1, 1, 1, 0, 0, 0, 0,
        0,
    ];
    let mut mask = SolidPixelMask::new(60, 58);
    for (y, left) in (0..29).zip(INSETS) {
        span(&mut mask, y, left, 58 - left);
        span(&mut mask, 57 - y, left, 58 - left);
    }
    mask
}

fn cutter(id: usize) -> Option<CollisionShapeMask> {
    // All cutter canvases include the five-pixel border used by terrain edits.
    let (w, h, x, y) = match id {
        0 => return None,
        1 => (29, 28, 14, 14),
        2 => (29, 36, 14, 16),
        3 => (29, 33, 14, 21),
        4 => (29, 29, 14, 16),
        5 => (33, 33, 16, 16),
        6..=11 => (42, 42, 22, 24),
        12 => (16, 16, 8, 8),
        13 => (15, 15, 7, 7),
        14 => (14, 14, 7, 7),
        15 => (13, 13, 6, 6),
        _ => unreachable!("unknown cutter"),
    };
    let mut mask = SolidPixelMask::new(w, h);
    match id {
        1 => words(&mut mask, 5, 5, geometry::MOLE),
        2..=11 => {
            let reflected = id >= 9;
            let source = if reflected { id - 3 } else { id };
            let (top, rows) = geometry::cutter_rows(source);
            for (row, &(left, right)) in (y + top..).zip(rows) {
                let (left, right) = (i32::from(left), i32::from(right));
                let (left, right) = if reflected {
                    (1 - right, 1 - left)
                } else {
                    (left, right)
                };
                span(&mut mask, row, x + left, x + right);
            }
        }
        _ => {
            let size = i32::from(w) - 10;
            for row in 0..size {
                let inset = i32::from(row == 0 || row == size - 1);
                span(&mut mask, 5 + row, 5 + inset, 5 + size - inset);
            }
        }
    }
    Some(CollisionShapeMask {
        mask,
        hotspot_x: x,
        hotspot_y: y,
    })
}
