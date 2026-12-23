// SPDX-License-Identifier: 0BSD

use crate::font::{draw_text, ellipsize, width};
use crate::mask_recipe::Shapes;
use crate::raster::{Color, SpriteCanvas};
use crate::{UiPack, Viewport};
use ow_scene::decode_label_bytes;
use ow_scene::{Scene, VisualObjectKind, WormInfo};

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TextStyle {
    #[serde(default)]
    overlay: crate::match_hud::OverlayStyle,
    min_size: [i32; 2],
    large_at: [i32; 2],
    margin: i32,
    timer_width: i32,
    wind_width: i32,
    compact_width: i32,
    standings_cap: i32,
    foreground: u32,
    muted: u32,
    urgent: u32,
    wind_left: u32,
    wind_right: u32,
    team_colours: [u32; 6],
    unassigned_colour: u32,
    anonymous_colour: u32,
}

impl TextStyle {
    pub(crate) fn valid(self) -> bool {
        self.overlay.valid()
            && self
                .min_size
                .into_iter()
                .chain(self.large_at)
                .all(|n| (64..=8192).contains(&n))
            && (1..=16).contains(&self.margin)
            && [
                self.timer_width,
                self.wind_width,
                self.compact_width,
                self.standings_cap,
            ]
            .into_iter()
            .all(|n| (48..=2048).contains(&n))
            && [
                self.foreground,
                self.muted,
                self.urgent,
                self.wind_left,
                self.wind_right,
                self.unassigned_colour,
                self.anonymous_colour,
            ]
            .into_iter()
            .chain(self.team_colours)
            .all(|c| c <= 0xffffff)
    }

    fn team(self, colour: u8) -> u32 {
        self.team_colours
            .get(colour as usize)
            .copied()
            .unwrap_or(self.unassigned_colour)
    }
}

fn centered(canvas: &mut SpriteCanvas<'_>, x: i32, y: i32, label: &str, scale: i32, color: Color) {
    draw_text(canvas, x - width(label, scale) / 2, y, label, scale, color);
}

fn box_rect(canvas: &mut SpriteCanvas<'_>, x: i32, y: i32, w: i32, h: i32, border: Color) {
    canvas.rect(x, y, w, h, border);
    canvas.rect(x + 1, y + 1, w - 2, h - 2, 0);
}

