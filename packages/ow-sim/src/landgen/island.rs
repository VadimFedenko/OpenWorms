// SPDX-License-Identifier: 0BSD
use super::generator::LandscapeGenerator;
use super::pipeline::{PlacementHolePlan, finish};
use super::{BuildError, ColourMapParameters, GeneratedLandscape, Picture, TerrainThemeGraphics};
use alloc::vec::Vec;

pub fn register_landscape_palette(
    colours: &[[u8; 3]],
) -> Result<([u8; 256], Vec<[u8; 3]>), BuildError> {
    if colours.len() >= 256 {
        return Err(BuildError::PaletteCapacityExceeded);
    }
    let mut palette = Vec::new();
    let mut table = [0; 256];
    for (index, slot) in table.iter_mut().enumerate().take(colours.len() + 1).skip(1) {
        let rgb = colours.get(index).copied().unwrap_or([0; 3]);
        let entry = if let Some(index) = palette.iter().position(|&previous| previous == rgb) {
            index
        } else {
            palette.push(rgb);
            palette.len() - 1
        };
        *slot = u8::try_from(entry + 1).unwrap_or_default();
    }
    Ok((table, palette))
}

pub fn build(
    request: ColourMapParameters,
    picture: &Picture,
    colours: Option<&[[u8; 3]]>,
    limit: u16,
    theme: &TerrainThemeGraphics,
) -> Result<GeneratedLandscape, BuildError> {
    let (w, h) = (picture.width, picture.height);
    if !picture.valid() || w == 0 || h == 0 {
        return Err(BuildError::InvalidPictureDimensions);
    }
    if colours.is_some()
        && (!(640..32512).contains(&w) || !(32..32608).contains(&h) || w % 8 != 0 || h % 8 != 0)
    {
        return Err(BuildError::InvalidPictureDimensions);
    }
    if request.placement_hole_quota > 301 || limit > 301 {
        return Err(BuildError::SpawnPoolCapacityExceeded);
    }
    let mut art = Picture::new(w, h);
    let mut palette = theme.palette.clone();
    let index_mapping = if let Some(colours) = colours {
        let (mapping, map_palette) = register_landscape_palette(colours)?;
        if palette.is_empty() {
            palette = map_palette;
        }
        Some(mapping)
    } else {
        None
    };
    let width = usize::from(w);
    for (dst, src) in art
        .pixels
        .chunks_exact_mut(art.stride)
        .zip(picture.pixels.chunks_exact(picture.stride))
    {
        if let Some(mapping) = &index_mapping {
            for (out, &pixel) in dst[..width].iter_mut().zip(src) {
                *out = mapping[usize::from(pixel)];
            }
        } else {
            dst[..width].copy_from_slice(&src[..width]);
        }
    }
    let mut g = LandscapeGenerator::from_picture(art, theme, false, request.water_level_percentage);
    if colours.is_some() {
        g.masks();
    } else {
        g.build_collision_mask();
    }
    g.rng_state = request.placement_seed;
    finish(
        g,
        PlacementHolePlan {
            quota: request.placement_hole_quota,
            capacity: limit,
        },
        request.cavern_mode.clamp(0, 1),
        palette,
    )
}
