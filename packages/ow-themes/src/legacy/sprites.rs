// SPDX-License-Identifier: 0BSD
use crate::raster::{Color, SpriteCanvas, rgb};
use crate::{PackSource, Viewport};
use ow_formats::{
    dir::WaDirArchive,
    img::{PixelRowAlignment, decode_img_picture},
    spr::{SpriteFrameRounding, animation_frame_index, decode_sprite_record},
    sprite_registry::SpriteBank,
};
use std::{collections::HashMap, io, sync::OnceLock};

const FLIP_HORIZONTALLY: u32 = 0x0004_0000;
const FLIP_VERTICALLY: u32 = 0x0008_0000;
const ADDITIVE_BLEND: u32 = 0x0020_0000;
const POISON_TINT: u32 = 0x0040_0000;
const REVERSED_SPRITE_ORDER: u32 = 0x0080_0000;
const ANGLE_QUARTER_ROTATIONS: u32 = 0x0100_0000;
const SPRITE_BOUNCE_FLAG: u32 = 0x0200_0000;
const LINEAR_LIGHT_LOOKUP: u32 = 0x0400_0000;
const DITHER_EVEN_ROWS: u32 = 0x0800_0000;
const DITHER_ODD_ROWS: u32 = 0x1000_0000;

#[derive(Clone, Copy, Default)]
pub(super) struct SpriteStyle {
    pub flags: u32,
    pub animation_frame_limit: u16,
    pub round: bool,
    pub dither_row_parity: u32,
}

#[derive(Default)]
pub(super) struct Sprites {
    main: HashMap<String, Graphic>,
    girders: [Option<Graphic>; 18],
    arrows: [Option<Graphic>; 32],
    water: HashMap<String, Graphic>,
}

pub(super) struct Graphic {
    size: [i32; 2],
    palette: Vec<Color>,
    frames: Vec<Frame>,
    playback: u16,
}

struct Frame {
    pixels_offset: crate::canvas::Cached,
    // The palette header includes the oriented frame dimensions.
    palettes: [crate::canvas::Cached; 2],
    bounds: [i32; 4],
    pixels: Vec<u8>,
}

pub(super) fn placement_image(handle: u8) -> String {
    match handle {
        1..=9 => format!("grds{}.img", handle - 1),
        10..=18 => format!("grdl{}.img", handle - 10),
        _ => "stopsign.img".to_owned(),
    }
}

impl Sprites {
    pub(super) fn load(
        source: &dyn PackSource,
        water: Option<&WaDirArchive<'_>>,
        bindings: &super::ArtworkBindings,
    ) -> io::Result<Self> {
        let mut sprites = Self::default();
        let results: Vec<_> = bindings
            .graphics_archives
            .iter()
            .map(|path| {
                let stamp_archive = bindings
                    .terrain_stamp_archive
                    .as_ref()
                    .is_some_and(|s| s.eq_ignore_ascii_case(path));
                sprites.load_archive(source, path, stamp_archive)
            })
            .collect();
        if sprites.main.is_empty() {
            if let Some(error) =
                results
                    .into_iter()
                    .rev()
                    .filter_map(Result::err)
                    .reduce(|first, next| {
                        if first.kind() == io::ErrorKind::NotFound
                            && next.kind() != io::ErrorKind::NotFound
                        {
                            next
                        } else {
                            first
                        }
                    })
            {
                return Err(error);
            }
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the W:A graphics archives contain no usable graphics",
            ));
        }
        if let Some(archive) = water {
            insert_archive_graphics(archive, &mut sprites.water);
        }
        Ok(sprites)
    }

    fn load_archive(
        &mut self,
        source: &dyn PackSource,
        path: &str,
        stamp_archive: bool,
    ) -> io::Result<()> {
        let bytes = source.read(path)?;
        let archive = WaDirArchive::parse(&bytes).map_err(|error| {
            io::Error::new(io::ErrorKind::InvalidData, format!("{path}: {error}"))
        })?;
        if stamp_archive {
            let image = |name: &str| Graphic::image(archive.record(archive.find(name).ok()?).ok()?);
            self.girders = std::array::from_fn(|i| image(&placement_image(i as u8 + 1)));
            self.arrows = std::array::from_fn(|i| image(&format!("arrow{i:02}.img")));
        }
        insert_archive_graphics(&archive, &mut self.main);
        Ok(())
    }

    pub(super) fn terrain_stamp(&self, kind: ow_scene::TerrainStampKind) -> Option<&Graphic> {
        use ow_scene::TerrainStampKind::{Arrow, Girder};
        match kind {
            Girder(i) => self.girders.get(usize::from(i).checked_sub(1)?),
            Arrow(i) => self.arrows.get(usize::from(i)),
        }?
        .as_ref()
    }

    pub(super) fn get(&self, name: &str) -> Option<&Graphic> {
        self.get_in(SpriteBank::Graphics, name)
    }

    pub(super) fn get_in(&self, bank: SpriteBank, names: &str) -> Option<&Graphic> {
        let default = match bank {
            SpriteBank::Water => &self.water,
            SpriteBank::Graphics | SpriteBank::Bungee => &self.main,
        };
        names.split('|').find_map(|name| {
            let (bank, name) = name
                .strip_prefix("water/")
                .map_or((default, name), |name| (&self.water, name));
            bank.get(name.strip_suffix(".spr").unwrap_or(name))
        })
    }

    pub(super) fn draw(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        view: Viewport,
        name: &str,
        frame: i32,
        position: (i32, i32),
        flip: bool,
    ) -> bool {
        let Some(graphic) = self.get(name) else {
            return false;
        };
        let index = frame.rem_euclid(graphic.frames.len() as i32) as usize;
        let orientation = Orientation {
            flip_x: flip,
            ..Orientation::default()
        };
        graphic.draw(
            canvas,
            view,
            position,
            index,
            orientation,
            SpriteStyle::default(),
        );
        true
    }

    pub(super) fn draw_registered(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        view: Viewport,
        name: &str,
        phase: i32,
        position: (i32, i32),
        style: SpriteStyle,
    ) -> bool {
        let Some(graphic) = self.get(name) else {
            return false;
        };
        graphic.draw_phase(canvas, view, phase, position, style);
        true
    }
}

