// SPDX-License-Identifier: 0BSD

mod scenery;

use super::super::{
    PackSource, Viewport,
    mask_terrain::Land,
    raster::{Color, SpriteCanvas, rgb},
};
use crate::canvas::TerrainPlane;
use ow_formats::{dir::WaDirArchive, terrain_sync::EmbeddedTerrain};
use ow_scene::{Scene, TerrainInk};
use scenery::{BackgroundSurface, Picture, UnderwaterBubbles, screen_row};
use std::{borrow::Cow, sync::Arc};

/// Resource locations and indexed colors selected during match setup.
#[derive(Clone, Debug, Default)]
pub struct LandscapeStyle {
    /// Reserved match palette slots before the foreground bank, excluding zero.
    pub foreground_palette_offset: u8,
    /// Entry zero in this vector contains the RGB value for pixel index one.
    pub palette: Vec<[u8; 3]>,
    pub terrain_theme_directory: String,
    pub water_graphics_directory: String,
    pub themed: bool,
    pub embedded: Option<Arc<EmbeddedTerrain>>,
    pub foreground: Option<PaintedForeground>,
    pub level: Option<Arc<[u8]>>,
}

#[derive(Clone, Debug)]
pub struct PaintedForeground {
    pub initial: Arc<ow_scene::TerrainPicture>,
    pub material: Arc<ow_scene::TerrainMaterial>,
}

impl LandscapeStyle {
    fn level(&self, source: &dyn PackSource) -> Option<Cow<'_, [u8]>> {
        match &self.embedded {
            Some(theme) => Some(Cow::Borrowed(&theme.level_dir)),
            None => self.level.as_deref().map(Cow::Borrowed).or_else(|| {
                open(source, &self.terrain_theme_directory, "Level.dir").map(Cow::Owned)
            }),
        }
    }

    pub(super) fn water(
        &self,
        source: &dyn PackSource,
        bindings: &super::ArtworkBindings,
    ) -> Option<Cow<'_, [u8]>> {
        if let Some(bytes) = self
            .embedded
            .as_ref()
            .and_then(|theme| theme.water_dir.as_deref())
        {
            return Some(Cow::Borrowed(bytes));
        }
        // The game's display uses Gfx/Water.dir for its standard water.
        let standard = || source.read(&bindings.standard_water).ok();
        let selected = || open(source, &self.water_graphics_directory, "Water.dir");
        if self.water_graphics_directory.is_empty()
            || self
                .water_graphics_directory
                .eq_ignore_ascii_case(r"Data\water\blue")
        {
            standard().or_else(selected)
        } else {
            selected().or_else(standard)
        }
        .map(Cow::Owned)
    }
}

#[derive(Default)]
struct StampImage {
    footprint: std::sync::Weak<ow_scene::SolidPixelMask>,
    image: Option<super::sprites::Graphic>,
}

pub(super) struct Terrain {
    stamps: Vec<StampImage>,
    palette: crate::canvas::Cached,
    pub(super) background: bool,
    colors: Option<[Color; 256]>,
    foreground: Option<PaintedForeground>,
    foreground_source: Arc<()>,
    border: [Color; 2],
    gradient: Option<Picture>,
    background_scenery: Option<BackgroundSurface>,
    water_wave_texture: Option<BackgroundSurface>,
    water: Option<Color>,
    bubbles: Option<UnderwaterBubbles>,
    debris: Option<scenery::Debris>,
    columns: Vec<i32>,
    fallback: Land,
}

