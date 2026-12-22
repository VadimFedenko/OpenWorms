// SPDX-License-Identifier: 0BSD
//! Tick-based visual motion. Launch draws belong to individual events, while
//! subsequent impulses share a presentation-only stream in creation order.
use super::{EffectKind, RoundWorld, VisualEffect};
use alloc::vec::Vec;

type Point = (i64, i64);
const ONE: i32 = 65536;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParticleKind {
    Smoke(i32),
    Ember { mirrored: bool },
}

#[derive(Clone)]
struct Particle {
    kind: ParticleKind,
    at: Point,
    previous: Point,
    speed: Point,
    phase: i32,
    rate: i32,
    trail: i64,
}

impl Particle {
    fn new(kind: ParticleKind, at: Point, speed: Point, rate: i32) -> Self {
        Self {
            kind,
            at,
            previous: at,
            speed,
            phase: 0,
            rate,
            trail: 0,
        }
    }
}

fn next_particle_draw(rng_state: &mut u32) -> u32 {
    *rng_state = rng_state.wrapping_mul(1664525).wrapping_add(1013904223);
    *rng_state
}

#[derive(Clone)]
pub struct ParticleField {
    frame: u32,
    seed: u32,
    live: Vec<Particle>,
    weather: Vec<Flake>,
    weather_rng: u32,
}

impl ParticleField {
    pub fn new(seed: u32, frame: u32) -> Self {
        Self {
            frame,
            seed,
            live: Vec::new(),
            weather: Vec::new(),
            weather_rng: 0x87654321,
        }
    }

    /// Pass only newly emitted cues. Held frames never advance the stream.
    pub fn update(&mut self, world: &RoundWorld, events: &[VisualEffect]) {
        let frame = world.frame().0;
        if frame != self.frame {
            self.drift(world, events);
            self.advance(
                world.state().gravity.raw(),
                world.state().water_surface_y_px,
            );
            self.frame = frame;
        }
        for event in events {
            if matches!(event.kind, EffectKind::Smoke | EffectKind::Ember)
                && event.position.1 < world.state().water_surface_y_px
            {
                self.launch(event);
            }
        }
    }

    fn counts(&self) -> (usize, usize) {
        let embers = self
            .live
            .iter()
            .filter(|p| matches!(p.kind, ParticleKind::Ember { .. }))
            .count();
        (embers, self.live.len() - embers)
    }

    fn launch(&mut self, e: &VisualEffect) {
        let mut seed = e.seed;
        let mut sample = || i64::from(next_particle_draw(&mut seed) & 65535);
        let at = (
            (i64::from(e.position.0) << 16) + i64::from(e.subpixel.0),
            (i64::from(e.position.1) << 16) + i64::from(e.subpixel.1),
        );
        let (embers, smoke_puff_count) = self.counts();
        if e.kind == EffectKind::Ember {
            let speed = |s: i64| (s * i64::from(e.launch_scale)) >> 16;
            for _ in 0..e.size.clamp(0, 24 - embers as i32) {
                let velocity = (speed(sample() - 32768), speed(sample() - 98304));
                let kind = ParticleKind::Ember {
                    mirrored: sample() < 32768,
                };
                self.live.push(Particle::new(
                    kind,
                    at,
                    velocity,
                    655 + sample() as i32 / 40,
                ));
            }
        } else if let Some(count) = e.puff_count {
            for _ in 0..count.clamp(0, 48usize.saturating_sub(smoke_puff_count) as i32) {
                let velocity = (sample() - 32768, sample() - 32768);
                self.live.push(Particle::new(
                    ParticleKind::Smoke(e.sprite.unwrap_or(615)),
                    at,
                    velocity,
                    524 + sample() as i32 / 200,
                ));
            }
        } else {
            // The two primary explosion rings bypass the secondary puff cap.
            let size = e.size.clamp(1, 200);
            let kind = ParticleKind::Smoke(match size {
                1..=29 => 609,
                30..=44 => 610,
                _ => 611,
            });
            for (spread, rate, divisor) in [(60, 1638, 30), (100, 983, 15)] {
                for i in 0..size / 10 + 3 {
                    let unit = e.smoke_direction(i);
                    let offset = |d| {
                        (
                            i64::from(unit.0 * ((size + 5) / d)),
                            i64::from(unit.1 * ((size + 5) / d)),
                        )
                    };
                    let (x, y) = offset(spread);
                    self.live.push(Particle::new(
                        kind,
                        (at.0 + x, at.1 + y),
                        offset(divisor),
                        rate + sample() as i32 / 100,
                    ));
                }
            }
        }
    }

