// SPDX-License-Identifier: 0BSD
use crate::{Reader, Result};

// Only game mode can expand packed or run-length encoded pixels.
const MAX_GAME_MODE_PIXELS: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Windows,
    Game,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bmp {
    pub width: usize,
    pub height: usize,
    pub source_sample_bits: u16,
    pub colours: Vec<[u8; 3]>,
    pub pixels: Vec<u8>,
}
fn index(row: &[u8], x: usize, bits: u16) -> u8 {
    match bits {
        8 => row[x],
        4 => packed_pixel_nibble(row[x / 2], x),
        _ => 1 & (row[x / 8] >> (7 - x % 8)),
    }
}
fn packed_pixel_nibble(byte: u8, x: usize) -> u8 {
    if x.is_multiple_of(2) {
        byte >> 4
    } else {
        byte & 15
    }
}

fn decode_runs(r: &mut Reader<'_>, width: usize, height: usize, bits: u16) -> Result<Vec<u8>> {
    let packed = bits == 4;
    let capacity = if packed { width * 4 + 28 } else { width };
    let mut output = vec![None; width * height];
    let mut scratch = vec![None; width];
    for row in output.chunks_exact_mut(width).rev() {
        if !packed {
            scratch.fill(None);
        }
        let mut x = 0usize;
        let terminator = loop {
            let count = usize::from(r.u8()?);
            let value = r.u8()?;
            if count == 0 && value < 3 {
                break value;
            }
            let run = if count == 0 {
                usize::from(value)
            } else {
                count
            };
            r.check(x + run <= capacity, "BMP run exceeds row buffer")?;
            // The game accepts runs past the visible part of a packed row.
            let visible = &mut scratch[x.min(width)..(x + run).min(width)];
            if count == 0 {
                let bytes = if packed { run.div_ceil(2) } else { run };
                let literal = r.take(bytes)?;
                for (i, pixel) in visible.iter_mut().enumerate() {
                    *pixel = Some(index(literal, i, bits));
                }
                if bytes & 1 != 0 {
                    let _ = r.u8();
                }
            } else {
                for (i, pixel) in visible.iter_mut().enumerate() {
                    *pixel = Some(if packed {
                        packed_pixel_nibble(value, i)
                    } else {
                        value
                    });
                }
            }
            x += run;
        };
        // A delta ends game BMP decoding without committing a packed row.
        if !packed || terminator != 2 {
            row.copy_from_slice(&scratch[..width]);
        }
        if terminator != 0 {
            break;
        }
    }
    output
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| r.error("unwritten BMP pixels"))
}

pub fn decode_bmp_picture(file: &[u8], mode: Mode) -> Result<Bmp> {
    let mut r = Reader::new(file);
    let magic = r.array::<2>()?;
    r.check(magic == *b"BM", "invalid BMP signature")?;
    r.take(8)?;
    let offset = usize::try_from(r.u32()?).unwrap();
    let info = usize::try_from(r.u32()?).unwrap();
    let width = r.i32()?;
    let height = r.i32()?;
    let planes = r.u16()?;
    let bits = r.u16()?;
    let compression = r.u32()?;
    r.take(12)?;
    let palette_colours_used = r.u32()?;
    r.take(4)?;
    let windows = mode == Mode::Windows;
    if windows {
        r.check(
            matches!(info, 40 | 108 | 124) && planes == 1 && bits == 8 && compression == 0,
            "unsupported Windows BMP layout",
        )?;
    } else {
        r.check(
            info >= 40 && matches!(bits, 1 | 4 | 8),
            "unsupported game BMP layout",
        )?;
    }
    r.check(width > 0 && height > 0, "invalid bottom-up BMP dimensions")?;
    let (width, height) = (
        usize::try_from(width).unwrap(),
        usize::try_from(height).unwrap(),
    );
    let area = width
        .checked_mul(height)
        .ok_or_else(|| r.error("BMP dimensions overflow"))?;
    let count = match palette_colours_used {
        0 => 1u32 << bits,
        0x80000000.. if !windows => 0,
        value => value,
    };
    r.check(count <= 256, "BMP palette exceeds 256 colours")?;
    let palette_at = if windows { 14 + info } else { 54 };
    let table_end_offset = palette_at + usize::try_from(count).unwrap() * 4;
    let colours = file
        .get(palette_at..table_end_offset)
        .ok_or_else(|| r.error("truncated BMP palette"))?
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&[b, g, r, _]| [r, g, b])
        .collect::<Vec<_>>();
    let offset = if windows && offset == 0 {
        table_end_offset
    } else {
        offset
    };
    let data = file
        .get(offset..)
        .ok_or_else(|| r.error("BMP pixels outside file"))?;
    let rle = compression != 0 && bits != 1;
    r.check(
        windows || area <= MAX_GAME_MODE_PIXELS,
        "BMP decoded pixel count exceeds the OpenWorms limit",
    )?;
    let mut pixels = if rle {
        r.check(
            area <= data.len().saturating_mul(128),
            "BMP stream too short to fill pixels",
        )?;
        let mut input = Reader::new(data);
        input.offset = offset;
        decode_runs(&mut input, width, height, bits)?
    } else {
        let row = width
            .checked_mul(usize::from(bits))
            .ok_or_else(|| r.error("BMP row width overflow"))?
            .div_ceil(8);
        let stride = row.next_multiple_of(4);
        let wanted = (height - 1)
            .checked_mul(stride)
            .and_then(|v| v.checked_add(if windows { stride } else { row }))
            .ok_or_else(|| r.error("BMP frame size overflow"))?;
        r.check(data.len() >= wanted, "truncated BMP rows")?;
        let mut pixels = Vec::with_capacity(area);
        for scanline in data[..wanted].chunks(stride).rev() {
            pixels.extend((0..width).map(|x| index(scanline, x, bits)));
        }
        pixels
    };
    if windows {
        let lookup = colours
            .iter()
            .map(|rgb| u8::try_from(colours.iter().position(|v| v == rgb).unwrap()).unwrap())
            .collect::<Vec<_>>();
        for pixel in &mut pixels {
            *pixel = *lookup
                .get(usize::from(*pixel))
                .ok_or_else(|| r.error("BMP pixel index exceeds palette"))?;
        }
    }
    Ok(Bmp {
        width,
        height,
        source_sample_bits: bits,
        colours,
        pixels,
    })
}

/// Maps palette entries using the original binary32 weights, represented
/// exactly on a common denominator of 2^24.
pub fn remap_palette_indices(picture: &Bmp, target: &[[u8; 3]; 256]) -> Result<Vec<u8>> {
    if picture.colours.as_slice() == target {
        return Ok(picture.pixels.clone());
    }
    let lookup = picture
        .colours
        .iter()
        .map(|&source| {
            target
                .iter()
                .enumerate()
                .min_by_key(|(_, rgb)| {
                    let red = u64::from(rgb[0].abs_diff(source[0]));
                    let green = u64::from(rgb[1].abs_diff(source[1]));
                    let blue = u64::from(rgb[2].abs_diff(source[2]));
                    (red * 16_777_216 + green * 20_132_660 + blue * 13_421_773) >> 24
                })
                .map_or(0, |(index, _)| u8::try_from(index).unwrap())
        })
        .collect::<Vec<_>>();
    picture
        .pixels
        .iter()
        .enumerate()
        .map(|(offset, &index)| {
            lookup
                .get(usize::from(index))
                .copied()
                .ok_or(crate::FormatError {
                    offset,
                    reason: "BMP pixel index exceeds remap palette",
                })
        })
        .collect()
}
