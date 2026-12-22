// SPDX-License-Identifier: 0BSD
use super::{Picture, SolidPixelMask, TerrainThemeGraphics};
use alloc::vec::Vec;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

pub struct LandscapeGenerator<'a> {
    pub art: Picture,
    pub collision: SolidPixelMask,
    /// Terrain visible in the renderer; it need not be solid in the collision mask.
    pub display: SolidPixelMask,
    pub placement_grid_cells: Picture,
    pub outline: Vec<Point>,
    pub outline_complexity: [i32; 4],
    pub rng_state: u32,
    pub cavern: bool,
    pub water: i32,
    /// Compatibility input for [`super::outline::build`]: 3 requests sparse column fill.
    pub map_input_mode: i32,
    pub theme: &'a TerrainThemeGraphics,
}

impl<'a> LandscapeGenerator<'a> {
    /// Construct a generator using the numeric input mode accepted by low-level callers.
    pub fn new(
        art: Picture,
        theme: &'a TerrainThemeGraphics,
        cavern: bool,
        water: i32,
        map_input_mode: i32,
    ) -> Self {
        Self {
            map_input_mode,
            ..Self::from_picture(art, theme, cavern, water)
        }
    }

    pub(super) fn from_picture(
        art: Picture,
        theme: &'a TerrainThemeGraphics,
        cavern: bool,
        water: i32,
    ) -> Self {
        let (w, h) = (art.width, art.height);
        Self {
            art,
            collision: SolidPixelMask::new(w, h),
            display: SolidPixelMask::new(w, h),
            placement_grid_cells: Picture::new(w / 8, h / 8),
            outline: Vec::new(),
            outline_complexity: [0; 4],
            rng_state: 0,
            cavern,
            water,
            map_input_mode: 0,
            theme,
        }
    }
    pub fn width(&self) -> i32 {
        i32::from(self.art.width)
    }
    pub fn height(&self) -> i32 {
        i32::from(self.art.height)
    }
    pub fn roll(&mut self) -> u32 {
        self.rng_state = lcg(self.rng_state);
        self.rng_state
    }
}

pub use ow_math::lcg_step as lcg;
