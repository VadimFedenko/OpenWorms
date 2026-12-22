// SPDX-License-Identifier: 0BSD

use super::{Landscape, TerrainInk, TerrainStampKind};
use crate::PixelBounds;
use crate::landgen::{Picture, SolidPixelMask};
use alloc::sync::Arc;

impl Landscape {
    pub fn solid(&self, x: i32, y: i32) -> bool {
        self.collision_mask.get(x, y)
    }

    pub fn solid_in_legacy_initial_mask(&self, x: i32, y: i32) -> bool {
        self.pre_border_collision_mask
            .as_ref()
            .unwrap_or(&self.collision_mask)
            .get(x, y)
    }

    pub(crate) fn stamp_object(
        &mut self,
        kind: TerrainStampKind,
        shape: &SolidPixelMask,
        x: i32,
        y: i32,
    ) {
        if self.stamp(shape, None, x, y).is_some() {
            let bounds = centered_on_pixel(x, y, shape.width(), shape.height());
            self.paint.add_stamp(kind, shape, bounds.x, bounds.y);
        }
    }

    pub fn stamp(
        &mut self,
        image: &SolidPixelMask,
        art: Option<&Picture>,
        x: i32,
        y: i32,
    ) -> Option<PixelBounds> {
        let rect = centered_on_pixel(x, y, image.width(), image.height());
        let changed_terrain_rect =
            art.map_or(rect, |art| centered_on_pixel(x, y, art.width, art.height));
        let clipped = clip_to_image_bounds(rect, self.art.width, self.art.height);
        let mut paint = self.paint.writer(centered_on_pixel(
            x,
            y,
            image.width().max(art.map_or(0, |p| p.width)),
            image.height().max(art.map_or(0, |p| p.height)),
        ));
        if let Some(clipped) = clipped {
            self.changes.mark(clipped);
            let collision = Arc::make_mut(&mut self.collision_mask);
            let picture = Arc::make_mut(&mut self.art);
            for y in clipped.y..clipped.y + clipped.height {
                for x in clipped.x..clipped.x + clipped.width {
                    if image.get(x - rect.x, y - rect.y) {
                        collision.set(x, y, true);
                        if art.is_none() {
                            picture.set(x, y, self.material.destroyed_soil_border_colour_index);
                            paint.set(x, y, TerrainInk::Rim);
                        }
                    }
                }
            }
        }
        if let Some(art) = art {
            Arc::make_mut(&mut self.art).stamp_nonzero(
                art,
                [changed_terrain_rect.x, changed_terrain_rect.y],
                crate::landgen::picture_ops::PixelPlacement::Overlay,
            );
        }
        // A girder's artwork and collision stencil can have different bounds.
        let changed = clip_to_image_bounds(changed_terrain_rect, self.art.width, self.art.height)?;
        if let Some(art) = art
            && !paint.is_empty()
        {
            for y in changed.y..changed.y + changed.height {
                for x in changed.x..changed.x + changed.width {
                    if art.get(x - changed_terrain_rect.x, y - changed_terrain_rect.y) != 0 {
                        paint.set(x, y, TerrainInk::Live);
                    }
                }
            }
        }
        if art.is_some() && changed_terrain_rect != rect {
            self.changes.mark(changed);
        }
        Some(changed)
    }

    pub fn cut(&mut self, shape: &SolidPixelMask, left: i32, top: i32) -> Option<PixelBounds> {
        let rect = PixelBounds {
            x: left,
            y: top,
            width: shape.width().into(),
            height: shape.height().into(),
        };
        if self.is_indestructible {
            return None;
        }
        let clipped = clip(rect, self.destructible_bounds)?;
        self.changes.mark(clipped);
        let mut paint = self.paint.writer(clipped);
        let art = Arc::make_mut(&mut self.art);
        let collision = Arc::make_mut(&mut self.collision_mask);
        for y in clipped.y..clipped.y + clipped.height {
            for x in clipped.x..clipped.x + clipped.width {
                if shape.get(x - rect.x, y - rect.y) {
                    let ink = erase_terrain_pixel(
                        art,
                        collision,
                        &self.render_visibility_mask,
                        self.material.soil.as_ref(),
                        x,
                        y,
                    );
                    paint.set(x, y, ink);
                }
            }
        }
        // The themed rim samples solid pixels within five pixels of the stencil.
        if self.material.destroyed_soil_border_colour_index != 0 {
            for y in clipped.y..clipped.y + clipped.height {
                for x in clipped.x..clipped.x + clipped.width {
                    if collision.get(x, y) && grown_contains(shape, x - rect.x, y - rect.y) {
                        art.set(x, y, self.material.destroyed_soil_border_colour_index);
                        paint.set(x, y, TerrainInk::Rim);
                    }
                }
            }
        }
        Some(clipped)
    }

