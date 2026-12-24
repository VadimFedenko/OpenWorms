// SPDX-License-Identifier: 0BSD
mod font;
mod layout;
use crate::chat::fit_text;
use crate::hud_scale::{TRANSPARENT, composite};
use crate::{PackSource, UiPack, Viewport, raster::SpriteCanvas};
use font::Face;
use layout::{HudProjection, logical_size};
use ow_formats::{
    dir::WaDirArchive,
    img::{Image, PixelRowAlignment, read_image_limited},
};
use ow_scene::{Scene, TeamView, VisualObjectKind};

#[derive(Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct HudStyle {
    #[serde(default)]
    overlay: crate::match_hud::OverlayStyle,
    palette_image: String,
    phone: String,
    plain_font: String,
    edge_font: String,
    team_fonts: [String; 6],
    team_headers: [String; 6],
    seconds_fonts: [String; 3],
    wind: [String; 2],
    slide_ms: u64,
    fallback_teams: [u32; 6],
    colours: HudColours,
}

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct HudColours {
    plain: u32,
    edge: u32,
    urgent: u32,
    anonymous: u32,
    dim: u32,
    warning: u32,
    inventory: u32,
    wind: [u32; 2],
}

impl HudStyle {
    pub(super) fn valid(&self) -> bool {
        self.overlay.valid()
            && self.slide_ms <= 2000
            && [
                &self.palette_image,
                &self.phone,
                &self.plain_font,
                &self.edge_font,
            ]
            .into_iter()
            .chain(&self.team_fonts)
            .chain(&self.team_headers)
            .chain(&self.seconds_fonts)
            .chain(&self.wind)
            .all(|n| {
                !n.is_empty()
                    && n.len() <= 64
                    && n.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
            })
    }
}

struct HudImage {
    image: Image,
    pixels: crate::canvas::Cached,
    palettes: [crate::canvas::Cached; 2],
}

fn image(archive: &WaDirArchive<'_>, name: &str) -> Option<HudImage> {
    let bytes = archive.record_named(name).ok()?;
    let mut index = 0;
    let decoded = read_image_limited(
        bytes,
        PixelRowAlignment::Dword,
        |_| {
            index += 1;
            index
        },
        65536,
    )
    .ok()?;
    Some(HudImage {
        image: decoded.image,
        pixels: Default::default(),
        palettes: Default::default(),
    })
}

fn pixel(img: &Image, x: i32, y: i32) -> Option<u32> {
    let index = img.pixel(x, y).checked_sub(1)?;
    let &[r, g, b] = img.palette.get(usize::from(index))?;
    Some(u32::from_be_bytes([0, r, g, b]))
}

#[derive(Clone, Copy)]
enum HudImageStyle {
    Normal,
    Inventory,
}

impl HudImageStyle {
    // Both variants share one-based pixel indices, but use different palettes.
    fn colour(self, source: u32) -> Option<u32> {
        match (self, source) {
            (Self::Normal, _) => Some(source),
            (_, 0) => None,
            (Self::Inventory, _) => Some(source),
        }
    }
}
fn blit(
    canvas: &mut SpriteCanvas<'_>,
    source: &HudImage,
    [x, y, w, h]: [i32; 4],
    [sx, sy]: [i32; 2],
    style: HudImageStyle,
) {
    let img = &source.image;
    let w = w.min(i32::from(img.width) - sx);
    let h = h.min(i32::from(img.height) - sy);
    if w <= 0 || h <= 0 {
        return;
    }
    if let Some(c) = &mut canvas.commands {
        let palette = source.palettes[style as usize].get(c, |c| {
            let mut colors = [u32::MAX; 256];
            for (slot, &[r, g, b]) in colors[1..].iter_mut().zip(&img.palette) {
                let color = u32::from_be_bytes([0, r, g, b]);
                if let Some(color) = style.colour(color) {
                    *slot = color;
                }
            }
            c.palette(colors)
        });
        let pixels = source.pixels.get(c, |c| c.bytes(&img.pixels));
        return c.layer(
            [x, y, w, h],
            crate::canvas::Layer::Blit,
            [pixels, palette, img.stride as i32],
            [sx, sy, i32::from(img.bits_per_pixel == 1), 0],
        );
    }
    for j in 0..h {
        for i in 0..w {
            if let Some(color) = pixel(img, sx + i, sy + j).and_then(|color| style.colour(color)) {
                canvas.set(x + i, y + j, color);
            }
        }
    }
}

struct Panel {
    overlay: crate::match_hud::OverlayStyle,
    inks: HudColours,
    slide_ms: u64,
    header: [Option<Face>; 6],
    board_face: Option<Face>,
    hud_phone_icon: Option<super::sprites::Graphic>,
    markers: [Option<super::sprites::Graphic>; 6],
    teams: [Option<Face>; 6],
    colours: [u32; 6],
    plain: Face,
    warning: Face,
    anonymous: Face,
    dim: Face,
    key_font: Option<Face>,
    hover_key: Option<Face>,
    idle_icons: Vec<Option<HudImage>>,
    grey_font: Option<Face>,
    seconds: [Option<Face>; 3],
    wind: [Option<HudImage>; 2],
    icons: Vec<Option<HudImage>>,
}

