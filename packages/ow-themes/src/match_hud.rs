// SPDX-License-Identifier: 0BSD
//! Shared match overlays. Coordinates are logical HUD pixels after projection.
use crate::{
    chat::{Font, fit_text},
    raster::SpriteCanvas,
};
use ow_scene::{ChatColour as Ink, Scene, VisualObjectKind as Kind};

/// All fields are optional for older manifests and third-party packs.
#[derive(Clone, Copy, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct OverlayStyle {
    pub panel: u32,
    pub edge: u32,
    pub alert: u32,
    pub utility: u32,
    pub super_weapon: u32,
    pub laser: u32,
    pub laser_center: u32,
    pub icon_size: i32,
}
impl Default for OverlayStyle {
    fn default() -> Self {
        Self {
            panel: 0,
            edge: 0x888888,
            alert: 0xff3020,
            utility: 0x5bbee4,
            super_weapon: 0xe4c55b,
            laser: 0x910e0b,
            laser_center: 0xffeeee,
            icon_size: 26,
        }
    }
}
impl OverlayStyle {
    pub fn valid(&self) -> bool {
        (16..=32).contains(&self.icon_size)
            && [
                self.panel,
                self.edge,
                self.alert,
                self.utility,
                self.super_weapon,
                self.laser,
                self.laser_center,
            ]
            .iter()
            .all(|&rgb| rgb <= 0xffffff)
    }
}
pub(crate) fn shade(c: &mut SpriteCanvas<'_>, [x, y, w, h]: [i32; 4], colour: u32) {
    if let Some(cmd) = &mut c.commands {
        cmd.layer(
            [x, y, w, h],
            crate::canvas::Layer::Checker,
            [colour as i32, 0, 0],
            [x, 0, 0, 0],
        );
    } else {
        for j in y.max(0)..(y + h).min(c.height) {
            for i in x.max(0)..(x + w).min(c.width) {
                if (i - x + j) & 1 == 0 {
                    c.set(i, j, colour);
                }
            }
        }
    }
}

fn caption(c: &mut SpriteCanvas<'_>, f: &impl Font, x: i32, y: i32, text: &str, ink: Ink) {
    let line = fit_text(text, c.width - 10, |s| f.width_text(s));
    let w = f.width_text(line) + 8;
    let left = (x - w / 2).clamp(0, (c.width - w).max(0));
    c.panel(
        left,
        y,
        w,
        18,
        f.overlay().panel,
        match ink {
            Ink::Team(t) => f.colour(t),
            Ink::Warning => f.overlay().alert,
            _ => f.overlay().edge,
        },
    );
    f.draw_text(c, left + 4, y + 1, line, ink);
}

fn arrow(c: &mut SpriteCanvas<'_>, (x, y): (i32, i32), (dx, dy): (i32, i32), colour: u32) {
    let len = f64::from(dx).hypot(f64::from(dy)).max(1.);
    let (a, b) = (f64::from(dx) / len, f64::from(dy) / len);
    for (offset, ink) in [(2, 0), (0, colour)] {
        let p = |i: f64, j: f64| {
            (
                x + offset + (i * a - j * b).round() as i32,
                y + offset + (i * b + j * a).round() as i32,
            )
        };
        for j in -2..=2 {
            c.line(p(-8., f64::from(j)), p(5., f64::from(j)), ink);
        }
        for i in 0..8 {
            c.line(p(i as f64, 7. - i as f64), p(i as f64, i as f64 - 7.), ink);
        }
    }
}

