// SPDX-License-Identifier: 0BSD
use super::{
    Worm, WormState as S, low_i32,
    runtime::{GodWormsImmunity, commit, consume_worm_energy, take_view},
};
use crate::{
    GameCtx, StepError,
    physics::{self, CollisionApproachSide},
    tasks::{TaskData, TaskId},
};
use ow_types::Fix16;

fn collision_impact(state: S) -> bool {
    matches!(
        state,
        S::Sliding | S::UncontrolledFlight | S::UncontrolledRoll | S::UncontrolledSkimmingRoll
    )
}

fn stop(worm: &mut Worm) {
    worm.entity.velocity_x = Fix16::ZERO;
    worm.entity.velocity_y = Fix16::ZERO;
    worm.entity.angular_step_raw = 0;
}

fn sum_absolute_velocity(worm: &Worm) -> i32 {
    worm.entity
        .velocity_x
        .raw()
        .wrapping_abs()
        .wrapping_add(worm.entity.velocity_y.raw().wrapping_abs())
}

fn layer(ctx: &GameCtx<'_>, id: TaskId) -> u8 {
    ctx.tasks
        .get(id)
        .and_then(TaskData::physics_body)
        .map_or(0, |entity| entity.layer)
}

fn fall_damage(logic: i32, collision_impact: i32, gravity: i32, scale: i32) -> i32 {
    if logic >= 20 && scale == 0 {
        return 0;
    }
    let impact_above_damage_threshold = collision_impact.wrapping_sub(if logic >= 29 {
        524287_i32.wrapping_add(gravity)
    } else if logic >= 9 {
        0x80000
    } else {
        0x70000
    });
    if logic >= 224 {
        let scaled_excess_speed =
            low_i32((i64::from(scale) * i64::from(impact_above_damage_threshold)) >> 16);
        let high = low_i32((i64::from(scaled_excess_speed) * 0x38e38e39) >> 32);
        (high >> 2).wrapping_add(1)
    } else {
        let product = scale
            .wrapping_mul(impact_above_damage_threshold)
            .wrapping_add(if logic >= 19 { 0x120000 } else { 0 });
        (product >> 16) / 18
    }
}

pub(crate) fn handle_collision_impact(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    moving: TaskId,
    side: CollisionApproachSide,
) -> Result<i32, StepError> {
    let mut worm = take_view(ctx, id)?;
    if worm.state() == S::Frozen {
        return Ok(0);
    }
    let Some(mover) = ctx.tasks.get(moving).and_then(TaskData::physics_body) else {
        return Ok(0);
    };
    let other_state = S::from_code(mover.object_state_code);
    let dx = (mover.x - worm.entity.x).raw();
    let dy = (mover.y - worm.entity.y).raw();
    if mover.layer == 4 && dy > 0x80000 && dx.wrapping_abs() < dy {
        let velocity_y = mover.velocity_y;
        worm.replace_runtime_state(S::UncontrolledFlight, ctx, id)?;
        worm.entity.velocity_y = velocity_y;
        worm.entity.velocity_x = Fix16::ZERO;
        commit(ctx, id, worm)?;
        return Ok(1);
    }
    if mover.layer == 3 && collision_impact(other_state) {
        let mut push = mover.velocity_x.raw();
        if let Some(TaskData::Worm(other)) = ctx.tasks.get(moving)
            && ctx.logic() >= -2
            && other.body.rope_roll_collision_knock_flag != 0
            && ctx.state.teams.roster[usize::from(other.team - 1)].worm_in_control
                == i32::from(other.slot)
        {
            push = push.wrapping_mul(i32::from(
                ctx.state
                    .round_initialization
                    .rules
                    .extended
                    .rope_knocking_force,
            )) / 100;
        }
        physics::apply_mass_scaled_impulse(ctx, id, push, 0, 0)?;
        worm = take_view(ctx, id)?;
        if worm.state() != other_state {
            let next = if ctx.logic() >= -1 && worm.body.controls_current_turn != 0 {
                if ctx.logic() >= 21 {
                    S::Sliding
                } else {
                    S::Falling
                }
            } else {
                other_state
            };
            worm.replace_runtime_state(next, ctx, id)?;
        }
        let draw = ctx.game_random();
        worm.say(
            ctx,
            id,
            worm.team_speech_line(38 + (draw & 255).cast_signed() % 3),
        );
        commit(ctx, id, worm)?;
        return Ok(1);
    }
    if collision_impact(worm.state()) || matches!(worm.state(), S::Jumping | S::Falling) {
        return physics::ordinary_collision_response(ctx, id, moving, side);
    }
    Ok(0)
}