mod inventory;
mod slides;
use inventory::{Inventory, weapon_bit};
#[derive(Default)]
struct HudScratch {
    menu: Option<crate::menu::Layout>,
    slides: slides::Slides,
    inventory: Inventory,
    team_rows: Vec<usize>,
    x_samples: Vec<usize>,
}

impl Panel {
    fn load(
        bytes: &[u8],
        ext: Option<&[u8]>,
        icons: &super::indexed_recipe::IconBindings,
        style: &HudStyle,
    ) -> Option<Self> {
        let dir = WaDirArchive::parse(bytes).ok()?;
        let inks = style.colours;
        let colours_img = image(&dir, &style.palette_image);
        let colours = std::array::from_fn(|i| {
            colours_img
                .as_ref()
                .and_then(|img| pixel(&img.image, i as i32, 0))
                .unwrap_or(style.fallback_teams[i])
        });
        let face = |name: &str, extra: Option<&[u8]>, colour| {
            Face::new(dir.record(dir.find(name).ok()?).ok()?, extra, colour)
        };
        let teams = std::array::from_fn(|i| face(&style.team_fonts[i], ext, colours[i]));
        let header = std::array::from_fn(|i| face(&style.team_headers[i], None, colours[i]));
        let hud_phone_icon = dir
            .find(&style.phone)
            .ok()
            .and_then(|e| dir.record(e).ok())
            .and_then(super::sprites::Graphic::sprite);
        let plain = face(&style.plain_font, ext, inks.plain)?;
        Some(Self {
            inks,
            overlay: style.overlay,
            slide_ms: style.slide_ms,
            header,
            board_face: face("medwht1.fnt", None, inks.plain),
            hud_phone_icon,
            markers: ['r', 'b', 'g', 'y', 'p', 'c'].map(|suffix| {
                super::sprites::Graphic::sprite(
                    dir.record_named(&format!("cursor{suffix}.spr")).ok()?,
                )
            }),
            teams,
            colours,
            anonymous: plain.tinted(inks.anonymous),
            dim: plain.tinted(inks.dim),
            warning: plain.tinted(inks.warning),
            plain,
            key_font: face("smlwht2.fnt", None, inks.edge),
            hover_key: face("smlwht1.fnt", None, inks.plain),
            idle_icons: (0..=70)
                .map(|id| {
                    let name = icons.get(id as usize)?;
                    image(&dir, &format!(r"lo\{name}.img"))
                })
                .collect(),
            grey_font: face(&style.edge_font, ext, inks.edge),
            seconds: std::array::from_fn(|i| {
                face(
                    &style.seconds_fonts[i],
                    None,
                    [inks.edge, inks.plain, inks.urgent][i],
                )
            }),
            wind: std::array::from_fn(|i| image(&dir, &style.wind[i])),
            icons: (0..=70)
                .map(|id| {
                    let name = icons.get(id as usize)?;
                    image(&dir, &format!(r"hi\{name}.img|lo\{name}.img"))
                })
                .collect(),
        })
    }

    fn draw_label(&self, canvas: &mut SpriteCanvas<'_>, font: &Face, x: i32, y: i32, text: &[u8]) {
        draw_boxed_label(canvas, font, x, y, text, self.inks.edge);
    }

    fn draw_text_label(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        face: &Face,
        x: i32,
        y: i32,
        text: &str,
    ) {
        draw_boxed_text(canvas, face, x, y, text, self.inks.edge);
    }

    fn header_face(&self, ink: ow_scene::ChatColour) -> &Face {
        match ink {
            ow_scene::ChatColour::Team(i) => self
                .header
                .get(i as usize)
                .and_then(Option::as_ref)
                .unwrap_or_else(|| self.team_face(i)),
            _ => self.board_face.as_ref().unwrap_or(&self.plain),
        }
    }

    fn team_face(&self, n: u8) -> &Face {
        self.teams
            .get(n as usize)
            .and_then(Option::as_ref)
            .unwrap_or(&self.plain)
    }