fn insert_archive_graphics(archive: &WaDirArchive<'_>, bank: &mut HashMap<String, Graphic>) {
    for entry in archive.entries() {
        let Ok(name) = std::str::from_utf8(entry.name) else {
            continue;
        };
        let name = name.to_ascii_lowercase();
        // The animated water surface uses a separate device sprite format.
        if matches!(name.as_str(), "layer.spr" | "layer\\layer.spr") {
            continue;
        }
        let Some((key, decode)) = asset_decoder(&name) else {
            continue;
        };
        if !bank.contains_key(key)
            && let Ok(record) = archive.record(entry)
            && let Some(graphic) = decode(record)
        {
            bank.insert(key.to_owned(), graphic);
        }
    }
}

type GraphicDecoder = fn(&[u8]) -> Option<Graphic>;

fn asset_decoder(name: &str) -> Option<(&str, GraphicDecoder)> {
    if let Some(stem) = name.strip_suffix(".spr") {
        Some((stem, Graphic::sprite))
    } else if name.ends_with(".img") {
        Some((name, Graphic::image))
    } else {
        None
    }
}

fn palette_indices() -> impl FnMut([u8; 3]) -> u8 {
    let mut index = 0u8;
    move |_| {
        index = index.saturating_add(1);
        index
    }
}

fn sprite_palette_with_zero_slot(entries: Vec<[u8; 3]>) -> Vec<Color> {
    std::iter::once(0)
        .chain(
            entries
                .into_iter()
                .map(|[r, g, b]| rgb(r.into(), g.into(), b.into())),
        )
        .collect()
}

impl Graphic {
    pub(super) fn surviving_stamp(&self, stamp: &ow_scene::TerrainStamp) -> Self {
        let mask = &stamp.visible;
        let width = i32::from(mask.width());
        let height = i32::from(mask.height());
        // Clip the artwork to the stencil, including any trimmed girder padding.
        let pixels = (0..height)
            .flat_map(|y| {
                (0..width).map(move |x| {
                    if mask.get(x, y) && x < self.size[0] && y < self.size[1] {
                        self.frames[0].pixels[(y * self.size[0] + x) as usize]
                    } else {
                        0
                    }
                })
            })
            .collect();
        Self {
            size: [width, height],
            frames: vec![Frame {
                pixels_offset: Default::default(),
                palettes: Default::default(),
                bounds: [0, 0, width, height],
                pixels,
            }],
            playback: 0,
            palette: self.palette.clone(),
        }
    }

