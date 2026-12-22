// SPDX-License-Identifier: 0BSD
use ow_sim::{
    GameEvent,
    objects::{EffectEvent, FlameSmoke, WaterBubbleSizeSampling},
    physics::components,
    tasks::TaskId,
};
use ow_types::Fix16;

use crate::floor_world_to_pixels;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectKind {
    Explosion,
    Smoke,
    Ember,
    Debris,
    Splash,
    Bubble,
    Dust,
    Impact,
    Trail,
    Spark,
    Casing,
    Rain,
    Strike,
    LandArrow,
}

/// A transient presentation cue emitted by the simulation. The client owns
/// its lifespan and any procedural particles generated from its seed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VisualEffect {
    pub kind: EffectKind,
    pub position: (i32, i32),
    /// Velocity components in raw 16.16 units.
    pub velocity: (i32, i32),
    /// Size in pixels, or the number of pieces for debris and ember bursts.
    pub size: i32,
    pub frame: u32,
    pub seed: u32,
    pub sprite: Option<i32>,
    /// Per-step sprite phase in raw 16.16 units when set by the source.
    pub phase_step: Option<i32>,
    pub acceleration_y: i32,
    pub launch_scale: i32,
    pub subpixel: (u16, u16),
    pub source: TaskId,
    /// Kind from the explosion parameters, when this cue came from a blast.
    pub blast_damage_class: Option<i32>,
    /// Terrain sample position in pixels and launch velocity in 16.16 units per tick.
    pub chip: Option<((i32, i32), (i32, i32))>,
    /// Strength, spread, placement jitter, and random-clock frame of a burst.
    pub impact_particles: Option<(i32, i32, bool, u32)>,
    pub puff_count: Option<i32>,
}

impl VisualEffect {
    /// Initial direction of a smoke puff with this index, in 16.16 units.
    pub fn smoke_direction(&self, index: i32) -> (i32, i32) {
        let count = self.size.clamp(1, 200) / 10 + 3;
        let angle = (index.rem_euclid(count) * Fix16::FIXED16_UNIT_RAW
            + Fix16::FIXED16_UNIT_RAW / 2)
            / count;
        let [sine, cosine] = components(angle);
        (cosine.raw(), sine.raw())
    }