pub(crate) fn draw(
    c: &mut SpriteCanvas<'_>,
    scene: &Scene<'_>,
    f: &impl Font,
    screen: impl Fn(i32, i32) -> (i32, i32),
    mut icon: impl FnMut(&mut SpriteCanvas<'_>, i32, i32, i32, i32) -> bool,
) {
    let hud = &scene.hud;
    let (w, h) = (c.width, c.height);
    if w < 64 || h < 64 {
        return;
    }
    for (wx, wy) in scene.laser_points() {
        let (x, y) = screen(wx, wy);
        c.disc(x, y, 2, 2, f.overlay().laser);
        c.set(x, y, f.overlay().laser_center);
    }
    let mut badge = |c: &mut SpriteCanvas<'_>, id: i32, x: i32, y: i32, size: i32, edge: u32| {
        let left = x - size / 2;
        let top = y - size / 2;
        c.rect(left, top, size, size, f.overlay().panel);
        for side in [-1, size] {
            c.span(left, top + side, size, edge);
            c.rect(left + side, top, 1, size, edge);
        }
        if !icon(c, id, x, y, size) && size >= 12 {
            let name = scene.language().display_weapon_label(id).unwrap_or("?");
            let upper: String = name
                .chars()
                .filter(|ch| ch.is_uppercase())
                .take(3)
                .collect();
            let short: String = if upper.chars().count() > 1 {
                upper
            } else {
                name.chars().take((size / 6) as usize).collect()
            };
            f.draw_text(c, x - f.width_text(&short) / 2, y - 8, &short, Ink::Plain);
        }
    };
    for o in &scene.objects {
        if o.submerged || !matches!(o.kind, Kind::Worm | Kind::Projectile | Kind::SupplyCrate) {
            continue;
        }
        let (wx, wy) = o.position;
        let (x, y) = screen(wx, wy);
        let team = scene.teams.iter().find(|t| Some(t.id) == o.team);
        let colour = team.map_or(0xececec, |t| f.colour(t.colour));
        let (left, top, right) = scene.flight_bounds;
        let margin = if o.kind == Kind::Worm { 16 } else { 0 };
        let edge = if matches!(o.kind, Kind::Worm | Kind::Projectile)
            && (wx < left - margin || wx > right + margin || wy < top - margin)
        {
            let inset = 48.min((right - left) / 2);
            Some((wx.clamp(left + inset, right - inset), wy.max(top + 48)))
        } else {
            None
        };
        let ppm = (screen(100, 0).0 - screen(0, 0).0).max(1);
        let marker = if let Some((ex, ey)) = edge {
            Some((screen(ex, ey), wx - ex, wy - ey, o.velocity))
        } else if o.tracked_crate {
            let mx = (128 * ppm / 100).min(w / 2);
            let my = (128 * ppm / 100).min(h / 2);
            let at = (x.clamp(mx, w - mx), y.clamp(my, h - my));
            let (dx, dy) = ((x - at.0) * 100 / ppm, (y - at.1) * 100 / ppm);
            ((dx, dy) != (0, 0)).then_some((at, dx, dy, (dx, dy)))
        } else {
            None
        };
        if let Some((at, dx, dy, dir)) = marker {
            let length = f64::from(dx).hypot(f64::from(dy));
            let speed = f64::from(dir.0).hypot(f64::from(dir.1)).max(1.0);
            let back = |n: i32| {
                let scale = f64::from(n) * f64::from(ppm) / 100. / speed;
                (
                    at.0 - (scale * f64::from(dir.0)).round() as i32,
                    at.1 - (scale * f64::from(dir.1)).round() as i32,
                )
            };
            let shift = if o.tracked_crate { 32 } else { 0 };
            // Neutral shots report distance only. Legacy provides a rotating
            // team cursor, packs without one use their vector arrow.
            if o.kind != Kind::Projectile || o.team.is_some() {
                let phase = (f64::from(dir.0).atan2(f64::from(dir.1)) * 65536.
                    / std::f64::consts::TAU)
                    .round() as i32
                    & 65535;
                let marker = back(shift);
                if o.tracked_crate
                    || !team.is_some_and(|t| f.flight_marker(c, marker, t.colour, phase))
                {
                    arrow(c, marker, if dir == (0, 0) { (0, 1) } else { dir }, colour);
                }
            }
            let (tx, ty) = back(shift + 32);
            f.tag(
                c,
                tx,
                ty,
                ((length / 10.) as i32).to_string().as_bytes(),
                Ink::Plain,
                crate::chat::TagStyle {
                    opaque: true,
                    poisoned: false,
                },
            );
        }
        if o.kind != Kind::Worm {
            continue;
        }
        if let Some(fuel) = o.fuel {
            let (fx, fy) = screen(wx, wy - 25);
            let ink = team
                .filter(|_| !scene.highlighted(o.active))
                .map_or(Ink::Plain, |t| Ink::Team(t.colour));
            f.tag(
                c,
                fx,
                fy,
                fuel.to_string().as_bytes(),
                ink,
                crate::chat::TagStyle {
                    opaque: scene.worm_info_opaque,
                    poisoned: scene.poison_warning(o),
                },
            );
        }
        if let Some((id, q)) = o.icon
            && f.has_icon(id)
        {
            let size = (q.min(65536) * f.overlay().icon_size / 65536) & !1;
            let dx = ((20 * i64::from(q) * i64::from(o.icon_facing)) >> 32) as i32;
            let (ix, iy) = screen(wx + dx, wy - 8 + ((-20 * q) >> 16));
            if size > 0 {
                badge(
                    c,
                    id,
                    ix,
                    iy,
                    size,
                    if scene.blink() {
                        f.overlay().edge
                    } else {
                        0xffffff
                    },
                );
            }
        }
    }
    if let Some(remaining) = scene.review_clock() {
        let shift = scene
            .display
            .review_exit
            .map_or(0, |exit| exit.age as i32 * 73);
        let text = scene
            .language()
            .message("hud.review", &[("count", &remaining)]);
        caption(
            c,
            f,
            55 - shift,
            94 - shift,
            &text,
            if scene.blink() {
                Ink::Warning
            } else {
                Ink::Plain
            },
        );
    } else if !scene.show_inventory {
        let active = (63..=68).filter(|&id| hud.strip.0 & (1 << (id - 63)) != 0 && f.has_icon(id));
        let width = active.clone().count() as i32 * 28 + 2;
        if width > 2 && hud.strip.1 > 0 {
            let left =
                w - 10 - width + (65536 - hud.strip.1.clamp(0, 65536)) * (width + 30) / 65536;
            let top = h - 53;
            let style = f.overlay();
            c.rect(left + 1, top + 1, width - 2, 28, style.panel);
            for y in [top, top + 29] {
                c.span(left + 1, y, width - 2, style.edge);
            }
            for x in [left, left + width - 1] {
                c.rect(x, top + 1, 1, 28, style.edge);
            }
            for (i, id) in active.enumerate() {
                let x = left + 15 + i as i32 * 28;
                if !icon(c, id, x, top + 15, 28) {
                    let name = scene.language().display_weapon_label(id).unwrap_or("?");
                    let short: String = name.chars().take(4).collect();
                    f.draw_text(c, x - f.width_text(&short) / 2, top + 7, &short, Ink::Plain);
                }
            }
        }
    }
    if let Some(speed) = scene.speed_label() {
        caption(
            c,
            f,
            if scene.extra_info { 58 } else { 38 },
            h - 95,
            &speed,
            Ink::Dim,
        );
    }
    if let Some(line) = &scene.board {
        let top = if scene.reviewing() {
            14
        } else {
            match scene.display.review_exit.map(|exit| exit.age) {
                Some(0) => 14,
                Some(1) => 7,
                _ => 4,
            }
        };
        if line.opacity >= 65536 {
            f.board_text(c, top, &line.text, line.ink);
        } else {
            // Render through the pack's own font and background. A missing
            // pixel in this temporary strip must leave the world untouched.
            let height = c.height.min(top + 64);
            let mut strip = vec![u32::MAX; (c.width * height) as usize];
            f.board_text(
                &mut SpriteCanvas::new(c.width, height, &mut strip),
                top,
                &line.text,
                line.ink,
            );
            // The first and last visible step still has approximately one lit pixel in five.
            let density = line.opacity.max(65536 / 5) as u32;
            for (row, pixels) in strip.chunks_exact(c.width as usize).enumerate() {
                let mut coverage = (row as u32 * 25033) & 65535;
                for (column, &pixel) in pixels.iter().enumerate() {
                    coverage += density;
                    if coverage >= 65536 {
                        coverage -= 65536;
                        if pixel != u32::MAX {
                            c.set(column as i32, row as i32, pixel);
                        }
                    }
                }
            }
        }
    }
}

