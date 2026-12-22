// SPDX-License-Identifier: 0BSD
use super::{EffectLayer, MIRROR, SpritePainter, SpriteStyle, TURN};
use crate::raster::{SpriteCanvas, noise, wave_sample};
use ow_scene::{EffectKind, Scene, VisualEffect};
use std::collections::HashMap;

type Point = (i32, i32);
type Origin = (i64, i64);

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct ImpactBurst {
    frame: u32,
    origin: Origin,
    velocity: Point,
    seed: u32,
    hit: i32,
    radius: i32,
    jitter: bool,
    random_frame: u32,
}

struct ImpactParticle {
    origin: Origin,
    velocity: Point,
    rate: i32,
}

/// Match-local presentation cache. The keys contain all trajectory inputs;
/// terrain contacts and chip colours are still tested against the live scene.
#[derive(Default)]
pub(in crate::legacy) struct Trajectories {
    frame: Option<u32>,
    impacts: HashMap<ImpactBurst, Vec<ImpactParticle>>,
}

impl Trajectories {
    pub(in crate::legacy) fn clear(&mut self) {
        self.impacts.clear();
        self.frame = None;
    }

    pub(super) fn begin_frame(&mut self, frame: u32) {
        if self.frame == Some(frame) {
            return;
        }
        self.frame = Some(frame);
        self.impacts
            .retain(|key, _| frame.checked_sub(key.frame).is_some_and(|age| age < 34));
    }

    fn impact(&mut self, key: ImpactBurst) -> &[ImpactParticle] {
        self.impacts
            .entry(key)
            .or_insert_with(|| impact_parameters(key))
    }
}

pub(super) fn draw(
    painter: &SpritePainter<'_>,
    trajectories: &mut Trajectories,
    canvas: &mut SpriteCanvas<'_>,
    cue: &VisualEffect,
    scene: &Scene<'_>,
) -> bool {
    let Some(age) = painter.frame.checked_sub(cue.frame) else {
        return true;
    };
    let life = match cue.kind {
        EffectKind::Explosion => 20,
        EffectKind::Smoke if cue.puff_count.is_some() => 126,
        EffectKind::Smoke => 67,
        EffectKind::Ember => 142,
        EffectKind::Debris if cue.chip.is_some() => 100,
        EffectKind::Debris => 34,
        EffectKind::Splash => 28,
        EffectKind::Bubble => 32,
        EffectKind::Dust if cue.size >= 4 => 26,
        EffectKind::Dust => 20,
        EffectKind::Casing => 11,
        EffectKind::LandArrow => 42,
        EffectKind::Trail => 75,
        EffectKind::Spark => 51,
        EffectKind::Impact | EffectKind::Rain | EffectKind::Strike => 11,
    };
    if age >= life {
        return true;
    }
    let age = age as i32;
    let lag = (painter.lag as i32).clamp(0, TURN).min(age * TURN);
    let elapsed = age * TURN - lag;
    let water = scene.water_surface_y_px;
    let rate = cue.phase_step.unwrap_or(TURN / life as i32);
    let phase = multiply_q16(rate, elapsed);
    if phase >= TURN {
        return true;
    }
    let initial = cue.position;
    let xy = moving_point(
        cue_position(cue),
        cue.velocity,
        cue.acceleration_y,
        age,
        lag,
    );
    let size = cue.size.clamp(1, 200);
    if cue.kind == EffectKind::Explosion && cue.blast_damage_class.is_some() {
        // The indexed blast flash comes from its smoke cue, alongside its puffs.
        return true;
    }
    if let Some(sprite_code) = cue
        .sprite
        .filter(|_| !matches!(cue.kind, EffectKind::Smoke | EffectKind::Debris))
        && (sprite_code == 0 || painter.draw_sprite(canvas, sprite_code, phase, xy))
    {
        return true;
    }

    match cue.kind {
        EffectKind::Explosion => flash(painter, canvas, cue.size, elapsed, xy),
        EffectKind::Smoke => smoke(painter, canvas, cue, age, lag),
        EffectKind::Ember => true,
        EffectKind::Debris => debris(painter, trajectories, canvas, cue, scene, age, lag),
        EffectKind::Splash => {
            let mut drawn = false;
            for i in 0..10 {
                let key = noise(i, initial.0, cue.seed);
                let vx = (key % 31) as i32 - 15;
                let vy = ((key >> 8) % 18) as i32 + 5;
                let pos = (xy.0 + vx * age / 10, xy.1 + age * age / 18 - vy * age / 10);
                if pos.1 <= initial.1 {
                    drawn |=
                        painter.draw_named_sprite(canvas, "water/bubble2|circle25", phase, pos, 0);
                }
            }
            drawn || age > 20
        }
        EffectKind::Bubble => {
            let size = size.clamp(1, 4);
            let name = [
                "water/bubble1|bubble1",
                "water/bubble2|bubble2",
                "water/bubble3|bubble3",
                "water/bubble4|bubble4",
            ][size as usize - 1];
            let delay = age.min(7);
            let initial_drift = (i64::from(cue.velocity.0) * i64::from(delay)) >> 16;
            let x = initial.0
                + initial_drift as i32
                + wave_sample(age * 5 + (cue.seed & 31) as i32, 48) / 95;
            let y = initial.1 - (age - delay / 2) * (3 * size + 2) / 6;
            y <= water || painter.draw_named_sprite(canvas, name, age * 393, (x, y), 0)
        }
        EffectKind::Dust => painter.draw_named_sprite(
            canvas,
            if size >= 4 { "wexhaust" } else { "skdsmoke" },
            phase,
            (xy.0, xy.1 + if size >= 4 { 8 } else { 7 }),
            0,
        ),
        EffectKind::Impact => painter.draw_named_sprite(
            canvas,
            if size >= 5 { "wormhit2" } else { "wormhit1" },
            phase,
            (xy.0, xy.1 + 7),
            0,
        ),
        EffectKind::Trail => {
            painter.draw_named_sprite(canvas, "smkdrk20", phase, (xy.0, xy.1 - age / 4), 1 << 21)
        }
        EffectKind::Spark => painter.draw_named_sprite(canvas, "kamismk", phase, xy, 0),
        EffectKind::Casing => painter.draw_sprite(
            canvas,
            (if size >= 3 { 117 } else { 115 })
                | if cue.velocity.0 < 0 { MIRROR as i32 } else { 0 },
            phase,
            xy,
        ),
        EffectKind::Rain => painter.draw_named_sprite(canvas, "circle25", phase, xy, 0),
        EffectKind::Strike => painter.draw_named_sprite(canvas, "smklt25", phase, xy, 0),
        EffectKind::LandArrow => {
            let angle = (cue.seed as i32).rem_euclid(32);
            painter.draw_named_sprite(canvas, &format!("arrow{angle:02}.img"), phase, xy, 0)
        }
    }
}

