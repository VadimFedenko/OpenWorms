// SPDX-License-Identifier: 0BSD

use crate::landgen::SolidPixelMask;
use alloc::boxed::Box;

pub const LONGBOW_ARROW_SPRITE_COUNT: usize = 32;
pub const MAX_SPRITE_ID_SLOTS: usize = 1024;
pub const COLLISION_SHAPE_COUNT: usize = 42;
pub const TERRAIN_ERASER_SHAPE_COUNT: usize = 16;
pub const PLACEMENT_CURSOR_MASK_COUNT: usize = 19;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpriteTiming {
    pub playback_rate_fixed: i32,
    pub wraps: bool,
    pub divisor: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollisionShapeMask {
    pub mask: SolidPixelMask,
    pub hotspot_x: i32,
    pub hotspot_y: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameResources {
    pub sprite_timings: Box<[Option<SpriteTiming>; MAX_SPRITE_ID_SLOTS]>,
    pub collision_shapes: [Option<CollisionShapeMask>; COLLISION_SHAPE_COUNT],
    pub terrain_eraser_shapes: [Option<CollisionShapeMask>; TERRAIN_ERASER_SHAPE_COUNT],
    pub placement_cursor_masks: [SolidPixelMask; PLACEMENT_CURSOR_MASK_COUNT],
    pub longbow_arrow_terrain_masks: [SolidPixelMask; LONGBOW_ARROW_SPRITE_COUNT],
}