fn has_footing(ctx: &mut GameCtx<'_>, id: TaskId, worm: &Worm) -> bool {
    physics::query_collision_position(
        ctx.state,
        ctx.tasks,
        id,
        worm.entity.x,
        worm.entity.y + Fix16::ONE,
    )
    .is_some()
}

fn landing(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    other: TaskId,
    side: CollisionApproachSide,
) -> Result<bool, StepError> {
    let mut worm = take_view(ctx, id)?;
    if worm.state() == S::Frozen {
        if ctx.state.random.earthquake_impulse_amplitude == 0 {
            worm.local_sound_cue(
                ctx,
                id,
                106,
                Fix16::from_raw(sum_absolute_velocity(&worm) / 4),
                false,
            );
        }
        physics::confirm_default_collision(ctx, id, other, side)?;
        return Ok(true);
    }
    let alternate_physics_layer = layer(ctx, other);
    if matches!(alternate_physics_layer, 11 | 12) && worm.body.crate_pickup_scan_pending != 0 {
        if super::collect_crates_at(ctx, id, i32::from(worm.team), i32::from(worm.slot))? != 0 {
            return Ok(true);
        }
        worm = take_view(ctx, id)?;
    }
    let sx = worm.entity.velocity_x.raw().wrapping_abs();
    let vy = worm.entity.velocity_y.raw();
    let sy = vy.wrapping_abs();
    let total = sx.wrapping_add(sy);
    worm.body.rope_use_registered = 0;
    worm.body.remaining_rope_swings = 0;
    worm.body.ninja_rope_projectile_flying = 0;
    if worm.state() == S::RopeRoll {
        worm.replace_runtime_state(S::UncontrolledFlight, ctx, id)?;
        worm.body.rope_roll_collision_knock_flag = 1;
    }
    let state = worm.state();
    let logic = ctx.logic();
    if matches!(
        state,
        S::FirePunchStrike | S::Jumping | S::Parachute | S::Falling
    ) {
        if side == CollisionApproachSide::Up
            && (state != S::Jumping || alternate_physics_layer != 2)
        {
            stop(&mut worm);
            let draw = ctx.game_random();
            worm.say(
                ctx,
                id,
                worm.team_speech_line(38 + (draw & 255).cast_signed() % 3),
            );
            commit(ctx, id, worm)?;
            return Ok(true);
        }
        let settles = match side {
            CollisionApproachSide::Up => false,
            CollisionApproachSide::Down => {
                ctx.state.round_initialization.rules.extended.glide_glitch == 0
                    || has_footing(ctx, id, &worm)
            }
            _ => vy > -Fix16::FIXED16_UNIT_RAW && has_footing(ctx, id, &worm),
        };
        if settles {
            if state != S::FirePunchStrike {
                worm.replace_runtime_state(S::Landing, ctx, id)?;
            }
            stop(&mut worm);
            commit(ctx, id, worm)?;
            return Ok(true);
        }
    }
    if state == S::PneumaticDrill
        && side == CollisionApproachSide::Down
        && logic >= 93
        && (logic < 175 || alternate_physics_layer != 1)
        && ctx
            .state
            .frame
            .0
            .cast_signed()
            .wrapping_sub(worm.body.drill_last_cut_frame_or_pending)
            >= 10
    {
        worm.body.drill_last_cut_frame_or_pending = -1;
    }
    if state == S::JetPack {
        worm.play_in_worm_voice_slot(
            ctx,
            id,
            crate::AudioClip::Effect(35),
            Fix16::from_raw(total / 10),
            3,
        );
    }
    if collision_impact(state) {
        worm.body.maximum_impact_speed_x = worm.body.maximum_impact_speed_x.max(sx);
        worm.body.maximum_impact_speed_y = worm.body.maximum_impact_speed_y.max(sy);
        worm.body.impact_dust_emission_rate = worm
            .body
            .impact_dust_emission_rate
            .wrapping_add(total.wrapping_abs() / 6)
            .min(Fix16::FIXED16_UNIT_RAW);
        let collision_impact = if matches!(
            side,
            CollisionApproachSide::Down | CollisionApproachSide::Up
        ) && alternate_physics_layer != 2
        {
            sy
        } else {
            0
        };
        let damage = fall_damage(
            logic,
            collision_impact,
            ctx.state.gravity.raw(),
            worm.body.fall_damage_scale,
        );
        if damage > 0 {
            let (x, y) = (worm.entity.x, worm.entity.y);
            let scaled =
                damage.wrapping_mul(ctx.state.turn_control.damage_multiplier.cast_signed());
            consume_worm_energy(ctx, id, &mut worm, scaled, GodWormsImmunity::Respect)?;
            crate::objects::runtime::effect(
                ctx,
                id,
                crate::objects::EffectEvent::Impact {
                    x,
                    y,
                    blood_enabled: ctx.state.round_initialization.rules.base.blood_enabled != 0,
                },
            );
        }
        let gravity = if logic >= 31 {
            ctx.state.gravity.raw()
        } else {
            0
        };
        if alternate_physics_layer == 1
            && worm.body.maximum_impact_speed_x < (vy / 20).wrapping_abs()
            && vy >= gravity.wrapping_add(0x80000)
        {
            worm.body.high_impact_landing = 1;
            stop(&mut worm);
            worm.replace_runtime_state(S::LandingRecovery, ctx, id)?;
            let twang = (ctx.game_random() & 255) % 6;
            worm.play_worm_effect(ctx, id, 8 + twang.cast_signed());
            commit(ctx, id, worm)?;
            return Ok(true);
        }
        if total > 0x30000 && worm.body.impact_speech_cooldown_frames <= 0 {
            let draw = ctx.game_random();
            worm.say(
                ctx,
                id,
                worm.team_speech_line(35 + (draw & 255).cast_signed() % 6),
            );
            worm.body.impact_speech_cooldown_frames = 12;
        }
    }
    commit(ctx, id, worm)?;
    physics::confirm_default_collision(ctx, id, other, side)?;
    let mut worm = take_view(ctx, id)?;
    let vx = worm.entity.velocity_x.raw();
    if collision_impact(worm.state())
        && (side != CollisionApproachSide::Up
            || ctx
                .state
                .round_initialization
                .rules
                .extended
                .keep_control_after_bumping_head
                != 0)
    {
        let next = if vx.wrapping_abs() >= 0x50000
            && ctx
                .state
                .round_initialization
                .rules
                .extended
                .x_impact_loss_of_control_mode
                >= 0
        {
            S::UncontrolledFlight
        } else {
            S::Sliding
        };
        if next != worm.state() {
            worm.replace_runtime_state(next, ctx, id)?;
        }
    }
    let frame = ctx.state.frame.0.cast_signed();
    if frame.wrapping_sub(worm.body.facing_animation_frame) > 10
        && !matches!(worm.state(), S::Jumping | S::Parachute)
        && vx.wrapping_abs() > 26214
    {
        worm.body.facing_animation_frame = frame;
        worm.facing = vx.signum();
    }
    commit(ctx, id, worm)?;
    Ok(logic < 93 || layer(ctx, other) != 3)
}

