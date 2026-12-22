// SPDX-License-Identifier: 0BSD
use super::Picture;
use alloc::vec::Vec;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Debug)]
pub struct TerrainDecoration {
    pub art: Picture,
    pub fit: Picture,
    pub collision_coverage: Picture,
    pub stamp_collision: bool,
    pub stamp_display: bool,
    pub reserve: bool,
    pub weight: i32,
    pub anchor: Anchor,
    pub behind: bool,
}

#[derive(Clone, Debug, Default)]
pub struct TerrainThemeGraphics {
    pub texture: Option<Picture>,
    pub soil: Option<Picture>,
    pub grass: Option<Picture>,
    pub left_bridge_sprite: Option<Picture>,
    pub bridge: Option<Picture>,
    pub right_bridge_sprite: Option<Picture>,
    pub objects: Vec<TerrainDecoration>,
    pub palette: Vec<[u8; 3]>,
}

impl TerrainThemeGraphics {
    /// Owned grass image; a zero spawn quota with more than 65 colours uses a rim swatch.
    pub fn island_grass(&self, placement_hole_quota: u16, colours: usize) -> Option<Picture> {
        if placement_hole_quota != 0 || colours <= 65 {
            return self.grass.clone();
        }
        let mut grass = Picture::new(136, 16);
        grass.set(128, 0, 1);
        Some(grass)
    }
}

impl TerrainDecoration {
    pub fn from_art(art: Picture, anchor: Anchor, weight: i32) -> Self {
        let w = art.width.div_ceil(8);
        let h = art.height.div_ceil(8);
        let mut collision_coverage = Picture::new(w, h);
        let mut fit = Picture::new(w, h);
        let (w, h) = (i32::from(w), i32::from(h));
        for y in 0..h {
            for x in 0..w {
                let occupied_pixel_count = (0..8)
                    .flat_map(|dy| (0..8).map(move |dx| (dx, dy)))
                    .filter(|&(dx, dy)| art.get(x * 8 + dx, y * 8 + dy) != 0)
                    .count();
                collision_coverage.set(
                    x,
                    y,
                    match occupied_pixel_count {
                        0 => b'0',
                        64 => b'2',
                        _ => b'1',
                    },
                );
                fit.set(
                    x,
                    y,
                    if occupied_pixel_count == 0 {
                        b'1'
                    } else {
                        b'0'
                    },
                );
            }
        }
        let (span, depth) = match anchor {
            Anchor::Left | Anchor::Right => (h, w),
            Anchor::Up | Anchor::Down => (w, h),
        };
        let solid = ((span + depth) / 16).max(1);
        let free = ((span + depth) / 8).max(1);
        for layer in 0..(depth - 1).min(solid + free) {
            for along in 0..span {
                let (x, y) = match anchor {
                    Anchor::Left => (layer, along),
                    Anchor::Right => (w - 1 - layer, along),
                    Anchor::Up => (along, layer),
                    Anchor::Down => (along, h - 1 - layer),
                };
                fit.set(
                    x,
                    y,
                    if layer < solid && collision_coverage.get(x, y) != b'0' {
                        b'2'
                    } else {
                        b'1'
                    },
                );
            }
        }
        Self {
            art,
            fit,
            collision_coverage,
            stamp_collision: false,
            stamp_display: false,
            reserve: false,
            weight,
            anchor,
            behind: false,
        }
    }

    pub fn mirrored(&self) -> Self {
        let mut reversed = self.art.clone();
        let stride = reversed.stride;
        let width = usize::from(reversed.width);
        if stride != 0 {
            for row in reversed.pixels.chunks_exact_mut(stride) {
                row[..width].reverse();
            }
        }
        let anchor = match self.anchor {
            Anchor::Left => Anchor::Right,
            Anchor::Right => Anchor::Left,
            vertical => vertical,
        };
        Self {
            stamp_collision: self.stamp_collision,
            stamp_display: self.stamp_display,
            reserve: self.reserve,
            behind: self.behind,
            ..Self::from_art(reversed, anchor, self.weight)
        }
    }
}
