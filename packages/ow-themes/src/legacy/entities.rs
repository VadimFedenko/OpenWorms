// SPDX-License-Identifier: 0BSD
use super::{
    indexed_recipe::SpriteBindings,
    sprites::{SpriteStyle, Sprites},
};
use crate::{
    Viewport,
    raster::{SpriteCanvas, mix, rgb},
    shape_objects,
};
use ow_formats::sprite_registry::SpriteBank;
use ow_scene::{
    AimMode, AimView, RopeView, Scene, SpritePose, TeamView, VisualObject, VisualObjectKind,
};

mod particles;
pub(super) use particles::Trajectories;

const TURN: i32 = 65_536;
const MIRROR: u32 = 1 << 18;
const COLORS: [char; 6] = ['r', 'b', 'g', 'y', 'p', 'c'];

struct SpritePainter<'a> {
    sprites: &'a Sprites,
    bindings: &'a SpriteBindings,
    view: Viewport,
    frame: u32,
    lag: u32,
}

impl SpritePainter<'_> {
    fn draw_named_sprite(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        name: &str,
        phase: i32,
        position: (i32, i32),
        flags: u32,
    ) -> bool {
        self.sprites.draw_registered(
            canvas,
            self.view,
            name,
            phase,
            position,
            SpriteStyle {
                flags,
                dither_row_parity: self.frame & 1,
                ..SpriteStyle::default()
            },
        )
    }

    fn pose(&self, canvas: &mut SpriteCanvas<'_>, pose: SpritePose) -> bool {
        let id = (pose.sprite_code & 0xffff) as usize;
        let Some(entry) = self.bindings.get(id) else {
            return false;
        };
        let bank: SpriteBank = entry.bank.into();
        let names = entry.names.as_str();
        let (round, limit) = (entry.round, entry.limit);
        let base = names.split('|').next().unwrap_or(names);
        let style = SpriteStyle {
            flags: pose.sprite_code.cast_unsigned(),
            dither_row_parity: self.frame & 1,
            ..SpriteStyle::default()
        };
        let water_asset = match id {
            110..=113 => Some(641),
            96..=98 => Some(636 + id - 96),
            99..=101 => Some(636 + id - 99),
            102 => Some(639),
            107..=109 => Some(636 + id - 107),
            _ => None,
        };
        if pose.underwater
            && bank != SpriteBank::Water
            && let Some(graphic) = self.sprites.get_in(
                SpriteBank::Water,
                water_asset
                    .and_then(|id| self.bindings.get(id))
                    .map_or(base, |e| e.names.as_str()),
            )
        {
            graphic.draw_phase(canvas, self.view, pose.phase, pose.position, style);
            return true;
        }

        let slope = if pose.slope != 0
            && let Some(base) = base.strip_suffix(".spr")
        {
            let suffix = if pose.slope < 0 { 'u' } else { 'd' };
            self.sprites.get_in(bank, &format!("{base}{suffix}.spr"))
        } else {
            None
        };
        let Some(graphic) = slope.or_else(|| self.sprites.get_in(bank, names)) else {
            return false;
        };
        graphic.draw_phase(
            canvas,
            self.view,
            pose.phase,
            pose.position,
            SpriteStyle {
                round,
                animation_frame_limit: limit,
                ..style
            },
        );
        true
    }

    fn draw_sprite(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        sprite_code: i32,
        phase: i32,
        position: (i32, i32),
    ) -> bool {
        self.pose(
            canvas,
            SpritePose {
                sprite_code,
                phase,
                position,
                underwater: false,
                slope: 0,
            },
        )
    }

    fn cycle(&self, ticks: u32) -> i32 {
        (self.frame % ticks) as i32 * TURN / ticks as i32
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EffectLayer {
    Debris,
    General,
    Ember,
}
impl EffectLayer {
    fn of(kind: ow_scene::EffectKind) -> Self {
        match kind {
            ow_scene::EffectKind::Debris => Self::Debris,
            ow_scene::EffectKind::Ember => Self::Ember,
            _ => Self::General,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Layer {
    Effects,
    Ropes,
    Bodies(usize),
    Markers,
}

pub(super) fn draw_layer(
    layer: Layer,
    sprites: &Sprites,
    bindings: &SpriteBindings,
    trajectories: &mut Trajectories,
    canvas: &mut SpriteCanvas<'_>,
    view: Viewport,
    scene: &Scene<'_>,
) {
    let painter = SpritePainter {
        sprites,
        bindings,
        view,
        frame: scene.frame,
        lag: scene.lag,
    };
    match layer {
        Layer::Effects => {
            trajectories.begin_frame(scene.frame);
            // Effects are behind ropes and game objects. Preserve their own layering.
            for layer in [
                EffectLayer::Debris,
                EffectLayer::General,
                EffectLayer::Ember,
            ] {
                if layer != EffectLayer::Debris {
                    particles::draw_field(&painter, canvas, scene, layer);
                }
                for effect in scene
                    .effects
                    .iter()
                    .filter(|effect| EffectLayer::of(effect.kind) == layer)
                {
                    if !particles::draw(&painter, trajectories, canvas, effect, scene) {
                        bindings.effects.draw(canvas, view, scene.frame, effect);
                    }
                }
            }
        }
        Layer::Ropes => {
            for object in &scene.objects {
                if let Some(rope) = &object.rope {
                    paint_ninja_rope(&painter, canvas, rope);
                }
            }
        }
        Layer::Bodies(index) => {
            for object in scene.body_layers()[index] {
                let team = object
                    .team
                    .and_then(|id| scene.teams.iter().find(|team| team.id == id));
                if !paint_game_object(&painter, canvas, object, team)
                    && object.kind != VisualObjectKind::BackgroundCloud
                {
                    let (x, y) = view.screen(object.position.0, object.position.1);
                    canvas.rect(
                        x - 2,
                        y - 2,
                        5,
                        5,
                        bindings.shapes.colour(object, &scene.teams),
                    );
                }
                if object.invisible {
                    let (x, y) = view.screen(object.position.0, object.position.1);
                    for row in -8i32..=8 {
                        let half = 9 - row.abs() / 2;
                        canvas.tint([x - half, y + row - 2, 2 * half, 1], 0x74cfc7, 88);
                    }
                }
                if view.hud
                    && let Some(at) = object.turn_arrow
                {
                    let color = team.map_or('r', team_color);
                    let style = if scene.hud.worm_selection_enabled {
                        "arrowsd"
                    } else {
                        "arrowdn"
                    };
                    painter.draw_named_sprite(
                        canvas,
                        &format!("{style}{color}"),
                        painter.cycle(50),
                        at,
                        0,
                    );
                }
            }
        }
        Layer::Markers => {
            if let Some(placement) = &scene.placement {
                let picture = super::sprites::placement_image(placement.handle as u8);
                let drawn = scene.aim.as_ref().is_some_and(|aim| {
                    if placement.valid {
                        painter
                            .sprites
                            .draw(canvas, view, &picture, 0, aim.target, false)
                    } else {
                        painter.draw_named_sprite(canvas, &picture, 0, aim.target, 1 << 27)
                    }
                });
                if !drawn && let Some(aim) = &scene.aim {
                    shape_objects::target(
                        canvas,
                        view,
                        aim.target,
                        if placement.valid { 0xa2f8e7 } else { 0xff857d },
                    );
                }
            }
            if let Some(aim) = &scene.aim
                && !scene.hud.laser
            {
                let color = scene
                    .teams
                    .iter()
                    .find(|team| team.active)
                    .map(|team| usize::from(team.colour))
                    .filter(|&color| color < COLORS.len())
                    .unwrap_or(0);
                draw_aim(&painter, canvas, aim, color);
            }
            for team in &scene.teams {
                if team.worms_alive > 0
                    && let Some(target) = team.target
                    && !painter.draw_named_sprite(
                        canvas,
                        &format!("marker{}", team_color(team)),
                        scene.frame.wrapping_mul(0xccc) as i32,
                        target,
                        0,
                    )
                {
                    shape_objects::target(
                        canvas,
                        view,
                        target,
                        bindings.shapes.team_colour(team.colour),
                    );
                }
            }
        }
    }
}

fn team_color(team: &TeamView<'_>) -> char {
    COLORS.get(usize::from(team.colour)).copied().unwrap_or('r')
}

fn paint_game_object(
    painter: &SpritePainter<'_>,
    canvas: &mut SpriteCanvas<'_>,
    object: &VisualObject<'_>,
    team: Option<&TeamView<'_>>,
) -> bool {
    if object.kind == VisualObjectKind::Gravestone {
        return draw_grave(painter, canvas, object, team);
    }
    if let Some((point, phase)) = object.thought_bubble_overlay {
        painter.draw_named_sprite(canvas, "tcloud", phase, point, 0);
    }
    if let Some([lean, jetpack_horizontal_throttle, jetpack_vertical_throttle]) = object.jetpack {
        let (x, y) = object.position;
        let shift = lean.clamp(-229376, 229376);
        if jetpack_horizontal_throttle != 0 {
            painter.draw_named_sprite(
                canvas,
                "wjetflmb",
                jetpack_horizontal_throttle,
                (x - shift / 16384, y + 3),
                if lean > 0 { MIRROR } else { 0 },
            );
        }
        if jetpack_vertical_throttle != 0 {
            painter.draw_named_sprite(
                canvas,
                "wjetflmd",
                jetpack_vertical_throttle,
                (x - shift / 32768, y + 16),
                0,
            );
        }
    }
    if object.kind == VisualObjectKind::Worm {
        let v = painter.view;
        let at = v.screen(object.position.0, object.position.1);
        let ink = painter
            .bindings
            .shapes
            .team_colour(team.map_or(u8::MAX, |team| team.colour));
        if crate::contours::draw(canvas, v, object, at, ink) {
            return true;
        }
    }
    let Some(pose) = object.sprite else {
        return false;
    };
    if object.kind == VisualObjectKind::PoisonGasCloud && pose.phase >= TURN {
        return true;
    }
    if painter.pose(canvas, pose) {
        return true;
    }
    let id = pose.sprite_code & 0xffff;
    let name = match object.kind {
        VisualObjectKind::Worm => {
            use ow_scene::WormState::*;
            match ow_scene::WormState::from_code(object.state.unwrap_or_default()) {
                Walking => "wwalk",
                NinjaRope | NinjaRopeFiring => "wbatrope",
                Bungee => "wbungee",
                JetPack => "wjetfly1",
                Parachute => "wparacht",
                RopeRoll | UncontrolledRoll | UncontrolledSkimmingRoll => "wroll",
                Jumping | Falling | UncontrolledFlight => "wfly1",
                _ => "wbrth1",
            }
        }
        VisualObjectKind::SupplyCrate => match object.phase {
            2 => "mcrate1",
            4 => "ucrate1",
            5 => "donor",
            _ if object.state == Some(101) => "wcrate2",
            _ => "wcrate1",
        },
        VisualObjectKind::AirStrikeRun => "airjetb",
        // Custom poses can still use the base graphic if a different sprite is missing.
        VisualObjectKind::Mine if pose.sprite_code != 45 && id != 47 => "mineoff",
        VisualObjectKind::OilDrum if !(110..=113).contains(&id) => "oildrum1",
        VisualObjectKind::Arrow if id != 46 => "arrow",
        VisualObjectKind::DragonBall => "fireball",
        VisualObjectKind::Flamelet => "petrol4",
        VisualObjectKind::PoisonGasCloud => "gassgrn",
        VisualObjectKind::GasCanister => "vase",
        _ => return false,
    };
    painter.draw_named_sprite(
        canvas,
        name,
        pose.phase,
        pose.position,
        pose.sprite_code.cast_unsigned() & 0xffff0000,
    )
}

fn draw_grave(
    painter: &SpritePainter<'_>,
    canvas: &mut SpriteCanvas<'_>,
    object: &VisualObject<'_>,
    team: Option<&TeamView<'_>>,
) -> bool {
    let grave = team.map_or(1, |team| team.gravestone_sprite_index);
    if grave > 0 {
        let name = format!("grave{}", grave.clamp(1, 6));
        let flags = if object.looking_left { MIRROR } else { 0 };
        return (object.submerged
            && painter.draw_named_sprite(
                canvas,
                &format!("water/{name}"),
                object.phase,
                object.position,
                flags,
            ))
            || painter.draw_named_sprite(canvas, &name, object.phase, object.position, flags);
    }
    let Some(team) = team.filter(|team| {
        team.gravestone_pixels.len() == 24 * 32 && team.gravestone_palette.len() >= 768
    }) else {
        return false;
    };
    let (x, y) = object.position;
    if let Some(c) = &mut canvas.commands {
        let view = painter.view;
        let (left, top) = view.screen(x - 12, y - 28);
        let (right, bottom) = view.screen(x + 12, y + 4);
        let colors = team
            .gravestone_palette
            .as_chunks::<3>()
            .0
            .iter()
            .map(|&[r, g, b]| {
                let color = u32::from_be_bytes([0, r, g, b]);
                if object.submerged {
                    mix(color, 0x134e77, 128)
                } else {
                    color
                }
            });
        let palette = c.palette([24, 32, 256].into_iter().chain(colors));
        let pixels = c.bytes(team.gravestone_pixels);
        let scale = view.zoom_256;
        let bias = |pos: i32, center: i32| 255 - ((pos - center) * scale).rem_euclid(256);
        c.layer(
            [left, top, right - left, bottom - top],
            crate::canvas::Layer::Sprite,
            [pixels, palette, 24],
            [
                bias(x - 12, view.center.0),
                bias(y - 28, view.center.1),
                scale,
                0,
            ],
        );
        return true;
    }
    for (index, &pixel) in team
        .gravestone_pixels
        .iter()
        .enumerate()
        .filter(|&(_, &p)| p != 0)
    {
        let px = x - 12 + (index % 24) as i32;
        let py = y - 28 + (index / 24) as i32;
        let palette = usize::from(pixel) * 3;
        let color = rgb(
            team.gravestone_palette[palette].into(),
            team.gravestone_palette[palette + 1].into(),
            team.gravestone_palette[palette + 2].into(),
        );
        let color = if object.submerged {
            mix(color, 0x134e77, 128)
        } else {
            color
        };
        let (left, top) = painter.view.screen(px, py);
        let (right, bottom) = painter.view.screen(px + 1, py + 1);
        canvas.rect(left, top, right - left, bottom - top, color);
    }
    true
}

fn paint_ninja_rope(painter: &SpritePainter<'_>, canvas: &mut SpriteCanvas<'_>, rope: &RopeView) {
    let Some(first) = rope.points.first().copied() else {
        return;
    };
    let Some(last) = rope.points.last().copied() else {
        return;
    };
    // W:A first places the joints on the pixel grid, then samples each
    // span at column centres. Keeping fractional ends here makes a near-
    // vertical link flicker between the axial and diagonal stroke rules.
    let project = |(x, y): (i32, i32)| {
        let (x, y) = painter.view.screen(x, y);
        (i64::from(x) << 16, i64::from(y) << 16)
    };
    for pair in rope.points.windows(2) {
        rope_segment(
            canvas,
            project(pair[0]),
            project(pair[1]),
            painter.view.zoom_256,
        );
    }
    if !rope.tip_visible {
        return;
    }
    let (tip, sprite_code, name) = if rope.attached {
        (first, 69, "ropecuff")
    } else {
        (last, 68, "ropetip")
    };
    if !painter.draw_sprite(canvas, sprite_code, rope.tip_sprite_orientation_phase, tip)
        && !painter.draw_named_sprite(canvas, name, rope.tip_sprite_orientation_phase, tip, 0)
    {
        let (x, y) = painter.view.screen(tip.0, tip.1);
        canvas.disc(x, y, 2, 2, 0xe7d2a7);
    }
}

/// Sample one rope section at pixel centers along its dominant axis.
fn rope_segment(canvas: &mut SpriteCanvas<'_>, a: (i64, i64), b: (i64, i64), zoom: i32) {
    const PIXEL: i64 = TURN as i64;
    const ROPE_OUTLINE_COLOR: u32 = 0x9c9d9c;
    const ROPE_FILL_COLOR: u32 = 0xfcfefc;
    let steep = a.0.abs_diff(b.0) < a.1.abs_diff(b.1);
    let order = |(x, y)| if steep { (y, x) } else { (x, y) };
    let ((a, mut offset_a), (b, mut offset_b)) = {
        let a = order(a);
        let b = order(b);
        if a.0 <= b.0 { (a, b) } else { (b, a) }
    };
    if offset_a == offset_b {
        offset_a -= PIXEL;
        offset_b -= PIXEL;
    }
    let limit = if steep { canvas.height } else { canvas.width };
    let initial_pixel = a.div_euclid(PIXEL);
    let start = initial_pixel.max(-2);
    let stop = b.div_euclid(PIXEL).min(i64::from(limit) + 1);
    if start >= stop || a == b {
        return;
    }
    let slope = (i128::from(offset_b) - i128::from(offset_a)) * i128::from(PIXEL)
        / (i128::from(b) - i128::from(a));
    let first =
        i128::from(offset_a) + ((i128::from(initial_pixel * PIXEL + PIXEL / 2 - a) * slope) >> 16);
    let stroke_width = ((zoom + 64) / 128).clamp(1, 12);
    let border = ((zoom + 128) / 256).clamp(1, 6);
    let origin = 1 - (stroke_width + 1) / 2;
    for (outline, color) in [(true, ROPE_OUTLINE_COLOR), (false, ROPE_FILL_COLOR)] {
        for p in start..stop {
            let q = (first + i128::from(p - initial_pixel) * slope) >> 16;
            let Ok(q) = i32::try_from(q) else {
                continue;
            };
            let (x, y) = if steep { (q, p as i32) } else { (p as i32, q) };
            // Two crossing strips form the outline. The second pass covers their centre.
            let margin = stroke_width + border;
            if x < -margin
                || x > canvas.width.saturating_add(margin)
                || y < -margin
                || y > canvas.height.saturating_add(margin)
            {
                continue;
            }
            let (x, y) = (x + origin, y + origin);
            if outline {
                canvas.rect(
                    x - border,
                    y,
                    stroke_width + 2 * border,
                    stroke_width,
                    color,
                );
                canvas.rect(
                    x,
                    y - border,
                    stroke_width,
                    stroke_width + 2 * border,
                    color,
                );
            } else {
                canvas.rect(x, y, stroke_width, stroke_width, color);
            }
        }
    }
}

fn draw_aim(
    painter: &SpritePainter<'_>,
    canvas: &mut SpriteCanvas<'_>,
    aim: &AimView,
    team_color: usize,
) {
    let color = COLORS[team_color];
    let drawn = if aim.mode == AimMode::Direction {
        let flags = (1 << 25) | (if aim.looking_left { 0 } else { MIRROR });
        let charge = aim.charge.clamp(0, TURN);
        if let Some([(ox, oy), (dx, dy)]) = aim.ray {
            for i in 0..(charge >> 12) {
                let along = (charge & 4095) + i * 68812 / 16;
                let position = |origin: i32, reach: i32| {
                    let raw = i64::from(origin) + ((i64::from(along) * i64::from(reach)) >> 16);
                    ((raw + 32768) >> 16) as i32
                };
                let at = (position(ox, dx), position(oy, dy));
                let phase = i * (TURN / 16);
                if !painter.draw_sprite(canvas, 619, phase, at) {
                    painter.draw_named_sprite(canvas, "blob", phase, at, 0);
                }
            }
            if dx == 0 && dy == 0 {
                return;
            }
        }
        painter.draw_sprite(
            canvas,
            (2 + team_color as i32) | flags as i32,
            aim.phase,
            aim.target,
        ) || painter.draw_named_sprite(
            canvas,
            &format!("crshair{color}"),
            aim.phase,
            aim.target,
            flags,
        )
    } else {
        if aim.teleport {
            painter.draw_named_sprite(
                canvas,
                "wbrth1",
                painter.frame.wrapping_mul(0xccc) as i32 / 4,
                aim.target,
                0,
            );
        }
        let position = aim.pointer.unwrap_or(aim.target);
        painter.draw_sprite(canvas, 32 + team_color as i32, aim.phase, position)
            || painter.draw_named_sprite(canvas, &format!("cursor{color}"), aim.phase, position, 0)
    };
    if !drawn {
        shape_objects::aim(canvas, painter.view, aim);
    }
}