    pub(super) fn draw_static(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        view: Viewport,
        at: (i32, i32),
    ) {
        self.draw(
            canvas,
            view,
            at,
            0,
            Orientation::default(),
            SpriteStyle::default(),
        );
    }

    pub(super) fn draw_phase(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        view: Viewport,
        phase: i32,
        position: (i32, i32),
        style: SpriteStyle,
    ) {
        let (phase, orientation) = Orientation::for_phase(phase, style.flags);
        let index = self.select_frame(phase, style);
        self.draw(canvas, view, position, index, orientation, style);
    }

    pub(super) fn sprite(bytes: &[u8]) -> Option<Self> {
        if !bytes.starts_with(b"SPR\x1a") {
            return None;
        }
        let sprite = decode_sprite_record(bytes, palette_indices()).ok()?;
        let frames: Vec<_> = sprite
            .images()
            .map(|image| {
                let image = image.ok()?;
                let left = i32::from(image.left);
                let top = i32::from(image.top);
                Some(Frame {
                    pixels_offset: Default::default(),
                    palettes: Default::default(),
                    bounds: [
                        left,
                        top,
                        left + i32::from(image.width),
                        top + i32::from(image.height),
                    ],
                    pixels: image.pixels,
                })
            })
            .collect::<Option<_>>()?;
        if frames.is_empty() {
            return None;
        }
        Some(Self {
            size: [sprite.width.into(), sprite.height.into()],
            frames,
            playback: sprite.animation.playback,
            palette: sprite_palette_with_zero_slot(sprite.palette),
        })
    }

    fn image(bytes: &[u8]) -> Option<Self> {
        let image = decode_img_picture(bytes, PixelRowAlignment::Dword, palette_indices())
            .ok()?
            .image;
        if image.palette.is_empty() || image.width == 0 || image.height == 0 {
            return None;
        }
        let size = [i32::from(image.width), i32::from(image.height)];
        let mut pixels = Vec::with_capacity(usize::from(image.width) * usize::from(image.height));
        for y in 0..size[1] {
            for x in 0..size[0] {
                pixels.push(image.pixel(x, y));
            }
        }
        Some(Self {
            size,
            frames: vec![Frame {
                pixels_offset: Default::default(),
                palettes: Default::default(),
                bounds: [0, 0, size[0], size[1]],
                pixels,
            }],
            playback: 0,
            palette: sprite_palette_with_zero_slot(image.palette),
        })
    }

    pub(super) fn hud_sprite(&self, canvas: &mut SpriteCanvas<'_>, at: (i32, i32), phase: i32) {
        let view = Viewport {
            width: canvas.width as usize,
            height: canvas.height as usize,
            center: (canvas.width / 2, canvas.height / 2),
            zoom_256: 256,
            hud: true,
            hud_percent: 0,
        };
        let style = SpriteStyle::default();
        self.draw(
            canvas,
            view,
            at,
            self.select_frame(phase, style),
            Orientation::default(),
            style,
        );
    }

    fn select_frame(&self, phase: i32, style: SpriteStyle) -> usize {
        let count = u16::try_from(self.frames.len()).expect("frame count from the SPR header");
        let count = if style.animation_frame_limit == 0 {
            count
        } else {
            count.min(style.animation_frame_limit)
        };
        let rounding = if style.round {
            SpriteFrameRounding::Round
        } else {
            SpriteFrameRounding::Truncate
        };
        animation_frame_index(phase, self.playback, count, rounding)
    }

