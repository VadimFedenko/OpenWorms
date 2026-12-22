// SPDX-License-Identifier: 0BSD
//! Stock PNG theme geometry. The replay itself supplies the surface pixels.

use super::{BRIDGE, EDGE, SOIL, TerrainFootprint, grass_profile, solid_tile, spawn_platform};
use crate::terrain_theme::TerrainThemeAssets;
use ow_sim::landgen::Picture;

/// Supplies the optional spawn platform and the rim/soil for terrain changes.
/// Modern PNGs do not texture the original surface or place scenery or bridges
/// across it. They read only the grass rim marker, not its edge profiles.
pub(crate) fn custom_theme(theme_name: &str) -> Option<TerrainThemeAssets> {
    grass_profile(theme_name)?;
    let mut rim = Picture::new(129, 1);
    rim.set(128, 0, 1);
    Some(TerrainThemeAssets {
        soil: Some(TerrainFootprint::new(solid_tile(), SOIL)),
        grass: Some(TerrainFootprint::new(rim, EDGE)),
        bridge: Some(TerrainFootprint::new(spawn_platform(), BRIDGE)),
        ..TerrainThemeAssets::default()
    })
}