pub(crate) fn confirm_collision_contact(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    other: TaskId,
    side: CollisionApproachSide,
) -> Result<bool, StepError> {
    let bounce = ctx
        .state
        .round_initialization
        .rules
        .extended
        .rubberworm_bounciness;
    if bounce == Fix16::ZERO {
        return landing(ctx, id, other, side);
    }
    let mut worm = take_view(ctx, id)?;
    let mode = ctx.state.round_initialization.rules.version.emulation;
    let early = ctx
        .state
        .round_initialization
        .rules
        .version
        .legacy_rubberworm_emulation;
    if matches!(
        worm.state(),
        S::Jumping | S::Parachute | S::PneumaticDrill | S::FirePunchStrike
    ) {
        worm.entity.restitution_x = Fix16::from_raw(0x9999);
        worm.entity.restitution_y = Fix16::ZERO;
        commit(ctx, id, worm)?;
        let came_to_rest = landing(ctx, id, other, side)?;
        let mut worm = take_view(ctx, id)?;
        worm.entity.restitution_x = bounce;
        worm.entity.restitution_y = bounce;
        commit(ctx, id, worm)?;
        return Ok(came_to_rest || (!early && mode < 35));
    }
    worm.entity.restitution_x = bounce;
    worm.entity.restitution_y = bounce;
    let logic = ctx.logic();
    if !(2..35).contains(&mode)
        && let Some(TaskData::Worm(hit)) = ctx.tasks.get(other)
        && let Some(collision_pairs) = ctx.state.rubberworm_collision_pair_history.as_mut()
    {
        let key = |w: &Worm| u16::from(w.team) * 16 + u16::from(w.slot);
        let (first, second) = (key(&worm), key(hit));
        let frame = ctx.state.frame.0;
        let size = if mode >= 35 && logic >= 59 {
            collision_pairs.len()
        } else {
            20
        };
        let active_collision_pairs = &mut collision_pairs[..size];
        if active_collision_pairs.contains(&(first, second, frame.wrapping_sub(1))) {
            let step = |speed| {
                if speed <= Fix16::ZERO {
                    -Fix16::ONE
                } else {
                    Fix16::ONE
                }
            };
            if side == CollisionApproachSide::Left
                || (side == CollisionApproachSide::Right && mode >= 35)
            {
                worm.entity.x += step(worm.entity.velocity_x);
            } else {
                worm.entity.y += step(worm.entity.velocity_y);
            }
            commit(ctx, id, worm)?;
            return Ok(true);
        }
        if let Some(pair) = active_collision_pairs
            .iter_mut()
            .find(|pair| pair.2 < frame.wrapping_sub(1))
        {
            *pair = (
                if early && side != CollisionApproachSide::Left {
                    0
                } else {
                    first
                },
                second,
                frame,
            );
        }
    }
    worm.local_sound_cue(
        ctx,
        id,
        111,
        Fix16::from_raw(sum_absolute_velocity(&worm) / 4),
        true,
    );
    commit(ctx, id, worm)?;
    physics::confirm_default_collision(ctx, id, other, side)
}

