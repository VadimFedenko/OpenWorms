// SPDX-License-Identifier: 0BSD
use crate::{
    Reader, Result,
    img::{Image, PixelRowAlignment, read_image_limited},
};

// A landscape stores whole-map images; each image has its own decoded row budget.
const LAND_IMAGE_ROW_STORAGE_LIMIT: usize = 256 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct Land {
    pub magic: u32,
    pub file_byte_count: u32,
    pub width: u32,
    pub height: u32,
    pub border: u32,
    pub water_level_percentage: u32,
    /// Raw LND word preceding the placement count. The generator writes its requested quota here.
    /// Older data may contain other values; see [Land Data file](https://worms2d.info/index.php?oldid=31406).
    pub placement_quota_hint: u32,
    pub placement_holes: Vec<(i32, i32)>,
    pub art: Image,
    pub collision: Option<Image>,
    pub mask: Option<Image>,
    pub terrain_theme_directory: Vec<u8>,
    pub water_graphics_directory: Vec<u8>,
}

pub fn parse_land(bytes: &[u8], mut palette_index: impl FnMut([u8; 3]) -> u8) -> Result<Land> {
    let mut input = Reader::new(bytes);
    let magic = input.u32()?;
    let file_byte_count = input.u32()?;
    let width = input.u32()?;
    let height = input.u32()?;
    let border = input.u32()?;
    let water_level_percentage = input.u32()?;
    let placement_quota_hint = input.u32()?;
    let count = input.u32()?;
    input.check(count <= 301, "LND spawn point count exceeds limit")?;
    let placement_holes = (0..count)
        .map(|_| Ok((input.i32()?, input.i32()?)))
        .collect::<Result<_>>()?;
    let mut image = || {
        let decoded = read_image_limited(
            input.rest,
            PixelRowAlignment::None,
            &mut palette_index,
            LAND_IMAGE_ROW_STORAGE_LIMIT,
        )
        .map_err(|mut error| {
            error.offset += input.offset;
            error
        })?;
        input.take(decoded.size)?;
        Ok(decoded.image)
    };
    let art = image()?;
    let collision = Some(image()?).filter(|image| image.bits_per_pixel == 1);
    let mask = Some(image()?).filter(|image| image.bits_per_pixel == 1);
    let mut directory = || {
        if input.rest.is_empty() {
            Ok(Vec::new())
        } else {
            input.counted(255)
        }
    };
    let terrain_theme_directory = directory()?;
    let water_graphics_directory = directory()?;
    Ok(Land {
        magic,
        file_byte_count,
        width,
        height,
        border,
        water_level_percentage,
        placement_quota_hint,
        placement_holes,
        art,
        collision,
        mask,
        terrain_theme_directory,
        water_graphics_directory,
    })
}
