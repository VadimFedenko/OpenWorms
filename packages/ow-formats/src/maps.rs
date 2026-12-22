// SPDX-License-Identifier: 0BSD
use crate::{FormatError, Reader, Result};
use std::io::Cursor;

/// Replay map selectors precede the theme or point into the game's map library.
/// A numbered entry may be read even when the game mode cannot be launched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapSelector<'a> {
    Theme(i32),
    Seeded(u32),
    Named { seed: u32, name: &'a [u8] },
    Numbered { kind: i32, seed: u32, number: i32 },
}

pub fn map_selector(bytes: &[u8]) -> Result<MapSelector<'_>> {
    let mut r = Reader::new(bytes);
    let kind = r.i32()?;
    Ok(match kind {
        1.. => MapSelector::Theme(kind),
        -1 => MapSelector::Seeded(r.u32()?),
        -2 => {
            let seed = r.u32()?;
            r.check(r.rest.len() <= 32, "map name exceeds 32 bytes")?;
            MapSelector::Named { seed, name: r.rest }
        }
        -4 | -3 => MapSelector::Numbered {
            kind,
            seed: r.u32()?,
            number: r.i32()?,
        },
        _ => return Err(r.error("unknown map selector")),
    })
}

/// [Monochrome map and PNG metadata layout](https://worms2d.info/index.php?oldid=35453#File_Format_Specifications).
#[derive(Clone, Debug)]
pub struct LandscapeHeader {
    /// Land Seed (0x00 in LEV/BIT), distinct from Object Seed at 0x04.
    pub land_seed: u32,
    pub object_seed: u32,
    pub cavern: i32,
    pub land_style: i32,
    pub no_indestructible_borders: i32,
    pub object_percentage: i32,
    pub bridge_placement_percentage: i32,
    pub water_level_percentage: i32,
    pub soil_texture_index_and_version: u32,
    pub legacy_water_colour: i32,
    /// Worm Places in the map format: requested placement holes for worms, mines, drums and girders.
    pub placement_hole_quota: u16,
}

impl LandscapeHeader {
    pub fn terrain_theme_index_and_version(&self) -> (u32, i16) {
        let version = (self.soil_texture_index_and_version >> 16) as i16;
        let mut index = self.soil_texture_index_and_version & 65535;
        if (version == -1 && index == 26) || (version == 0 && index >= 26) {
            index += 1;
        }
        (index, version)
    }
}

#[derive(Clone, Debug)]
pub struct LandscapeDescriptor {
    pub header: LandscapeHeader,
    pub source: MapSource,
}

#[derive(Clone, Debug)]
pub enum MapSource {
    Generated,
    MonochromeBitmap(Vec<u8>),
    Png(LandscapePicture),
}

#[derive(Clone, Debug)]
pub struct LandscapePicture {
    pub header: LandscapeHeader,
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    pub palette: Vec<[u8; 3]>,
}

fn parse_file_header_fields(
    input: &mut Reader<'_>,
    placement_hole_quota: u16,
) -> Result<LandscapeHeader> {
    Ok(LandscapeHeader {
        land_seed: input.u32()?,
        object_seed: input.u32()?,
        cavern: input.i32()?,
        land_style: input.i32()?,
        no_indestructible_borders: input.i32()?,
        object_percentage: input.i32()?,
        bridge_placement_percentage: input.i32()?,
        water_level_percentage: input.i32()?,
        soil_texture_index_and_version: input.u32()?,
        legacy_water_colour: input.i32()?,
        placement_hole_quota,
    })
}

fn validate_header(input: Reader<'_>, header: &LandscapeHeader, embedded: bool) -> Result<()> {
    let (index, version) = header.terrain_theme_index_and_version();
    input.check((-2..=1).contains(&version), "invalid terrain version")?;
    input.check(embedded || index < 29, "invalid terrain index")?;
    input.check(header.placement_hole_quota <= 300, "invalid spawn quota")?;
    input.check(
        version < 0 || header.legacy_water_colour == 0,
        "nonzero reserved map header bytes",
    )?;
    Ok(())
}