    pub fn cut_terrain(
        &mut self,
        radius: i32,
        x: i32,
        y: i32,
        logic: i32,
        retain_background: bool,
    ) -> Option<PixelBounds> {
        if self.is_indestructible {
            return None;
        }
        let requested = radius.clamp(0, 200);
        let custom = logic >= 6 && requested > 100;
        let class = 15 * requested.min(100) / 100;
        let radius = if custom {
            requested
        } else {
            stencil_radius(class)
        };
        let outer_radius = radius + 5;
        let rect = centered_on_pixel(x, y, disc_size(outer_radius), disc_size(outer_radius));
        let changed = clip(rect, self.destructible_bounds)?;
        let mut paint = self.paint.writer(changed);
        let art = Arc::make_mut(&mut self.art);
        let collision = Arc::make_mut(&mut self.collision_mask);
        if !retain_background && requested >= 75 {
            let clear_radius = if custom {
                10 * radius / 13
            } else {
                stencil_radius(15 * requested.min(100) / 130)
            };
            let visibility = Arc::make_mut(&mut self.render_visibility_mask);
            for_disc(self.destructible_bounds, x, y, clear_radius, |px, py| {
                art.set(px, py, 0);
                visibility.set(px, py, false);
                paint.set(px, py, TerrainInk::Live);
            });
        }
        for_disc(self.destructible_bounds, x, y, radius, |px, py| {
            let ink = erase_terrain_pixel(
                art,
                collision,
                &self.render_visibility_mask,
                self.material.soil.as_ref(),
                px,
                py,
            );
            paint.set(px, py, ink);
        });
        if self.material.destroyed_soil_border_colour_index != 0 {
            for_disc(self.destructible_bounds, x, y, outer_radius, |px, py| {
                if collision.get(px, py) {
                    art.set(px, py, self.material.destroyed_soil_border_colour_index);
                    paint.set(px, py, TerrainInk::Rim);
                }
            });
        }
        self.changes.mark(changed);
        Some(changed)
    }

    pub fn flood_row(&mut self, y: i32) -> Option<PixelBounds> {
        let row = PixelBounds {
            x: 0,
            y,
            width: i32::from(self.collision_mask.width()),
            height: 1,
        };
        let clipped = clip_to_image_bounds(row, self.art.width, self.art.height)?;
        self.changes.mark(clipped);
        let row = usize::try_from(clipped.y).unwrap();
        Arc::make_mut(&mut self.collision_mask).clear_row(row);
        let art = Arc::make_mut(&mut self.art);
        let start = row * art.stride;
        art.pixels[start..start + usize::from(art.width)].fill(0);
        let mut writer = self.paint.writer(clipped);
        if !writer.is_empty() {
            for x in 0..i32::from(art.width) {
                writer.set(x, y, TerrainInk::Live);
            }
        }
        Some(clipped)
    }
}

fn erase_terrain_pixel(
    art: &mut Picture,
    collision: &mut SolidPixelMask,
    visibility: &SolidPixelMask,
    soil: Option<&Picture>,
    x: i32,
    y: i32,
) -> TerrainInk {
    collision.set(x, y, false);
    if visibility.get(x, y) {
        art.set(
            x,
            y,
            soil.map_or(0, |picture| picture.get(x & 255, y & 255)),
        );
        TerrainInk::Soil
    } else {
        art.set(x, y, 0);
        TerrainInk::Live
    }
}

fn grown_contains(shape: &SolidPixelMask, x: i32, y: i32) -> bool {
    (-5..=5).any(|dy| (-5..=5).any(|dx| shape.get(x + dx, y + dy)))
}

fn stencil_radius(class: i32) -> i32 {
    94 * class / 15 + 6
}

fn disc_size(radius: i32) -> u16 {
    u16::try_from(2 * radius + 1).expect("crater disc fits u16")
}

fn for_disc(clip: [i32; 4], x: i32, y: i32, radius: i32, mut apply: impl FnMut(i32, i32)) {
    let square = radius * radius + radius;
    let [left, top, right, bottom] = clip;
    for offset in 1 - radius..radius {
        let py = y.saturating_add(offset);
        if py < top || py >= bottom {
            continue;
        }
        let distance = offset.abs();
        let half = (square - distance * (distance + 1)).isqrt();
        let from = left.max(x.saturating_sub(half - 1));
        let to = right.min(x.saturating_add(half));
        for px in from..to {
            apply(px, py);
        }
    }
}

pub(crate) fn centered_on_pixel(x: i32, y: i32, width: u16, height: u16) -> PixelBounds {
    PixelBounds {
        x: x.wrapping_sub(i32::from(width / 2)),
        y: y.wrapping_sub(i32::from(height / 2)),
        width: width.into(),
        height: height.into(),
    }
}

fn clip_to_image_bounds(rect: PixelBounds, width: u16, height: u16) -> Option<PixelBounds> {
    clip(rect, [0, 0, width.into(), height.into()])
}

fn clip(rect: PixelBounds, [left, top, right, bottom]: [i32; 4]) -> Option<PixelBounds> {
    let x = rect.x.max(left);
    let y = rect.y.max(top);
    let endpoint_x = rect.x.wrapping_add(rect.width).min(right);
    let endpoint_y = rect.y.wrapping_add(rect.height).min(bottom);
    if x < endpoint_x && y < endpoint_y {
        Some(PixelBounds {
            x,
            y,
            width: endpoint_x - x,
            height: endpoint_y - y,
        })
    } else {
        None
    }
}
