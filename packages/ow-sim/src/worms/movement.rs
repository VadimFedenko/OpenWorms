// SPDX-License-Identifier: 0BSD
use super::{Worm, WormState, idle, low_i32, queue, runtime, weapons};
use crate::{
    GameCtx, StepError,
    physics::{self, GroundSlideResult},
    tasks::TaskId,
};
use ow_math::{Angle, cosine, screen_heading, sine};
use ow_types::Fix16;

pub(super) fn jump_key_pressed(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    upward_jump: bool,
) -> Result<(), StepError> {
    use WormState::*;
    let state = worm.state();
    if upward_jump {
        if worm.body.artillery_mode != 0 {
            return Ok(());
        }
        if state == JumpPreparation && worm.body.jump_style_code == 0 {
            worm.body.backflip_requested = 1;
        }
        if state.is_standing() {
            worm.replace_runtime_state(JumpPreparation, ctx, id)?;
            worm.body.jump_style_code = 0;
            worm.body.backflip_requested = 0;
        }
        return Ok(());
    }
    if worm.body.artillery_mode != 0
        && !worm.entity.rope_attached
        && (ctx.logic() < 30 || !matches!(state, JetPack | Parachute))
    {
        return Ok(());
    }
    if state.is_standing() {
        worm.body.jump_style_code = 1;
        worm.body.backflip_requested = 0;
        return worm.replace_runtime_state(JumpPreparation, ctx, id);
    }
    match state {
        JumpPreparation => worm.body.jump_style_code = -1,
        JetPack | NinjaRope | Bungee | Parachute => {
            worm.body.fall_damage_scale =
                i32::from(ctx.state.round_initialization.rules.base.fall_damage_scale);
            match state {
                JetPack => {
                    worm.play_worm_effect(ctx, id, 27);
                    let fall = ctx
                        .state
                        .round_initialization
                        .rules
                        .extended
                        .jetpack_bungee_glitch
                        == 0
                        && runtime::active_physics_object(worm);
                    worm.entity.velocity_x = Fix16::ZERO;
                    worm.replace_runtime_state(if fall { Falling } else { Idle }, ctx, id)?;
                }
                NinjaRope => {
                    let [low, high, _, _] = worm
                        .entity
                        .orientation_angle_raw
                        .wrapping_add(0x8000)
                        .to_le_bytes();
                    worm.replace_runtime_state(RopeRoll, ctx, id)?;
                    worm.body.ninja_rope_angle =
                        i32::from(u16::from_le_bytes([low, high])).clamp(0x6666, 0x9999);
                }
                Bungee => {
                    runtime::commit(ctx, id, worm.clone())?;
                    physics::apply_mass_scaled_impulse(
                        ctx,
                        id,
                        0,
                        worm.body.bungee_length_velocity,
                        0,
                    )?;
                    *worm = runtime::take_view(ctx, id)?;
                    worm.replace_runtime_state(RopeRoll, ctx, id)?;
                }
                _ => worm.replace_runtime_state(
                    if runtime::active_physics_object(worm) {
                        Falling
                    } else {
                        Idle
                    },
                    ctx,
                    id,
                )?,
            }
        }
        RopeRoll => super::flight::try_rope_roll_weapon_drop(ctx, id, worm)?,
        _ => {}
    }
    Ok(())
}