    fn advance(&mut self, gravity: i32, water: i32) {
        let mut puffs = self.counts().1;
        let mut index = 0;
        // A newly emitted trail starts moving during the same tick.
        while index < self.live.len() {
            let p = &mut self.live[index];
            index += 1;
            p.previous = p.at;
            p.at.0 += p.speed.0;
            p.at.1 += p.speed.1;
            p.phase += p.rate;
            match p.kind {
                ParticleKind::Smoke(_) => {
                    let r = next_particle_draw(&mut self.seed);
                    p.speed.0 = ((p.speed.0 + i64::from(r >> 16) - 32768) * 62259) >> 16;
                    p.speed.1 = ((p.speed.1 + i64::from(r & 65535) - 42598) * 62259) >> 16;
                    if p.phase >= ONE {
                        puffs -= 1;
                    }
                }
                ParticleKind::Ember { .. } => {
                    if p.at.1 >> 16 >= i64::from(water) || p.phase >= ONE {
                        p.phase = ONE;
                        continue;
                    }
                    p.speed.1 += i64::from(gravity);
                    p.trail += (p.speed.0.abs() + p.speed.1.abs()) / 20;
                    let count = p.trail >> 16;
                    p.trail &= 65535;
                    let at = p.at;
                    let kind = ParticleKind::Smoke(615 - p.phase * 3 / ONE);
                    for _ in 0..count {
                        let rate = 1638 + (next_particle_draw(&mut self.seed) & 65535) as i32 / 100;
                        if puffs < 48 {
                            self.live.push(Particle::new(kind, at, (0, 0), rate));
                            puffs += 1;
                        }
                    }
                }
            }
        }
        self.live.retain(|p| p.phase < ONE);
    }

    pub fn sample(&self, lag: u32) -> impl Iterator<Item = (ParticleKind, (i32, i32), i32)> + '_ {
        let lag = i64::from(lag.min(65536));
        self.live.iter().map(move |p| {
            let axis = |a: i64, b: i64| ((a + (((b - a) * lag) >> 16)) >> 16) as i32;
            let phase = (p.phase - ((i64::from(p.rate) * lag) >> 16) as i32).max(0);
            (
                p.kind,
                (axis(p.at.0, p.previous.0), axis(p.at.1, p.previous.1)),
                phase,
            )
        })
    }
}

// Independent of the smoke RNG and of the active graphics pack. Store the
// displacement so interpolation never crosses the map when a flake wraps.
#[derive(Clone)]
struct Flake {
    at: Point,
    step: Point,
    rate: i32,
}
impl ParticleField {
    fn drift(&mut self, world: &RoundWorld, cues: &[VisualEffect]) {
        let state = world.state();
        let closed = state.has_cavern_ceiling_or_indestructible_border;
        let margin = if closed { 0 } else { 2046i64 };
        let span = (i64::from(state.landscape.collision_mask.width()) + 2 * margin).max(1);
        let water = i64::from(state.water_surface_y_px);
        let wind = i64::from(state.wind.raw());
        if self.weather.is_empty() {
            let count = if closed { 66 } else { 200 };
            for i in 0..count {
                let x = span * i / count - margin;
                let y = i64::from(self.weather_rng & 4095) % (water + 256).max(1) - 256;
                let rate = 262 + i32::from(next_particle_draw(&mut self.weather_rng) as u16) / 200;
                next_particle_draw(&mut self.weather_rng);
                self.weather.push(Flake {
                    at: (x << 16, y << 16),
                    step: (0, 0),
                    rate,
                });
            }
        }
        for blast in cues.iter().filter(|e| e.kind == EffectKind::Explosion) {
            let radius = 10 * i64::from(blast.size.clamp(1, 1024));
            for p in &mut self.weather {
                let dx = (p.at.0 >> 16) - i64::from(blast.position.0);
                let dy = (p.at.1 >> 16) - i64::from(blast.position.1);
                if dx.abs() >= radius || dy.abs() >= radius {
                    continue;
                }
                let distance = (dx * dx + dy * dy).isqrt().max(1);
                if distance < radius {
                    let push = (radius - distance) * 32768 / (radius * distance);
                    p.step.0 += dx * push;
                    p.step.1 += dy * push;
                }
            }
        }
        for p in &mut self.weather {
            let gust = next_particle_draw(&mut self.weather_rng);
            let acceleration = (
                wind * 10 + i64::from(gust as i16),
                i64::from(p.rate) * 50 + i64::from((gust >> 16) as i16),
            );
            p.step.0 = 4 * (p.step.0 + acceleration.0) / 5;
            p.step.1 = 4 * (p.step.1 + acceleration.1) / 5;
            p.at.0 += p.step.0;
            p.at.1 += p.step.1;
            if p.at.0 < -(margin << 16) || p.at.0 >= ((span - margin) << 16) {
                p.at.0 = (p.at.0 + (margin << 16)).rem_euclid(span << 16) - (margin << 16);
            }
            if p.at.1 >= water << 16 {
                p.at.1 = -256 << 16;
                p.step = (0, 0);
            }
        }
    }

    pub fn scenery(&self, lag: u32) -> impl Iterator<Item = (i32, i32, i32)> + '_ {
        let lag = i64::from(lag.min(65536));
        let axis = move |at: i64, delta: i64| ((at - ((delta * lag) >> 16)) >> 16) as i32;
        self.weather.iter().map(move |p| {
            let phase = (self.frame.wrapping_mul(p.rate as u32) & 65535) as i32
                - ((i64::from(p.rate) * lag) >> 16) as i32;
            (
                axis(p.at.0, p.step.0),
                axis(p.at.1, p.step.1),
                phase & 65535,
            )
        })
    }
}
