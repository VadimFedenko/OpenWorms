// SPDX-License-Identifier: 0BSD

use crate::Viewport;
use crate::raster::{Color, SpriteCanvas, rgb};
use ow_scene::Scene;

pub(crate) struct Land {
    pub background: bool,
    columns: Vec<i32>,
    pub(crate) colours: MaskColours,
}

impl Land {
    pub fn new(colours: MaskColours, background: bool) -> Self {
        Self {
            colours,
            background,
            columns: Vec::new(),
        }
    }

    pub fn draw(&mut self, canvas: &mut SpriteCanvas<'_>, scene: &Scene<'_>, view: Viewport) {
        if self.background && scene.display.sky_visible() {
            self.sky(canvas, scene.display.banded_sky());
        } else {
            canvas.pixels.fill(self.colours.empty);
        }
        self.water(canvas, scene, view);
        self.terrain(canvas, scene, view);
    }

    pub(crate) fn sky(&self, canvas: &mut SpriteCanvas<'_>, bands: bool) {
        if bands {
            for i in 0..8 {
                let top = canvas.height * i / 8;
                let step = |shift: u32| ((self.colours.sky >> shift) & 255) * i as u32 / 7;
                canvas.rect(
                    0,
                    top,
                    canvas.width,
                    canvas.height * (i + 1) / 8 - top,
                    rgb(step(16), step(8), step(0)),
                );
            }
            return;
        }
        if let Some(c) = &mut canvas.commands {
            return c.layer(
                [0, 0, canvas.width, canvas.height],
                crate::canvas::Layer::Gradient,
                [self.colours.sky as i32, 0, 0],
                [0; 4],
            );
        }
        let height = i64::from((canvas.height - 1).max(1));
        for (y, row) in canvas.rows_mut().enumerate() {
            let step =
                |shift| ((y as i64 * i64::from((self.colours.sky >> shift) & 255)) / height) as u32;
            row.fill(rgb(step(16_u32), step(8), step(0)));
        }
    }

    pub(crate) fn water(&self, canvas: &mut SpriteCanvas<'_>, scene: &Scene<'_>, view: Viewport) {
        let surface = crate::raster::mix(self.colours.surface, 0xffffff, scene.hud.water_flash);
        let water = crate::raster::mix(self.colours.water, 0xffffff, scene.hud.water_flash);
        let top = view.screen(0, scene.water_surface_y_px).1;
        if canvas.commands.is_some() {
            canvas.rect(0, top, canvas.width, 1, surface);
            return canvas.rect(0, top + 1, canvas.width, canvas.height - top - 1, water);
        }
        for (y, row) in canvas.rows_mut().enumerate().skip(top.max(0) as usize) {
            row.fill(if y as i32 == top { surface } else { water });
        }
    }

    pub(crate) fn terrain(
        &mut self,
        canvas: &mut SpriteCanvas<'_>,
        scene: &Scene<'_>,
        view: Viewport,
    ) {
        let (bits, stride) = scene.landscape_bits();
        if stride == 0 {
            return;
        }
        if let Some(c) = &mut canvas.commands {
            return c.layer(
                [0, 0, canvas.width, canvas.height],
                crate::canvas::Layer::Solid,
                [
                    self.colours.terrain as i32,
                    self.colours.submerged as i32,
                    0,
                ],
                [
                    scene.width,
                    scene.height,
                    stride as i32,
                    scene.water_surface_y_px,
                ],
            );
        }
        self.columns.clear();
        self.columns
            .extend((0..canvas.width).map(|x| view.world(x, 0).0));
        let left = self.columns.partition_point(|&x| x < 0);
        let right = self.columns.partition_point(|&x| x < scene.width);
        let columns = &self.columns[left..right];
        for (sy, row) in canvas.rows_mut().enumerate() {
            let y = view.world(0, sy as i32).1;
            if y < 0 {
                continue;
            }
            if y >= scene.height {
                break;
            }
            let start = y as usize * stride;
            let mask = &bits[start..start + stride];
            let color = if y >= scene.water_surface_y_px {
                self.colours.submerged
            } else {
                self.colours.terrain
            };
            let pixels = &mut row[left..right];
            if let Some(&first_x) = columns.first()
                && view.zoom_256 == 256
            {
                paint_mask_span(pixels, mask, first_x as usize, color);
            } else {
                for (&x, pixel) in columns.iter().zip(pixels) {
                    if mask[(x >> 3) as usize] & (1 << (x & 7)) != 0 {
                        *pixel = color;
                    }
                }
            }
        }
    }
}

// At native scale eight neighboring pixels share a mask byte.
fn paint_mask_span(mut pixels: &mut [Color], mask: &[u8], mut x: usize, color: Color) {
    while !pixels.is_empty() {
        let bit = x % 8;
        let width = (8 - bit).min(pixels.len());
        let (span, rest) = pixels.split_at_mut(width);
        match mask[x / 8] {
            0 => {}
            0xff => span.fill(color),
            byte => {
                for (i, pixel) in span.iter_mut().enumerate() {
                    if byte & (1 << (bit + i)) != 0 {
                        *pixel = color;
                    }
                }
            }
        }
        pixels = rest;
        x += width;
    }
}

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MaskColours {
    pub empty: u32,
    pub sky: u32,
    pub surface: u32,
    pub water: u32,
    pub terrain: u32,
    pub submerged: u32,
}