impl Terrain {
    pub(super) fn load(
        source: &dyn PackSource,
        style: &LandscapeStyle,
        water: Option<&WaDirArchive<'_>>,
        bindings: &super::ArtworkBindings,
        fallback_palette: crate::mask_terrain::MaskColours,
    ) -> Self {
        let level = style.level(source);
        let level = level
            .as_deref()
            .and_then(|bytes| WaDirArchive::parse(bytes).ok());
        let border = source
            .read(&bindings.border_archive)
            .ok()
            .and_then(|bytes| {
                let gfx = WaDirArchive::parse(&bytes).ok()?;
                let picture = Picture::load(&gfx, &bindings.border_image)?;
                Some([picture.color_at(0, 0)?, picture.color_at(3, 0)?])
            });
        let colors = (!style.palette.is_empty()).then(|| {
            let mut colors = [0; 256];
            for (slot, &[r, g, b]) in colors[1..].iter_mut().zip(&style.palette) {
                *slot = rgb(r.into(), g.into(), b.into());
            }
            colors
        });
        let fallback = Land::new(fallback_palette, true);
        Self {
            stamps: Vec::new(),
            palette: Default::default(),
            background: false,
            colors,
            foreground: style.foreground.clone(),
            foreground_source: Arc::default(),
            border: border.unwrap_or([0xff8080, 0xffff80]),
            gradient: level
                .as_ref()
                .and_then(|archive| Picture::load(archive, "gradient.img")),
            background_scenery: level
                .as_ref()
                .filter(|_| style.themed)
                .and_then(|archive| BackgroundSurface::load(archive, "back.spr")),
            water_wave_texture: water
                .and_then(|archive| BackgroundSurface::load(archive, r"layer\layer.spr|layer.spr")),
            water: water
                .and_then(|archive| Picture::load(archive, "fill.img"))
                .and_then(|picture| picture.color_at(0, 0)),
            bubbles: water.map(UnderwaterBubbles::load),
            debris: level
                .as_ref()
                .filter(|_| style.themed)
                .and_then(scenery::Debris::load),
            columns: Vec::new(),
            fallback,
        }
    }

    pub(super) fn reset(&mut self) {
        self.columns.clear();
        self.stamps.clear();
    }

    pub(super) fn draw(
        &mut self,
        canvas: &mut SpriteCanvas<'_>,
        view: Viewport,
        scene: &Scene<'_>,
        sprites: &super::sprites::Sprites,
    ) {
        if let Some(c) = &mut canvas.commands {
            let picture = self.direct_indices(scene);
            let recolour = |x: i32, y: i32, row: &mut [u8]| {
                if let Some((pixels, stride)) = picture {
                    let start = y as usize * stride + x as usize;
                    row.copy_from_slice(&pixels[start..start + row.len()]);
                } else {
                    for (dx, pixel) in row.iter_mut().enumerate() {
                        *pixel = self.foreground_palette_index_at(scene, x + dx as i32, y);
                    }
                }
            };
            let paint = self.foreground.as_ref().map(|_| {
                (
                    &self.foreground_source,
                    &recolour as &dyn Fn(i32, i32, &mut [u8]),
                )
            });
            let plane = if self.colors.is_some() {
                TerrainPlane::PaletteIndices
            } else {
                TerrainPlane::CollisionBits
            };
            c.cache_terrain(scene, view, plane, paint);
        } else {
            self.columns.clear();
            self.columns
                .extend((0..canvas.width).map(|x| view.world(x, 0).0));
        }
        if self.background && scene.display.sky_visible() {
            self.draw_backdrop(canvas, view, scene, sprites);
        } else {
            canvas.rect(0, 0, canvas.width, canvas.height, 0);
        }
        if self.water.is_none() {
            self.fallback.water(canvas, scene, view);
        }
        if let Some(colors) = &self.colors {
            self.indexed_land(canvas, view, scene, colors);
        } else {
            self.fallback.terrain(canvas, scene, view);
        }
        self.draw_stamps(canvas, view, scene, sprites);
        if let Some(water) = self.water {
            let water = crate::raster::mix(water, 0xffffff, scene.hud.water_flash);
            fill_below(canvas, view, scene.water_surface_y_px + 40, water);
        }
        if scene.display.detail >= 4
            && let Some(bubbles) = &self.bubbles
        {
            bubbles.draw(canvas, view, scene, self.background);
        }
    }

    fn draw_stamps(
        &mut self,
        canvas: &mut SpriteCanvas<'_>,
        view: Viewport,
        scene: &Scene<'_>,
        sprites: &super::sprites::Sprites,
    ) {
        let stamps = scene.terrain_stamps();
        self.stamps.resize_with(stamps.len(), StampImage::default);
        for (cached, stamp) in self.stamps.iter_mut().zip(stamps) {
            let footprint = Arc::downgrade(&stamp.visible);
            if !cached.footprint.ptr_eq(&footprint) {
                cached.image = sprites
                    .terrain_stamp(stamp.kind)
                    .map(|graphic| graphic.surviving_stamp(stamp));
                cached.footprint = footprint;
            }
            if let Some(image) = &cached.image {
                let center = (
                    stamp.left + i32::from(stamp.visible.width()) / 2,
                    stamp.top + i32::from(stamp.visible.height()) / 2,
                );
                image.draw_static(canvas, view, center);
            }
        }
    }