    fn draw(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        view: Viewport,
        position: (i32, i32),
        index: usize,
        orientation: Orientation,
        style: SpriteStyle,
    ) {
        let frame = &self.frames[index];
        let [left, top, right, bottom] = frame.bounds;
        if left >= right || top >= bottom || canvas.width <= 0 || canvas.height <= 0 {
            return;
        }
        let (mut x, mut y, mut full) = ((left, right), (top, bottom), self.size);
        if orientation.transpose {
            std::mem::swap(&mut x, &mut y);
            full.swap(0, 1);
        }

        let scale = i64::from(view.zoom_256.max(1));
        let horizontal = SpriteMirrorAxis::new(
            x,
            full[0],
            orientation.flip_x,
            position.0,
            view.center.0,
            view.width,
            scale,
        );
        let vertical = SpriteMirrorAxis::new(
            y,
            full[1],
            orientation.flip_y,
            position.1,
            view.center.1,
            view.height,
            scale,
        );
        let x_range = horizontal.clip(canvas.width);
        let y_range = vertical.clip(canvas.height);
        let stride = (right - left) as usize;
        let mode = PixelMode::new(style);
        if let Some(c) = &mut canvas.commands {
            if x_range.is_empty() || y_range.is_empty() {
                return;
            }
            let bounds = [
                x_range.start as i32,
                y_range.start as i32,
                x_range.len() as i32,
                y_range.len() as i32,
            ];
            // Bits 0..2 orient the frame, 3..5 select colour operations.
            // Bits 6 and 7 keep even or odd pixels respectively (canvas.wgsl).
            let flags = i32::from(horizontal.mirrored)
                | i32::from(vertical.mirrored) << 1
                | i32::from(orientation.transpose) << 2
                | i32::from(mode.poison) << 3
                | i32::from(mode.additive) << 4
                | i32::from(mode.linear.is_some()) << 5
                | mode.apply_sprite_dithering.map_or(0, |p| 64 << p);
            if mode.additive || mode.linear.is_some() {
                c.sample(bounds, mode.linear);
            }
            let pixels = frame.pixels_offset.get(c, |c| c.bytes(&frame.pixels));
            let palette = frame.palettes[usize::from(orientation.transpose)].get(c, |c| {
                c.palette(
                    [
                        horizontal.size as u32,
                        vertical.size as u32,
                        self.palette.len() as u32,
                    ]
                    .into_iter()
                    .chain(self.palette.iter().copied()),
                )
            });
            return c.layer(
                bounds,
                crate::canvas::Layer::Sprite,
                [pixels, palette, stride as i32],
                [
                    horizontal.bias(x_range.start),
                    vertical.bias(y_range.start),
                    scale as i32,
                    flags,
                ],
            );
        }
        for (dy, row) in canvas
            .rows_mut()
            .enumerate()
            .skip(y_range.start)
            .take(y_range.len())
        {
            let sy = vertical.sample(dy);
            for (dx, dest) in row
                .iter_mut()
                .enumerate()
                .skip(x_range.start)
                .take(x_range.len())
            {
                let sx = horizontal.sample(dx);
                let si = if orientation.transpose {
                    sx * stride + sy
                } else {
                    sy * stride + sx
                };
                let index = usize::from(frame.pixels[si]);
                if index != 0
                    && let Some(&colour) = self.palette.get(index)
                {
                    mode.write(dest, colour, dx ^ dy);
                }
            }
        }
    }
}

#[derive(Default)]
struct Orientation {
    transpose: bool,
    flip_x: bool,
    flip_y: bool,
}

impl Orientation {
    fn for_phase(mut phase: i32, flags: u32) -> (i32, Self) {
        let mut result = Self::default();
        if flags & REVERSED_SPRITE_ORDER != 0 {
            phase = 0x10000i32.wrapping_sub(phase);
            if (469..=471).contains(&(flags & 0xffff)) {
                phase = phase.wrapping_mul(8) / 18;
            }
        }
        if flags & SPRITE_BOUNCE_FLAG != 0 {
            let squeezed = phase.wrapping_mul(31) / 32;
            phase = ((squeezed.wrapping_add(0x400) & 0xffff) % 0xf800) / 2;
            if phase & 0x400 != 0 {
                phase = (phase & !0x400) | 0x8000;
            }
        }
        if flags & ANGLE_QUARTER_ROTATIONS != 0 {
            let sector = phase.wrapping_mul(4).wrapping_add(0x8000);
            let quarter = (sector >> 16) % 4;
            phase = sector & 0xffff;
            result.transpose = matches!(quarter, 1 | 3);
            result.flip_x = matches!(quarter, 0 | 1);
            result.flip_y = matches!(quarter, 0 | 3);
        }
        result.flip_x ^= flags & FLIP_HORIZONTALLY != 0;
        result.flip_y ^= flags & FLIP_VERTICALLY != 0;
        (phase, result)
    }
}

struct SpriteMirrorAxis {
    start: i64,
    end: i64,
    scale: i64,
    screen_center: i64,
    world_start: i64,
    size: usize,
    mirrored: bool,
}