pub(super) fn draw_field(
    painter: &SpritePainter<'_>,
    canvas: &mut SpriteCanvas<'_>,
    scene: &Scene<'_>,
    layer: EffectLayer,
) {
    use ow_scene::ParticleKind;
    for (kind, at, phase) in scene.particles.sample(painter.lag) {
        match kind {
            ParticleKind::Smoke(sprite) if layer == EffectLayer::General => {
                let name = match sprite {
                    609 => "smklt25",
                    610 => "smklt50",
                    611 => "smklt75",
                    613 => "smkdrk20",
                    614 => "smkdrk30",
                    _ => "smkdrk40",
                };
                painter.draw_named_sprite(canvas, name, phase, at, 0);
            }
            ParticleKind::Ember { mirrored } if layer == EffectLayer::Ember => {
                painter.draw_named_sprite(
                    canvas,
                    "flame1",
                    phase,
                    at,
                    if mirrored { MIRROR } else { 0 },
                );
            }
            _ => {}
        }
    }
}

fn multiply_q16(left_raw: i32, right_raw: i32) -> i32 {
    ((i64::from(left_raw) * i64::from(right_raw)) >> 16) as i32
}

fn cue_position(cue: &VisualEffect) -> (i64, i64) {
    (
        (i64::from(cue.position.0) << 16) + i64::from(cue.subpixel.0),
        (i64::from(cue.position.1) << 16) + i64::from(cue.subpixel.1),
    )
}

