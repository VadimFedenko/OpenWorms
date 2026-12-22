// SPDX-License-Identifier: 0BSD
use crate::{FormatError, Result};

#[derive(Clone, Copy)]
pub struct Rows<'a> {
    pub width: u16,
    pub height: u16,
    pub stride: usize,
    pub bytes: &'a [u8],
}

pub struct LandWrite<'a> {
    pub art: Rows<'a>,
    pub collision: Rows<'a>,
    pub display: Rows<'a>,
    pub border: i32,
    pub water_level_percentage: i32,
    pub placement_hole_quota: u16,
    pub placement_holes: &'a [(i32, i32)],
    pub palette: &'a [[u8; 3]],
    pub terrain_theme_directory: &'a [u8],
    pub water_graphics_directory: &'a [u8],
}

fn failure(offset: usize, reason: &'static str) -> FormatError {
    FormatError { offset, reason }
}

fn patch_length(out: &mut [u8], start: usize) -> Result<()> {
    let len = u32::try_from(out.len() - start)
        .map_err(|_| failure(start, "LND length exceeds 32 bits"))?;
    out[start + 4..start + 8].copy_from_slice(&len.to_le_bytes());
    Ok(())
}

fn rows<'a>(image: Rows<'a>, bytes_per_row: usize) -> Result<impl Iterator<Item = &'a [u8]>> {
    if image.stride < bytes_per_row
        || image
            .stride
            .checked_mul(usize::from(image.height))
            .is_none_or(|required| required > image.bytes.len())
    {
        return Err(failure(0, "LND picture rows are truncated"));
    }
    Ok((0..usize::from(image.height)).map(move |y| {
        let start = y * image.stride;
        &image.bytes[start..start + bytes_per_row]
    }))
}

fn image_header(out: &mut Vec<u8>, image: Rows<'_>, flags: u16) -> usize {
    let start = out.len();
    out.extend_from_slice(b"IMG\x1a\0\0\0\0");
    out.extend_from_slice(&flags.to_le_bytes());
    if flags & 0x8000 == 0 {
        dimensions(out, image);
    }
    start
}
fn dimensions(out: &mut Vec<u8>, image: Rows<'_>) {
    out.extend_from_slice(&image.width.to_le_bytes());
    out.extend_from_slice(&image.height.to_le_bytes());
}

/// Compact used nonzero foreground indices in file order; zero stays transparent.
pub fn compact_foreground_palette(
    art: Rows<'_>,
    colours: &[[u8; 3]],
) -> Result<([u8; 256], Vec<[u8; 3]>)> {
    let mut used = [false; 256];
    for row in rows(art, usize::from(art.width))? {
        for &index in row {
            used[usize::from(index)] = true;
        }
    }
    let mut rank = [0u8; 256];
    let mut palette = Vec::new();
    for index in 1..256 {
        if used[index] {
            let colour = colours
                .get(index - 1)
                .ok_or_else(|| failure(0, "LND art uses an unregistered colour"))?;
            palette.push(*colour);
            rank[index] = u8::try_from(palette.len())
                .map_err(|_| failure(0, "LND palette exceeds 255 colours"))?;
        }
    }
    Ok((rank, palette))
}

pub fn serialize_landscape(request: &LandWrite<'_>) -> Result<Vec<u8>> {
    if request.placement_holes.len() > 301 {
        return Err(failure(28, "LND spawn point count exceeds limit"));
    }
    let theme_length = u8::try_from(request.terrain_theme_directory.len())
        .map_err(|_| failure(0, "LND theme directory exceeds 255 bytes"))?;
    let water_length = u8::try_from(request.water_graphics_directory.len())
        .map_err(|_| failure(0, "LND water directory exceeds 255 bytes"))?;
    let (rank, palette) = compact_foreground_palette(request.art, request.palette)?;

    let mut out = b"LND\x1a\0\0\0\0".to_vec();
    for field in [
        u32::from(request.art.width),
        u32::from(request.art.height),
        u32::from_ne_bytes(request.border.to_ne_bytes()),
        u32::from_ne_bytes(request.water_level_percentage.to_ne_bytes()),
        u32::from(request.placement_hole_quota),
        u32::try_from(request.placement_holes.len()).unwrap_or_default(),
    ] {
        out.extend_from_slice(&field.to_le_bytes());
    }
    for &(x, y) in request.placement_holes {
        out.extend_from_slice(&x.to_le_bytes());
        out.extend_from_slice(&y.to_le_bytes());
    }
    let art = image_header(&mut out, request.art, 0x8008);
    out.extend_from_slice(
        &u16::try_from(palette.len())
            .unwrap_or_default()
            .to_le_bytes(),
    );
    for colour in palette {
        out.extend_from_slice(&colour);
    }
    dimensions(&mut out, request.art);
    for row in rows(request.art, usize::from(request.art.width))? {
        out.extend(row.iter().map(|&index| rank[usize::from(index)]));
    }
    patch_length(&mut out, art)?;
    for mask in [request.collision, request.display] {
        let start = image_header(&mut out, mask, 1);
        for row in rows(mask, usize::from(mask.width).div_ceil(8))? {
            out.extend_from_slice(row);
        }
        patch_length(&mut out, start)?;
    }
    out.push(theme_length);
    out.extend_from_slice(request.terrain_theme_directory);
    out.push(water_length);
    out.extend_from_slice(request.water_graphics_directory);
    patch_length(&mut out, 0)?;
    Ok(out)
}