impl SpriteMirrorAxis {
    fn new(
        bounds: (i32, i32),
        sprite_extent_px: i32,
        mirrored: bool,
        sprite_position_px: i32,
        view_center_px: i32,
        viewport_extent_px: usize,
        zoom_256: i64,
    ) -> Self {
        let (first, last) = bounds;
        let offset = if mirrored {
            sprite_extent_px / 2 - last
        } else {
            first - sprite_extent_px / 2
        };
        let world_start =
            i64::from(sprite_position_px) - i64::from(view_center_px) + i64::from(offset);
        let size = (last - first) as usize;
        let screen_center = (viewport_extent_px / 2) as i64;
        let project = |value: i64| {
            ((i128::from(value) * i128::from(zoom_256)).div_euclid(256) + i128::from(screen_center))
                .clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
        };
        Self {
            start: project(world_start),
            end: project(world_start + size as i64),
            scale: zoom_256,
            screen_center,
            world_start,
            size,
            mirrored,
        }
    }

    fn clip(&self, limit: i32) -> std::ops::Range<usize> {
        let limit = i64::from(limit);
        self.start.clamp(0, limit) as usize..self.end.clamp(0, limit) as usize
    }

    // Subtract the world origin before narrowing to the shader's 32-bit coordinates.
    fn bias(&self, pixel: usize) -> i32 {
        ((pixel as i64 - self.screen_center + 1) * 256 - 1 - self.world_start * self.scale) as i32
    }

    fn sample(&self, pixel: usize) -> usize {
        // Invert the floored boundaries used to place the sprite. A source
        // pixel owns the output pixels between its boundary and the next.
        let edge = (pixel as i64 - self.screen_center + 1) * 256 - 1;
        let source = (edge.div_euclid(self.scale) - self.world_start) as usize;
        if self.mirrored {
            self.size - 1 - source
        } else {
            source
        }
    }
}

struct PixelMode {
    additive: bool,
    poison: bool,
    linear: Option<&'static [u8]>,
    apply_sprite_dithering: Option<usize>,
}

impl PixelMode {
    fn new(style: SpriteStyle) -> Self {
        let additive = style.flags & ADDITIVE_BLEND != 0;
        let linear = (!additive && style.flags & LINEAR_LIGHT_LOOKUP != 0).then(linear_intensity);
        let apply_sprite_dithering = (!additive
            && linear.is_none()
            && style.flags & (DITHER_EVEN_ROWS | DITHER_ODD_ROWS) != 0)
            .then_some(
                ((style.dither_row_parity & 1) ^ u32::from(style.flags & DITHER_EVEN_ROWS == 0))
                    as usize,
            );
        Self {
            additive,
            poison: style.flags & POISON_TINT != 0,
            linear,
            apply_sprite_dithering,
        }
    }

    fn write(&self, dest: &mut Color, mut source: Color, dither_row_parity: usize) {
        if self
            .apply_sprite_dithering
            .is_some_and(|expected_row_parity| dither_row_parity & 1 != expected_row_parity)
        {
            return;
        }
        if self.poison {
            source = combine(source, 0x1c4323, |a, b| a.saturating_add(b));
        }
        *dest = if self.additive {
            combine(source, *dest, |a, b| a.saturating_add(b))
        } else if let Some(table) = self.linear {
            combine(source, *dest, |a, b| {
                table[usize::from(a) * 256 + usize::from(b)]
            })
        } else {
            source
        };
    }
}

fn combine(a: Color, b: Color, channel: impl Fn(u8, u8) -> u8) -> Color {
    let mix = |shift| u32::from(channel((a >> shift) as u8, (b >> shift) as u8)) << shift;
    mix(16) | mix(8) | mix(0)
}

fn linear_intensity() -> &'static [u8] {
    static SPRITE_LOOKUP_TABLE: OnceLock<Vec<u8>> = OnceLock::new();
    SPRITE_LOOKUP_TABLE.get_or_init(|| {
        // Gamma 2.2 = 2 + 1/5. Find the fifth root in Q22, then use
        // the same monotone curve for the inverse (rounding up).
        let values: [u64; 256] = std::array::from_fn(|value| {
            let target = (value as u128) << 110;
            let (mut low, mut high) = (0u64, 4 << 22);
            while high - low > 1 {
                let mid = (low + high) / 2;
                if u128::from(mid).pow(5) <= target {
                    low = mid;
                } else {
                    high = mid;
                }
            }
            low * (value as u64).pow(2)
        });
        let mut table = vec![0; 256 * 256];
        for a in 0..256 {
            for b in a..256 {
                let sum = values[a] + values[b];
                let level = values.partition_point(|&v| 2 * v < sum) as u8;
                table[a * 256 + b] = level;
                table[b * 256 + a] = level;
            }
        }
        table
    })
}
