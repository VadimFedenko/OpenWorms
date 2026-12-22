// SPDX-License-Identifier: 0BSD

use crate::{
    Viewport,
    raster::{Color, SpriteCanvas, rgb},
};
use ow_formats::{
    dir::WaDirArchive,
    img::{Image, PixelRowAlignment, decode_img_picture},
    spr::{SpriteAnimation, SpriteFrameImage, SpriteFrameRounding, decode_sprite_record},
    sprite_device_picture::{SpriteDeviceImage, decode_sprite_device},
};
use ow_scene::Scene;

struct Palette {
    cached: crate::canvas::Cached,
    colors: [Color; 256],
    count: u8,
}

impl Palette {
    fn new() -> Self {
        Self {
            cached: Default::default(),
            colors: [0; 256],
            count: 0,
        }
    }

    fn add(&mut self, [r, g, b]: [u8; 3]) -> u8 {
        self.count = self.count.saturating_add(1);
        self.colors[usize::from(self.count)] = rgb(r.into(), g.into(), b.into());
        self.count
    }

    fn color(&self, index: u8) -> Option<Color> {
        (index != 0 && index <= self.count).then(|| self.colors[usize::from(index)])
    }
}

pub(super) struct Picture {
    cached_pixels: crate::canvas::Cached,
    image: Image,
    palette: Palette,
}

impl Picture {
    pub(super) fn load(archive: &WaDirArchive<'_>, name: &str) -> Option<Self> {
        let mut palette = Palette::new();
        let image = decode_img_picture(
            archive.record_named(name).ok()?,
            PixelRowAlignment::Dword,
            |rgb| palette.add(rgb),
        )
        .ok()?
        .image;
        (image.bits_per_pixel == 8 && image.width > 0 && image.height > 0 && palette.count > 0)
            .then_some(Self {
                image,
                palette,
                cached_pixels: Default::default(),
            })
    }

    pub(super) fn color_at(&self, x: i32, y: i32) -> Option<Color> {
        self.palette.color(self.image.pixel(x, y))
    }

    fn sky_colors(&self) -> Vec<Color> {
        let mut colors = Vec::new();
        for y in 0..i32::from(self.image.height) {
            if let Some(color) = self.color_at(0, y)
                && !colors.contains(&color)
            {
                colors.push(color);
                if colors.len() == 20 {
                    break;
                }
            }
        }
        colors
    }

    pub(super) fn bands(&self, canvas: &mut SpriteCanvas<'_>, view: Viewport, height: i32) {
        let colors = self.sky_colors();
        if colors.is_empty() {
            return canvas.rect(0, 0, canvas.width, canvas.height, 0);
        }
        let step = (height + 220) / colors.len() as i32;
        let mut top = 0;
        for (i, color) in colors.iter().enumerate() {
            let bottom = if i + 1 == colors.len() {
                canvas.height
            } else {
                screen_row(view, canvas, step * (i as i32 + 1) - 256)
            };
            canvas.rect(0, top, canvas.width, bottom - top, *color);
            top = bottom;
        }
    }