#[derive(Clone, Copy)]
struct CellBounds {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl CellBounds {
    fn contains(self, (x, y): (i32, i32)) -> bool {
        (self.left..self.right).contains(&x) && (self.top..self.bottom).contains(&y)
    }
}

#[derive(Default)]
struct StockPanel {
    cells: Vec<(CellBounds, i32)>,
    bounds: Option<[i32; 4]>,
}

fn draw(
    canvas: &mut SpriteCanvas<'_>,
    scene: &Scene<'_>,
    view: Viewport,
    stock: &mut StockPanel,
    style: TextStyle,
    shapes: &Shapes,
) {
    stock.cells.clear();
    stock.bounds = None;
    if scene.menu.is_some_and(|m| m.hide_other_hud) {
        return;
    }
    if canvas.width < style.min_size[0] || canvas.height < style.min_size[1] {
        return;
    }
    let scale = if view.hud_percent == 0
        && canvas.width >= style.large_at[0]
        && canvas.height >= style.large_at[1]
    {
        2
    } else {
        1
    };
    let margin = style.margin * scale;
    let timer_w = (style.timer_width * scale).min(canvas.width / 2 - 2 * margin);
    let wind_w = (style.wind_width * scale).min(canvas.width / 2 - 2 * margin);
    let bottom = canvas.height - margin;
    let narrow = canvas.width < style.compact_width * scale;
    let standings_bottom = if narrow { bottom - 50 * scale } else { bottom };
    labels(canvas, scene, view, scale, false, style, shapes);

    let hud = &scene.hud;
    let timer_color = scene
        .teams
        .iter()
        .find(|t| Some(t.id) == hud.timer_team)
        .map_or(style.muted, |t| style.team(t.colour));
    let timer_top = canvas.height
        - (canvas.height - bottom + 39 * scale)
            * if scene.extra_info && hud.timer_pinned {
                65536
            } else {
                hud.timer_slide
            }
            / 65536;
    draw_text(
        canvas,
        margin,
        bottom - 51 * scale,
        &scene.elapsed_clock(),
        scale,
        style.muted,
    );
    box_rect(canvas, margin, timer_top, timer_w, 39 * scale, timer_color);
    let time = scene.turn_clock();
    let urgency = if scene.timer_alert() {
        style.urgent
    } else if !hud.turn_timer_running {
        style.muted
    } else {
        style.foreground
    };
    let digit_scale = if width(&time, 2 * scale) < timer_w - 4 {
        2 * scale
    } else {
        scale
    };
    centered(
        canvas,
        margin + timer_w / 2,
        timer_top + 5 * scale,
        &time,
        digit_scale,
        urgency,
    );
    if let Some(round_countdown_text) = scene.round_clock() {
        centered(
            canvas,
            margin + timer_w / 2,
            timer_top + 26 * scale,
            &round_countdown_text,
            scale,
            style.muted,
        );
    }

    if scene.wind_drop() < 32 {
        wind(
            canvas,
            scene,
            canvas.width - margin - wind_w,
            bottom - 12 * scale + scene.wind_drop() * scale,
            wind_w,
            12 * scale,
            style,
        );
    }
    if !scene.team_status_autohide || hud.standings_slide > 0 {
        let available = if narrow {
            canvas.width - 2 * margin
        } else {
            canvas.width - 2 * timer_w.max(wind_w) - 4 * margin
        };
        teams(
            canvas,
            scene,
            standings_bottom,
            (available / 2).min(style.standings_cap * scale),
            scale,
            style,
        );
    }

    if let Some(phase) = scene.phase_key() {
        let label = scene.language().text(phase);
        centered(
            canvas,
            canvas.width / 2,
            margin,
            label,
            scale,
            style.foreground,
        );
    }
    if let Some((ink, ready)) = scene.ready_prompt() {
        let colour = match ink {
            ow_scene::ChatColour::Team(id) => style.team(id),
            _ => style.foreground,
        };
        centered(
            canvas,
            canvas.width / 2,
            margin + 10 * scale,
            &ready,
            scale,
            colour,
        );
    }
    crate::match_hud::draw(
        canvas,
        scene,
        &ChatFont(style),
        |x, y| view.screen(x, y),
        |_, _, _, _, _| false,
    );
    if scene.show_inventory {
        inventory(canvas, scene, bottom - 16 * scale, style, stock);
    }
}

fn wind(
    canvas: &mut SpriteCanvas<'_>,
    scene: &Scene<'_>,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    style: TextStyle,
) {
    box_rect(canvas, x, y, w, h, style.muted);
    let center = x + w / 2;
    let radius = w / 2 - 2;
    let delta = (i64::from(scene.display_wind) * i64::from(radius) * 35 / (10 << 16))
        .clamp(-i64::from(radius), i64::from(radius)) as i32;
    canvas.rect(
        center.min(center + delta),
        y + 2,
        delta.abs(),
        h - 4,
        if delta < 0 {
            style.wind_left
        } else {
            style.wind_right
        },
    );
    for i in 0..delta.abs() {
        if (i - scene.hud.wind_phase) % 8 == 0 {
            canvas.rect(
                center + i * delta.signum(),
                y + 2,
                1,
                h - 4,
                style.foreground,
            );
        }
    }
    canvas.rect(center, y + 1, 1, h - 2, style.foreground);
}

fn teams(
    canvas: &mut SpriteCanvas<'_>,
    scene: &Scene<'_>,
    bottom: i32,
    half_width: i32,
    scale: i32,
    style: TextStyle,
) {
    let row_h = 13 * scale;
    let rows: Vec<_> = scene
        .standing_rows
        .iter()
        .filter_map(|&(id, _)| scene.teams.iter().find(|t| t.id == id))
        .collect();
    let height = rows.len() as i32 * row_h;
    let slide = if scene.team_status_autohide {
        scene.hud.standings_slide.clamp(0, 65536)
    } else {
        65536
    };
    let mut y = bottom - ((i64::from(height) * i64::from(slide)) >> 16) as i32;
    let middle = canvas.width / 2;
    for team in rows {
        if y + row_h > bottom {
            break;
        }
        let offset = scene.standings_offset(team.id, row_h);
        y += offset;
        let color = if scene.highlighted(team.active) {
            style.foreground
        } else {
            style.team(team.colour)
        };
        let health = team.health.to_string();
        let name = decode_label_bytes(team.name);
        let label = ellipsize(
            &name,
            ((half_width - 4 * scale) / (6 * scale)).max(1) as usize,
        );
        let x = middle - width(&label, scale) - 4 * scale;
        canvas.rect(x - 2, y, width(&label, scale) + 4, 11 * scale, 0);
        draw_text(canvas, x, y + 2 * scale, &label, scale, color);
        let bar_w = (half_width - width(&health, scale) - 6 * scale).max(4);
        box_rect(
            canvas,
            middle,
            y,
            bar_w,
            11 * scale,
            if team.active {
                style.foreground
            } else {
                style.muted
            },
        );
        let fraction = i64::from(team.health_bar_fraction.clamp(0, 65536));
        let fill = ((fraction * i64::from(bar_w - 4)) >> 16) as i32;
        canvas.rect(middle + 2, y + 2, fill, 11 * scale - 4, color);
        let x = middle + bar_w + 4 * scale;
        canvas.rect(x - 1, y, width(&health, scale) + 2, 11 * scale, 0);
        draw_text(canvas, x, y + 2 * scale, &health, scale, color);
        crate::match_hud::flame(canvas, scene, team.flame, middle + 2, y, fill);
        y += row_h - offset;
    }
}

fn labels(
    canvas: &mut SpriteCanvas<'_>,
    scene: &Scene<'_>,
    view: Viewport,
    scale: i32,
    world: bool,
    style: TextStyle,
    shapes: &Shapes,
) {
    let line_h = 9 * scale;
    for object in scene.label_order() {
        let (x, y) = view.screen(object.position.0, object.position.1);
        let visible = (0..canvas.width).contains(&x) && (0..canvas.height).contains(&y);
        if object.kind == VisualObjectKind::Worm {
            if !world && let Some((tx, ty)) = object.turn_arrow {
                let (x, y) = view.screen(tx, ty);
                let ink = shapes.colour(object, &scene.teams);
                if scene.hud.worm_selection_enabled {
                    canvas.rect(x + 1, y - 8, 3, 10, 0);
                    for i in 0..6 {
                        canvas.span(x - 3 + i, y - 2 + i, 11 - 2 * i, 0);
                    }
                }
                canvas.rect(x - 1, y - 10, 3, 10, ink);
                for i in 0..6 {
                    canvas.span(x - 5 + i, y - 4 + i, 11 - 2 * i, ink);
                }
            }
            continue;
        }
        if !visible || object.label_behind_bodies() != world {
            continue;
        }
        let Some(label) = scene.object_caption(object) else {
            continue;
        };
        let columns = ((canvas.width - 4) / (6 * scale)).min(22) as usize;
        let label = ellipsize(&label, columns);
        let w = width(&label, scale) + 4;
        let h = line_h;
        if let Some(ow_scene::FuseLabel {
            center: (wx, wy),
            warning,
            highlight,
        }) = scene.projectile_label(object)
        {
            let (cx, cy) = view.screen(wx, wy);
            box_rect(
                canvas,
                cx - w / 2,
                cy - h / 2,
                w,
                h,
                if highlight {
                    style.foreground
                } else {
                    style.muted
                },
            );
            centered(
                canvas,
                cx,
                cy - h / 2 + 1,
                &label,
                scale,
                if warning {
                    style.urgent
                } else {
                    style.foreground
                },
            );
            continue;
        }
        let left = x - w / 2;
        let top = object
            .hitbox
            .map_or(y - 4, |b| view.screen(b.left, b.top).1);
        let gap = if object.active { 10 } else { 3 };
        let row = top - gap - h;
        let paint = |c: &mut SpriteCanvas<'_>, left, top| {
            c.rect(left, top, w, line_h, 0);
            centered(
                c,
                left + w / 2,
                top + 1,
                &label,
                scale,
                if object.super_weapon_crate && scene.blink() {
                    style.foreground
                } else {
                    shapes.colour(object, &scene.teams)
                },
            );
        };
        if scene.worm_info_opaque || object.kind == VisualObjectKind::Mine {
            paint(canvas, left, row);
        } else {
            canvas.translucent_label([left, row, w, line_h], |local| paint(local, 0, 0));
        }
    }
    if !world {
        return;
    }
    for object in &scene.objects {
        if let Some((text, _)) = object.damage_popup {
            let (x, y) = object.damage_center();
            let (cx, cy) = view.screen(x, y);
            centered(
                canvas,
                cx,
                cy - line_h / 2,
                &decode_label_bytes(text),
                scale,
                shapes.colour(object, &scene.teams),
            );
        }
    }
}