    pub fn from_event(event: &GameEvent, frame: u32) -> Option<Self> {
        let cue = |source, kind, x, y, size, seed| Self {
            kind,
            position: floor_world_to_pixels(x, y),
            velocity: (0, 0),
            size,
            frame,
            seed,
            sprite: None,
            phase_step: None,
            acceleration_y: 0,
            launch_scale: 0,
            subpixel: (x.raw() as u16, y.raw() as u16),
            source,
            blast_damage_class: None,
            chip: None,
            impact_particles: None,
            puff_count: None,
        };
        Some(match *event {
            GameEvent::BlastVisualEffects {
                source,
                blast,
                effects_rng,
                blast_crater_radius,
                ..
            } => {
                let radius = if blast_crater_radius > 0 {
                    blast_crater_radius
                } else {
                    blast.strength.max(1)
                };
                let mut out = cue(
                    source,
                    EffectKind::Explosion,
                    blast.x,
                    blast.y,
                    radius,
                    effects_rng,
                );
                out.blast_damage_class = Some(blast.kind);
                out.sprite = match blast.kind {
                    1 => None,
                    2 => Some(116),
                    3..=5 => Some(114),
                    _ => Some(0),
                };
                out
            }
            GameEvent::TerrainChipEjected {
                source,
                x,
                y,
                direction,
                velocity_x_random_draw,
                velocity_y_random_draw,
                pixel_pos_x,
                pixel_pos_y,
            } => {
                let mut out = cue(source, EffectKind::Debris, x, y, 1, velocity_x_random_draw);
                let [sine, cosine] = components(direction);
                let centered_particle_jitter =
                    |draw: u32| 2 * (draw & 0xffff) as i32 - Fix16::FIXED16_UNIT_RAW;
                let velocity = (
                    centered_particle_jitter(velocity_x_random_draw) - 5 * sine.raw(),
                    centered_particle_jitter(velocity_y_random_draw) + 5 * cosine.raw(),
                );
                out.chip = Some(((pixel_pos_x, pixel_pos_y), velocity));
                out.velocity.0 = direction.signum() * Fix16::FIXED16_UNIT_RAW;
                out
            }
            GameEvent::EffectParticlesEmitted {
                source,
                x,
                y,
                dx,
                dy,
                hit,
                spread,
                jitter,
                blood_enabled,
                gravity,
                match_logic_rng,
                frame,
            } => {
                let mut out = cue(
                    source,
                    EffectKind::Debris,
                    x,
                    y,
                    spread.max(1),
                    match_logic_rng,
                );
                out.velocity = (dx.raw(), dy.raw());
                out.acceleration_y = gravity.raw();
                out.sprite = Some(if blood_enabled { 119 } else { 118 });
                out.impact_particles = Some((hit, spread, jitter, frame.0));
                out
            }
            GameEvent::EmbersScattered {
                source,
                x,
                y,
                count,
                scale,
                effects_rng,
            } => {
                let mut effect = cue(source, EffectKind::Ember, x, y, count, effects_rng);
                effect.launch_scale = scale;
                effect
            }
            GameEvent::SmokeParticleEmitted {
                source,
                blast,
                effects_rng,
                explosion_caption_variant,
            } => {
                let mut out = cue(
                    source,
                    EffectKind::Smoke,
                    blast.x,
                    blast.y,
                    blast.strength.max(1),
                    effects_rng,
                );
                out.blast_damage_class = Some(blast.kind);
                out.sprite = explosion_caption_variant
                    .filter(|&explosion_caption_variant| explosion_caption_variant < 4)
                    .map(|explosion_caption_variant| 596 + explosion_caption_variant as i32);
                out
            }
            GameEvent::Audio(ow_sim::AudioCue {
                clip: ow_sim::AudioClip::Effect(57),
                source: ow_sim::SoundOrigin::Object(source, x, y),
                ..
            }) => cue(source, EffectKind::Splash, x, y, 12, 0),
            // W:A sample ID 57 is emitted on impact at the water's surface.
            GameEvent::Sound {
                source,
                id: 57,
                x,
                y,
            } => cue(
                source,
                EffectKind::Splash,
                Fix16::from_raw(x),
                Fix16::from_raw(y),
                12,
                0,
            ),
            GameEvent::Effect { source, event } => match event {
                EffectEvent::LandArrow { direction, x, y } => cue(
                    source,
                    EffectKind::LandArrow,
                    Fix16::from_pixels(x),
                    Fix16::from_pixels(y),
                    5,
                    u32::try_from(direction).unwrap_or_default(),
                ),
                EffectEvent::CartridgeEjected {
                    x,
                    y,
                    facing,
                    shotgun,
                    gravity,
                    effects_rng,
                } => {
                    let mut out = cue(
                        source,
                        EffectKind::Casing,
                        x,
                        y,
                        if shotgun { 3 } else { 2 },
                        effects_rng,
                    );
                    let mut random = effects_rng;
                    let vertical = lower_half_word(&mut random) - 98304;
                    let horizontal = lower_half_word(&mut random) - 98304;
                    out.velocity = (facing.signum() * horizontal, vertical);
                    out.acceleration_y = gravity.raw();
                    out.phase_step = Some(6553);
                    out
                }
                EffectEvent::Bubble {
                    x,
                    y,
                    velocity_x,
                    sizing,
                    effects_rng,
                    ..
                } => {
                    let mut random = effects_rng;
                    lower_half_word(&mut random);
                    let size = 1 + match sizing {
                        WaterBubbleSizeSampling::LowBitsFourSizes => random & 3,
                        WaterBubbleSizeSampling::HighBitsFourSizes => (random >> 16) & 3,
                        WaterBubbleSizeSampling::HighWordThreeSizes => (random >> 16) % 3,
                    };
                    let mut out = cue(source, EffectKind::Bubble, x, y, size as i32, effects_rng);
                    out.velocity = (velocity_x.raw(), 0);
                    out
                }
                EffectEvent::Dust {
                    x,
                    y,
                    large_puff,
                    rate,
                } => {
                    let mut out = cue(
                        source,
                        EffectKind::Dust,
                        x,
                        y,
                        if large_puff { 4 } else { 2 },
                        0,
                    );
                    if !large_puff {
                        // The walking puff ends at the rate supplied by the loadout.
                        out.phase_step = Some((rate / 20).max(1));
                    }
                    out
                }
                EffectEvent::Impact {
                    x,
                    y,
                    blood_enabled,
                } => cue(
                    source,
                    EffectKind::Impact,
                    x,
                    y,
                    if blood_enabled { 5 } else { 3 },
                    0,
                ),
                EffectEvent::DudSmoke { x, y, effects_rng } => {
                    let mut out = cue(source, EffectKind::Smoke, x, y, 8, effects_rng);
                    out.sprite = Some(615);
                    out.puff_count = Some(10);
                    out
                }
                EffectEvent::FlameSmoke {
                    x,
                    y,
                    kind,
                    count,
                    effects_rng,
                } => {
                    let mut out = cue(source, EffectKind::Smoke, x, y, count.max(1), effects_rng);
                    out.puff_count = Some(count);
                    out.sprite = Some(match kind {
                        FlameSmoke::Burning => 615,
                        FlameSmoke::ObjectBurning => 609,
                        FlameSmoke::Steam => 610,
                    });
                    out
                }
                EffectEvent::Trail {
                    x,
                    y,
                    bubble,
                    sprite,
                    scale,
                    effects_rng,
                    ..
                } => {
                    let kind = if bubble {
                        EffectKind::Bubble
                    } else {
                        EffectKind::Trail
                    };
                    let mut random = effects_rng;
                    let vertical = lower_half_word(&mut random) - 32768;
                    let size = if bubble {
                        ((random >> 16) % 3) as i32 + 1
                    } else {
                        (scale >> 16).max(1)
                    };
                    let mut out = cue(source, kind, x, y, size, effects_rng);
                    if !bubble {
                        out.sprite = Some(sprite);
                        out.phase_step = Some((scale.wrapping_mul(5242) / 100).max(1));
                        out.velocity = (lower_half_word(&mut random) - 32768, vertical);
                    }
                    out
                }
                EffectEvent::Spark {
                    x,
                    y,
                    flame,
                    effects_rng,
                } => {
                    let mut random = effects_rng;
                    let dy = lower_half_word(&mut random) - 32768;
                    let dx = lower_half_word(&mut random) - 32768;
                    let base = if flame { 0 } else { 2 << 16 };
                    let ty = Fix16::from_raw(lower_half_word(&mut random) * 4 - base);
                    let tx = Fix16::from_raw(lower_half_word(&mut random) * 4 - base);
                    let mut out = cue(
                        source,
                        EffectKind::Spark,
                        x + tx,
                        y + ty,
                        if flame { 4 } else { 2 },
                        effects_rng,
                    );
                    out.velocity = (dx, dy);
                    out
                }

                EffectEvent::RainImpactParticle { x, y } => {
                    cue(source, EffectKind::Rain, x, y, 6, 0)
                }
                EffectEvent::StrikePuff { x, y, sprite } => {
                    let mut out = cue(source, EffectKind::Strike, x, y, 5, 0);
                    out.sprite = Some(sprite.cast_signed());
                    out
                }
                EffectEvent::AudioVoiceSlot { .. }
                | EffectEvent::ProjectileRotationMode { .. }
                | EffectEvent::WeaponPanelHeldOpen => return None,
            },
            GameEvent::Audio(_)
            | GameEvent::Speech { .. }
            | GameEvent::Notification { .. }
            | GameEvent::Sound { .. }
            | GameEvent::FocusReset(_)
            | GameEvent::CameraFocusHold(_)
            | GameEvent::RoundAnnouncement(_)
            | GameEvent::RoundConclusionStarted
            | GameEvent::Spawned(_)
            | GameEvent::Removed { .. } => return None,
        })
    }
}

fn lower_half_word(random: &mut u32) -> i32 {
    *random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (*random & 0xffff) as i32
}
