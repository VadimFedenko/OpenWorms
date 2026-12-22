// SPDX-License-Identifier: 0BSD
//! Landscape construction for the classic [BIT and LEV maps](https://worms2d.info/index.php?oldid=1789)
//! and [colour maps](https://worms2d.info/index.php?oldid=36512).
// Map inputs and construction.
mod input;
pub mod island;
pub mod land_builder;
mod pipeline;
pub mod random_terrain;
mod seeds;
mod themes;

// Geometry and mask construction.
pub mod fixed_math;
pub mod generator;
mod occupancy;
pub mod outline;
pub mod picture_ops;
mod raster;

// Artwork and placement.
mod bridges;
mod decoration;
pub mod placement;
pub mod spawn_search;
pub mod surface;
pub mod terrain_theme_artwork;

pub use land_builder::*;
pub use picture_ops::{Picture, SolidPixelMask};
pub use terrain_theme_artwork::{Anchor, TerrainDecoration, TerrainThemeGraphics};

/// Earlier engine versions include the indexed terrain art in the replay checksum.
pub const FIRST_MASK_ONLY_TERRAIN_LOGIC: i32 = 33;
