// SPDX-License-Identifier: 0BSD
use super::generator::LandscapeGenerator;
use super::{
    BuildError, GeneratedLandscape, Picture, ProceduralMapParameters, TerrainThemeGraphics,
};
use super::{
    outline,
    pipeline::{PlacementHolePlan, finish},
    placement, surface,
};

pub const WIDTH: u16 = 1920;
pub const HEIGHT: u16 = 696;

pub fn build(
    request: ProceduralMapParameters,
    picture: Option<&Picture>,
    placement_hole_capacity: u16,
    theme: &TerrainThemeGraphics,
) -> Result<GeneratedLandscape, BuildError> {
    if placement_hole_capacity > 301 {
        return Err(BuildError::SpawnPoolCapacityExceeded);
    }
    let art = match picture {
        Some(picture) if picture.width == WIDTH && picture.height == HEIGHT && picture.valid() => {
            picture.clone()
        }
        Some(_) => return Err(BuildError::DrawnMapDecodeFailure),
        None => Picture::new(WIDTH, HEIGHT),
    };
    let cavern = request.cavern.clamp(0, 1);
    let mut g =
        LandscapeGenerator::from_picture(art, theme, cavern != 0, request.water_level_percentage);
    outline::prepare(&mut g, request.land_seed);
    if picture.is_none()
        && !outline::build_with_fill(
            &mut g,
            request.land_style.clamp(0, 3),
            request.spline_control_capacity,
            outline::ColumnFill::All,
        )
    {
        return Err(BuildError::SplineControlOverflow);
    }
    if !surface::texture(&mut g) {
        return Err(BuildError::TerrainThemeReadFailure("text.img"));
    }
    // BIT also treats a solid run starting on row one as clipped at the top.
    let top_clip_row = i32::from(picture.is_some());
    if !surface::grass(&mut g, request.grass_edge_alignment, top_clip_row) {
        return Err(BuildError::TerrainThemeReadFailure("grass.img"));
    }
    g.masks();
    g.rng_state = request.object_seed;
    if !placement::place_map_bridges(
        &mut g,
        placement::attempt_count(request.bridge_placement_percentage),
    ) {
        return Err(BuildError::TerrainThemeReadFailure("bridge.img"));
    }
    g.rng_state = request.object_seed;
    if !placement::objects(
        &mut g,
        placement::attempt_count(request.terrain_decoration_density_percent),
    ) {
        return Err(BuildError::TerrainThemeReadFailure("index.txt"));
    }
    finish(
        g,
        PlacementHolePlan {
            quota: 18,
            capacity: placement_hole_capacity,
        },
        cavern,
        theme.palette.clone(),
    )
}
