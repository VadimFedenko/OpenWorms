// SPDX-License-Identifier: 0BSD
//! Final occupancy and spawn selection are shared by imported and procedural maps.
use super::TerrainMaterial;
use super::{BuildError, GeneratedLandscape, generator::LandscapeGenerator, spawn_search};
use alloc::{string::String, vec::Vec};

pub(super) struct PlacementHolePlan {
    pub quota: u16,
    pub capacity: u16,
}

pub(super) fn finish(
    mut g: LandscapeGenerator<'_>,
    plan: PlacementHolePlan,
    cavern_mode: i32,
    palette: Vec<[u8; 3]>,
) -> Result<GeneratedLandscape, BuildError> {
    g.classify_occupancy(0, 0, g.width() / 8, g.height() / 8);
    let theme = g.theme;
    let placement_holes = spawn_search::place(
        &mut g,
        plan.quota,
        plan.capacity,
        theme.grass.as_ref(),
        theme.bridge.as_ref(),
    )?;
    Ok(GeneratedLandscape {
        material: TerrainMaterial {
            soil: g.theme.soil.clone(),
            destroyed_soil_border_colour_index: g
                .theme
                .grass
                .as_ref()
                .map_or(0, |grass| grass.get(128, 0)),
        },
        art: g.art,
        collision: g.collision,
        render_visibility_mask: g.display,
        placement_holes,
        palette,
        terrain_theme_directory: String::new(),
        water_graphics_directory: String::new(),
        water_level_percentage: g.water,
        cavern_mode,
        map_indestructible_border: None,
        placement_hole_quota: plan.quota,
        setup_random_seed: 0,
        generator_rng_state_after_placement: g.rng_state,
    })
}