fn inventory(
    canvas: &mut SpriteCanvas<'_>,
    scene: &Scene<'_>,
    bottom: i32,
    style: TextStyle,
    stock: &mut StockPanel,
) {
    let ids: Vec<_> = scene
        .inventory
        .iter()
        .map(|&(id, _)| id)
        .chain(scene.delayed_weapon_ids.iter().copied())
        .collect();
    let bottom = bottom.min(canvas.height - 48);
    let per_column = ((bottom - 38) / 12).max(1) as usize;
    let columns = ids.len().div_ceil(per_column).max(1) as i32;
    let width = ((canvas.width - 16) / columns).clamp(10, 210);
    let start = canvas.width - 8 - width * columns;
    let y = bottom - 22 - 12 * ids.len().min(per_column) as i32;
    let right = canvas.width - 8;
    stock.bounds = Some(if scene.tabs().len() > 1 {
        [start.min(canvas.width - 187), y, right, canvas.height - 25]
    } else {
        [start, y, right, bottom]
    });
    box_rect(canvas, start, y, width * columns, bottom - y, style.muted);
    let foreign = scene.foreign_stock();
    let label = |canvas: &mut SpriteCanvas<'_>, id, left, top, available: i32, ink| {
        let (name, count) = scene.inventory_columns(id);
        let right = left + available;
        let space = if count.is_empty() {
            0
        } else {
            crate::font::width(&count, 1) + 6
        };
        let cols = ((available - space).max(0) / 6) as usize;
        if cols > 0 {
            draw_text(canvas, left, top, &ellipsize(&name, cols), 1, ink);
        }
        if space > 0 && space - 6 <= available {
            draw_text(canvas, right - space + 6, top, &count, 1, ink);
        }
    };
    let mut hovered = None;
    for (i, &id) in ids.iter().enumerate() {
        let x = start + width * (i / per_column) as i32;
        let top = y + 2 + 12 * (i % per_column) as i32;
        let bounds = CellBounds {
            left: x,
            top,
            right: x + width,
            bottom: top + 12,
        };
        if scene.inventory_pointer.is_some_and(|p| bounds.contains(p)) {
            hovered = Some(id);
            canvas.rect(x + 1, top, width - 2, 12, 0x444444);
        }
        let delayed = scene.delayed_weapon_ids.contains(&id);
        if !delayed {
            stock.cells.push((bounds, id));
        }
        if hovered == Some(id) {
            canvas.rect(x + 1, top, 2, 11, style.foreground);
        }
        let ink = if delayed {
            style.muted
        } else if id >= 62 {
            style.overlay.utility
        } else if scene.super_weapons.contains(&id) {
            style.overlay.super_weapon
        } else {
            style.foreground
        };
        label(canvas, id, x + 5, top + 1, width - 8, ink);
    }
    if let Some(id) = hovered {
        let ink = if scene.delayed_weapon_ids.contains(&id) {
            style.muted
        } else {
            style.foreground
        };
        label(canvas, id, start + 4, bottom - 14, width * columns - 8, ink);
    }
    if foreign {
        canvas.tint(
            [start + 1, y + 1, width * columns - 2, bottom - y - 2],
            style.overlay.panel,
            96,
        );
    }
    crate::match_hud::tabs(canvas, scene, &ChatFont(style), 0);
}