    fn draw_backdrop(
        &mut self,
        canvas: &mut SpriteCanvas<'_>,
        view: Viewport,
        scene: &Scene<'_>,
        sprites: &super::sprites::Sprites,
    ) {
        if let Some(gradient) = &self.gradient {
            if scene.display.banded_sky() {
                gradient.bands(canvas, view, scene.height);
            } else {
                gradient.sky(canvas, view, scene.height, &self.columns);
            }
        } else {
            self.fallback.sky(canvas, scene.display.banded_sky());
        }
        if scene.display.distant_scenery()
            && let Some(background_scenery) = &self.background_scenery
        {
            background_scenery.tile(
                canvas,
                view,
                &self.columns,
                (scene.width / 2, scene.height - 124),
                50,
                (0, 0),
            );
        }
        if let Some(water) = self.water {
            let water = crate::raster::mix(water, 0xffffff, scene.hud.water_flash);
            let top = screen_row(view, canvas, scene.water_surface_y_px - 44);
            let bottom = screen_row(view, canvas, scene.water_surface_y_px);
            canvas.rect(0, top, canvas.width, bottom - top, water);
        }
        self.water_wave_rows(canvas, view, scene, &[2, 1]);
        if scene.display.airborne_debris()
            && let Some(debris) = &self.debris
        {
            debris.draw(
                canvas,
                view,
                scene,
                if scene.hud.sudden_death {
                    sprites.get("fallout.spr")
                } else {
                    None
                },
            );
        }
    }

    pub(super) fn draw_front(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        view: Viewport,
        scene: &Scene<'_>,
    ) {
        if let Some(water) = self.water {
            let water = crate::raster::mix(water, 0xffffff, scene.hud.water_flash);
            let top = screen_row(view, canvas, scene.water_surface_y_px - 4);
            let bottom = screen_row(view, canvas, scene.water_surface_y_px + 40);
            canvas.rect(0, top, canvas.width, bottom - top, water);
        }
        let rows: &[i32] = if scene.display.detail == 0 {
            &[0]
        } else {
            &[0, -1, -2]
        };
        self.water_wave_rows(canvas, view, scene, rows);
    }

    fn water_wave_rows(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        view: Viewport,
        scene: &Scene<'_>,
        rows: &[i32],
    ) {
        let Some(water_wave_texture) = &self.water_wave_texture else {
            return;
        };
        for &row in rows {
            let phase = (i32::from(scene.frame.wrapping_mul(0x7ae) as u16) + row * 0x3333
                - ((scene.lag as i32 * 0x7ae) >> 16))
                & 0xffff;
            let y = scene.water_surface_y_px - 20 * row - 4;
            water_wave_texture.tile(
                canvas,
                view,
                &self.columns,
                (scene.width / 2, y),
                20 * row - 10,
                (phase, scene.hud.water_flash),
            );
        }
    }