    fn draw(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        scene: &Scene<'_>,
        view: &HudProjection,
        scratch: &mut HudScratch,
    ) {
        scratch.slides.update(scene, self.slide_ms);
        if scene.menu.is_some_and(|m| m.hide_other_hud) {
            scratch.menu = crate::menu::draw_at(canvas, scene, self, scratch.slides.menu());
            return;
        }
        if scene.show_inventory {
            scratch
                .inventory
                .refresh(scene, canvas.width, canvas.height, |i| {
                    self.icons[i]
                        .as_ref()
                        .map(|icon| (i32::from(icon.image.width), i32::from(icon.image.height)))
                });
        }
        self.draw_object_labels(canvas, scene, view, false);
        self.teams(canvas, scene, &mut scratch.team_rows);
        self.wind(canvas, scene);
        crate::match_hud::draw(
            canvas,
            scene,
            self,
            |x, y| view.screen(x, y),
            |c, id, x, y, size| {
                let Some(icon) = self.icons.get(id as usize).and_then(Option::as_ref) else {
                    return false;
                };
                let ox = (i32::from(icon.image.width) - size).max(0) / 2;
                let oy = (i32::from(icon.image.height) - size).max(0) / 2;
                blit(
                    c,
                    icon,
                    [x - size / 2, y - size / 2, size, size],
                    [ox, oy],
                    HudImageStyle::Normal,
                );
                true
            },
        );
        self.timer(canvas, scene);
        if let Some((ink, ready)) = scene.ready_prompt() {
            let face = self.header_face(ink);
            self.draw_text_label(
                canvas,
                face,
                canvas.width / 2,
                52,
                fit_text(&ready, canvas.width - 10, |part| face.width_text(part)),
            );
        }
        let chat_y = scratch.slides.chat.top(crate::chat_height(
            canvas.height,
            scene.chat_rows_adjustment,
        ));
        let inventory_dx = scratch
            .slides
            .inventory_dx(canvas.width - scratch.inventory.x);
        if let Some(phone) = &self.hud_phone_icon
            && let Some(at) = scratch
                .slides
                .chat
                .phone(scene, canvas.width, view.center_x())
        {
            let phase = (scene.hud.animation_millis % 1000 * 65536 / 1000) as i32;
            phone.hud_sprite(canvas, at, phase);
        }
        if let Some(y) = chat_y {
            crate::chat::draw_at(canvas, scene, self, y);
        }
        if let Some(dx) = inventory_dx {
            self.inventory(canvas, scene, &scratch.inventory, dx);
        }
        scratch.menu = crate::menu::draw_at(canvas, scene, self, scratch.slides.menu());
    }

    fn draw_object_labels(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        scene: &Scene<'_>,
        view: &HudProjection,
        world: bool,
    ) {
        let names = world || !view.native_size();
        // See-through names blend over damage. Opaque names must leave it legible.
        if names && !scene.worm_info_opaque {
            self.damage_labels(canvas, scene, view);
        }
        for object in scene.label_order() {
            if object.label_behind_bodies() {
                if !names {
                    continue;
                }
            } else if world {
                continue;
            }
            if object.kind != VisualObjectKind::Worm {
                let (x, y) = view.screen(object.position.0, object.position.1);
                let visible = (0..canvas.width).contains(&x) && (0..canvas.height).contains(&y);
                if !visible {
                    continue;
                }
                if let Some(caption) = scene.object_caption(object) {
                    let face = if object.super_weapon_crate && scene.blink() {
                        &self.plain
                    } else {
                        self.grey_font.as_ref().unwrap_or(&self.plain)
                    };
                    if let Some(ow_scene::FuseLabel {
                        center: (wx, wy),
                        warning,
                        highlight,
                    }) = scene.projectile_label(object)
                    {
                        let (cx, cy) = view.screen(wx, wy);
                        let font = if warning {
                            self.team_face(0)
                        } else {
                            &self.plain
                        };
                        draw_boxed_text(
                            canvas,
                            font,
                            cx,
                            cy - font.height() / 2,
                            &caption,
                            if highlight {
                                self.inks.plain
                            } else {
                                self.inks.edge
                            },
                        );
                        continue;
                    }
                    let opaque = object.kind == VisualObjectKind::Mine || scene.worm_info_opaque;
                    let width = face.width_text(&caption);
                    let center = layout::clamp_center(x, width, canvas.width);
                    let top =
                        (y - view.vertical_pixels(if object.kind == VisualObjectKind::Mine {
                            26
                        } else {
                            25
                        }))
                        .clamp(0, (canvas.height - face.height() - 1).max(0));
                    if opaque {
                        draw_boxed_text(canvas, face, center, top, &caption, self.inks.edge);
                    } else {
                        canvas.translucent_label(
                            [center - width / 2 - 4, top, width + 7, face.height() + 1],
                            |local| {
                                draw_boxed_text(
                                    local,
                                    face,
                                    4 + width / 2,
                                    0,
                                    &caption,
                                    self.inks.edge,
                                )
                            },
                        );
                    }
                }
                continue;
            }
            let Some((wx, wy)) = object.worm_label_anchor() else {
                continue;
            };
            let (x, y) = view.screen(wx, wy);
            let Some(hp) = object.health else { continue };
            let team = scene.teams.iter().find(|t| Some(t.id) == object.team);
            let colour = team.map_or(6, |t| t.colour);
            let health = hp.to_string();
            let face = if scene.highlighted(object.active) {
                &self.plain
            } else {
                self.team_face(colour)
            };
            let step = face.height() + 1;
            let health_y =
                y - view.vertical_pixels(team.map_or(25, |t| t.worm_label_offset())) - step / 2;
            let border = if scene.poison_warning(object) {
                self.colours[2]
            } else {
                self.inks.edge
            };
            for (row, label) in team
                .map_or(scene.worm_info, |t| t.visible_rows(scene.worm_info))
                .rows(
                    health.as_bytes(),
                    object.label.unwrap_or_default(),
                    team.map_or(&[], |t| t.name),
                )
            {
                draw_worm_label(
                    canvas,
                    face,
                    label_center(x, face, label),
                    health_y - row * step,
                    label,
                    border,
                    scene.worm_info_opaque,
                );
            }
        }
        if names && scene.worm_info_opaque {
            self.damage_labels(canvas, scene, view);
        }
    }