struct ChatFont(TextStyle);

impl crate::chat::Font for ChatFont {
    fn overlay(&self) -> crate::match_hud::OverlayStyle {
        self.0.overlay
    }
    fn width(&self, bytes: &[u8]) -> i32 {
        bytes.len() as i32 * 6
    }
    fn colour(&self, team: u8) -> u32 {
        self.0.team(team)
    }
    fn draw(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        x: i32,
        y: i32,
        bytes: &[u8],
        ink: ow_scene::ChatColour,
    ) {
        self.draw_text(canvas, x, y, &decode_label_bytes(bytes), ink);
    }
    fn width_text(&self, text: &str) -> i32 {
        text.chars().count() as i32 * 6
    }
    fn draw_text(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        x: i32,
        y: i32,
        text: &str,
        ink: ow_scene::ChatColour,
    ) {
        use ow_scene::ChatColour::*;
        let colour = match ink {
            Plain => self.0.foreground,
            Dim => self.0.muted,
            Anonymous => self.0.anonymous_colour,
            Team(c) => self.0.team(c),
            Warning => crate::CHAT_WARNING,
        };
        draw_text(canvas, x, y + 4, text, 1, colour);
    }
}

pub(crate) struct TextHud {
    scaled_pixels: Vec<u32>,
    x_samples: Vec<usize>,
    menu: Option<crate::menu::Layout>,
    chat: crate::chat::ChatMotion,
    stock: StockPanel,
    style: TextStyle,
    shapes: Shapes,
}

