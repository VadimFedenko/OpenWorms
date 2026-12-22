// SPDX-License-Identifier: 0BSD
use crate::Viewport;
mod atlas;
mod terrain;
pub(crate) use atlas::Cached;
pub(crate) use terrain::TerrainPlane;
mod layers;
pub(crate) use layers::Layer;

use ow_scene::{Hitbox, Scene};

// Keep these discriminants in sync with the fragment shader in canvas.wgsl.
#[repr(i32)]
enum Primitive {
    Rect = 0,
    Land = 1,
    Mask = 2,
    Glyph = 3,
    Line = 4,
    Ring = 5,
    Image = 6,
    Outline = 7,
}

/// One frame in painter's order. No device handles or references into the simulation.
#[derive(Default)]
pub struct Canvas {
    // Three vec4s per instance, shared with canvas.wgsl. All coordinates are pixels.
    commands: Vec<[[i32; 4]; 3]>,
    terrain: terrain::Terrain,
    land_info: [i32; 4],
    atlas: atlas::Atlas,
    masks: Vec<u8>,
    pixels: Vec<u32>,
    hud: Option<[i32; 3]>,
    world_end: Option<u32>,
    full_uploads: u64,
    lookup: Option<i32>,
    samples: Vec<(u32, [i32; 4])>,
}

impl Canvas {
    pub fn clear(&mut self) {
        self.atlas.begin_frame();
        self.commands.clear();
        self.hud = None;
        self.world_end = None;
        self.lookup = None;
        self.samples.clear();
        self.masks.clear();
        self.pixels.clear();
    }

    /// End of world commands. Full software images have no separate HUD.
    pub fn world_end(&self) -> Option<u32> {
        self.world_end
    }
    pub(crate) fn finish_world(&mut self) {
        self.world_end = u32::try_from(self.commands.len()).ok();
    }
    pub fn full_image_uploads(&self) -> u64 {
        self.full_uploads
    }

    pub fn commands(&self) -> &[[[i32; 4]; 3]] {
        &self.commands
    }

    pub fn masks(&self) -> &[u8] {
        &self.masks
    }

    pub fn pixels(&self) -> &[u32] {
        &self.pixels
    }

    fn push(&mut self, bounds: [i32; 4], kind: Primitive, color: u32, data: [i32; 4]) {
        self.commands
            .push([bounds, [kind as i32, color as i32, 0, 0], data]);
    }

    pub fn image(&mut self, view: Viewport) -> &mut [u32] {
        self.clear();
        self.full_uploads = self.full_uploads.saturating_add(1);
        self.terrain = Default::default();
        self.pixels.resize(view.width * view.height, 0);
        self.push(
            [0, 0, view.width as i32, view.height as i32],
            Primitive::Image,
            0,
            [0; 4],
        );
        &mut self.pixels
    }

    pub fn rect(&mut self, bounds: [i32; 4], color: u32) {
        if bounds[2] > 0 && bounds[3] > 0 {
            self.push(bounds, Primitive::Rect, color, [0; 4]);
        }
    }

    pub(crate) fn land_with_colours(
        &mut self,
        scene: &Scene<'_>,
        view: Viewport,
        background: bool,
        colours: crate::mask_terrain::MaskColours,
        cached: &Cached,
    ) {
        self.clear();
        self.cache_terrain(scene, view, TerrainPlane::CollisionBits, None);
        let colours = [
            colours.empty,
            colours.sky,
            crate::raster::mix(colours.surface, 0xffffff, scene.hud.water_flash),
            crate::raster::mix(colours.water, 0xffffff, scene.hud.water_flash),
            colours.terrain,
            colours.submerged,
        ];
        let offset = if scene.hud.water_flash == 0 {
            cached.get(self, |c| c.palette(colours))
        } else {
            self.palette(colours)
        };
        self.commands.push([
            [0, 0, view.width as i32, view.height as i32],
            [
                Primitive::Land as i32,
                offset,
                i32::from(background),
                i32::from(scene.display.banded_sky()),
            ],
            [scene.width, scene.height, 0, scene.water_surface_y_px],
        ]);
    }

    pub fn mask(&mut self, bounds: [i32; 4], hitbox: Hitbox<'_>, color: u32, outline: bool) {
        let (bits, stride) = hitbox.bits();
        let start = (self.terrain().len() + self.masks.len()) as i32;
        self.masks.extend_from_slice(bits);
        self.commands.push([
            bounds,
            [
                if outline {
                    Primitive::Outline
                } else {
                    Primitive::Mask
                } as i32,
                color as i32,
                start,
                stride as i32,
            ],
            [hitbox.left, hitbox.top, hitbox.right + 1, hitbox.bottom + 1],
        ]);
    }

    pub fn glyph(&mut self, x: i32, y: i32, scale: i32, color: u32, rows: [u8; 7]) {
        let [a, b, c, d, e, f, g] = rows;
        self.push(
            [x, y, 5 * scale, 7 * scale],
            Primitive::Glyph,
            color,
            [
                i32::from_le_bytes([a, b, c, d]),
                i32::from_le_bytes([e, f, g, 0]),
                scale,
                0,
            ],
        );
    }

    pub fn line(&mut self, (x, y): (i32, i32), (u, v): (i32, i32), color: u32) {
        self.push(
            [x.min(u), y.min(v), (x - u).abs() + 1, (y - v).abs() + 1],
            Primitive::Line,
            color,
            [x, y, u, v],
        );
    }

    pub fn ring(&mut self, x: i32, y: i32, radius: i32, color: u32, amount: u32) {
        let size = radius * 2 + 1;
        self.push(
            [x - radius, y - radius, size, size],
            Primitive::Ring,
            color,
            [x, y, radius, amount as i32],
        );
    }
}