    fn damage_labels(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        scene: &Scene<'_>,
        view: &HudProjection,
    ) {
        for object in &scene.objects {
            if let Some((text, _)) = object.damage_popup {
                let (x, y) = object.damage_center();
                let (cx, cy) = view.screen(x, y);
                let face = scene
                    .teams
                    .iter()
                    .find(|t| Some(t.id) == object.team)
                    .map_or(&self.plain, |team| self.team_face(team.colour));
                let center = label_center(cx, face, text);
                self.draw_label(canvas, face, center, cy - face.height() / 2, text);
            }
        }
    }

    fn teams(&self, canvas: &mut SpriteCanvas<'_>, scene: &Scene<'_>, rows: &mut Vec<usize>) {
        let middle = canvas.width / 2;
        inventory::team_rows(scene, rows);
        let line = self.plain.height();
        let groups = rows
            .iter()
            .enumerate()
            .filter(|(i, t)| {
                *i == 0 || scene.teams[rows[*i - 1]].alliance != scene.teams[**t].alliance
            })
            .count();
        let height = line * rows.len() as i32 + 3 * groups as i32 + 1;
        // The visible replay HUD keeps the standings pinned when the match's
        // temporary turn-transition panel has already slid away.
        let standings_slide_progress = if scene.team_status_autohide {
            scene.hud.standings_slide.clamp(0, 65536)
        } else {
            65536
        };
        let mut y = canvas.height + 1
            - ((i64::from(height) * i64::from(standings_slide_progress)) >> 16) as i32;
        let mut previous = None;
        for &i in rows.iter() {
            let t = &scene.teams[i];
            if previous.is_some_and(|group| group != t.alliance) {
                y += 3;
            }
            previous = Some(t.alliance);
            let offset = scene.standings_offset(t.id, line);
            y += offset;
            let highlight = scene.highlighted(t.active);
            let face = if highlight {
                &self.plain
            } else {
                self.team_face(t.colour)
            };
            let name = face.fit(t.name, middle - 124);
            let w = face.width(name);
            let colour = if highlight {
                self.inks.plain
            } else {
                self.allied_team_colour(t.colour)
            };
            self.draw_label(canvas, face, middle - 4 - (w + 7) / 2, y, name);
            let has_flag = !t.team_flag_pixels.is_empty();
            if has_flag {
                flag(canvas, middle - 2, y, t);
            }
            let x = middle + if has_flag { 20 } else { 0 };
            let bar = ((i64::from(t.health_bar_fraction) * 100) >> 16)
                .clamp(0, i64::from(canvas.width - 198 - x)) as i32;
            outlined(canvas, x, y, bar + 4, line + 1, self.inks.edge);
            canvas.rect(x + 2, y + 2, bar, line - 3, colour);
            for corner in [x + 2, x + bar + 1] {
                canvas.set(corner, y + 2, 0);
                canvas.set(corner, y + line - 2, 0);
            }
            crate::match_hud::flame(canvas, scene, t.flame, x + 2, y, bar);
            y += line - offset;
        }
    }

    fn allied_team_colour(&self, n: u8) -> u32 {
        self.colours
            .get(usize::from(n))
            .copied()
            .unwrap_or(self.inks.plain)
    }

    fn wind(&self, canvas: &mut SpriteCanvas<'_>, scene: &Scene<'_>) {
        let x = canvas.width - 190;
        let y = canvas.height - 20 + scene.wind_drop();
        outlined(canvas, x, y, 181, 17, self.inks.plain);
        canvas.rect(x + 90, y, 1, 17, self.inks.plain);
        // wind_offset already converts the full gauge to a signed half-width.
        let delta = wind_offset(scene.display_wind);
        let right = delta > 0;
        if (-1..=2).contains(&delta) {
            return;
        }
        // The source rectangle already reverses direction for the right strip.
        // Using signed wind here would make both strips travel to the right.
        let scroll = scene.hud.wind_phase;
        let start = if right { 92 } else { 90 + delta };
        let strip = self.wind[usize::from(right)].as_ref();
        if let Some(img) = strip {
            blit(
                canvas,
                img,
                [x + start, y + 2, delta.abs() - 1, 13],
                [if right { 7 - scroll } else { scroll }, 0],
                HudImageStyle::Normal,
            );
        } else {
            for col in 0..delta.abs() - 1 {
                for row in 0i32..13 {
                    let src = col + if right { 7 - scroll } else { scroll };
                    if (src - (row - 6).abs() * delta.signum()).rem_euclid(8) < 4 {
                        canvas.set(
                            x + start + col,
                            y + row + 2,
                            self.inks.wind[usize::from(right)],
                        );
                    }
                }
            }
        }
        canvas.set(x + 90 + delta, y + 2, 0);
        canvas.set(x + 90 + delta, y + if right { 14 } else { 15 }, 0);
    }

