// SPDX-License-Identifier: 0BSD
use crate::RoundSetupError;
use ow_formats::{
    dir::WaDirArchive,
    img::{Image, PixelRowAlignment, decode_img_picture},
    maps::{
        LandscapeDescriptor, LandscapeHeader, LandscapePicture, MapSource, parse_embedded_thm,
        parse_level_index, parse_level_object_info, parse_thm,
    },
};
use ow_sim::landgen::{
    Anchor, BuildError, ColourMapParameters, GeneratedLandscape, GrassEdgeAlignment,
    LandscapeBuildLimits, LandscapeInput, Picture, ProceduralMapParameters, TerrainDecoration,
    TerrainThemeGraphics, build_land_with_directory, island::register_landscape_palette,
    terrain_theme_directory,
};

const WA_DATA_DIRECTORY: &str = "Data";
// Includes the decoded storage for both copies of each decoration.
const THEME_OBJECT_PICTURE_BYTE_LIMIT: usize = 32 * 1024 * 1024;
const THEME_RASTER_LIMIT: usize = 64 * 1024 * 1024;

fn charge_raster(remaining: &mut usize, bytes: usize) -> Result<(), RoundSetupError> {
    *remaining = remaining
        .checked_sub(bytes)
        .ok_or_else(|| resource_error("terrain raster budget exceeded"))?;
    Ok(())
}

fn resource_error(name: impl Into<String>) -> RoundSetupError {
    RoundSetupError::InvalidResource(name.into())
}

pub(crate) fn indexed_terrain_picture(mut image: Image) -> Picture {
    if image.bits_per_pixel == 8 {
        image
            .pixels
            .truncate(image.stride * usize::from(image.height));
        if image.stride != 0 {
            for row in image.pixels.chunks_exact_mut(image.stride) {
                row[usize::from(image.width)..].fill(0);
            }
        }
        return Picture {
            width: image.width,
            height: image.height,
            stride: image.stride,
            pixels: image.pixels,
        };
    }
    let mut art = Picture::new(image.width, image.height);
    for y in 0..i32::from(image.height) {
        for x in 0..i32::from(image.width) {
            art.set(x, y, image.pixel(x, y));
        }
    }
    art
}

pub(crate) fn register(palette: &mut Vec<[u8; 3]>, rgb: [u8; 3]) -> u8 {
    if let Some(index) = palette.iter().position(|&entry| entry == rgb) {
        return u8::try_from(index + 1).unwrap_or(255);
    }
    if palette.len() == 255 {
        return 255;
    }
    palette.push(rgb);
    u8::try_from(palette.len()).unwrap_or(255)
}

fn optional_picture(
    archive: &WaDirArchive<'_>,
    record: &'static str,
    palette: &mut Vec<[u8; 3]>,
    remaining: &mut usize,
) -> Result<Option<Picture>, RoundSetupError> {
    let Ok(entry) = archive.find(record) else {
        return Ok(None);
    };
    let input = archive
        .record(entry)
        .map_err(|_| BuildError::TerrainThemeReadFailure(record))?;
    let read = decode_img_picture(input, PixelRowAlignment::Dword, |rgb| {
        register(palette, rgb)
    })
    .map_err(|_| BuildError::TerrainThemeReadFailure(record))?;
    // Packed 1-bit rows expand to one palette index per pixel.
    let expanded = usize::from(read.image.width)
        .next_multiple_of(4)
        .checked_mul(usize::from(read.image.height))
        .filter(|&bytes| bytes <= 16 << 20)
        .ok_or_else(|| resource_error(record))?;
    charge_raster(remaining, expanded)?;
    Ok(Some(indexed_terrain_picture(read.image)))
}

fn objects(
    archive: &WaDirArchive<'_>,
    palette: &mut Vec<[u8; 3]>,
    remaining: &mut usize,
) -> Result<Vec<TerrainDecoration>, RoundSetupError> {
    let index = archive
        .find("index.txt")
        .map_err(|_| BuildError::TerrainThemeReadFailure("index.txt"))?;
    let index = archive
        .record(index)
        .map_err(|_| BuildError::TerrainThemeReadFailure("index.txt"))?;
    let mut output = Vec::new();
    let mut picture_payload_bytes = 0usize;
    for name in parse_level_index(index) {
        let name =
            std::str::from_utf8(name).map_err(|_| resource_error("index.txt object name"))?;
        let info = archive
            .find(&format!("{name}.inf"))
            .and_then(|entry| archive.record(entry))
            .map_err(|_| resource_error(format!("{name}.inf")))?;
        let img = archive
            .find(&format!("{name}.img"))
            .and_then(|entry| archive.record(entry))
            .map_err(|_| resource_error(format!("{name}.img")))?;
        let read = decode_img_picture(img, PixelRowAlignment::Dword, |rgb| register(palette, rgb))?;
        let info = parse_level_object_info(info)?;
        if read.image.bits_per_pixel != 8 {
            return Err(resource_error(format!("{name}.img must be 8-bit")));
        }
        picture_payload_bytes += 2 * read.image.pixels.len();
        if picture_payload_bytes > THEME_OBJECT_PICTURE_BYTE_LIMIT {
            return Err(resource_error(format!(
                "{name}.img exceeds theme object budget"
            )));
        }
        // Original and mirrored art each carry two 8x8 coverage planes.
        let coverage = usize::from(read.image.width.div_ceil(8)).next_multiple_of(4)
            * usize::from(read.image.height.div_ceil(8));
        charge_raster(remaining, 2 * read.image.pixels.len() + 4 * coverage)?;
        let anchor = match info.anchor {
            0 => Anchor::Left,
            1 => Anchor::Right,
            2 => Anchor::Up,
            3 => Anchor::Down,
            _ => return Err(resource_error(format!("{name}.inf object anchor"))),
        };
        let mut object =
            TerrainDecoration::from_art(indexed_terrain_picture(read.image), anchor, info.weight);
        object.behind = info.behind;
        object.reserve = info.reserve;
        object.stamp_collision = info.stamp_collision;
        object.stamp_display = info.stamp_display;
        let mirrored = object.mirrored();
        output.push(object);
        output.push(mirrored);
    }
    Ok(output)
}

