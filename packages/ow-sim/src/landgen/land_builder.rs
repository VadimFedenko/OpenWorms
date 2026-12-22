// SPDX-License-Identifier: 0BSD
//! Resolve the source once, then build with a caller-provided or default directory.
use super::{Picture, TerrainThemeGraphics, island, random_terrain};
pub use super::{input::*, seeds::*, themes::*};
use alloc::{format, string::String};

enum Layout<'a> {
    Procedural(ProceduralMapParameters, Option<&'a Picture>),
    Colour(ColourMapParameters, &'a Picture, Option<&'a [[u8; 3]]>),
}

struct BuildPlan<'a> {
    layout: Layout<'a>,
    capacity: u16,
    setup_seed_after_map_selection: u32,
}

impl<'a> BuildPlan<'a> {
    fn resolve(source: LandscapeInput<'a>, limits: LandscapeBuildLimits) -> Self {
        match source {
            LandscapeInput::Generated(request) => Self::classic(request, None, limits),
            LandscapeInput::MonochromeBitmap {
                mut request,
                picture,
            } => {
                request.land_seed = u32::MAX;
                Self::classic(request, Some(picture), limits)
            }
            LandscapeInput::Png {
                mut request,
                picture,
                palette,
            } => {
                request.water_level_percentage = limits.cap_water(request.water_level_percentage);
                Self {
                    capacity: limits.island_placement_hole_capacity(request.placement_hole_quota),
                    layout: Layout::Colour(request, picture, Some(palette)),
                    setup_seed_after_map_selection: 0,
                }
            }
            LandscapeInput::Named {
                name,
                picture,
                setup_random_seed,
            } => {
                let request = ColourMapParameters {
                    placement_seed: setup_random_seed,
                    terrain_theme_index: 21,
                    cavern_mode: i32::from(named_map_is_cavern(name)),
                    water_level_percentage: 0,
                    placement_hole_quota: 18,
                };
                Self {
                    layout: Layout::Colour(request, picture, None),
                    capacity: 32,
                    setup_seed_after_map_selection: advance_setup_seed(setup_random_seed),
                }
            }
            LandscapeInput::Seeded {
                setup_random_seed,
                logic,
            } => {
                let (request, setup_seed_after_map_selection) =
                    seeded_request(setup_random_seed, logic);
                Self {
                    layout: Layout::Procedural(request, None),
                    capacity: 32,
                    setup_seed_after_map_selection,
                }
            }
        }
    }

    fn classic(
        mut request: ProceduralMapParameters,
        picture: Option<&'a Picture>,
        limits: LandscapeBuildLimits,
    ) -> Self {
        request.water_level_percentage = limits.cap_water(request.water_level_percentage);
        Self {
            layout: Layout::Procedural(request, picture),
            capacity: limits.placement_hole_capacity,
            setup_seed_after_map_selection: 0,
        }
    }

    fn directory(&self, root: &str) -> Result<String, BuildError> {
        match &self.layout {
            Layout::Procedural(request, _) => {
                terrain_theme_directory(request.terrain_theme_index, false, root)
            }
            Layout::Colour(request, _, Some(_)) => {
                terrain_theme_directory(request.terrain_theme_index, true, root)
            }
            Layout::Colour(_, _, None) => Ok(format!("{root}\\custom\\snow")),
        }
    }

    fn build(
        self,
        theme: &TerrainThemeGraphics,
        root: &str,
        directory: String,
    ) -> Result<GeneratedLandscape, BuildError> {
        let mut land = match self.layout {
            Layout::Procedural(request, picture) => {
                random_terrain::build(request, picture, self.capacity, theme)?
            }
            Layout::Colour(request, picture, palette) => {
                island::build(request, picture, palette, self.capacity, theme)?
            }
        };
        land.terrain_theme_directory = directory;
        land.water_graphics_directory = format!("{root}\\water\\blue");
        land.setup_random_seed = self.setup_seed_after_map_selection;
        Ok(land)
    }
}

pub fn generate_landscape(
    source: LandscapeInput<'_>,
    limits: LandscapeBuildLimits,
    theme: &TerrainThemeGraphics,
    root: &str,
) -> Result<GeneratedLandscape, BuildError> {
    let plan = BuildPlan::resolve(source, limits);
    let directory = plan.directory(root)?;
    plan.build(theme, root, directory)
}

/// Build with the resource location already resolved by the host.
pub fn build_land_with_directory(
    source: LandscapeInput<'_>,
    limits: LandscapeBuildLimits,
    theme: &TerrainThemeGraphics,
    root: &str,
    directory: String,
) -> Result<GeneratedLandscape, BuildError> {
    BuildPlan::resolve(source, limits).build(theme, root, directory)
}