    pub(super) fn sky(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        view: Viewport,
        landscape_height_pixels: i32,
        columns: &[i32],
    ) {
        let width = i32::from(self.image.width);
        let height = i32::from(self.image.height);
        let display_height = if landscape_height_pixels == 696 {
            height
        } else {
            (landscape_height_pixels + 220).max(1)
        };
        let left = project_depth(0, view.center.0, 100);
        let top = project_depth(-256, view.center.1, 100);
        let first = self.color_at(0, 0).unwrap_or_default();
        if let Some(c) = &mut canvas.commands {
            let pixels = self.cached_pixels.get(c, |c| c.bytes(&self.image.pixels));
            let palette = c.palette(
                [first]
                    .into_iter()
                    .chain(self.palette.colors[1..].iter().copied())
                    .chain([display_height as u32]),
            );
            return c.layer(
                [0, 0, canvas.width, canvas.height],
                crate::canvas::Layer::Sky,
                [pixels, palette, self.image.stride as i32],
                [left, top, width, height],
            );
        }
        let columns = texture_columns(columns, left, width);
        // Expand just the first tile when the sampled columns actually repeat.
        // Fractional zoom can otherwise shift the pattern between tiles.
        let tile = ((i64::from(width) * i64::from(view.zoom_256)) / 256)
            .clamp(1, columns.len() as i64) as usize;
        let period = if columns[tile..] == columns[..columns.len() - tile] {
            tile
        } else {
            columns.len()
        };
        for (sy, row) in canvas.rows_mut().enumerate() {
            let y = view
                .world(0, sy as i32)
                .1
                .saturating_sub(top)
                .clamp(0, display_height - 1);
            let y = (i64::from(y) * i64::from(height) / i64::from(display_height)) as i32;
            let start = y as usize * self.image.stride;
            let source = &self.image.pixels[start..start + width as usize];
            if source.iter().all(|index| *index == source[0]) {
                row.fill(self.palette.color(source[0]).unwrap_or(first));
            } else {
                for (pixel, &x) in row[..period].iter_mut().zip(&columns) {
                    *pixel = self.palette.color(source[x]).unwrap_or(first);
                }
                let mut filled = period;
                while filled < row.len() {
                    let count = filled.min(row.len() - filled);
                    row.copy_within(..count, filled);
                    filled += count;
                }
            }
        }
    }
}

pub(super) struct BackgroundSurface {
    sprite: SpriteDeviceImage,
    palette: Palette,
}

impl BackgroundSurface {
    pub(super) fn load(archive: &WaDirArchive<'_>, name: &str) -> Option<Self> {
        let mut palette = Palette::new();
        let sprite =
            decode_sprite_device(archive.record_named(name).ok()?, |rgb| palette.add(rgb)).ok()?;
        (!sprite.frames.is_empty()).then_some(Self { sprite, palette })
    }

    pub(super) fn tile(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        view: Viewport,
        columns: &[i32],
        center: (i32, i32),
        depth: i32,
        animation: (i32, u32),
    ) {
        let (phase, flash) = animation;
        let brighten = |color| crate::raster::mix(color, 0xffffff, flash);
        let frame = &self.sprite.frames
            [surface_frame(self.sprite.frames.len(), self.sprite.playback, phase)];
        let (width, height) = (frame.width(), frame.height());
        if width <= 0 || height <= 0 {
            return;
        }
        let left = project_depth(center.0, view.center.0, depth)
            .saturating_add(i32::from(frame.bounds[0]) - i32::from(self.sprite.width) / 2);
        let top = center.1 + i32::from(frame.bounds[1]) - i32::from(self.sprite.height) / 2;
        let (from, to) = visible_rows(view, canvas, top, height);
        if let Some(c) = &mut canvas.commands {
            if from < to {
                let pixels = c.bytes(&frame.pixels);
                let palette = if flash == 0 {
                    self.palette
                        .cached
                        .get(c, |c| c.palette(self.palette.colors))
                } else {
                    c.palette(self.palette.colors.map(brighten))
                };
                c.layer(
                    [0, from as i32, canvas.width, (to - from) as i32],
                    crate::canvas::Layer::Tile,
                    [pixels, palette, width],
                    [left, top, width, height],
                );
            }
            return;
        }
        if from >= to {
            return;
        }
        let columns = texture_columns(columns, left, width);
        for (sy, row) in canvas.rows_mut().enumerate().take(to).skip(from) {
            let y = view.world(0, sy as i32).1 - top;
            let source = &frame.pixels[y as usize * width as usize..];
            for (pixel, &x) in row.iter_mut().zip(&columns) {
                if let Some(color) = self.palette.color(source[x]) {
                    *pixel = brighten(color);
                }
            }
        }
    }
}

fn surface_frame(count: usize, playback: u16, phase: i32) -> usize {
    let phase = if playback & 1 != 0 {
        phase & 0xffff
    } else {
        phase.clamp(0, 0xffff)
    } as usize;
    let span = if playback & 2 != 0 {
        2 * count - 1
    } else {
        count
    };
    let frame = span * phase / 65_536;
    if frame >= count { span - frame } else { frame }
}

