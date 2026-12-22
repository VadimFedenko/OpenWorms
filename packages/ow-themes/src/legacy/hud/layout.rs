// SPDX-License-Identifier: 0BSD
use crate::Viewport;

pub(super) const TRANSPARENT: u32 = u32::MAX;

pub(super) fn logical_size(view: Viewport) -> (usize, usize) {
    let (width, height) = (view.width, view.height);
    if width < 640 || height < 480 {
        return (
            ((width as u64 * 480 / height as u64).clamp(640, 2560)) as usize,
            ((height as u64 * 640 / width as u64).clamp(480, 1440)) as usize,
        );
    }

    // Keep the native glyph pixels at ordinary sizes and double them on
    // high-resolution screens. Preserve a little extra space on odd sizes.
    let scale = (width / 1280).min(height / 720).clamp(1, 3);
    (width.div_ceil(scale), height.div_ceil(scale))
}

pub(super) struct HudProjection {
    view: Viewport,
    width: usize,
    height: usize,
}

impl HudProjection {
    pub fn new(view: Viewport, width: usize, height: usize) -> Self {
        Self {
            view,
            width,
            height,
        }
    }

    pub fn center_x(&self) -> i32 {
        self.view.center.0
    }

    pub fn screen(&self, x: i32, y: i32) -> (i32, i32) {
        let (x, y) = self.view.screen(x, y);
        let map = |p, from, to| {
            ((i64::from(p) * to as i64).div_euclid(from as i64))
                .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
        };
        (
            map(x, self.view.width, self.width),
            map(y, self.view.height, self.height),
        )
    }

    pub fn native_size(&self) -> bool {
        (self.width, self.height) == (self.view.width, self.view.height)
    }
    pub fn vertical_pixels(&self, pixels: i32) -> i32 {
        let scaled = (i64::from(pixels) * i64::from(self.view.zoom_256.max(1)))
            .saturating_mul(self.height as i64)
            / self.view.height as i64
            / 256;
        scaled.clamp(0, i64::from(i32::MAX / 4)) as i32
    }
}

pub(super) fn clamp_center(center: i32, width: i32, available: i32) -> i32 {
    let left = width / 2 + 4;
    center.clamp(left, (available - width - 7 + left).max(left))
}

pub(super) fn composite(
    source: &[u32],
    (logical_width, logical_height): (usize, usize),
    dest: &mut [u32],
    view: Viewport,
    x_samples: &mut Vec<usize>,
) {
    let sample = |i, src, dest| (i as u64 * src as u64 / dest as u64) as usize;
    x_samples.clear();
    x_samples.extend((0..view.width).map(|x| sample(x, logical_width, view.width)));
    for (y, row) in dest.chunks_exact_mut(view.width).enumerate() {
        let start = sample(y, logical_height, view.height) * logical_width;
        let source = &source[start..start + logical_width];
        for (pixel, &x) in row.iter_mut().zip(x_samples.iter()) {
            let src = source[x];
            if src != TRANSPARENT {
                *pixel = if src >> 24 == 0 {
                    src
                } else {
                    crate::raster::mix(*pixel, src, src >> 24)
                };
            }
        }
    }
}
