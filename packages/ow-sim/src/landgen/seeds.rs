// SPDX-License-Identifier: 0BSD
//! Map construction and the map editor consume different setup rolls.
use super::ProceduralMapParameters;
pub use ow_math::advance_setup_seed;

pub fn seeded_request(land_seed: u32, logic: i32) -> (ProceduralMapParameters, u32) {
    let object_seed = advance_setup_seed(land_seed);
    let shape = advance_setup_seed(object_seed);
    let objects = advance_setup_seed(shape);
    let place_map_bridges = advance_setup_seed(objects);
    let theme = advance_setup_seed(place_map_bridges);
    let terrain_theme_index = if logic >= 43 || logic == -4 {
        theme % 29
    } else {
        let index = theme % 28;
        index + u32::from(index >= 26)
    };
    (
        ProceduralMapParameters {
            land_seed,
            object_seed,
            terrain_theme_index,
            land_style: i32::try_from(shape % 4).unwrap_or_default(),
            terrain_decoration_density_percent: i32::try_from(objects % 101).unwrap_or_default(),
            bridge_placement_percentage: i32::try_from(place_map_bridges % 101).unwrap_or_default(),
            ..ProceduralMapParameters::default()
        },
        advance_setup_seed(theme),
    )
}

pub fn generate_random_landscape(
    land_seed: u32,
    christmas: bool,
) -> (ProceduralMapParameters, u32) {
    let object_seed = advance_setup_seed(land_seed);
    let objects = advance_setup_seed(object_seed);
    let place_map_bridges = advance_setup_seed(objects);
    let theme = advance_setup_seed(place_map_bridges);
    let shape = land_seed >> 16;
    (
        ProceduralMapParameters {
            land_seed,
            object_seed,
            terrain_theme_index: if christmas { 21 } else { theme % 28 },
            cavern: i32::from(shape & 7 >= 4),
            land_style: i32::try_from(shape & 3).unwrap_or_default(),
            terrain_decoration_density_percent: 50
                + i32::try_from(objects % 50).unwrap_or_default(),
            bridge_placement_percentage: i32::try_from(place_map_bridges % 101).unwrap_or_default(),
            ..ProceduralMapParameters::default()
        },
        advance_setup_seed(theme),
    )
}