pub(crate) fn archive_theme(
    archive: &WaDirArchive<'_>,
    terrain: bool,
    placement_hole_quota: u16,
    mut palette: Vec<[u8; 3]>,
) -> Result<TerrainThemeGraphics, RoundSetupError> {
    let mut theme = TerrainThemeGraphics::default();
    let mut remaining = THEME_RASTER_LIMIT - 256 * 3;
    let mut picture = |record| optional_picture(archive, record, &mut palette, &mut remaining);
    if terrain {
        theme.texture = picture("text.img")?;
        if theme
            .texture
            .as_ref()
            .is_none_or(|image| image.pixels.len() < 256 * 256)
        {
            return Err(BuildError::TerrainThemeReadFailure("text.img").into());
        }
    }
    theme.soil = picture("soil.img")?;
    theme.grass = picture("grass.img")?;
    if placement_hole_quota != 0 {
        theme.left_bridge_sprite = picture("bridge-l.img")?;
        theme.bridge = picture("bridge.img")?;
        theme.right_bridge_sprite = picture("bridge-r.img")?;
    }
    if terrain {
        if theme.grass.is_none() {
            return Err(BuildError::TerrainThemeReadFailure("grass.img").into());
        }
        theme.objects = objects(archive, &mut palette, &mut remaining)?;
    }
    theme.palette = palette;
    Ok(theme)
}

fn grass_edge_alignment(header: &LandscapeHeader, capped_water: i32) -> GrassEdgeAlignment {
    if header.placement_hole_quota <= 18
        && capped_water.cast_unsigned() <= 50
        && matches!(header.terrain_theme_index_and_version().1, -2 | -1)
    {
        GrassEdgeAlignment::ImageBounds
    } else {
        GrassEdgeAlignment::OccupiedRows
    }
}

pub(crate) fn themed_descriptor(
    thm_bytes: &[u8],
    embedded: Option<&ow_formats::terrain_sync::EmbeddedTerrain>,
) -> Result<(LandscapeDescriptor, String), RoundSetupError> {
    if let Some(theme) = embedded {
        return Ok((
            parse_embedded_thm(thm_bytes)?,
            format!(r"{WA_DATA_DIRECTORY}\Level\{}", theme.name),
        ));
    }
    let map = parse_thm(thm_bytes)?;
    let directory = terrain_theme_directory(
        map.header.terrain_theme_index_and_version().0,
        matches!(map.source, MapSource::Png(_)),
        WA_DATA_DIRECTORY,
    )?;
    Ok((map, directory))
}

pub(crate) fn build_theme_map(
    map: LandscapeDescriptor,
    directory: String,
    setup_random_seed: u32,
    limits: LandscapeBuildLimits,
    load: impl FnOnce(&str, bool, u16, Vec<[u8; 3]>) -> Result<TerrainThemeGraphics, RoundSetupError>,
) -> Result<GeneratedLandscape, RoundSetupError> {
    let header = map.header;
    let (terrain_theme_index, _) = header.terrain_theme_index_and_version();
    let mut land = match map.source {
        MapSource::Png(map) => {
            build_colour_map(&header, map, limits, directory, |directory, palette| {
                load(directory, false, header.placement_hole_quota, palette)
            })?
        }
        MapSource::Generated | MapSource::MonochromeBitmap(_) => {
            let request = ProceduralMapParameters {
                land_seed: header.land_seed,
                object_seed: header.object_seed,
                terrain_theme_index,
                cavern: header.cavern,
                land_style: header.land_style,
                terrain_decoration_density_percent: header.object_percentage,
                bridge_placement_percentage: header.bridge_placement_percentage,
                water_level_percentage: header.water_level_percentage,
                grass_edge_alignment: grass_edge_alignment(
                    &header,
                    limits.cap_water(header.water_level_percentage),
                ),
                ..ProceduralMapParameters::default()
            };
            let theme = load(&directory, true, 18, Vec::new())?;
            if let MapSource::MonochromeBitmap(bytes) = map.source {
                let drawing = ow_formats::ltri::parse_ltri(&bytes)
                    .map_err(|_| BuildError::DrawnMapDecodeFailure)?;
                let pixels = Picture::from_pixels(drawing.width, drawing.height, &drawing.pixels)
                    .ok_or(BuildError::DrawnMapDecodeFailure)?;
                build_land_with_directory(
                    LandscapeInput::MonochromeBitmap {
                        request,
                        picture: &pixels,
                    },
                    limits,
                    &theme,
                    WA_DATA_DIRECTORY,
                    directory,
                )?
            } else {
                build_land_with_directory(
                    LandscapeInput::Generated(request),
                    limits,
                    &theme,
                    WA_DATA_DIRECTORY,
                    directory,
                )?
            }
        }
    };
    land.setup_random_seed = setup_random_seed;
    land.map_indestructible_border = Some(header.no_indestructible_borders == 0);
    Ok(land)
}