    fn timer(&self, canvas: &mut SpriteCanvas<'_>, scene: &Scene<'_>) {
        let hud = &scene.hud;
        let time = scene.elapsed_clock();
        let center = if scene.extra_info { 58 } else { 38 };
        let digits = self.grey_font.as_ref().unwrap_or(&self.plain);
        self.draw_label(
            canvas,
            digits,
            center + 1 - (digits.width(time.as_bytes()) & 1),
            canvas.height - 73,
            time.as_bytes(),
        );
        if let Some(team) = scene.teams.iter().find(|t| Some(t.id) == hud.timer_team) {
            let ms = hud.display_turn_millis.max(0) as u32;
            let red = scene.timer_alert();
            let face_index = if red {
                2
            } else {
                usize::from(hud.turn_timer_running)
            };
            let face = self.seconds[face_index].as_ref().unwrap_or(&self.plain);
            let top = canvas.height - 51
                + if scene.extra_info && hud.timer_pinned {
                    0
                } else {
                    60 * (65536 - hud.timer_slide) / 65536
                };
            let border = self.allied_team_colour(team.colour);
            outlined(canvas, 10, top, 2 * (center - 10), 42, border);
            if scene.extra_info {
                canvas.rect(65, top + 1, 1, 40, border);
                for y in [top + 1, top + 40] {
                    canvas.set(64, y, border);
                }
            }
            let draw_time = |canvas: &mut SpriteCanvas<'_>, face: &Face, y, time_text: &str, ms| {
                let width = face.width(time_text.as_bytes());
                face.draw(
                    canvas,
                    if scene.extra_info {
                        61 - width
                    } else {
                        center - width / 2
                    },
                    y,
                    time_text.as_bytes(),
                );
                if scene.extra_info {
                    face.draw(canvas, 70, y, format!("{:02}", ms / 10 % 100).as_bytes());
                }
            };
            let round = scene.round_clock();
            let countdown_y = top + if round.is_none() { 6 } else { 0 };
            let turn = scene.turn_clock();
            draw_time(
                canvas,
                face,
                countdown_y,
                turn.split('.').next().unwrap_or_default(),
                ms,
            );
            if let Some(round) = round {
                let round_timer_ms = hud.round_countdown_ms as u32;
                let digits = if hud.turn_timer_running {
                    &self.plain
                } else {
                    self.grey_font.as_ref().unwrap_or(&self.plain)
                };
                let time_text = round.split('.').next().unwrap_or_default();
                draw_time(canvas, digits, top + 23, time_text, round_timer_ms);
            }
        }
        if let Some(key) = scene.phase_key() {
            let phase = scene.language().text(key);
            self.draw_text_label(canvas, &self.plain, canvas.width / 2, 10, phase);
        }
    }

    fn inventory(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        scene: &Scene<'_>,
        grid: &Inventory,
        dx: i32,
    ) {
        if grid.rows.is_empty() {
            crate::match_hud::tabs(canvas, scene, self, dx);
            return;
        }
        let Inventory {
            x,
            top,
            bottom,
            width,
            columns,
            ..
        } = *grid;
        let x = x + dx;
        let face = self.key_font.as_ref().unwrap_or(&self.plain);
        outlined(canvas, x, top, width, bottom - top, self.inks.edge);
        canvas.span(x + 1, top + 1, width - 2, self.inks.edge);
        let bottom = bottom + if grid.tabs { 0 } else { 21 };
        canvas.rect(x, top + 1, 2, grid.bottom - top - 2, self.inks.edge);
        canvas.rect(
            x + width - 2,
            top + 1,
            2,
            grid.bottom - top - 2,
            self.inks.edge,
        );
        let hovered = scene
            .inventory_pointer
            .filter(|_| scene.show_inventory)
            .and_then(|p| grid.cell_at(p, dx));
        let foreign = scene.foreign_stock();
        for row in &grid.rows {
            let y = row.y;
            canvas.span(x, y + 29, width, self.inks.edge);
            for j in 1..columns {
                canvas.rect(x + 1 + j * 29, y, 1, 29, self.inks.edge);
            }
            let key = if row.key == 0 {
                scene.language().text("hud.utilities").to_owned()
            } else if let Some(active) = scene.hud_bindings {
                active
                    .weapon_groups
                    .get(row.key - 1)
                    .cloned()
                    .unwrap_or_default()
            } else {
                scene
                    .language()
                    .message("hud.function_key", &[("key", &row.key.to_string())])
            };
            let highlighted = grid.cells[row.cells.clone()]
                .iter()
                .any(|cell| Some(cell.id) == hovered);
            let key_font = if highlighted {
                self.hover_key.as_ref().unwrap_or(face)
            } else {
                face
            };
            let key = fit_text(&key, width - 6, |part| key_font.width_text(part));
            key_font.draw_text(canvas, x + 3, y + 1, key);
            for cell in &grid.cells[row.cells.clone()] {
                let left = dx + cell.left;
                if Some(cell.id) == hovered {
                    let edge = if cell.id >= 62 {
                        self.overlay.utility
                    } else if scene.super_weapons.contains(&cell.id) {
                        self.overlay.super_weapon
                    } else {
                        0xb0b0b0
                    };
                    canvas.rect(left, y + 1, 28, 28, edge);
                    canvas.rect(left + 1, y + 2, 26, 26, 0x444444);
                }
                let delayed = grid.delayed & weapon_bit(cell.id) != 0;
                let index = cell.id as usize;
                let bright = self.icons[index].as_ref();
                let icon = if hovered == Some(cell.id) && !delayed {
                    bright
                } else {
                    self.idle_icons[index].as_ref().or(bright)
                };
                if let Some((mut bounds, source)) = cell.icon
                    && let Some(icon) = icon
                {
                    bounds[0] += dx;
                    blit(canvas, icon, bounds, source, HudImageStyle::Inventory);
                }
                if delayed && !foreign {
                    crate::match_hud::shade(canvas, [left, y + 1, 28, 28], self.overlay.panel);
                }
            }
            if foreign {
                for column in 0..columns {
                    crate::match_hud::shade(
                        canvas,
                        [x + 3 + column * 29, y + 2, 26, 26],
                        self.inks.inventory,
                    );
                }
            }
        }
        crate::match_hud::shade(
            canvas,
            if grid.tabs {
                [x + 2, bottom - 40, width - 4, 16]
            } else {
                [x + 3, bottom - 40, width - 6, 16]
            },
            self.inks.inventory,
        );
        if let Some(id) = hovered.filter(|id| {
            scene.inventory.iter().any(|(w, _)| w == id) || scene.delayed_weapon_ids.contains(id)
        }) {
            let (name, count) = scene.inventory_columns(id);
            let face = if grid.delayed & weapon_bit(id) != 0 {
                &self.dim
            } else {
                &self.plain
            };
            let count_width = face.width(count.as_bytes());
            face.draw_text(
                canvas,
                x + 5,
                bottom - 40,
                fit_text(
                    &name,
                    width - 10 - count_width - if count.is_empty() { 0 } else { 4 },
                    |part| face.width_text(part),
                ),
            );
            face.draw(
                canvas,
                x + width - 5 - count_width,
                bottom - 40,
                count.as_bytes(),
            );
        }
        if foreign {
            crate::match_hud::shade(
                canvas,
                [x + 3, bottom - 40, width - 6, 16],
                self.inks.inventory,
            );
        }
        if !grid.tabs {
            canvas.span(x + 1, bottom - 23, width - 2, self.inks.edge);
            return;
        }
        for y in [bottom - 23, bottom - 22, bottom - 2] {
            canvas.span(x, y, width, self.inks.edge);
        }
        for i in 0..columns {
            canvas.rect(x + 1 + i * 29, bottom - 21, 1, 19, self.inks.edge);
        }
        crate::match_hud::tabs(canvas, scene, self, dx);
    }
}