impl TextHud {
    pub(crate) fn world_labels(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        scene: &Scene<'_>,
        view: Viewport,
    ) {
        let style = self.style;
        if !view.hud
            || scene.menu.is_some_and(|m| m.hide_other_hud)
            || canvas.width < style.min_size[0]
            || canvas.height < style.min_size[1]
        {
            return;
        }
        let scale = if view.hud_percent == 0
            && canvas.width >= style.large_at[0]
            && canvas.height >= style.large_at[1]
        {
            2
        } else {
            1
        };
        labels(canvas, scene, view, scale, true, style, &self.shapes);
        let line_h = 9 * scale;
        for object in scene
            .objects
            .iter()
            .filter(|o| o.kind == VisualObjectKind::Worm)
        {
            if scene.worm_info == WormInfo::Hidden {
                continue;
            }
            let Some((wx, wy)) = object.worm_label_anchor() else {
                continue;
            };
            let Some(hp) = object.health else { continue };
            let team = scene.teams.iter().find(|t| Some(t.id) == object.team);
            let health = hp.to_string();
            let color = if scene.highlighted(object.active) {
                style.foreground
            } else {
                team.map_or(style.foreground, |t| style.team(t.colour))
            };
            let lift = team.map_or(25, |t| t.worm_label_offset());
            let (x, y) = view.screen(wx, wy - lift);
            let health_y = y - line_h / 2;
            for (row, bytes) in team
                .map_or(scene.worm_info, |t| t.visible_rows(scene.worm_info))
                .rows(
                    health.as_bytes(),
                    object.label.unwrap_or_default(),
                    team.map_or(&[], |t| t.name),
                )
            {
                let label = decode_label_bytes(bytes);
                let label_y = health_y - row * line_h;
                let w = width(&label, scale) + 4;
                let paint = |c: &mut SpriteCanvas<'_>, left, top| {
                    if scene.poison_warning(object) {
                        box_rect(c, left, top, w, line_h, style.urgent);
                    } else {
                        c.rect(left, top, w, line_h, 0);
                    }
                    centered(c, left + w / 2, top + 1, &label, scale, color);
                };
                if scene.worm_info_opaque {
                    paint(canvas, x - w / 2, label_y);
                } else {
                    canvas.translucent_label([x - w / 2, label_y, w, line_h], |local| {
                        paint(local, 0, 0)
                    });
                }
            }
        }
    }

    fn paint(&mut self, canvas: &mut SpriteCanvas<'_>, scene: &Scene<'_>, view: Viewport) {
        if view.hud_percent != 0 {
            self.world_labels(canvas, scene, view);
        }
        self.chat.update(scene, 160);
        let style = self.style;
        draw(canvas, scene, view, &mut self.stock, style, &self.shapes);
        self.menu = None;
        if scene.menu.is_some_and(|m| m.hide_other_hud) {
            self.menu = crate::menu::draw(canvas, scene, &ChatFont(style));
            return;
        }
        if canvas.width < style.min_size[0] || canvas.height < style.min_size[1] {
            return;
        }
        if let Some((x, y)) = self.chat.phone(scene, canvas.width, view.center.0) {
            let ink = if scene.blink() {
                style.foreground
            } else {
                style.urgent
            };
            box_rect(canvas, x - 12, y - 8, 25, 16, ink);
            canvas.line((x - 9, y - 5), (x, y + 1), ink);
            canvas.line((x + 9, y - 5), (x, y + 1), ink);
        }
        if let Some(y) = self.chat.top(crate::chat_height(
            canvas.height,
            scene.chat_rows_adjustment,
        )) {
            crate::chat::draw_at(canvas, scene, &ChatFont(style), y);
        }
        self.menu = crate::menu::draw(canvas, scene, &ChatFont(style));
    }

    pub(crate) fn styled(style: TextStyle, shapes: Shapes) -> Self {
        Self {
            style,
            shapes,
            scaled_pixels: Vec::new(),
            x_samples: Vec::new(),
            chat: Default::default(),
            menu: None,
            stock: StockPanel::default(),
        }
    }
}

