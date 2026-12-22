// SPDX-License-Identifier: 0BSD
//! Map parameters, build limits and materialized output.
use super::{Picture, SolidPixelMask};
use alloc::{string::String, vec::Vec};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildError {
    InvalidPictureDimensions,
    PaletteCapacityExceeded,
    DrawnMapDecodeFailure,
    UnrecognizedTerrainTheme,
    TerrainThemeReadFailure(&'static str),
    SpawnPoolCapacityExceeded,
    PlacementSearchOutsideCollisionMask,
    SplineControlOverflow,
}

#[derive(Clone, Debug)]
pub struct GeneratedLandscape {
    pub material: TerrainMaterial,
    pub art: Picture,
    pub collision: SolidPixelMask,
    pub render_visibility_mask: SolidPixelMask,
    /// Placement holes for worms, mines, oil drums and other map objects.
    /// See [Colour map](https://worms2d.info/index.php?oldid=36512).
    pub placement_holes: Vec<(i32, i32)>,
    pub palette: Vec<[u8; 3]>,
    pub terrain_theme_directory: String,
    pub water_graphics_directory: String,
    pub water_level_percentage: i32,
    pub cavern_mode: i32,
    pub map_indestructible_border: Option<bool>,
    /// Requested placement-hole quota. The actual generated count may differ.
    pub placement_hole_quota: u16,
    pub setup_random_seed: u32,
    /// Final state of the map LCG after placement holes and fallback girders.
    pub generator_rng_state_after_placement: u32,
}

#[derive(Clone, Debug, Default)]
pub struct TerrainMaterial {
    pub soil: Option<Picture>,
    pub destroyed_soil_border_colour_index: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LandscapeBuildLimits {
    pub maximum_water_percentage: Option<i32>,
    pub placement_hole_capacity: u16,
    pub quota_expands_placement_hole_capacity: bool,
}

impl Default for LandscapeBuildLimits {
    fn default() -> Self {
        Self {
            maximum_water_percentage: None,
            placement_hole_capacity: 32,
            quota_expands_placement_hole_capacity: false,
        }
    }
}

impl LandscapeBuildLimits {
    pub fn island_placement_hole_capacity(self, placement_hole_quota: u16) -> u16 {
        if self.placement_hole_capacity > 32 {
            self.placement_hole_capacity
        } else if self.quota_expands_placement_hole_capacity {
            placement_hole_quota.max(32)
        } else {
            32
        }
    }

    pub fn cap_water(self, water: i32) -> i32 {
        if let Some(cap) = self.maximum_water_percentage
            && water.cast_unsigned() > cap.cast_unsigned()
        {
            return if water < 0 { 0 } else { cap };
        }
        water
    }
}

/// Vertical references used to align the two halves of the grass sprite.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GrassEdgeAlignment {
    ImageBounds,
    #[default]
    OccupiedRows,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProceduralMapParameters {
    pub land_seed: u32,
    /// Object Seed initializes the RNG for theme decorations, bridges and subsequent placement holes.
    /// The source LEV/BIT field is Object Seed: <https://worms2d.info/index.php?oldid=35453>.
    pub object_seed: u32,
    pub terrain_theme_index: u32,
    pub cavern: i32,
    pub land_style: i32,
    /// Scales the theme decoration placement quota; independent of scheme hazard placement.
    pub terrain_decoration_density_percent: i32,
    pub bridge_placement_percentage: i32,
    pub water_level_percentage: i32,
    pub grass_edge_alignment: GrassEdgeAlignment,
    pub spline_control_capacity: usize,
}

impl Default for ProceduralMapParameters {
    fn default() -> Self {
        Self {
            land_seed: 0,
            object_seed: 0,
            terrain_theme_index: 0,
            cavern: 0,
            land_style: 0,
            terrain_decoration_density_percent: 0,
            bridge_placement_percentage: 0,
            water_level_percentage: 0,
            grass_edge_alignment: GrassEdgeAlignment::OccupiedRows,
            spline_control_capacity: 2048,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColourMapParameters {
    /// RNG seed for placement holes and fallback girders on an already drawn map.
    pub placement_seed: u32,
    pub terrain_theme_index: u32,
    pub cavern_mode: i32,
    pub water_level_percentage: i32,
    pub placement_hole_quota: u16,
}

#[derive(Clone, Copy, Debug)]
/// Map inputs with file decoding and theme resolution already complete.
pub enum LandscapeInput<'a> {
    Generated(ProceduralMapParameters),
    MonochromeBitmap {
        request: ProceduralMapParameters,
        picture: &'a Picture,
    },
    Png {
        request: ColourMapParameters,
        picture: &'a Picture,
        palette: &'a [[u8; 3]],
    },
    Named {
        name: &'a str,
        picture: &'a Picture,
        setup_random_seed: u32,
    },
    Seeded {
        setup_random_seed: u32,
        logic: i32,
    },
}