fn flag(canvas: &mut SpriteCanvas<'_>, x: i32, y: i32, team: &TeamView<'_>) {
    canvas.rect(x, y, 20, 17, 0);
    if let Some(c) = &mut canvas.commands {
        if team.team_flag_pixels.len() >= 320 {
            let mut colors = [0; 256];
            for (slot, p) in colors
                .iter_mut()
                .zip(team.team_flag_palette.as_chunks::<3>().0)
            {
                *slot = u32::from_be_bytes([0, p[0], p[1], p[2]]);
            }
            let palette = c.palette(colors);
            let pixels = c.bytes(team.team_flag_pixels);
            c.layer(
                [x + 1, y + 1, 18, 15],
                crate::canvas::Layer::Blit,
                [pixels, palette, 20],
                [1, 1, 0, 1],
            );
        }
        return;
    }
    for j in 1..16 {
        for i in 1..19 {
            if let Some(&p) = team.team_flag_pixels.get(j * 20 + i) {
                let offset = usize::from(p) * 3;
                if let Some(rgb) = team.team_flag_palette.get(offset..offset + 3) {
                    canvas.set(
                        x + i as i32,
                        y + j as i32,
                        u32::from_be_bytes([0, rgb[0], rgb[1], rgb[2]]),
                    );
                }
            }
        }
    }
}

fn wind_offset(raw: i32) -> i32 {
    let swing = raw.saturating_mul(3).clamp(-65536, 65536);
    ((177 * swing) >> 16) / 2
}

// The seven pixels of padding belong to the centred picture, not the glyphs.
fn label_center(x: i32, face: &Face, text: &[u8]) -> i32 {
    x + ((face.width(text) + 1) & 1)
}

fn draw_worm_label(
    canvas: &mut SpriteCanvas<'_>,
    font: &Face,
    x: i32,
    y: i32,
    text: &[u8],
    border: u32,
    opaque: bool,
) {
    if opaque {
        draw_boxed_label(canvas, font, x, y, text, border);
    } else {
        let w = font.width(text);
        canvas.translucent_label([x - w / 2 - 4, y, w + 7, font.height() + 1], |local| {
            draw_boxed_label(local, font, 4 + w / 2, 0, text, border);
        });
    }
}

fn draw_boxed_label(
    canvas: &mut SpriteCanvas<'_>,
    font: &Face,
    x: i32,
    y: i32,
    text: &[u8],
    border: u32,
) {
    let width = font.width(text);
    let left = x - width / 2;
    outlined(canvas, left - 4, y, width + 7, font.height() + 1, border);
    font.draw(canvas, left, y, text);
}

