// SPDX-License-Identifier: 0BSD
use super::VisualObject;
use crate::floor_world_to_pixels;
use ow_sim::weapons::ProjectileBehaviour;
use ow_sim::{
    RoundSimulationState,
    objects::{CrateKind, Object},
    physics::screen_heading,
    worms::{Worm, WormState},
};

const FLIP_X: i32 = 1 << 18;
const POISONED_WORM_SPRITE: i32 = 1 << 22;
const TURN: i32 = 65536;

/// A sprite selected by the simulation and its presentation state.
#[derive(Clone, Copy, Debug)]
pub struct SpritePose {
    pub sprite_code: i32,
    pub phase: i32,
    pub position: (i32, i32),
    /// Selects the water sprite variant; this is a rendering choice, not a collision test.
    pub underwater: bool,
    pub slope: i8,
}

pub(super) fn project_worm(view: &mut VisualObject<'_>, state: &RoundSimulationState, worm: &Worm) {
    let (mut sprite_code, mut phase) = worm.visual_animation();
    let mut position = view.position;
    let body = &worm.body;
    let stance = worm.state();
    let facing = if view.looking_left { -1 } else { 1 };
    let logic = state.round_initialization.rules.version.logic.0;
    let mut slope = body.facing_relative_slope_class.signum() as i8;
    match sprite_code & 0xffff {
        137 if stance == WormState::Walking => {
            position.0 = body.walk_cycle_origin_x >> 16;
            if facing != body.walking_direction {
                phase = (0xaaaa - (body.walking_animation_phase & 0xffff)) & 0xffff;
                let offset =
                    walk_sprite_offset(phase) + walk_sprite_offset(body.walking_animation_phase);
                position.0 = body
                    .walk_cycle_origin_x
                    .wrapping_add(offset * body.walking_direction.signum())
                    >> 16;
            }
        }
        140 => {
            let steps = if logic >= 56 { 8 } else { 6 };
            let step = (body
                .crosshair_angle
                .wrapping_mul(steps)
                .wrapping_add(TURN / 2)
                >> 16)
                .clamp(steps / 2 - 1, steps / 2 + 1);
            sprite_code += match step - steps / 2 {
                -1 => 2,
                1 => 1,
                _ => 0,
            };
            slope = 0;
            if stance == WormState::BlowTorch {
                position.0 = body.walk_cycle_origin_x >> 16;
            }
        }
        149 => {
            let fixed_sum = worm.entity.x.raw().wrapping_add(worm.entity.y.raw());
            let along = ((fixed_sum >> 16) / 20) & 3;
            sprite_code += along.min(4 - along);
        }
        424 => {
            let progress = body.teleport_animation_progress.clamp(0, TURN);
            phase = 2 * progress.min(TURN - progress);
        }
        516 | 552 | 555 => phase = 2 * phase.clamp(TURN / 4, 3 * TURN / 4) - TURN / 2,
        _ => {}
    }
    let flipped = if stance == WormState::JetPack {
        view.jetpack = Some([
            body.jetpack_tilt,
            body.jetpack_horizontal_throttle,
            body.jetpack_vertical_throttle,
        ]);
        slope = 0;
        body.jetpack_tilt >= 0
    } else {
        facing > 0
    };
    let arrow_grow = worm.shown.crosshair_scale_in.value.clamp(0, TURN);
    if arrow_grow != 0 && body.controls_current_turn != 0 {
        let y = (((i64::from(worm.entity.y.raw()) + (384 << 16)) * i64::from(arrow_grow)) >> 32)
            as i32
            - 464;
        view.turn_arrow = Some((position.0, y));
    }
    let angle = worm.entity.orientation_angle_raw.cast_signed();
    phase = match stance {
        WormState::RopeRoll | WormState::UncontrolledFlight | WormState::Falling => {
            (angle & 0xffff).wrapping_mul(facing)
        }
        WormState::NinjaRope => (angle.wrapping_mul(-facing) & 0xffff).wrapping_sub(0xbe00),
        WormState::Bungee if logic >= 8 => {
            (angle.wrapping_mul(facing) & 0xffff).wrapping_add(0x8600)
        }
        WormState::Bungee => {
            let upright = angle.wrapping_sub(TURN / 2) & 0xffff;
            4 * (upright.clamp(0x6000, 0xa000) - 0x6000) * facing
        }
        _ => phase,
    };
    if body.thought_bubble_state != 0 {
        let (x, y) = if body.thought_bubble_state == 2 {
            (
                body.thought_bubble_anchor_x >> 16,
                body.thought_bubble_anchor_y >> 16,
            )
        } else {
            position
        };
        view.thought_bubble_overlay = Some(((x + 8, y - 32), body.thought_bubble_animation));
    }
    view.sprite = Some(SpritePose {
        sprite_code: sprite_code ^ (if flipped { FLIP_X } else { 0 })
            | (if view.poisoned {
                POISONED_WORM_SPRITE
            } else {
                0
            }),
        phase,
        position,
        underwater: false,
        slope,
    });
}