pub(super) fn input(ctx: &mut GameCtx<'_>, id: TaskId, worm: &mut Worm) -> Result<(), StepError> {
    if worm.body.left_arrow_pressed != 0 && worm.body.right_arrow_pressed != 0 {
        worm.body.left_arrow_pressed = 0;
        worm.body.right_arrow_pressed = 0;
    }
    if worm.body.up_arrow_pressed != 0 && worm.body.down_arrow_pressed != 0 {
        worm.body.up_arrow_pressed = 0;
        worm.body.down_arrow_pressed = 0;
    }
    let direction = worm
        .body
        .right_arrow_pressed
        .wrapping_sub(worm.body.left_arrow_pressed);
    let turning = worm.body.up_arrow_pressed != 0 || worm.body.down_arrow_pressed != 0;
    match worm.state() {
        state if state.uses_transport_controls() => super::rope::input(ctx, id, worm)?,
        state => {
            for (cooldown, held) in [
                (
                    &mut worm.body.aim_up_repeat_delay_frames,
                    worm.body.up_arrow_pressed,
                ),
                (
                    &mut worm.body.aim_down_repeat_delay_frames,
                    worm.body.down_arrow_pressed,
                ),
            ] {
                if *cooldown > 0 {
                    *cooldown -= 1;
                } else if *cooldown < 0 && held == 0 {
                    *cooldown = 0;
                }
            }
            if direction != 0 {
                if state.is_standing()
                    && (ctx.logic() < 152 || worm.body.ninja_rope_projectile_flying == 0)
                {
                    worm.body.walking_step_accumulator = worm
                        .body
                        .walking_step_accumulator
                        .wrapping_add(worm.body.walking_step_rate_fixed);
                    while worm.body.walking_step_accumulator >> 16 > 0 {
                        update_walking(ctx, id, worm, direction)?;
                        if worm.state() != WormState::Walking {
                            break;
                        }
                        worm.body.walking_step_accumulator -= 65536;
                    }
                    if ctx.state.teams.roster[usize::from(worm.team - 1)].active_utility_flags
                        & crate::state::Team::UTILITY_FAST_WALK
                        != 0
                    {
                        worm.body.walking_step_rate_fixed = worm
                            .body
                            .walking_step_rate_fixed
                            .wrapping_add(0x7ae)
                            .clamp(65536, 0x20000);
                    }
                }
            } else if turning {
                let running = runtime::record(ctx, worm).weapon_action_in_progress != 0;
                if state == WormState::Walking {
                    worm.replace_runtime_state(WormState::Idle, ctx, id)?;
                }
                let aims_in_flight = running
                    && ctx
                        .state
                        .weapons
                        .get(ow_types::WeaponCode(worm.body.selected_weapon_id))
                        .is_some_and(|weapon| {
                            use crate::weapons::WeaponActivationType;
                            weapon.activation_type() == WeaponActivationType::Crosshair
                                || (weapon.activation_type() == WeaponActivationType::Spacebar
                                    && weapon.subtype() == 11)
                        });
                if (state.is_standing() && !running) || (!state.is_standing() && aims_in_flight) {
                    weapons::update_weapon_aim(ctx, id, worm)?;
                }
            } else if state == WormState::Walking {
                worm.replace_runtime_state(WormState::Idle, ctx, id)?;
            }
        }
    }
    worm.body.up_arrow_pressed = 0;
    worm.body.down_arrow_pressed = 0;
    worm.body.left_arrow_pressed = 0;
    worm.body.right_arrow_pressed = 0;
    worm.body.facing_direction_locked = 0;
    Ok(())
}

const WALK_PHASE_INCREMENT: i32 = 3932;

// Each cycle covers nine pixels. Offsets are measured in quarter pixels,
// with the foot planted for the final four frames.
fn walk_offset(phase: i32) -> i32 {
    const QUARTERS: [i32; 15] = [2, 4, 6, 8, 14, 21, 27, 32, 33, 34, 35, 36, 36, 36, 36];
    let fraction = phase & 0xffff;
    let index = usize::try_from((15 * fraction) >> 16).expect("bounded walk phase");
    QUARTERS[index] << 14
}