pub(crate) fn tabs(c: &mut SpriteCanvas<'_>, scene: &Scene<'_>, font: &impl Font, dx: i32) {
    let tabs = scene.tabs();
    if tabs.len() < 2 {
        return;
    }
    let x = c.width - 187 + dx;
    let y = c.height - 44;
    for (i, (a, colour)) in tabs.into_iter().enumerate() {
        let left = x + i as i32 * 29;
        let selected = scene.stock_alliance == Some(a);
        let hover = scene
            .inventory_pointer
            .and_then(|(px, py)| ow_scene::inventory_tab(c.width, c.height, px - dx, py))
            == Some(i);
        c.rect(left, y, 29, 19, 0);
        c.rect(left, y, 1, 19, font.overlay().edge);
        let (width, height) = if selected || hover { (22, 13) } else { (16, 7) };
        c.rect(
            left + 15 - width / 2,
            y + 9 - height / 2,
            width,
            height,
            font.colour(colour),
        );
    }
}

pub(crate) fn flame(
    c: &mut SpriteCanvas<'_>,
    scene: &Scene<'_>,
    style: i8,
    x: i32,
    y: i32,
    width: i32,
) {
    if style <= 0 {
        return;
    }
    for i in (0..width).step_by(3) {
        let t = crate::raster::noise(i, (scene.frame / 3) as i32, style as u32);
        let h = (t % 6) as i32;
        c.rect(
            x + i,
            y - h,
            2,
            h + 1,
            if style & 1 == 0 { 0x91dcff } else { 0xff9933 },
        );
    }
}

pub(crate) fn atmosphere(c: &mut SpriteCanvas<'_>, s: &Scene<'_>) {
    let bounds = [0, 0, c.width, c.height];
    let flash = (s.hud.flash.clamp(0, 65536) >> 8) as u32;
    if flash > 0 {
        c.tint(bounds, 0xffffff, flash);
    }
}

/// Apply the final fade to the composite, including the timer and names.
pub(crate) fn transition(canvas: &mut SpriteCanvas<'_>, scene: &Scene<'_>) {
    if scene.hud.transition != 0 {
        let (mut width, mut height) = (canvas.width, canvas.height);
        if let Some(commands) = &canvas.commands {
            let [_, w, h, _] = commands.legacy_globals();
            width = width.max(w);
            height = height.max(h);
        }
        canvas.tint([0, 0, width, height], 0, scene.hud.transition);
    }
}