fn draw_boxed_text(
    canvas: &mut SpriteCanvas<'_>,
    font: &Face,
    x: i32,
    y: i32,
    text: &str,
    border: u32,
) {
    let width = font.width_text(text);
    let left = x - width / 2;
    outlined(canvas, left - 4, y, width + 7, font.height() + 1, border);
    font.draw_text(canvas, left, y, text);
}

fn outlined(canvas: &mut SpriteCanvas<'_>, x: i32, y: i32, width: i32, height: i32, border: u32) {
    canvas.rect(x + 1, y, width - 2, height, border);
    canvas.rect(x, y + 1, width, height - 2, border);
    canvas.rect(x + 1, y + 1, width - 2, height - 2, 0);
    for column in [x + 1, x + width - 2] {
        canvas.set(column, y + 1, border);
        canvas.set(column, y + height - 2, border);
    }
}

/// HUD composed from the selected archives and panel recipe.
pub struct IndexedHud {
    panel: Panel,
    scaled_pixels: Vec<u32>,
    scratch: HudScratch,
}

impl IndexedHud {
    pub(super) fn replay_end_caption(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        caption: &str,
        amount: u32,
    ) {
        let face = self.panel.board_face.as_ref().unwrap_or(&self.panel.plain);
        let limit = canvas.width * 9 / 10;
        let mut text = std::borrow::Cow::Borrowed(caption);
        if face.width_text(caption) > limit {
            let suffix = "...";
            let head = fit_text(caption, limit - face.width_text(suffix), |part| {
                face.width_text(part)
            });
            text = format!("{head}{suffix}").into();
        }
        let x = (canvas.width - face.width_text(&text)) / 2;
        let y = (canvas.height - face.height()) / 2;
        if amount == 256 {
            face.draw_text(canvas, x, y, &text);
        } else {
            face.tinted(crate::raster::mix(0, self.panel.inks.plain, amount))
                .draw_text(canvas, x, y, &text);
        }
    }

    pub(super) fn world_labels(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        scene: &Scene<'_>,
        view: Viewport,
    ) {
        if view.hud
            && !scene.menu.is_some_and(|m| m.hide_other_hud)
            && logical_size(view) == (view.width, view.height)
        {
            self.panel.draw_object_labels(
                canvas,
                scene,
                &HudProjection::new(view, view.width, view.height),
                true,
            );
        }
    }

    pub(super) fn load_artwork_with_icons(
        source: &dyn PackSource,
        bindings: &super::ArtworkBindings,
        icons: &super::indexed_recipe::IconBindings,
        style: &HudStyle,
    ) -> Option<Self> {
        let ext = source.read(&bindings.font_extension).ok();
        let panel = bindings
            .graphics_archives
            .iter()
            .find_map(|file| Panel::load(&source.read(file).ok()?, ext.as_deref(), icons, style))?;
        Some(Self {
            panel,
            scaled_pixels: Vec::new(),
            scratch: Default::default(),
        })
    }
}

impl Inventory {
    // Use this frame's slide offset for both painting and click detection.
    fn cell_at(&self, (x, y): (i32, i32), dx: i32) -> Option<i32> {
        let row = self.rows.iter().find(|r| (r.y..r.y + 29).contains(&y))?;
        self.cells[row.cells.clone()]
            .iter()
            .find(|c| (c.left..c.left + 28).contains(&(x - dx)))
            .map(|c| c.id)
    }
}

impl UiPack for IndexedHud {
    fn weapon_at(&self, x: i32, y: i32) -> Option<i32> {
        let grid = &self.scratch.inventory;
        let (width, _, _) = grid.key?;
        let dx = self.scratch.slides.inventory_dx(width - grid.x)?;
        let id = grid.cell_at((x, y), dx)?;
        (grid.delayed & weapon_bit(id) == 0).then_some(id)
    }
    fn hud_feedback(&self) -> crate::HudFeedback {
        let mut feedback = self.scratch.slides.feedback();
        feedback.menu_layout = self.scratch.menu;
        let grid = &self.scratch.inventory;
        feedback.inventory_dx = grid
            .key
            .and_then(|(width, _, _)| self.scratch.slides.inventory_dx(width - grid.x))
            .unwrap_or(i32::MAX);
        if feedback.inventory_dx != i32::MAX && grid.key.is_some() {
            let x = grid.x + feedback.inventory_dx;
            feedback.inventory_bounds = Some([x, grid.top, x + grid.width, grid.bottom]);
        }
        feedback
    }
    fn hud_size(&self, view: Viewport) -> (usize, usize) {
        if view.width > 0 && view.height > 0 {
            logical_size(view)
        } else {
            (view.width, view.height)
        }
    }
    fn record_hud(
        &mut self,
        scene: &Scene<'_>,
        view: Viewport,
        canvas: &mut crate::Canvas,
    ) -> bool {
        let panel = &self.panel;
        let (width, height) = logical_size(view);
        let projection = HudProjection::new(view, width, height);
        canvas.begin_hud(width, height);
        panel.draw(
            &mut SpriteCanvas::recording(
                Viewport {
                    width,
                    height,
                    ..view
                },
                canvas,
            ),
            scene,
            &projection,
            &mut self.scratch,
        );
        true
    }

