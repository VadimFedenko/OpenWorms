// SPDX-License-Identifier: 0BSD

use crate::pixel_rle::{align_to_dword, decode_pixels};
use crate::{Reader, Result};

// This budget caps decoded row storage, not dimensions or input length.
const IMG_ROW_STORAGE_LIMIT: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelRowAlignment {
    None,
    Dword,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub flags: u16,
    pub bits_per_pixel: u8,
    pub width: u16,
    pub height: u16,
    pub stride: usize,
    pub description: Vec<u8>,
    pub palette: Vec<[u8; 3]>,
    pub pixels: Vec<u8>,
}

impl Image {
    pub fn row(&self, y: u16) -> Option<&[u8]> {
        if y >= self.height {
            return None;
        }
        let start = usize::from(y) * self.stride;
        Some(&self.pixels[start..start + self.stride])
    }

    pub fn pixel(&self, x: i32, y: i32) -> u8 {
        if x < 0 || x >= i32::from(self.width) {
            return 0;
        }
        let Some(row) = u16::try_from(y).ok().and_then(|y| self.row(y)) else {
            return 0;
        };
        let x = x as usize;
        match self.bits_per_pixel {
            1 => (row[x / 8] >> (x & 7)) & 1,
            _ => row[x],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedImage {
    pub image: Image,
    pub size: usize,
}

/// Compatible with legacy uncompressed files that omit zero pixels at EOF.
/// Use `decode_img_picture_strict` to diagnose missing uncompressed rows.
pub fn decode_img_picture(
    input: &[u8],
    alignment: PixelRowAlignment,
    palette_index: impl FnMut([u8; 3]) -> u8,
) -> Result<DecodedImage> {
    read_image_limited(input, alignment, palette_index, IMG_ROW_STORAGE_LIMIT)
}

/// Require every uncompressed scanline. The offset identifies the first short row.
pub fn decode_img_picture_strict(
    input: &[u8],
    alignment: PixelRowAlignment,
    palette_index: impl FnMut([u8; 3]) -> u8,
) -> Result<DecodedImage> {
    read_picture(input, alignment, palette_index, IMG_ROW_STORAGE_LIMIT, true)
}

/// Limits the total bytes in decoded rows, excluding the format's 32-byte tail.
pub fn read_image_limited(
    input: &[u8],
    alignment: PixelRowAlignment,
    palette_index: impl FnMut([u8; 3]) -> u8,
    max_row_storage_bytes: usize,
) -> Result<DecodedImage> {
    read_picture(
        input,
        alignment,
        palette_index,
        max_row_storage_bytes,
        false,
    )
}

fn read_picture(
    input: &[u8],
    alignment: PixelRowAlignment,
    mut palette_index: impl FnMut([u8; 3]) -> u8,
    max_row_storage_bytes: usize,
    strict_rows: bool,
) -> Result<DecodedImage> {
    let mut reader = Reader::new(input);
    let magic = reader.array::<4>()?;
    reader.check(&magic == b"IMG\x1a", "invalid IMG magic")?;
    let length = reader.u32()? as usize;
    let before_flags = reader;
    let mut flags = reader.u16()?;
    let description = if flags & 0x3ff6 != 0 {
        reader = before_flags;
        let end = reader
            .rest
            .iter()
            .position(|&b| b == 0)
            .ok_or_else(|| reader.error("unterminated IMG description"))?;
        let description = reader.take(end)?.to_vec();
        reader.take(1)?;
        flags = reader.u16()?;
        description
    } else {
        Vec::new()
    };

    let contains_palette = flags & 0x8000 != 0;
    let mut palette = Vec::new();
    let mut table = [0; 256];
    if contains_palette {
        let count = usize::from(reader.u16()?);
        reader.check(count <= 254, "IMG palette exceeds 254 colors")?;
        for (index, rgb) in reader
            .take(count * 3)?
            .as_chunks::<3>()
            .0
            .iter()
            .enumerate()
        {
            let rgb = *rgb;
            palette.push(rgb);
            table[index + 1] = palette_index(rgb);
        }
    }
    let width = reader.u16()?;
    let height = reader.u16()?;
    let bits_per_pixel = flags.to_le_bytes()[0];
    reader.check(matches!(bits_per_pixel, 1 | 8), "unsupported IMG depth")?;
    let row_byte_count = (usize::from(bits_per_pixel) * usize::from(width)).div_ceil(8);
    let stride = row_byte_count.next_multiple_of(4);
    let rows = stride
        .checked_mul(usize::from(height))
        .ok_or_else(|| reader.error("IMG row storage size overflow"))?;
    reader.check(
        rows <= max_row_storage_bytes,
        "IMG decoded row storage exceeds the OpenWorms byte limit",
    )?;
    let capacity = rows
        .checked_add(32)
        .ok_or_else(|| reader.error("IMG buffer size overflow"))?;
    if alignment == PixelRowAlignment::Dword {
        align_to_dword(&mut reader)?;
    }

    let mut pixels;
    if flags & 0x4000 != 0 {
        reader.check(contains_palette, "compressed IMG lacks a palette")?;
        let end = length.min(input.len());
        reader.check(end >= reader.offset, "IMG length ends inside header")?;
        let compressed_data_len = end - reader.offset;
        reader.check(
            compressed_data_len <= 0xc_0000,
            "IMG compressed data exceeds limit",
        )?;
        let start = reader.offset;
        let mut compressed = Reader::new(reader.take(compressed_data_len)?);
        compressed.offset = start;
        pixels = decode_pixels(&mut compressed, &table, capacity)?;
        pixels.resize(capacity, 0);
    } else {
        let remap = bits_per_pixel == 8 && contains_palette;
        reader.check(!remap || rows != 0, "empty paletted IMG")?;
        pixels = vec![0; capacity];
        for y in 0..usize::from(height) {
            reader.check(
                !strict_rows || reader.rest.len() >= row_byte_count,
                "truncated IMG row",
            )?;
            let source = reader.take(row_byte_count.min(reader.rest.len()))?;
            let dest = &mut pixels[y * stride..y * stride + source.len()];
            if remap {
                for (pixel, &index) in dest.iter_mut().zip(source) {
                    *pixel = table[usize::from(index)];
                }
            } else {
                dest.copy_from_slice(source);
            }
        }
    }

    Ok(DecodedImage {
        image: Image {
            flags,
            bits_per_pixel,
            width,
            height,
            stride,
            description,
            palette,
            pixels,
        },
        size: reader.offset,
    })
}