fn walk_sprite_offset(phase: i32) -> i32 {
    // Positions of the feet in the stock walk cycle, measured in quarter pixels.
    let quarter_pixels = match (15 * (phase & 0xffff)) >> 16 {
        frame @ 0..=3 => 2 * (frame + 1),
        4 => 14,
        5 => 21,
        6 => 27,
        frame @ 7..=10 => 25 + frame,
        _ => 36,
    };
    quarter_pixels * (TURN / 4)
}

pub(super) fn project_object(
    state: &RoundSimulationState,
    object: &Object,
    mut position: (i32, i32),
) -> Option<SpritePose> {
    let mut underwater = false;
    let mut flip = false;
    let cycle = (state.frame.0 % 50) as i32 * TURN / 50;
    let (sprite_code, phase) = match object {
        Object::Landscape(_) | Object::TaskMessageForwarder(_) | Object::Gravestone(_) => {
            return None;
        }
        Object::BackgroundCloud(scenery) => (scenery.sprite, scenery.animation_phase_fixed),
        Object::Mine(mine) => {
            underwater = mine.entity.uses_water_sprite();
            let lit =
                mine.fuse_countdown_active && (mine.fuse_remaining_ms / 250).rem_euclid(2) != 0;
            (
                if lit { 45 } else { 47 },
                if mine.entity.submerged {
                    0
                } else {
                    mine.entity.orientation_angle_raw.cast_signed()
                },
            )
        }
        Object::OilDrum(drum) => {
            underwater = drum.has_entered_water || drum.entity.submerged;
            (
                110 + (drum.accumulated_fire_damage.saturating_mul(4)
                    / ow_sim::objects::OIL_DRUM_FIRE_LIMIT)
                    .clamp(0, 3),
                cycle,
            )
        }
        Object::SupplyCrate(krate) => {
            underwater = krate.entity.object_state_code == 102 || krate.entity.submerged;
            let pack = match krate.contents.kind {
                CrateKind::DonorCard => {
                    position.1 -= 4;
                    102
                }
                kind => {
                    let offset = match kind {
                        CrateKind::Health => 1,
                        CrateKind::Utility => 2,
                        _ => 0,
                    };
                    let base = match krate.entity.object_state_code {
                        100 => 107,
                        101 => 99,
                        _ => 96,
                    };
                    base + offset
                }
            };
            let sway = if krate.entity.object_state_code == 100 {
                krate.parachute_deployment_progress_fixed.wrapping_neg() & (TURN - 1)
            } else if krate.entity.object_state_code == 101 {
                let t = (state.frame.0 as i32).wrapping_mul(1024) & 0xffff;
                let wave = (t - 32768).abs() - 16384;
                position.0 += wave / 4096;
                (wave + 16384) * 2
            } else if underwater {
                krate.entity.orientation_angle_raw.cast_signed() & 65535
            } else {
                cycle
            };
            (pack, sway)
        }
        Object::PoisonGasCloud(gas) => (gas.sprite, gas.lifetime_progress_fixed),
        Object::Flamelet(fire) if fire.blast_scatter_active => {
            let speed = (i64::from(fire.velocity_x.raw()).abs()
                + i64::from(fire.velocity_y.raw()).abs())
                / 3;
            (
                123 - ((speed >> 16) as i32).min(3),
                i32::from(screen_heading(fire.velocity_x, fire.velocity_y).0),
            )
        }
        Object::Flamelet(fire) => {
            position = floor_world_to_pixels(
                fire.x + ow_types::Fix16::from_raw(fire.sprite_jitter_x_fixed),
                fire.y + ow_types::Fix16::from_raw(fire.sprite_jitter_y_fixed),
            );
            (
                129 - (fire.flame_intensity_fixed >> 14).clamp(0, 3),
                fire.flicker_phase,
            )
        }
        Object::GasCanister(charge) => {
            underwater = charge.entity.uses_water_sprite();
            charge.sprite_pose()
        }
        Object::AirStrikeRun(air) => {
            flip = air.launch.velocity_x.raw() > 0;
            (air.sprite(), air.animation_phase)
        }
        Object::Arrow(arrow) => {
            underwater = arrow.entity.uses_water_sprite();
            (46, i32::from(arrow.heading))
        }
        Object::DragonBall(ball) => {
            flip = ball.launch.velocity_x.raw() < 0;
            (ball.sprite(), ball.spin)
        }
        Object::Projectile(shot) => {
            let data = shot.shot();
            let projectile_behaviour = data.behaviour();
            let angle =
                || i32::from(screen_heading(shot.entity.velocity_x, shot.entity.velocity_y).0);
            underwater = shot.entity.uses_water_sprite();
            let (mut sprite_code, rotation_mode) = if shot.homing_guidance_active {
                (data.guided_sprite(), data.guided_spin())
            } else {
                (data.sprite(), data.spin())
            };
            flip = shot.ground_travel_direction < 0;
            if projectile_behaviour == ProjectileBehaviour::Walking && shot.entity.submerged {
                (sprite_code, cycle)
            } else if projectile_behaviour == ProjectileBehaviour::Walking
                && shot.roaming_flight_stage == 1
            {
                flip = false;
                underwater |= position.1 >= state.water_surface_y_px;
                (
                    data.flight_animation((state.frame.0 / 5).is_multiple_of(2)),
                    shot.heading,
                )
            } else if projectile_behaviour == ProjectileBehaviour::Digging {
                let stage = if shot.burrow_clearance_frames_left == 0 {
                    0
                } else {
                    1 + (state.frame.0 / 3 % 3) as usize
                };
                let heading = screen_heading(
                    ow_types::Fix16::from_raw(shot.entity.velocity_x.raw().saturating_abs()),
                    shot.entity.velocity_y,
                )
                .0;
                (
                    data.drilling_sprite(stage),
                    if underwater {
                        0
                    } else {
                        (2 * i32::from(heading)).min(TURN - 1)
                    },
                )
            } else {
                if projectile_behaviour == ProjectileBehaviour::Walking {
                    position.1 += data.walking_sprite_offset().clamp(-512, 512);
                }
                if shot.poison_gas_active {
                    sprite_code = data.walking_sprite();
                }
                let phase = match rotation_mode {
                    0 if data.fuse().0 > 0 => {
                        (i64::from(data.fuse().0) - i64::from(shot.fuse_remaining_ms))
                            .saturating_mul(i64::from(TURN))
                            .div_euclid(i64::from(data.fuse().0))
                            .clamp(0, i64::from(TURN - 1)) as i32
                    }
                    1 => shot.entity.orientation_angle_raw.cast_signed(),
                    2 => angle(),
                    3 => {
                        flip = shot.entity.velocity_x.raw() < 0;
                        let speed = shot.entity.velocity_x.raw().unsigned_abs();
                        sprite_code = sprite_code.saturating_add(((speed >> 17) as i32).min(3));
                        shot.roll_phase
                    }
                    _ => shot.entity.orientation_angle_raw.cast_signed(),
                };
                (sprite_code, if underwater { 0 } else { phase })
            }
        }
    };
    Some(SpritePose {
        sprite_code: sprite_code ^ if flip { FLIP_X } else { 0 },
        phase,
        position,
        underwater,
        slope: 0,
    })
}