pub fn parse_thm(bytes: &[u8]) -> Result<LandscapeDescriptor> {
    parse_descriptor(bytes, false)
}

/// BIT/LEV with an embedded archive uses a recording-local terrain index.
pub fn parse_embedded_thm(bytes: &[u8]) -> Result<LandscapeDescriptor> {
    parse_descriptor(bytes, true)
}

fn parse_descriptor(bytes: &[u8], embedded: bool) -> Result<LandscapeDescriptor> {
    let mut input = Reader::new(bytes);
    let kind = input.u32()?;
    match kind {
        1 | 2 => {
            let header = parse_file_header_fields(&mut input, 18)?;
            let source = if kind == 2 {
                MapSource::Generated
            } else {
                let mut picture = input;
                let magic = picture.take(4)?;
                let flags = picture.u32()?;
                let [one, width, height, first_row_stride, second_row_stride, two] = [
                    picture.u16()?,
                    picture.u16()?,
                    picture.u16()?,
                    picture.u16()?,
                    picture.u16()?,
                    picture.u16()?,
                ];
                let zero = picture.u32()?;
                let white = picture.u32()?;
                picture.check(
                    magic == b"LTRI"
                        && flags & !64 == 1
                        && one == 1
                        && width == 1920
                        && height == 696
                        && first_row_stride == second_row_stride
                        && two == 2
                        && zero == 0
                        && white == 0xffffff,
                    "invalid THM drawing header",
                )?;
                MapSource::MonochromeBitmap(input.rest.to_vec())
            };
            validate_header(input, &header, embedded)?;
            Ok(LandscapeDescriptor { header, source })
        }
        3 if !embedded => {
            let picture = parse_map_png(input.rest).map_err(|mut error| {
                error.offset += 4;
                error
            })?;
            Ok(LandscapeDescriptor {
                header: picture.header.clone(),
                source: MapSource::Png(picture),
            })
        }
        _ => Err(input.error("unknown map descriptor type")),
    }
}

pub fn parse_lev(bytes: &[u8]) -> Result<LandscapeHeader> {
    parse_file_header_fields(&mut Reader::new(bytes), 18)
}

pub fn parse_map_png(bytes: &[u8]) -> Result<LandscapePicture> {
    let mut input = Reader::new(bytes);
    let signature = input.take(8)?;
    input.check(signature == b"\x89PNG\r\n\x1a\n", "invalid PNG signature")?;
    let mut header = None;
    while !input.rest.is_empty() {
        let length = u32::from_be_bytes(input.array()?) as usize;
        let name = input.array::<4>()?;
        let mut chunk = input;
        let data = input.take(length)?;
        let crc = u32::from_be_bytes(input.array()?);
        if &name == b"IDAT" {
            break;
        }
        if header.is_none()
            && ((&name == b"waLV" && length >= 40) || (&name == b"w2lv" && length == 40))
        {
            chunk.check(length <= 42, "oversized map metadata chunk")?;
            chunk.check(
                png_chunk_crc(&name, data) == crc,
                "bad map metadata checksum",
            )?;
            let quota = u16::from_le_bytes([
                data.get(40).copied().unwrap_or(18),
                data.get(41).copied().unwrap_or(0),
            ]);
            let metadata = parse_file_header_fields(&mut chunk, quota)?;
            validate_header(chunk, &metadata, false)?;
            header = Some(metadata);
        }
    }
    let header = header.ok_or_else(|| input.error("PNG is missing map metadata"))?;
    let png_decode_error = |_| FormatError {
        offset: 8,
        reason: "invalid PNG data",
    };
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_limits(png::Limits {
        bytes: 256 * 1024 * 1024,
    });
    let mut reader = decoder.read_info().map_err(png_decode_error)?;
    let info = reader.info();
    let (width, height) = (info.width, info.height);
    input.check(
        info.color_type == png::ColorType::Indexed
            && info.bit_depth == png::BitDepth::Eight
            && !info.interlaced,
        "map PNG requires 8-bit noninterlaced indexed pixels",
    )?;
    let (max_width, maximum_image_height) = if header.cavern == 0 {
        (0x6f00, 0x7760)
    } else {
        (0x7f00, 0x7f60)
    };
    input.check(
        (640..max_width).contains(&width)
            && (32..maximum_image_height).contains(&height)
            && width % 8 == 0
            && height % 8 == 0,
        "invalid map PNG dimensions",
    )?;
    let palette: Vec<[u8; 3]> = info
        .palette
        .as_deref()
        .unwrap_or_default()
        .as_chunks::<3>()
        .0
        .to_vec();
    input.check(
        palette.first() == Some(&[0, 0, 0]) && palette.len() <= 113,
        "invalid map PNG palette",
    )?;
    let size = reader
        .output_buffer_size()
        .filter(|&size| size <= 128 * 1024 * 1024)
        .ok_or_else(|| input.error("map PNG exceeds pixel limit"))?;
    let mut pixels = vec![0; size];
    let frame = reader.next_frame(&mut pixels).map_err(png_decode_error)?;
    pixels.truncate(frame.buffer_size());
    reader.finish().map_err(png_decode_error)?;
    Ok(LandscapePicture {
        header,
        width,
        height,
        pixels,
        palette,
    })
}