    /// Edits require per-pixel paint provenance; neither zoom nor a seek changes that rule.
    fn direct_indices<'a>(&'a self, scene: &'a Scene<'_>) -> Option<(&'a [u8], usize)> {
        let Some(foreground) = &self.foreground else {
            return Some(scene.landscape_art());
        };
        let picture = &foreground.initial;
        (!scene.has_paint_edits()
            && i32::from(picture.width) == scene.width
            && i32::from(picture.height) == scene.height
            && picture.valid())
        .then_some((&picture.pixels, picture.stride))
    }

    pub(super) fn foreground_palette_index_at(&self, scene: &Scene<'_>, x: i32, y: i32) -> u8 {
        if let Some(foreground) = &self.foreground {
            match scene.terrain_ink(x, y) {
                TerrainInk::Original => return foreground.initial.get(x, y),
                TerrainInk::Soil => {
                    return foreground
                        .material
                        .soil
                        .as_ref()
                        .map_or(0, |soil| soil.get(x & 255, y & 255));
                }
                TerrainInk::Rim => return foreground.material.destroyed_soil_border_colour_index,
                TerrainInk::Live => {}
            }
        }
        scene.art_index(x, y)
    }

    fn indexed_land(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        view: Viewport,
        scene: &Scene<'_>,
        colors: &[Color; 256],
    ) {
        if let Some(c) = &mut canvas.commands {
            let palette = self
                .palette
                .get(c, |c| c.palette(colors.iter().chain(&self.border).copied()));
            return c.layer(
                [0, 0, canvas.width, canvas.height],
                crate::canvas::Layer::Terrain,
                [palette, 0, 0],
                scene.terrain_clip,
            );
        }
        let picture = self.direct_indices(scene);
        let first = self.columns.partition_point(|&x| x < 0);
        let last = self.columns.partition_point(|&x| x < scene.width);
        let bottom = scene.height.min(scene.water_surface_y_px);
        let [left, top, right, floor] = scene.terrain_clip;
        let columns = &self.columns[first..last];
        let inner_left = columns.partition_point(|&x| x < left);
        let inner_right = columns.partition_point(|&x| x < right).max(inner_left);
        for (sy, row) in canvas.rows_mut().enumerate() {
            let y = view.world(0, sy as i32).1;
            if y < 0 {
                continue;
            }
            if y >= bottom {
                break;
            }
            let row = &mut row[first..last];
            let border = |pixels: &mut [Color], columns: &[i32]| {
                for (pixel, &x) in pixels.iter_mut().zip(columns) {
                    *pixel = self.border[(((x - y + 4) >> 3) & 1) as usize];
                }
            };
            if y < top || y >= floor || inner_left == inner_right {
                border(row, columns);
                continue;
            }
            border(&mut row[..inner_left], &columns[..inner_left]);
            border(&mut row[inner_right..], &columns[inner_right..]);
            let row = &mut row[inner_left..inner_right];
            let columns = &columns[inner_left..inner_right];
            if let Some((pixels, stride)) = picture {
                let source = &pixels[y as usize * stride..][..scene.width as usize];
                if view.zoom_256 == 256 {
                    let x = columns[0] as usize;
                    indexed_contiguous_row(row, &source[x..x + row.len()], colors);
                } else {
                    indexed_row(row, columns.iter().map(|&x| source[x as usize]), colors);
                }
            } else {
                indexed_row(
                    row,
                    columns
                        .iter()
                        .map(|&x| self.foreground_palette_index_at(scene, x, y)),
                    colors,
                );
            }
        }
    }
}

// Uniform indexed runs are common in untouched terrain and in empty space.
fn indexed_contiguous_row(row: &mut [Color], source: &[u8], colors: &[Color; 256]) {
    let (pixels, pixel_tail) = row.as_chunks_mut::<8>();
    let (indices, index_tail) = source.as_chunks::<8>();
    for (pixels, indices) in pixels.iter_mut().zip(indices) {
        let index = indices[0];
        if *indices == [index; 8] {
            if index != 0 {
                pixels.fill(colors[usize::from(index)]);
            }
        } else {
            indexed_row(pixels, indices.iter().copied(), colors);
        }
    }
    indexed_row(pixel_tail, index_tail.iter().copied(), colors);
}

fn indexed_row(row: &mut [Color], indices: impl Iterator<Item = u8>, colors: &[Color; 256]) {
    for (pixel, index) in row.iter_mut().zip(indices) {
        if index != 0 {
            *pixel = colors[usize::from(index)];
        }
    }
}

fn open(source: &dyn PackSource, directory: &str, file: &str) -> Option<Vec<u8>> {
    if directory.is_empty() {
        return None;
    }
    source
        .read(&format!("{}/{}", directory.replace('\\', "/"), file))
        .ok()
}

fn fill_below(canvas: &mut SpriteCanvas<'_>, view: Viewport, y: i32, color: Color) {
    let top = screen_row(view, canvas, y);
    canvas.rect(0, top, canvas.width, canvas.height - top, color);
}
