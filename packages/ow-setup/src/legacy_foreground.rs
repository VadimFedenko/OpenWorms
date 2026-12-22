//! Classic W:A loaded the generated LND into a new palette, separate from the
//! map builder's palette. Every live terrain writer needs this same indexing.
use crate::RoundSetupError;
use ow_formats::{
    dir::WaDirArchive,
    img::{PixelRowAlignment, decode_img_picture},
    land_write::{Rows, compact_foreground_palette},
};
use ow_sim::landgen::{FIRST_MASK_ONLY_TERRAIN_LOGIC, GeneratedLandscape, Picture};

const SPRITE_SLOTS: u8 = 105;
const WATER_SLOTS: u8 = 32;
const LAND_FIRST: u8 = 1 + SPRITE_SLOTS + WATER_SLOTS; // 0 is transparent.
const LAND_SLOTS: usize = 112;

#[derive(Default)]
pub(crate) struct LandPalette(Vec<[u8; 3]>);

impl LandPalette {
    pub(crate) fn index(&mut self, rgb: [u8; 3]) -> u8 {
        if let Some(i) = self.0.iter().position(|&old| old == rgb) {
            return LAND_FIRST + i as u8;
        }
        if self.0.len() == LAND_SLOTS {
            return 255;
        }
        let index = LAND_FIRST + self.0.len() as u8;
        self.0.push(rgb);
        index
    }

    pub(crate) fn image(
        &mut self,
        level: &WaDirArchive<'_>,
        name: &str,
    ) -> Result<Picture, RoundSetupError> {
        let data = level.record(level.find(name)?)?;
        let image =
            decode_img_picture(data, PixelRowAlignment::Dword, |rgb| self.index(rgb))?.image;
        if image.bits_per_pixel != 8 {
            return Err(RoundSetupError::InvalidResource(name.into()));
        }
        Ok(Picture {
            width: image.width,
            height: image.height,
            stride: image.stride,
            pixels: image.pixels,
        })
    }

    fn rgb_table(self) -> Vec<[u8; 3]> {
        let mut table = vec![[0; 3]; usize::from(LAND_FIRST) - 1];
        table.extend(self.0);
        table
    }
}

fn uses_level_resources(land: &GeneratedLandscape) -> bool {
    land.placement_hole_quota != 0 || land.palette.len() <= 64
}

/// Use the same old palette for the starting bitmap and its later crater writes.
pub(crate) fn bind_indexed(
    land: &mut GeneratedLandscape,
    logic: i32,
    read_surface: impl FnOnce(&str, &mut LandPalette) -> Result<(Picture, Picture), RoundSetupError>,
) -> Result<(u8, bool), RoundSetupError> {
    let unchanged = (0, uses_level_resources(land));
    if logic >= FIRST_MASK_ONLY_TERRAIN_LOGIC {
        return Ok(unchanged);
    }
    let art = &mut land.art;
    // Register the exact LND palette before World::start clears underwater rows.
    let (indices, colours) = compact_foreground_palette(
        Rows {
            width: art.width,
            height: art.height,
            stride: art.stride,
            bytes: &art.pixels,
        },
        &land.palette,
    )?;
    let mut bank = LandPalette::default();
    let mut file_to_runtime = [0; 256];
    for (index, rgb) in colours.into_iter().enumerate() {
        file_to_runtime[index + 1] = bank.index(rgb);
    }
    if file_to_runtime.contains(&255) {
        return Ok(unchanged);
    }
    // A PNG without level textures still uses the runtime foreground bank.
    // The 64-colour limit controls only the additional theme resources.
    let themed = land.placement_hole_quota != 0 || bank.0.len() <= 64;
    if themed {
        let (soil, grass) = read_surface(&land.terrain_theme_directory, &mut bank)?;
        let rim = grass.get(128, 0);
        if soil.pixels.contains(&255) || rim == 255 {
            return Ok(unchanged);
        }
        land.material.soil = Some(soil);
        land.material.destroyed_soil_border_colour_index = rim;
    }
    let width = usize::from(art.width);
    for row in art.pixels.chunks_exact_mut(art.stride) {
        for idx in &mut row[..width] {
            *idx = file_to_runtime[usize::from(indices[usize::from(*idx)])];
        }
    }
    land.palette = bank.rgb_table();
    Ok((LAND_FIRST - 1, themed))
}
