// SPDX-License-Identifier: 0BSD
use crate::{FormatError, Reader, Result};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontGlyph {
    pub left: u16,
    pub top: u16,
    pub width: u16,
    pub height: u16,
    pub pixels: Vec<u8>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Font {
    pub cell_height_pixels: u16,
    pub character_mapping: [u8; 256],
    pub colours: Vec<[u8; 3]>,
    pub glyphs: Vec<FontGlyph>,
    pub mapped_record: Vec<u8>,
    pub pixel_count_area: usize,
    pub record_byte_offsets: Vec<usize>,
}
impl Font {
    pub fn glyph(&self, character_code: u8) -> Option<&FontGlyph> {
        let index = self.character_mapping[usize::from(character_code)].checked_sub(1)?;
        self.glyphs.get(usize::from(index))
    }
    pub fn space_glyph_advance(&self) -> u16 {
        self.cell_height_pixels / 5 + 1
    }
}
pub fn decode_font(input: &[u8], mut register: impl FnMut([u8; 3]) -> u8) -> Result<Font> {
    let mut r = Reader::new(input);
    r.take(4)?;
    let declared_record_bytes = r.u32()?;
    r.take(2)?;
    let count = r.u16()?;
    r.check(count <= 255, "FNT palette exceeds 255 colours")?;
    let colours = r.take(3 * usize::from(count))?.as_chunks::<3>().0.to_vec();
    let mut dictionary = [0; 256];
    dictionary[0] = register([0; 3]);
    for (slot, &colour) in dictionary[1..].iter_mut().zip(&colours) {
        *slot = register(colour);
    }
    let character_mapping = r.array::<256>()?;
    let cell_height_pixels = r.u16()?;
    let number_of_glyphs = r.u16()?;
    r.check(
        cell_height_pixels <= 32767 && number_of_glyphs <= 32767,
        "negative FNT glyph count or cell height",
    )?;
    r.take(r.offset.next_multiple_of(4) - r.offset)?;
    let mut glyphs = Vec::new();
    let mut record_byte_offsets = Vec::new();
    for _ in 0..number_of_glyphs {
        let glyph = FontGlyph {
            left: r.u16()?,
            top: r.u16()?,
            width: r.u16()?,
            height: r.u16()?,
            pixels: Vec::new(),
        };
        r.check(
            i32::from(glyph.top) + i32::from(glyph.height) <= i32::from(cell_height_pixels),
            "FNT glyph extends below its cell",
        )?;
        record_byte_offsets.push(usize::try_from(r.u32()?).unwrap());
        glyphs.push(glyph);
    }
    let pixel_count_area = r.offset;
    let groups = declared_record_bytes
        .wrapping_sub(u32::try_from(pixel_count_area).unwrap())
        .cast_signed()
        / 4;
    r.check(groups > 0, "FNT contains no complete pixel groups")?;
    let pixel_group_bytes = usize::try_from(groups).unwrap() * 4;
    let pixels = r.take(pixel_group_bytes)?;
    r.check(
        pixels.iter().all(|&b| u16::from(b) <= count),
        "FNT pixel index exceeds palette",
    )?;
    r.check(
        character_mapping
            .iter()
            .all(|&b| u16::from(b) <= number_of_glyphs),
        "FNT character points outside glyph table",
    )?;
    let mut mapped_record = input.to_vec();
    for pixel in &mut mapped_record[pixel_count_area..pixel_count_area + pixel_group_bytes] {
        *pixel = dictionary[usize::from(*pixel)];
    }
    for (glyph, &offset) in glyphs.iter_mut().zip(&record_byte_offsets) {
        let size = usize::from(glyph.width) * usize::from(glyph.height);
        let start = pixel_count_area
            .checked_add(offset)
            .ok_or_else(|| r.error("FNT pixel offset overflow"))?;
        let end = start
            .checked_add(size)
            .ok_or_else(|| r.error("FNT pixel size overflow"))?;
        glyph.pixels = mapped_record
            .get(start..end)
            .ok_or_else(|| r.error("FNT glyph pixels outside record"))?
            .to_vec();
    }
    Ok(Font {
        cell_height_pixels,
        character_mapping,
        colours,
        glyphs,
        mapped_record,
        pixel_count_area,
        record_byte_offsets,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontSupplement {
    pub cell_height_pixels: i16,
    pub cell_row_count: usize,
    pub charset: Vec<u8>,
    pub intensities: Vec<u8>,
    pub glyphs: Vec<FontGlyph>,
}
pub fn decode_font_supplement(
    bytes: &[u8],
    cell_height_pixels: i16,
    charset: &[u8],
) -> Result<FontSupplement> {
    let size = usize::try_from(cell_height_pixels.max(0)).unwrap();
    let rows = size + usize::from(size >= 16);
    let cell_size_pixels = rows * size;
    let charset = ow_types::bytes_before_nul(charset);
    let mut glyphs = Vec::new();
    for index in 0..charset.len() {
        let start = index.saturating_mul(cell_size_pixels);
        let end = start.saturating_add(size * size).min(bytes.len());
        let present = bytes.get(start..end).unwrap_or_default();
        let (mut left, mut top, mut right, mut bottom) = (size, size, 0, 0);
        for (i, &value) in present.iter().enumerate() {
            if value != 0 {
                left = left.min(i % size);
                right = right.max(i % size);
                top = top.min(i / size);
                bottom = bottom.max(i / size);
            }
        }
        if left == size {
            return Err(FormatError {
                offset: start,
                reason: "blank FEX glyph cell",
            });
        }
        let mut pixels = Vec::new();
        for row in top..=bottom {
            for column in left..=right {
                pixels.push(
                    present
                        .get(row * size + column)
                        .copied()
                        .unwrap_or_default(),
                );
            }
        }
        let narrow = |value| u16::try_from(value).unwrap();
        glyphs.push(FontGlyph {
            left: narrow(left),
            top: narrow(top),
            width: narrow(right - left + 1),
            height: narrow(bottom - top + 1),
            pixels,
        });
    }
    Ok(FontSupplement {
        cell_height_pixels,
        cell_row_count: rows,
        charset: charset.to_vec(),
        intensities: bytes[..bytes
            .len()
            .min(cell_size_pixels.saturating_mul(charset.len()))]
            .to_vec(),
        glyphs,
    })
}