// Use the original untextured colour-map surface, not a stand-in for a theme.
fn untextured_png_theme(palette: Vec<[u8; 3]>) -> TerrainThemeGraphics {
    let mut grass = Picture::new(136, 16);
    grass.set(128, 0, 1);
    TerrainThemeGraphics {
        soil: Some(Picture::new(256, 256)),
        grass: Some(grass),
        palette,
        ..Default::default()
    }
}

// Only distinct colors used by opaque PNG pixels count toward the soil limit.
fn exceeds_themed_png_palette(
    pixels: &[u8],
    compact_slots: &[u8; 256],
    palette_entries: usize,
) -> bool {
    const THEMED_OPAQUE_COLORS: usize = 64;
    if palette_entries <= THEMED_OPAQUE_COLORS + 1 {
        return false;
    }
    let mut used = [false; 256];
    let mut count = 0;
    for &pixel in pixels {
        let slot = usize::from(pixel);
        if slot == 0 || slot >= palette_entries {
            continue;
        }
        let color = usize::from(compact_slots[slot]);
        if !used[color] {
            used[color] = true;
            count += 1;
            if count > THEMED_OPAQUE_COLORS {
                return true;
            }
        }
    }
    false
}

fn build_colour_map(
    header: &LandscapeHeader,
    map: LandscapePicture,
    limits: LandscapeBuildLimits,
    directory: String,
    load_theme: impl FnOnce(&str, Vec<[u8; 3]>) -> Result<TerrainThemeGraphics, RoundSetupError>,
) -> Result<GeneratedLandscape, RoundSetupError> {
    let width = u16::try_from(map.width).map_err(|_| BuildError::InvalidPictureDimensions)?;
    let height = u16::try_from(map.height).map_err(|_| BuildError::InvalidPictureDimensions)?;
    let picture = Picture::from_pixels(width, height, &map.pixels)
        .ok_or(BuildError::InvalidPictureDimensions)?;
    let (compact_slots, palette) = register_landscape_palette(&map.palette)?;
    let request = ColourMapParameters {
        // Preserve the current PNG placement input. WKB describes Object Seed for placement;
        // this path currently reads Land Seed and requires a separate compatibility investigation.
        // https://worms2d.info/index.php?oldid=35453
        placement_seed: header.land_seed,
        terrain_theme_index: header.terrain_theme_index_and_version().0,
        cavern_mode: header.cavern,
        water_level_percentage: header.water_level_percentage,
        placement_hole_quota: header.placement_hole_quota,
    };
    let theme = if request.placement_hole_quota == 0
        && exceeds_themed_png_palette(&picture.pixels, &compact_slots, map.palette.len())
    {
        untextured_png_theme(palette)
    } else {
        load_theme(&directory, palette)?
    };
    Ok(build_land_with_directory(
        LandscapeInput::Png {
            request,
            picture: &picture,
            palette: &map.palette,
        },
        limits,
        &theme,
        WA_DATA_DIRECTORY,
        directory,
    )?)
}

pub fn encode_land(land: &GeneratedLandscape) -> Result<Vec<u8>, RoundSetupError> {
    use ow_formats::land_write::{LandWrite, Rows, serialize_landscape};
    use ow_sim::landgen::SolidPixelMask;
    fn mask(mask: &SolidPixelMask) -> Rows<'_> {
        Rows {
            width: mask.width(),
            height: mask.height(),
            stride: mask.stride(),
            bytes: mask.bytes(),
        }
    }
    let art = &land.art;
    Ok(serialize_landscape(&LandWrite {
        art: Rows {
            width: art.width,
            height: art.height,
            stride: art.stride,
            bytes: &art.pixels,
        },
        collision: mask(&land.collision),
        display: mask(&land.render_visibility_mask),
        border: land.cavern_mode,
        water_level_percentage: land.water_level_percentage,
        placement_hole_quota: land.placement_hole_quota,
        placement_holes: &land.placement_holes,
        palette: &land.palette,
        terrain_theme_directory: land.terrain_theme_directory.as_bytes(),
        water_graphics_directory: land.water_graphics_directory.as_bytes(),
    })?)
}
