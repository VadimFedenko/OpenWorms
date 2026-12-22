// SPDX-License-Identifier: 0BSD
use crate::raster::{SpriteCanvas, mix};
use ow_formats::font::{FontGlyph, decode_font, decode_font_supplement};

use std::rc::Rc;

struct GlyphSet {
    atlas_offsets: Box<[crate::canvas::Cached]>,
    height: u16,
    character_mapping: [u8; 256],
    base_glyphs: Vec<FontGlyph>,
    extended_glyphs: Vec<(u8, FontGlyph)>,
}

pub(super) struct Face {
    glyphs: Rc<GlyphSet>,
    palettes: [crate::canvas::Cached; 2],
    palette: [u32; 256],
    colour: u32,
}

fn extension_codes() -> Vec<u8> {
    // Character cells in W:A's FontExt files, including the Return arrow.
    [0xbf, 0xa1]
        .into_iter()
        .chain(0x80..=0x94)
        .chain(0x96..=0x9e)
        .chain([0xa2])
        .chain(0xa5..=0xb8)
        .chain([10])
        .chain(0xb9..=0xbe)
        .collect()
}

impl Face {
    pub fn new(record: &[u8], extension: Option<&[u8]>, colour: u32) -> Option<Self> {
        let mut palette = [0; 256];
        let mut next = 0usize;
        let base = decode_font(record, |[r, g, b]| {
            palette[next] = u32::from_be_bytes([0, r, g, b]);
            next += 1;
            (next - 1) as u8
        })
        .ok()?;
        if base.cell_height_pixels == 0 || base.cell_height_pixels > 64 {
            return None;
        }
        let extended_glyphs = extension
            .and_then(|data| {
                decode_font_supplement(data, base.cell_height_pixels as i16, &extension_codes())
                    .ok()
            })
            .map(|extra| extra.charset.into_iter().zip(extra.glyphs).collect())
            .unwrap_or_default();
        Some(Self {
            glyphs: Rc::new(GlyphSet {
                atlas_offsets: (0..256).map(|_| Default::default()).collect(),
                height: base.cell_height_pixels,
                character_mapping: base.character_mapping,
                base_glyphs: base.glyphs,
                extended_glyphs,
            }),
            palettes: Default::default(),
            palette,
            colour,
        })
    }

    pub fn tinted(&self, colour: u32) -> Self {
        Self {
            glyphs: Rc::clone(&self.glyphs),
            palettes: Default::default(),
            palette: self.palette.map(|pixel| mix(0, colour, (pixel & 255) + 1)),
            colour,
        }
    }

    pub fn height(&self) -> i32 {
        self.glyphs.height.into()
    }

    pub fn width(&self, bytes: &[u8]) -> i32 {
        self.layout(None, 0, 0, bytes)
    }

    pub fn fit<'a>(&self, bytes: &'a [u8], limit: i32) -> &'a [u8] {
        let mut width = 0;
        let count = bytes
            .iter()
            .take_while(|byte| {
                width += self.width(std::slice::from_ref(*byte));
                width <= limit
            })
            .count();
        &bytes[..count]
    }

    pub fn draw(&self, canvas: &mut SpriteCanvas<'_>, x: i32, y: i32, bytes: &[u8]) {
        self.layout(Some(canvas), x, y, bytes);
    }

    fn mapped_code(&self, ch: char) -> Option<u8> {
        let code = ow_scene::legacy_character(ch)?;
        (ch.is_ascii()
            || self.glyphs.character_mapping[code as usize] != 0
            || self.glyphs.extended_glyphs.iter().any(|&(c, _)| c == code)
            || ch.is_control())
        .then_some(code)
    }

    pub fn width_text(&self, text: &str) -> i32 {
        text.chars()
            .map(|ch| self.mapped_code(ch).map_or(6, |code| self.width(&[code])))
            .sum()
    }

    pub fn draw_text(&self, canvas: &mut SpriteCanvas<'_>, mut x: i32, y: i32, text: &str) {
        for ch in text.chars() {
            if let Some(code) = self.mapped_code(ch) {
                x += self.layout(Some(canvas), x, y, &[code]);
            } else {
                let mut part = [0; 4];
                crate::font::draw_text(
                    canvas,
                    x,
                    y + (self.height() - 7) / 2,
                    ch.encode_utf8(&mut part),
                    1,
                    self.colour,
                );
                x += 6;
            }
        }
    }

    fn layout(
        &self,
        mut target: Option<&mut SpriteCanvas<'_>>,
        left: i32,
        y: i32,
        bytes: &[u8],
    ) -> i32 {
        let mut x = left;
        for &code in bytes {
            let extended = self
                .glyphs
                .extended_glyphs
                .iter()
                .find_map(|(character, glyph)| (*character == code).then_some(glyph));
            let base = || {
                let index = self.glyphs.character_mapping[usize::from(code)].checked_sub(1)?;
                self.glyphs.base_glyphs.get(usize::from(index))
            };
            let Some(glyph) = extended.or_else(base) else {
                x += i32::from(self.glyphs.height / 5 + 1);
                continue;
            };
            let w = usize::from(glyph.width);
            if let Some(canvas) = target.as_deref_mut()
                && w != 0
            {
                if let Some(c) = &mut canvas.commands {
                    let extra = extended.is_some();
                    let palette = self.palettes[usize::from(extra)].get(c, |c| {
                        if extra {
                            c.palette((0..256).map(|p| mix(0, self.colour, p + 1)))
                        } else {
                            c.palette(self.palette)
                        }
                    });
                    let pixels = self.glyphs.atlas_offsets[usize::from(code)]
                        .get(c, |c| c.bytes(&glyph.pixels));
                    c.layer(
                        [
                            x,
                            y + i32::from(glyph.top),
                            w as i32,
                            (glyph.pixels.len() / w) as i32,
                        ],
                        crate::canvas::Layer::Blit,
                        [pixels, palette, w as i32],
                        [0; 4],
                    );
                } else {
                    for (j, row) in glyph.pixels.chunks_exact(w).enumerate() {
                        for (i, &p) in row.iter().enumerate() {
                            if p == 0 {
                                continue;
                            }
                            let color = if extended.is_some() {
                                mix(0, self.colour, u32::from(p) + 1)
                            } else {
                                self.palette[p as usize]
                            };
                            canvas.set(x + i as i32, y + i32::from(glyph.top) + j as i32, color);
                        }
                    }
                }
            }
            x += w as i32 + 1;
        }
        x - left
    }
}