fn texture_columns(world_x: &[i32], left: i32, width: i32) -> Vec<usize> {
    world_x
        .iter()
        .map(|&x| (i64::from(x) - i64::from(left)).rem_euclid(i64::from(width)) as usize)
        .collect()
}

fn visible_rows(
    view: Viewport,
    canvas: &SpriteCanvas<'_>,
    top: i32,
    height: i32,
) -> (usize, usize) {
    (
        screen_row(view, canvas, top) as usize,
        screen_row(view, canvas, top + height) as usize,
    )
}

pub(super) fn screen_row(view: Viewport, canvas: &SpriteCanvas<'_>, y: i32) -> i32 {
    // At fractional zoom, screen() rounds down while world() also rounds down.
    // Advance the candidate edge if its pixel still samples the previous row.
    let sy = view.screen(0, y).1.clamp(0, canvas.height);
    sy.saturating_add(i32::from(view.world(0, sy).1 < y))
        .min(canvas.height)
}

pub(super) fn project_depth(position: i32, center: i32, depth: i32) -> i32 {
    let delta = (i64::from(position) - i64::from(center)) * 256;
    (i64::from(center) + delta.div_euclid(i64::from(256 + depth)))
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

struct Animation {
    animation: SpriteAnimation,
    width: u16,
    height: u16,
    frames: Vec<SpriteFrameImage>,
    palette: Palette,
}

impl Animation {
    fn load(archive: &WaDirArchive<'_>, name: &str) -> Option<Self> {
        let mut palette = Palette::new();
        let sprite =
            decode_sprite_record(archive.record_named(name).ok()?, |rgb| palette.add(rgb)).ok()?;
        if sprite.images().len() == 0 {
            return None;
        }
        let frames: Vec<_> = sprite.images().collect::<Result<_, _>>().ok()?;
        Some(Self {
            width: sprite.width,
            height: sprite.height,
            animation: sprite.animation,
            frames,
            palette,
        })
    }

    fn draw(&self, canvas: &mut SpriteCanvas<'_>, view: Viewport, (x, y): (i32, i32), phase: i32) {
        let i = self
            .animation
            .select(phase, SpriteFrameRounding::Truncate)
            .frame;
        let frame = &self.frames[i];
        let x = x.saturating_add(i32::from(frame.left) - i32::from(self.width) / 2);
        let y = y + i32::from(frame.top) - i32::from(self.height) / 2;
        self.draw_particle(canvas, view, frame, x, y);
    }

    fn draw_particle(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        view: Viewport,
        frame: &SpriteFrameImage,
        x: i32,
        y: i32,
    ) {
        let (from, to) = visible_rows(view, canvas, y, i32::from(frame.height));
        let left = view.screen(x, 0).0.clamp(0, canvas.width);
        let right = view
            .screen(x.saturating_add(i32::from(frame.width)), 0)
            .0
            .saturating_add(1)
            .clamp(left, canvas.width);
        if left == right || from >= to {
            return;
        }
        if let Some(c) = &mut canvas.commands {
            let pixels = c.bytes(&frame.pixels);
            let palette = self
                .palette
                .cached
                .get(c, |c| c.palette(self.palette.colors));
            let width = i32::from(frame.width);
            return c.layer(
                [left, from as i32, right - left, (to - from) as i32],
                crate::canvas::Layer::Particle,
                [pixels, palette, width],
                [x, y, width, i32::from(frame.height)],
            );
        }
        for (sy, row) in canvas.rows_mut().enumerate().take(to).skip(from) {
            let source_row_offset =
                (view.world(0, sy as i32).1 - y) as usize * usize::from(frame.width);
            for sx in left..right {
                let source_x = view.world(sx, 0).0.saturating_sub(x);
                if (0..i32::from(frame.width)).contains(&source_x)
                    && let Some(color) = self
                        .palette
                        .color(frame.pixels[source_row_offset + source_x as usize])
                {
                    row[sx as usize] = color;
                }
            }
        }
    }
}

pub(super) struct Debris(Animation);
impl Debris {
    pub(super) fn load(archive: &WaDirArchive<'_>) -> Option<Self> {
        Animation::load(archive, "debris.spr").map(Self)
    }
    pub(super) fn draw(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        view: Viewport,
        scene: &Scene<'_>,
        fallout: Option<&super::super::sprites::Graphic>,
    ) {
        for (x, y, phase) in scene.particles.scenery(scene.lag) {
            let at = (project_depth(x, view.center.0, 80), y);
            if let Some(sprite) = fallout {
                sprite.draw_phase(canvas, view, phase, at, Default::default());
            } else {
                self.0.draw(canvas, view, at, phase);
            }
        }
    }
}

pub(super) struct UnderwaterBubbles([Option<Animation>; 3]);

impl UnderwaterBubbles {
    pub(super) fn load(archive: &WaDirArchive<'_>) -> Self {
        Self(std::array::from_fn(|i| {
            Animation::load(archive, &format!("bubble{}.spr", i + 1))
        }))
    }

    pub(super) fn draw(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        view: Viewport,
        scene: &Scene<'_>,
        background: bool,
    ) {
        if scene.frame == 0 || view.world(0, canvas.height).1 <= scene.water_surface_y_px + 40 {
            return;
        }
        let particles = if scene.use_closed_map_scenery {
            66
        } else {
            200
        };
        let spawn_pos_y = if scene.use_closed_map_scenery {
            (scene.water_surface_y_px + 200).max(810)
        } else {
            scene.water_surface_y_px + 200
        };
        let last = (scene.frame - 1) / 8;
        let count = ((spawn_pos_y - scene.water_surface_y_px) / 8 + 4).clamp(0, 96) as u32;
        let first = last.saturating_sub(count);
        let stride = 3 + if background { 16 * particles } else { 0 };
        let mut random = random_ahead(0x87654321, 2 * particles + stride * u64::from(first));
        for n in first..=last {
            let x = i32::from(random as u16) % (scene.width + 512).max(1) - 256;
            let size = (random_ahead(random, 1) >> 16) as usize % 3;
            let age = scene.frame - n * 8;
            if let Some(animation) = &self.0[size] {
                let (mut dx, mut dy) = bubble_motion(random, size, age);
                if scene.lag > 0 {
                    let before = bubble_motion(random, size, age - 1);
                    dx += ((before.0 - dx) * scene.lag as i32 + 32768) >> 16;
                    dy += ((before.1 - dy) * scene.lag as i32 + 32768) >> 16;
                }
                let y = spawn_pos_y + dy;
                if y > scene.water_surface_y_px {
                    animation.draw(
                        canvas,
                        view,
                        (x + dx, y),
                        age as i32 * 0x189 - ((scene.lag as i32 * 0x189) >> 16),
                    );
                }
            }
            random = random_ahead(random, stride);
        }
    }
}

fn bubble_motion(mut random: u32, size: usize, age: u32) -> (i32, i32) {
    let lift = ((i64::from((size as i32 + 1) * 0x9999 + 0x6667) * 0x4ccc) >> 16) as i32;
    let damp = |value| ((i64::from(value) * 0xcccc) >> 16) as i32;
    let (mut x, mut y, mut vx, mut vy) = (0, 0, 0, 0);
    for _ in 0..age {
        x += vx;
        y += vy;
        advance(&mut random);
        vx = damp(vx + (random >> 16) as i32 - 0x8000);
        vy = damp(vy - lift + i32::from(random as u16) - 0x8000);
    }
    (x >> 16, y >> 16)
}

fn random_ahead(mut state: u32, mut steps: u64) -> u32 {
    let (mut mul, mut add) = (1_664_525_u32, 1_013_904_223_u32);
    while steps != 0 {
        if steps & 1 != 0 {
            state = state.wrapping_mul(mul).wrapping_add(add);
        }
        add = add.wrapping_mul(mul.wrapping_add(1));
        mul = mul.wrapping_mul(mul);
        steps >>= 1;
    }
    state
}

fn advance(random: &mut u32) {
    *random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
}