pub(crate) fn handle_rope_collision(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    other: TaskId,
) -> Result<(), StepError> {
    let worm = take_view(ctx, id)?;
    if matches!(layer(ctx, other), 11 | 12)
        && worm.body.crate_pickup_scan_pending != 0
        && super::collect_crates_at(ctx, id, i32::from(worm.team), i32::from(worm.slot))? != 0
    {
        return Ok(());
    }
    let logic = ctx.logic();
    let priority = if logic < 488 || (logic >= 489 && worm.body.controls_current_turn != 0) {
        3
    } else {
        0
    };
    worm.play_in_worm_voice_slot(
        ctx,
        id,
        crate::AudioClip::Effect(35),
        Fix16::from_raw(sum_absolute_velocity(&worm) / 16),
        priority,
    );
    physics::default_rope_collision(ctx, id, other)?;
    let worm = take_view(ctx, id)?;
    if worm.body.rope_horizontal_swing_input_active != 0
        && (ctx
            .state
            .round_initialization
            .rules
            .version
            .keep_high_speed_rope_thrust()
            || sum_absolute_velocity(&worm) < 0x100000)
    {
        physics::apply_mass_scaled_impulse(
            ctx,
            id,
            worm.entity.velocity_x.raw(),
            worm.entity.velocity_y.raw(),
            0,
        )?;
        if ctx
            .state
            .round_initialization
            .rules
            .extended
            .maximum_rope_speed
            != Fix16::ZERO
        {
            let mut worm = take_view(ctx, id)?;
            worm.body.rope_horizontal_swing_input_active = 0;
            commit(ctx, id, worm)?;
        }
    }
    Ok(())
}

pub(crate) fn push(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    dx: Fix16,
    dy: Fix16,
) -> Result<(), StepError> {
    let mut worm = take_view(ctx, id)?;
    if !matches!(
        worm.state(),
        S::JetPack | S::NinjaRope | S::Bungee | S::Parachute | S::Sliding | S::Frozen
    ) {
        worm.replace_runtime_state(S::Sliding, ctx, id)?;
    }
    worm.entity.velocity_x += dx;
    worm.entity.velocity_y += dy;
    commit(ctx, id, worm)
}

pub(crate) fn skimmed_water(ctx: &mut GameCtx<'_>, id: TaskId) -> Result<(), StepError> {
    let mut worm = take_view(ctx, id)?;
    match ctx
        .state
        .round_initialization
        .rules
        .extended
        .keep_control_after_skimming
    {
        0 if worm.state() != S::Frozen || ctx.logic() < 484 => {
            let next = if ctx.logic() >= 77 {
                S::UncontrolledSkimmingRoll
            } else {
                S::UncontrolledRoll
            };
            if worm.state() != next {
                worm.replace_runtime_state(next, ctx, id)?;
            }
        }
        1 if worm.state() == S::RopeRoll && worm.body.ninja_rope_projectile_flying == 0 => {
            worm.body.remaining_rope_swings = 0
        }
        _ => {}
    }
    if ctx
        .state
        .round_initialization
        .rules
        .base
        .checkpoint_kill_threshold
        < 20
    {
        ctx.state.transient.checkpoint_invalidation_hint = true;
    }
    commit(ctx, id, worm)
}

pub(crate) fn on_rope_terrain_contact_lost(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
) -> Result<(), StepError> {
    let mut worm = take_view(ctx, id)?;
    if worm.entity.rope_attached {
        worm.replace_runtime_state(S::RopeRoll, ctx, id)?;
    }
    commit(ctx, id, worm)
}
