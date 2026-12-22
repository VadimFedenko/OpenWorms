use crate::{
    init::StartError,
    landgen::{GeneratedLandscape, Picture, SolidPixelMask, TerrainMaterial},
    sync::Checksum,
};
use alloc::sync::Arc;
use ow_types::Fix16;

mod changes;
mod paint;
mod terrain;
pub use changes::TerrainChanges;
use paint::TerrainPaint;
pub use paint::{TerrainInk, TerrainStamp, TerrainStampKind};

#[derive(Clone)]
pub struct Landscape {
    pub material: Arc<TerrainMaterial>,
    // Replay checkpoints share the large layers until a terrain edit.
    // The change counters remain independent for each restored world.
    pub collision_mask: Arc<SolidPixelMask>,
    pub pre_border_collision_mask: Option<Arc<SolidPixelMask>>,
    pub render_visibility_mask: Arc<SolidPixelMask>,
    pub art: Arc<Picture>,
    pub changes: TerrainChanges,
    paint: TerrainPaint,
    pub destructible_bounds: [i32; 4],
    pub is_indestructible: bool,
    pub water_level_percentage: i32,
}
impl Landscape {
    pub fn new(
        mut land: GeneratedLandscape,
        legacy_build_165_compatibility: bool,
    ) -> Result<Self, StartError> {
        let mut mask = land.collision;
        let w = i32::from(mask.width());
        let h = i32::from(mask.height());
        if w == 0
            || h == 0
            || mask.width() != land.art.width
            || mask.height() != land.art.height
            || mask.width() != land.render_visibility_mask.width()
            || mask.height() != land.render_visibility_mask.height()
            || land.art.stride < usize::from(land.art.width)
            || land.art.stride.checked_mul(usize::from(land.art.height))
                != Some(land.art.pixels.len())
        {
            return Err(StartError::InvalidLand);
        }
        let line = water_surface_y(h, land.water_level_percentage).clamp(0, h);
        let first_submerged_row = usize::try_from(line).expect("clipped row");
        for row in first_submerged_row..usize::from(mask.height()) {
            mask.clear_row(row);
            land.render_visibility_mask.clear_row(row);
        }
        land.art.pixels[land.art.stride * first_submerged_row..].fill(0);
        let mask = Arc::new(mask);
        Ok(Self {
            material: Arc::new(land.material),
            pre_border_collision_mask: legacy_build_165_compatibility.then(|| mask.clone()),
            collision_mask: mask,
            render_visibility_mask: Arc::new(land.render_visibility_mask),
            changes: TerrainChanges::new(land.art.width, land.art.height),
            paint: TerrainPaint::new(land.art.width, land.art.height),
            art: Arc::new(land.art),
            destructible_bounds: [0, 0, w, h],
            is_indestructible: false,
            water_level_percentage: land.water_level_percentage,
        })
    }
    pub(super) fn enable_paint_tracking(&mut self) {
        self.paint.track_foreground = true;
    }

    /// With no paint edits the original foreground can be read directly.
    pub fn has_paint_edits(&self) -> bool {
        self.paint.has_edits()
    }

    pub fn ink(&self, x: i32, y: i32) -> TerrainInk {
        if x < 0 || y < 0 || x >= i32::from(self.art.width) || y >= i32::from(self.art.height) {
            TerrainInk::Original
        } else {
            self.paint.ink(x, y)
        }
    }

    pub fn terrain_stamps(&self) -> &[TerrainStamp] {
        &self.paint.stamps
    }