fn update_walking(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    direction: i32,
) -> Result<(), StepError> {
    let (initial_position_x, initial_position_y) = (worm.entity.x, worm.entity.y);
    let frame = worm.animation.current[0];
    let walking = worm.state() == WormState::Walking;
    let restart = !walking
        || if ctx.logic() >= 48 {
            direction != worm.body.walking_direction
        } else if worm.body.facing_direction_locked != 0 {
            (worm.body.accumulated_walk_displacement_x_fixed ^ direction) < 0
        } else {
            worm.facing != direction
        };
    worm.body.walking_direction = direction;
    if restart {
        if ctx
            .state
            .round_initialization
            .rules
            .extended
            .skipwalking_mode
            < 0
            && (direction ^ worm.body.accumulated_walk_displacement_x_fixed) >= 0
        {
            let pause = worm
                .body
                .accumulated_walk_displacement_x_fixed
                .wrapping_abs()
                .wrapping_mul(50)
                .wrapping_add(1769471)
                / 1769472;
            if ctx
                .state
                .frame
                .0
                .cast_signed()
                .wrapping_sub(worm.body.walking_start_frame)
                < pause
            {
                return Ok(());
            }
        }
        worm.body.walking_start_frame = ctx.state.frame.0.cast_signed();
        worm.body.accumulated_walk_displacement_x_fixed = 0;
        worm.body.walk_cycle_origin_x = initial_position_x.raw();
        worm.body.walking_animation_cycle = -1;
        worm.body.walking_animation_phase = 0;
    }
    if worm.body.facing_direction_locked == 0 {
        worm.facing = direction;
        worm.body.circular_aim_input_reversed = 0;
    }
    if worm.body.artillery_mode != 0 {
        return Ok(());
    }
    let mut x = initial_position_x;
    let mut y = initial_position_y;
    let dx = Fix16::from_raw(
        worm.body
            .walk_cycle_origin_x
            .wrapping_add(direction.wrapping_mul(walk_offset(worm.body.walking_animation_phase)))
            .wrapping_sub(x.raw()),
    );
    runtime::commit(ctx, id, worm.clone())?;
    let slide_result = physics::slide_position_x(ctx.state, ctx.tasks, id, dx, &mut x, &mut y, 8);
    let mut fell = slide_result == GroundSlideResult::Falling;
    let stopped = if fell {
        x = initial_position_x;
        if physics::slide_position_x(
            ctx.state,
            ctx.tasks,
            id,
            Fix16::from_pixels(direction),
            &mut x,
            &mut y,
            8,
        ) == GroundSlideResult::Falling
        {
            worm.replace_runtime_state(WormState::Falling, ctx, id)?;
            true
        } else {
            fell = false;
            false
        }
    } else {
        slide_result == GroundSlideResult::SlideObstructed
    };
    if stopped {
        if !matches!(
            worm.state(),
            WormState::Idle | WormState::PlacedAwaitingTurn
        ) {
            let embed_on_stop = ctx.logic() >= 31 && (ctx.logic() < 32 || fell);
            worm.replace_runtime_state(
                if embed_on_stop {
                    WormState::EmbeddedInTerrain
                } else {
                    WormState::Idle
                },
                ctx,
                id,
            )?;
        }
    } else if worm.state() != WormState::Walking {
        worm.replace_runtime_state(WormState::Walking, ctx, id)?;
    }

    runtime::commit(ctx, id, worm.clone())?;
    physics::relocate_to(ctx.state, ctx.tasks, id, x, y);
    let moved = runtime::take_view(ctx, id)?;
    worm.entity.x = moved.entity.x;
    worm.entity.y = moved.entity.y;
    worm.entity.motion_update_state = moved.entity.motion_update_state;
    worm.body.terrain_slope_sample_pending = 1;
    worm.body.accumulated_walk_displacement_x_fixed = worm
        .body
        .accumulated_walk_displacement_x_fixed
        .wrapping_add((x - initial_position_x).raw());
    if fell {
        super::rope::bungee_from_ledge(ctx, id, worm)?;
    }
    if worm.state() == WormState::Walking && frame == 137 {
        let phase = worm
            .body
            .walking_animation_phase
            .wrapping_add(WALK_PHASE_INCREMENT);
        if (worm.body.walking_animation_phase & 65535) <= 0x8000 && (phase & 65535) > 0x8000 {
            worm.play_worm_effect(ctx, id, 47);
        }
        worm.body.walking_animation_phase = phase;
        if worm.animation.current[2] == 0 {
            worm.animation.current[1] = phase;
        }
        let cycle = phase.cast_unsigned().wrapping_shr(16).cast_signed();
        if cycle != worm.body.walking_animation_cycle {
            worm.play_worm_effect(ctx, id, 48);
            worm.body.walk_cycle_origin_x = x.raw();
            worm.body.walking_animation_cycle = cycle;
        }
    }
    Ok(())
}

const FORWARD_JUMP: Angle = Angle(0x2aaa);
const BACKFLIP: Angle = Angle(0x3d70);
const BACKWARD_JUMP: Angle = Angle(0x38e3);

fn jump_velocity(angle: Angle) -> (i32, i32) {
    let scale = Fix16::from_raw(0x48000);
    ((scale * cosine(angle)).raw(), (scale * sine(angle)).raw())
}

fn start_worm_jump(ctx: &mut GameCtx<'_>, id: TaskId, worm: &mut Worm) -> Result<(), StepError> {
    let facing = worm.facing;
    let body = &worm.body;
    let (dx, dy) = if body.jump_style_code > 0 {
        let (x, y) = jump_velocity(FORWARD_JUMP);
        (x.wrapping_mul(facing), y.wrapping_neg())
    } else if body.jump_style_code == 0 && body.backflip_requested != 0 {
        let (x, y) = jump_velocity(BACKFLIP);
        (
            (3_i32.wrapping_mul(facing).wrapping_mul(x) / 2).wrapping_neg(),
            y.wrapping_neg().wrapping_mul(4) / 3,
        )
    } else {
        let (x, y) = jump_velocity(if body.jump_style_code < 0 {
            BACKWARD_JUMP
        } else {
            Angle::ANGLE_QUARTER_ROTATION
        });
        (x.wrapping_mul(facing).wrapping_neg(), y.wrapping_neg())
    };
    crate::worms::runtime::with_committed(ctx, id, worm, |ctx| {
        physics::apply_mass_scaled_impulse(ctx, id, dx, dy, 0)?;
        Ok(())
    })?;
    worm.replace_runtime_state(WormState::Jumping, ctx, id)
}