    fn draw_hud(&mut self, scene: &Scene<'_>, view: Viewport, pixels: &mut [u32]) {
        let panel = &self.panel;
        let Some(len) = view
            .width
            .checked_mul(view.height)
            .filter(|&n| n > 0 && n <= i32::MAX as usize && n <= pixels.len())
        else {
            return;
        };
        let (width, height) = logical_size(view);
        let projection = HudProjection::new(view, width, height);
        if (width, height) == (view.width, view.height) {
            let mut canvas = SpriteCanvas::new(width as i32, height as i32, &mut pixels[..len]);
            panel.draw(&mut canvas, scene, &projection, &mut self.scratch);
        } else {
            self.scaled_pixels.resize(width * height, TRANSPARENT);
            self.scaled_pixels.fill(TRANSPARENT);
            let mut canvas =
                SpriteCanvas::new(width as i32, height as i32, &mut self.scaled_pixels);
            panel.draw(&mut canvas, scene, &projection, &mut self.scratch);
            composite(
                &self.scaled_pixels,
                (width, height),
                &mut pixels[..len],
                view,
                &mut self.scratch.x_samples,
            );
        }
    }
    fn reset(&mut self) {
        self.scratch.slides = Default::default();
    }
}

impl crate::chat::Font for Panel {
    fn flight_marker(
        &self,
        c: &mut SpriteCanvas<'_>,
        at: (i32, i32),
        team: u8,
        phase: i32,
    ) -> bool {
        let Some(Some(marker)) = self.markers.get(team as usize) else {
            return false;
        };
        marker.hud_sprite(c, at, phase);
        true
    }
    fn board(&self, c: &mut SpriteCanvas<'_>, top: i32, text: &[u8], ink: ow_scene::ChatColour) {
        let face = self.header_face(ink);
        for (i, line) in crate::chat::board_lines(text, c.width - 10, |b| face.width(b))
            .into_iter()
            .enumerate()
        {
            if line.is_empty() {
                continue;
            }
            let center = label_center(c.width / 2, face, line);
            self.draw_label(c, face, center, top + i as i32 * (face.height() + 1), line);
        }
    }
    fn board_text(
        &self,
        c: &mut SpriteCanvas<'_>,
        top: i32,
        text: &str,
        ink: ow_scene::ChatColour,
    ) {
        let face = self.header_face(ink);
        let limit = c.width - 10;
        let head = fit_text(text, limit, |part| face.width_text(part));
        let end = if head.len() == text.len() {
            head.len()
        } else {
            // Match the indexed wrapping rule, including a space immediately after the prefix.
            let boundary = text[head.len()..]
                .chars()
                .next()
                .map_or(head.len(), |ch| head.len() + ch.len_utf8());
            text[..boundary]
                .rfind(' ')
                .filter(|&i| i > 0)
                .unwrap_or(head.len())
        };
        let tail = fit_text(text[end..].trim_start(), limit, |part| {
            face.width_text(part)
        });
        for (i, line) in [&text[..end], tail].into_iter().enumerate() {
            if !line.is_empty() {
                let center = c.width / 2 + ((face.width_text(line) + 1) & 1);
                self.draw_text_label(c, face, center, top + i as i32 * (face.height() + 1), line);
            }
        }
    }
    fn width_text(&self, text: &str) -> i32 {
        self.plain.width_text(text)
    }
    fn draw_text(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        x: i32,
        y: i32,
        text: &str,
        ink: ow_scene::ChatColour,
    ) {
        self.chat_face(ink).draw_text(canvas, x, y, text);
    }
    fn tag(
        &self,
        c: &mut SpriteCanvas<'_>,
        x: i32,
        y: i32,
        text: &[u8],
        ink: ow_scene::ChatColour,
        style: crate::chat::TagStyle,
    ) {
        let face = if let ow_scene::ChatColour::Team(i) = ink {
            self.team_face(i)
        } else {
            &self.plain
        };
        draw_worm_label(
            c,
            face,
            x,
            y - face.height() / 2,
            text,
            if style.poisoned {
                self.colours[2]
            } else {
                self.inks.edge
            },
            style.opaque,
        );
    }
    fn has_icon(&self, id: i32) -> bool {
        self.icons.get(id as usize).is_some_and(Option::is_some)
    }
    fn overlay(&self) -> crate::match_hud::OverlayStyle {
        self.overlay
    }
    fn width(&self, bytes: &[u8]) -> i32 {
        self.plain.width(bytes)
    }
    fn colour(&self, team: u8) -> u32 {
        self.colours[team as usize]
    }
    fn draw(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        x: i32,
        y: i32,
        bytes: &[u8],
        ink: ow_scene::ChatColour,
    ) {
        self.chat_face(ink).draw(canvas, x, y, bytes);
    }
}

impl Panel {
    fn chat_face(&self, ink: ow_scene::ChatColour) -> &Face {
        use ow_scene::ChatColour::*;
        match ink {
            Plain => &self.plain,
            Dim => &self.dim,
            Anonymous => &self.anonymous,
            Team(c) => self.team_face(c),
            Warning => &self.warning,
        }
    }
}