fn moving_point(
    (x, y): (i64, i64),
    (vx, vy): (i32, i32),
    gravity: i32,
    age: i32,
    lag: i32,
) -> (i32, i32) {
    let ticks = i64::from(age);
    let elapsed = ticks * i64::from(TURN) - i64::from(lag);
    let x = x + ((i64::from(vx) * elapsed) >> 16);
    let vertical = i64::from(vy) * elapsed
        + i64::from(gravity) * (ticks - 1).max(0) * (ticks * i64::from(TURN) / 2 - i64::from(lag));
    ((x >> 16) as i32, ((y + (vertical >> 16)) >> 16) as i32)
}

// At a full tick, the fixed-point parabola reduces exactly to repeated
// additions. The interpolated last point still uses moving_point.
fn completed_ticks(
    (mut x, mut y): Origin,
    (vx, vy): Point,
    gravity: i32,
    age: i32,
) -> impl Iterator<Item = Point> {
    let mut vertical = i64::from(vy);
    (1..age).map(move |_| {
        x += i64::from(vx);
        y += vertical;
        vertical += i64::from(gravity);
        ((x >> 16) as i32, (y >> 16) as i32)
    })
}

fn random(seed: &mut u32, frame: u32) -> u32 {
    *seed = seed
        .wrapping_add(frame)
        .wrapping_mul(1_664_525)
        .wrapping_add(1_013_904_223);
    *seed
}

fn sample(seed: &mut u32, frame: u32) -> i32 {
    (random(seed, frame) & 0xffff) as i32
}

fn flash(
    painter: &SpritePainter<'_>,
    canvas: &mut SpriteCanvas<'_>,
    size: i32,
    elapsed: i32,
    point: (i32, i32),
) -> bool {
    let (tier, circle, ellipse) = match size {
        ..=39 => (0, "circle25", "elipse25"),
        40..=59 => (1, "circle50", "elipse50"),
        60..=79 => (2, "circle75", "elipse75"),
        _ => (3, "circl100", "elips100"),
    };
    let mut drawn = false;
    for (sprite_code, name, rate) in [(604 + tier, ellipse, 3276), (600 + tier, circle, 6553)] {
        let phase = multiply_q16(rate, elapsed);
        if phase < TURN {
            drawn |= painter.draw_sprite(canvas, sprite_code, phase, point)
                || painter.draw_named_sprite(canvas, name, phase, point, 0);
        }
    }
    drawn
}

fn smoke(
    painter: &SpritePainter<'_>,
    canvas: &mut SpriteCanvas<'_>,
    cue: &VisualEffect,
    age: i32,
    lag: i32,
) -> bool {
    let elapsed = age * TURN - lag;
    if cue.puff_count.is_some() {
        return true;
    }
    let word_phase = multiply_q16(2621, elapsed);
    match cue.blast_damage_class {
        Some(1) => {
            flash(painter, canvas, cue.size, elapsed, cue.position);
        }
        Some(kind @ 2..=5) => {
            let (sprite_code, name, rate) = if kind == 2 {
                (116, "shothit", 1310)
            } else {
                (114, "uzi", 6553)
            };
            let phase = multiply_q16(rate, elapsed);
            if phase < TURN {
                let _ = painter.draw_sprite(canvas, sprite_code, phase, cue.position)
                    || painter.draw_named_sprite(canvas, name, phase, cue.position, 0);
            }
        }
        _ => {}
    }
    // Lettering must stay legible through the expanding centre of the blast.
    if word_phase < TURN
        && let Some(sprite_code) = cue.sprite
    {
        painter.draw_sprite(canvas, sprite_code, word_phase, cue.position);
    }
    true
}