fn png_chunk_crc(name: &[u8; 4], bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in name.iter().chain(bytes) {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb88320 & (0u32.wrapping_sub(crc & 1)));
        }
    }
    !crc
}

#[derive(Clone, Debug)]
pub struct TerrainDecorationInfo {
    pub weight: i32,
    pub behind: bool,
    pub stamp_display: bool,
    pub stamp_collision: bool,
    pub reserve: bool,
    pub anchor: u32,
}

fn index_file_separator(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n')
}

struct Tokens<'a> {
    data: &'a [u8],
    offset: usize,
}

impl<'a> Tokens<'a> {
    fn peek(&self) -> Option<u8> {
        self.data.get(self.offset).copied()
    }

    fn consume_separators(&mut self) {
        while let Some(byte) = self.peek() {
            if byte >= 128 {
                self.offset += 1;
                break;
            }
            if !index_file_separator(byte) {
                break;
            }
            self.offset += 1;
        }
    }

    fn token(&mut self) -> &'a [u8] {
        self.consume_separators();
        let start = self.offset;
        while self.offset - start < 31 {
            let Some(byte) = self.peek() else { break };
            if index_file_separator(byte) {
                break;
            }
            if byte >= 128 {
                let end = self.offset;
                self.offset += 1;
                return &self.data[start..end];
            }
            self.offset += 1;
        }
        &self.data[start..self.offset]
    }

    fn number(&mut self) -> u32 {
        self.consume_separators();
        let mut number: u32 = 0;
        while let Some(byte) = self.peek() {
            if byte >= 128 {
                self.offset += 1;
                break;
            }
            if !byte.is_ascii_digit() {
                break;
            }
            self.offset += 1;
            number = number.wrapping_mul(10).wrapping_add(u32::from(byte - b'0'));
        }
        number
    }
}

/// Read the names used by the game. A word longer than 31 bytes continues as
/// the next name; a theme uses at most 32 names.
pub fn parse_level_index(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut input = Tokens {
        data: bytes,
        offset: 0,
    };
    std::iter::from_fn(move || {
        let token = input.token();
        let name = ow_types::bytes_before_nul(token);
        (!token.is_empty() && name != b"!").then_some(name)
    })
    .take(32)
    .fuse()
}

pub fn parse_level_object_info(bytes: &[u8]) -> Result<TerrainDecorationInfo> {
    let mut input = Tokens {
        data: bytes,
        offset: 0,
    };
    let [weight, drawing, display, collision, reserve, anchor] =
        std::array::from_fn(|_| input.number());
    if anchor > 3 {
        return Err(FormatError {
            offset: input.offset,
            reason: "invalid level object anchor",
        });
    }
    Ok(TerrainDecorationInfo {
        weight: weight as i32,
        behind: drawing == 0,
        stamp_display: display != 0,
        stamp_collision: collision != 0,
        reserve: reserve != 0,
        anchor,
    })
}