    /// Stamp the indestructible ceiling; a framed map also gets walls and a floor.
    pub fn border(&mut self, all_sides: bool) {
        const INDESTRUCTIBLE_BORDER_THICKNESS_PX: i32 = 8;
        let w = i32::from(self.collision_mask.width());
        let h = i32::from(self.collision_mask.height());
        self.changes.mark(crate::PixelBounds {
            x: 0,
            y: 0,
            width: w,
            height: h,
        });
        let mask = Arc::make_mut(&mut self.collision_mask);
        self.destructible_bounds[1] = INDESTRUCTIBLE_BORDER_THICKNESS_PX;
        for y in 0..INDESTRUCTIBLE_BORDER_THICKNESS_PX {
            for x in 0..w {
                mask.set(x, y, true)
            }
        }
        if all_sides {
            self.destructible_bounds = [
                INDESTRUCTIBLE_BORDER_THICKNESS_PX,
                INDESTRUCTIBLE_BORDER_THICKNESS_PX,
                w - INDESTRUCTIBLE_BORDER_THICKNESS_PX,
                h - INDESTRUCTIBLE_BORDER_THICKNESS_PX,
            ];
            for y in 0..h {
                for x in 0..INDESTRUCTIBLE_BORDER_THICKNESS_PX {
                    mask.set(x, y, true);
                    mask.set(w - 1 - x, y, true);
                }
            }
            for y in h - INDESTRUCTIBLE_BORDER_THICKNESS_PX..h {
                for x in 0..w {
                    mask.set(x, y, true)
                }
            }
        }
    }
    pub(super) fn paint_indexed_border(&mut self) {
        let [left, top, right, bottom] = self.destructible_bounds;
        let art = Arc::make_mut(&mut self.art);
        let width = i32::from(art.width);
        for y in 0..i32::from(art.height) {
            let spans = if y < top || y >= bottom {
                [0..width, 0..0]
            } else {
                [0..left, right..width]
            };
            for x in spans.into_iter().flatten() {
                // Older checksums see the stripes in the reserved sprite palette.
                let index = if (x - y + 4) & 8 == 0 { 1 } else { 4 };
                art.set(x, y, index);
            }
        }
    }

    pub fn contribution(&self, hash: Checksum, logic: i32) -> Checksum {
        let mask = Checksum::bitmap(
            self.collision_mask.bytes(),
            self.collision_mask.stride(),
            usize::from(self.collision_mask.width()) / 8,
        )
        .unwrap();
        let art = (logic < crate::landgen::FIRST_MASK_ONLY_TERRAIN_LOGIC).then(|| {
            Checksum::bitmap(
                &self.art.pixels,
                self.art.stride,
                usize::from(self.art.width),
            )
            .unwrap()
        });
        hash.with_land(mask, art)
    }
}
pub(super) fn water_surface_y(height: i32, percent: i32) -> i32 {
    100i32.wrapping_sub(percent).wrapping_mul(height) / 100
}

#[derive(Clone, Copy, Debug)]
pub struct Boundaries {
    pub left: Fix16,
    pub top: Fix16,
    pub right: Fix16,
    pub projectile_horizontal_termination_distance_px: i32,
    pub weapon_rain_spawn_height_above_map_px: i32,
    pub bottom_despawn_y: i32,
}
impl Boundaries {
    pub fn new(
        land: &Landscape,
        has_cavern_ceiling_or_indestructible_border: bool,
        logic: i32,
    ) -> (Self, i32) {
        let width = i32::from(land.collision_mask.width());
        let height = i32::from(land.collision_mask.height());
        let (left, top, right) = if has_cavern_ceiling_or_indestructible_border {
            (0, 2, width)
        } else {
            (-2046, -2046, width + 2046)
        };
        let line = water_surface_y(height, land.water_level_percentage);
        let water = if logic >= 378 { line.max(0) } else { line };
        let floor = Fix16::from_pixels(water.wrapping_add(160)).max(Fix16::from_pixels(top + 768));
        let y = floor.floor_pixels() + 40;
        (
            Self {
                left: Fix16::from_pixels(left),
                top: Fix16::from_pixels(top),
                right: Fix16::from_pixels(right),
                projectile_horizontal_termination_distance_px: if logic >= 51 {
                    width + 10580
                } else {
                    12500
                },
                weapon_rain_spawn_height_above_map_px: if logic >= 51 { 696 } else { height },
                bottom_despawn_y: if logic >= 287 { y.min(32767) } else { y },
            },
            water,
        )
    }
}