fn debris(
    painter: &SpritePainter<'_>,
    trajectories: &mut Trajectories,
    canvas: &mut SpriteCanvas<'_>,
    cue: &VisualEffect,
    scene: &Scene<'_>,
    age: i32,
    lag: i32,
) -> bool {
    let origin = cue_position(cue);
    if let Some((sample_pixel, (velocity_x_raw, velocity_y_raw))) = cue.chip {
        let velocity = (velocity_x_raw, velocity_y_raw.saturating_add(scene.gravity));
        let at = moving_point(origin, velocity, scene.gravity, age, lag);
        let (x, y) = painter.view.screen(at.0, at.1);
        // Chips cover [x-1,x+3) and [y-1,y+3). Off-screen chips cannot
        // change the frame, so skip the terrain walk and colour sample.
        if !(-2..=canvas.width).contains(&x) || !(-2..=canvas.height).contains(&y) {
            return true;
        }
        let mut inside = scene.solid(cue.position.0, cue.position.1);
        let points = completed_ticks(origin, velocity, scene.gravity, age);
        for (x, y) in points.chain((age > 0).then_some(at)) {
            let solid = scene.solid(x, y);
            if y > scene.water_surface_y_px || solid && !inside {
                return true;
            }
            inside = solid;
        }
        let sample = chip_sample(painter, canvas, scene, sample_pixel);
        let color = if let Some((sx, sy)) = sample {
            if let Some(c) = &mut canvas.commands {
                c.sample([sx, sy, 1, 1], None);
                c.layer(
                    [x - 1, y - 1, 4, 4],
                    crate::canvas::Layer::Chip,
                    [0; 3],
                    [sx, sy, 0, 0],
                );
                return true;
            }
            canvas.pixels[(sy * canvas.width + sx) as usize]
        } else {
            0x9b7a70
        };
        canvas.rect(x, y - 1, 2, 1, color);
        canvas.rect(x - 1, y, 4, 2, color);
        canvas.rect(x, y + 2, 2, 1, color);
        return true;
    }

    let Some((hit, radius, jitter, frame)) = cue.impact_particles else {
        return false;
    };
    let key = ImpactBurst {
        frame: cue.frame,
        origin,
        velocity: cue.velocity,
        seed: cue.seed,
        hit,
        radius,
        jitter,
        random_frame: frame,
    };
    let name = if cue.sprite == Some(119) {
        "wormhit2"
    } else {
        "wormhit1"
    };
    let Some(graphic) = painter.sprites.get(name) else {
        return false;
    };
    let style = SpriteStyle {
        dither_row_parity: painter.frame & 1,
        ..Default::default()
    };
    for particle in trajectories.impact(key) {
        let phase = multiply_q16(particle.rate, age * TURN - lag);
        if phase >= TURN {
            continue;
        }
        let position = moving_point(
            particle.origin,
            particle.velocity,
            cue.acceleration_y,
            age,
            lag,
        );
        graphic.draw_phase(canvas, painter.view, phase, position, style);
    }
    true
}

// The visual generator is advanced in the original order once per burst.
fn impact_parameters(key: ImpactBurst) -> Vec<ImpactParticle> {
    let mut seed = key.seed;
    let radius = key.radius.clamp(0, 63);
    let base_speed = (2 * TURN).saturating_add(key.hit.saturating_mul(TURN / 20));
    let (dx, dy) = key.velocity;
    let mut particles = Vec::with_capacity((2 * radius + 1) as usize);
    for n in -radius..=radius {
        let (vy, vx) = if key.jitter {
            (
                2 * sample(&mut seed, key.random_frame) - TURN,
                2 * sample(&mut seed, key.random_frame) - TURN,
            )
        } else {
            (0, 0)
        };
        let rate =
            (if key.jitter { 1966 } else { 3276 }) + sample(&mut seed, key.random_frame) / 100;
        let y = sample(&mut seed, key.random_frame) - TURN / 2;
        let x = sample(&mut seed, key.random_frame) - TURN / 2;
        let origin = (
            key.origin.0 + i64::from(x) - 2 * i64::from(n) * i64::from(dy),
            key.origin.1 + i64::from(y) - 2 * i64::from(n) * i64::from(dx),
        );
        let velocity = (
            vx.saturating_add(multiply_q16(base_speed, dx)),
            vy.saturating_add(multiply_q16(base_speed, dy)),
        );
        particles.push(ImpactParticle {
            origin,
            velocity,
            rate,
        });
    }
    particles
}

fn chip_sample(
    painter: &SpritePainter<'_>,
    canvas: &SpriteCanvas<'_>,
    scene: &Scene<'_>,
    sample: (i32, i32),
) -> Option<(i32, i32)> {
    // When the source pixel has already been removed, sample the closest
    // exposed piece of terrain with a visible colour.
    for radius in 0..=12 {
        for (dx, dy) in [(-radius, 0), (radius, 0), (0, -radius), (0, radius)] {
            let world = (sample.0 + dx, sample.1 + dy);
            if !scene.solid(world.0, world.1) {
                continue;
            }
            let (x, y) = painter.view.screen(world.0, world.1);
            if (0..canvas.width).contains(&x) && (0..canvas.height).contains(&y) {
                return Some((x, y));
            }
        }
    }
    None
}