fn overlay_view(view: Viewport) -> Viewport {
    let (width, height) = view.scaled_hud();
    let zoom = i64::from(view.zoom_256) * width as i64;
    Viewport {
        width,
        height,
        zoom_256: ((zoom + view.width as i64 / 2) / view.width.max(1) as i64) as i32,
        ..view
    }
}

impl UiPack for TextHud {
    fn weapon_at(&self, x: i32, y: i32) -> Option<i32> {
        self.stock
            .cells
            .iter()
            .find_map(|(r, id)| r.contains((x, y)).then_some(*id))
    }
    fn record_hud(
        &mut self,
        scene: &Scene<'_>,
        view: Viewport,
        canvas: &mut crate::Canvas,
    ) -> bool {
        let view = overlay_view(view);
        if view.hud_percent != 0 {
            canvas.begin_hud(view.width, view.height);
        }
        self.paint(&mut SpriteCanvas::recording(view, canvas), scene, view);
        true
    }
    fn draw_hud(&mut self, scene: &Scene<'_>, view: Viewport, pixels: &mut [u32]) {
        if let Some(len) = view.width.checked_mul(view.height)
            && len > 0
            && len <= i32::MAX as usize
            && pixels.len() >= len
        {
            let overlay = overlay_view(view);
            if overlay != view {
                use crate::hud_scale::{TRANSPARENT, composite};
                let (w, h) = (overlay.width, overlay.height);
                let mut layer = std::mem::take(&mut self.scaled_pixels);
                layer.resize(w * h, TRANSPARENT);
                layer.fill(TRANSPARENT);
                self.paint(
                    &mut SpriteCanvas::new(w as i32, h as i32, &mut layer),
                    scene,
                    overlay,
                );
                composite(
                    &layer,
                    (w, h),
                    &mut pixels[..len],
                    view,
                    &mut self.x_samples,
                );
                self.scaled_pixels = layer;
                return;
            }
            let mut canvas =
                SpriteCanvas::new(view.width as i32, view.height as i32, &mut pixels[..len]);
            self.paint(&mut canvas, scene, view);
        }
    }

    fn hud_feedback(&self) -> crate::HudFeedback {
        let mut feedback = crate::HudFeedback {
            menu_layout: self.menu,
            inventory_bounds: self.stock.bounds,
            ..Default::default()
        };
        self.chat.feedback(&mut feedback);
        feedback
    }

    fn reset(&mut self) {
        self.chat = Default::default();
        self.stock.cells.clear();
        self.stock.bounds = None;
    }
}