pub(super) fn tick(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    animation: [i32; 5],
) -> Result<(), StepError> {
    let [sprite_code, frame, ..] = animation;
    let (dx, dy) = (worm.entity.velocity_x, worm.entity.velocity_y);
    use WormState::*;
    match worm.state() {
        Idle | PlacedAwaitingTurn | EmbeddedInTerrain => idle::restore(worm, ctx)?,
        RopeRoll | UncontrolledFlight if sprite_code == 148 && worm.animation.current[2] == 0 => {
            worm.animation.current[1] = worm.facing.wrapping_mul(
                i32::try_from(worm.entity.orientation_angle_raw & 65535).unwrap_or_default(),
            );
        }
        WaitingForNuclearStrike if ctx.state.turn_control.turn_resolution_delay_frames.0 == 0 => {
            worm.replace_runtime_state(Idle, ctx, id)?;
            runtime::record_worm_camera_target(ctx, worm);
        }
        LandingRecovery => {
            if worm.body.high_impact_landing != 0 && frame >= 44136 {
                worm.play_worm_effect(ctx, id, 54);
                worm.body.high_impact_landing = 0;
            }
            if frame >= 65536 {
                worm.replace_runtime_state(Idle, ctx, id)?;
            }
        }
        JumpPreparation if frame >> 16 >= 1 => start_worm_jump(ctx, id, worm)?,
        Jumping if sprite_code == 508 && dy > Fix16::ZERO => {
            queue(worm, ctx, 278)?;
            queue(worm, ctx, 509)?;
        }
        Landing if frame >= 65536 => worm.replace_runtime_state(Idle, ctx, id)?,
        Parachute
            if worm.body.controls_current_turn == 0 || worm.body.worm_action_finished != 0 =>
        {
            worm.replace_runtime_state(Idle, ctx, id)?
        }
        Sliding if !runtime::active_physics_object(worm) => {
            worm.replace_runtime_state(LandingRecovery, ctx, id)?
        }
        UncontrolledRoll | UncontrolledSkimmingRoll => {
            if dx.raw() < -26214 {
                worm.facing = -1;
            }
            if dx.raw() > 26214 {
                worm.facing = 1;
            }
            if sprite_code == 149
                && (dx != Fix16::ZERO || dy != Fix16::ZERO)
                && worm.animation.current[2] == 0
            {
                let turn = i32::from(screen_heading(dx, dy).0) * 2;
                let turn = if turn > 65536 { 0x20000 - turn } else { turn };
                worm.animation.current[1] = low_i32((i64::from(turn) * 65535) >> 16);
            }
        }
        Frozen => {
            worm.entity.layer = if runtime::active_physics_object(worm) {
                7
            } else {
                6
            };
            if sprite_code == 481 {
                if worm.body.idle_fidget_cooldown_frames != 0 {
                    worm.body.idle_fidget_cooldown_frames -= 1;
                } else {
                    worm.body.idle_fidget_cooldown_frames =
                        i32::try_from((ctx.game_random() & 65535) % 100).unwrap_or_default() + 200;
                    let sprite_code = match (ctx.game_random() >> 16) % 3 {
                        0 => 478,
                        1 => 480,
                        _ => 479,
                    };
                    worm.animation.reset();
                    queue(worm, ctx, sprite_code)?;
                    queue(worm, ctx, 481)?;
                    ctx.state.handles.touch(worm.handle);
                }
            }
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn update_slope(ctx: &mut GameCtx<'_>, id: TaskId, worm: &mut Worm, x: Fix16, y: Fix16) {
    if worm.body.terrain_slope_sample_pending != 0 && !runtime::active_physics_object(worm) {
        let slope = physics::sample_terrain_slope_fixed(ctx.state, ctx.tasks, id, x, y, 8);
        worm.body.sampled_terrain_slope_fixed = slope.unwrap_or_default();
        if slope.is_some() {
            worm.body.terrain_slope_sample_pending = 0;
        }
    }
    let ahead = worm
        .body
        .sampled_terrain_slope_fixed
        .wrapping_mul(worm.facing);
    worm.body.facing_relative_slope_class = match worm.body.facing_relative_slope_class {
        -1 if ahead >= 0 => 0,
        1 if ahead <= 0 => 0,
        0 if ahead > 21626 => 1,
        0 if ahead < -21626 => -1,
        direction => direction,
    };
}
