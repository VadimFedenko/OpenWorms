// SPDX-License-Identifier: 0BSD
use alloc::{vec, vec::Vec};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u16,
    pub height: u16,
    pub stride: usize,
    pub pixels: Vec<u8>,
}

#[derive(Clone, Copy)]
pub(crate) enum PixelPlacement {
    Overlay,
    OnlyEmpty,
}

impl Picture {
    pub fn new(width: u16, height: u16) -> Self {
        let stride = usize::from(width).next_multiple_of(4);
        Self {
            width,
            height,
            stride,
            pixels: vec![0; stride * usize::from(height)],
        }
    }

    pub fn from_pixels(width: u16, height: u16, pixels: &[u8]) -> Option<Self> {
        if pixels.len() != usize::from(width) * usize::from(height) {
            return None;
        }
        let mut picture = Self::new(width, height);
        if width != 0 {
            for (dst, src) in picture
                .pixels
                .chunks_exact_mut(picture.stride)
                .zip(pixels.chunks_exact(usize::from(width)))
            {
                dst[..src.len()].copy_from_slice(src);
            }
        }
        Some(picture)
    }

    /// Check the row stride and total byte length, not whether the image has any nonzero pixels.
    pub fn valid(&self) -> bool {
        self.stride >= usize::from(self.width)
            && self.stride.checked_mul(usize::from(self.height)) == Some(self.pixels.len())
    }

    fn pixel_offset(&self, x: i32, y: i32) -> Option<usize> {
        if x < 0 || y < 0 || x >= i32::from(self.width) || y >= i32::from(self.height) {
            return None;
        }
        Some(usize::try_from(y).ok()? * self.stride + usize::try_from(x).ok()?)
    }

    pub fn get(&self, x: i32, y: i32) -> u8 {
        self.pixel_offset(x, y)
            .and_then(|i| self.pixels.get(i))
            .copied()
            .unwrap_or(0)
    }

    pub fn set(&mut self, x: i32, y: i32, pixel: u8) {
        if let Some(slot) = self.pixel_offset(x, y).and_then(|i| self.pixels.get_mut(i)) {
            *slot = pixel;
        }
    }

    pub(crate) fn stamp_nonzero(
        &mut self,
        source: &Picture,
        [x, y]: [i32; 2],
        placement: PixelPlacement,
    ) {
        for row in 0..i32::from(source.height) {
            for col in 0..i32::from(source.width) {
                let tx = x.saturating_add(col);
                let ty = y.saturating_add(row);
                let pixel = source.get(col, row);
                if pixel != 0
                    && (matches!(placement, PixelPlacement::Overlay) || self.get(tx, ty) == 0)
                {
                    self.set(tx, ty, pixel);
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SolidPixelMask {
    width: u16,
    height: u16,
    stride: usize,
    bytes: Vec<u8>,
}

impl SolidPixelMask {
    pub fn new(width: u16, height: u16) -> Self {
        let stride = usize::from(width).div_ceil(8).next_multiple_of(4);
        Self {
            width,
            height,
            stride,
            bytes: vec![0; stride * usize::from(height)],
        }
    }

    pub fn from_bytes(width: u16, height: u16, stride: usize, bytes: Vec<u8>) -> Option<Self> {
        if stride < usize::from(width).div_ceil(8)
            || stride.checked_mul(usize::from(height))? != bytes.len()
        {
            return None;
        }
        Some(Self {
            width,
            height,
            stride,
            bytes,
        })
    }

    pub fn width(&self) -> u16 {
        self.width
    }
    pub fn height(&self) -> u16 {
        self.height
    }
    pub fn stride(&self) -> usize {
        self.stride
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub(crate) fn clear_row(&mut self, y: usize) {
        let start = y * self.stride;
        let end = start + usize::from(self.width / 8);
        self.bytes[start..end].fill(0);
        // Preserve padding bits used by legacy collision checks.
        if !self.width.is_multiple_of(8) {
            self.bytes[end] &= u8::MAX << (self.width % 8);
        }
    }

    fn pixel_bit_location(&self, x: i32, y: i32) -> Option<(usize, u8)> {
        if x < 0 || y < 0 || x >= i32::from(self.width) || y >= i32::from(self.height) {
            return None;
        }
        let x = usize::try_from(x).ok()?;
        Some((usize::try_from(y).ok()? * self.stride + x / 8, 1 << (x & 7)))
    }

    pub fn get(&self, x: i32, y: i32) -> bool {
        self.pixel_bit_location(x, y)
            .is_some_and(|(index, bit)| self.bytes[index] & bit != 0)
    }

    pub fn set(&mut self, x: i32, y: i32, solid: bool) {
        if let Some((index, bit)) = self.pixel_bit_location(x, y) {
            if solid {
                self.bytes[index] |= bit;
            } else {
                self.bytes[index] &= !bit;
            }
        }
    }

    /// Set bits covered by nonzero source pixels. Transparent source pixels leave old bits intact.
    pub fn stamp(&mut self, x: i32, y: i32, source: &Picture) {
        for row in 0..i32::from(source.height) {
            for col in 0..i32::from(source.width) {
                if source.get(col, row) != 0 {
                    self.set(x.saturating_add(col), y.saturating_add(row), true);
                }
            }
        }
    }
}

pub fn blit(destination: &mut Picture, x: i32, y: i32, source: &Picture, behind: bool) {
    let placement = if behind {
        PixelPlacement::OnlyEmpty
    } else {
        PixelPlacement::Overlay
    };
    destination.stamp_nonzero(source, [x, y], placement);
}

pub fn disc_rows(radius: i32, mut row: impl FnMut(i32, i32)) {
    let radius = i64::from(radius);
    for dy in 0..radius {
        let squared = radius * radius + radius - dy * (dy + 1);
        let half = i32::try_from(squared.isqrt()).unwrap_or(i32::MAX) - 1;
        let dy = i32::try_from(dy).unwrap_or(i32::MAX);
        row(-dy, half);
        if dy != 0 {
            row(dy, half);
        }
    }
}

pub fn rasterize_filled_circle(picture: &mut Picture, value: u8, x: i32, y: i32, radius: i32) {
    disc_rows(radius, |dy, half| {
        for col in x.saturating_sub(half)..=x.saturating_add(half) {
            picture.set(col, y.saturating_add(dy), value);
        }
    });
}
