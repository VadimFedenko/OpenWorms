// SPDX-License-Identifier: 0BSD
//! Ninja Rope controls and movement. See the [rope article](https://worms2d.info/index.php?oldid=35848)
//! for player-facing techniques and the historical rope glitches.
pub(super) use super::flight::{attack_while_airborne, attack_while_suspended};
use super::{Worm, WormState, low_i32, queue, runtime, weapons};
use crate::{
    AudioClip, AudioCue, GameCtx, GameEvent, SoundOrigin, StepError, physics, tasks::TaskId,
};
use ow_math::{Angle, cosine, sine};
use ow_types::{Fix16, WeaponCode};

fn options(ctx: &GameCtx<'_>, weapon: i32) -> i32 {
    ctx.state
        .weapons
        .get(WeaponCode(weapon))
        .map_or(0, |weapon| weapon.activation_options_word())
}

pub(super) fn clamp_crosshair_angle(ctx: &GameCtx<'_>, aim: i32) -> i32 {
    let low = match (options(ctx, 37) >> 16) & 255 {
        0 => 13107,
        1 => 32768,
        _ => 49152,
    };
    aim.clamp(low, 65536)
}

pub(super) fn fire_ninja_rope(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    use_aim: bool,
) -> Result<(), StepError> {
    let rope_settings_word = options(ctx, 37);
    if !ctx
        .state
        .transient
        .turn_checksum_checkpoint
        .checksum_expected
    {
        ctx.state.transient.turn_checksum_checkpoint.arm_pending = true;
    }
    if worm.body.rope_use_registered == 0 {
        let swing_limit_setting = i32::from(rope_settings_word.to_le_bytes()[0].cast_signed());
        worm.body.remaining_rope_swings = if swing_limit_setting >= 0 {
            swing_limit_setting + 1
        } else {
            swing_limit_setting
        };
    }
    worm.body.maximum_ninja_rope_length_px =
        21 * i32::from(rope_settings_word.to_le_bytes()[1]) / 5;
    worm.body.rope_tip_travel_px = 0;
    worm.body.rope_tip_travel_fixed = 0;
    worm.body.ninja_rope_projectile_flying = 1;
    worm.body.ninja_rope_angle = if use_aim {
        if ctx
            .state
            .round_initialization
            .rules
            .extended
            .indian_rope_glitch
            == 0
        {
            worm.body.crosshair_angle = clamp_crosshair_angle(ctx, worm.body.crosshair_angle);
        }
        worm.replace_runtime_state(WormState::NinjaRopeFiring, ctx, id)?;
        worm.animation.reset();
        worm.animation
            .queue_at(
                &ctx.state.round_game_resources,
                540,
                worm.body.crosshair_angle,
            )
            .map_err(|_| StepError::Fatal("missing worm rope sprite"))?;
        worm.body.crosshair_visible = 0;
        if worm.facing < 0 {
            (0x20000_i32.wrapping_sub(worm.body.crosshair_angle)) / 2
        } else {
            worm.body.crosshair_angle / 2
        }
    } else {
        worm.body.ninja_rope_angle
    };
    worm.queue_sound(ctx, id, AudioClip::Effect(86), 3);
    Ok(())
}

pub(super) fn fly(ctx: &mut GameCtx<'_>, id: TaskId, worm: &mut Worm) -> Result<(), StepError> {
    use WormState::*;
    if worm.body.ninja_rope_projectile_flying == 0 {
        return Ok(());
    }
    let logic = ctx.logic();
    let keep_rope_projectile = match worm.state() {
        NinjaRopeFiring | RopeRoll | JumpPreparation | Jumping | Landing | Falling => true,
        EmbeddedInTerrain if logic >= 484 => true,
        Idle | PlacedAwaitingTurn if logic >= 151 => true,
        state if worm.body.controls_current_turn != 0 && worm.body.worm_action_finished == 0 => {
            if logic < 77 {
                worm.entity.velocity_y.raw().wrapping_abs() < 0x80000
            } else {
                state == UncontrolledSkimmingRoll
            }
        }
        _ => false,
    };
    if !keep_rope_projectile {
        worm.body.ninja_rope_projectile_flying = 0;
        return Ok(());
    }
    worm.body.rope_tip_travel_fixed = worm.body.rope_tip_travel_fixed.wrapping_add(0x140000);
    let reach = worm.body.rope_tip_travel_fixed >> 16;
    worm.body.rope_tip_travel_px = reach;
    if reach >= worm.body.maximum_ninja_rope_length_px {
        worm.body.ninja_rope_projectile_flying = 0;
        return Ok(());
    }
    let angle = Angle::from_wrapping_units(worm.body.ninja_rope_angle);
    let (dx, dy) = (sine(angle).raw(), cosine(angle).raw());
    let (x, y) = (worm.entity.x.raw(), worm.entity.y.raw());
    let mask = if logic < 107 { !65535 } else { -1 };
    let anchor_hit_distance_pixels =
        physics::first_solid_terrain_ray_step(ctx.state, x & mask, y & mask, dx, dy, reach);
    if anchor_hit_distance_pixels < 0 {
        return Ok(());
    }
    let (rope_anchor_pos_x, rope_anchor_pos_y) = (
        x.wrapping_add(anchor_hit_distance_pixels.wrapping_mul(dx)),
        y.wrapping_add(anchor_hit_distance_pixels.wrapping_mul(dy)),
    );
    worm.body.ninja_rope_projectile_flying = 0;
    ctx.emit(GameEvent::Audio(AudioCue::effect(
        87,
        3,
        SoundOrigin::Point(
            Fix16::from_raw(rope_anchor_pos_x),
            Fix16::from_raw(rope_anchor_pos_y),
        ),
    )));
    let attachment = if logic < 35 {
        runtime::with_committed(ctx, id, worm, |ctx| {
            let fits = physics::try_attach_rope_nearby(
                ctx.state,
                ctx.tasks,
                id,
                rope_anchor_pos_x,
                rope_anchor_pos_y,
            )?;
            Ok(fits)
        })?
    } else if anchor_hit_distance_pixels < 10 {
        false
    } else {
        physics::attach_rope_or_bungee(
            ctx.state,
            &mut worm.entity,
            rope_anchor_pos_x,
            rope_anchor_pos_y,
            anchor_hit_distance_pixels << 16,
            worm.body.ninja_rope_angle.wrapping_neg(),
        )?
    };
    if !attachment {
        return Ok(());
    }
    let record = runtime::record_mut(ctx.state, worm);
    // Big Billy's circus award counts successful rope launches, including repeat swings.
    // See [Statistics](https://worms2d.info/index.php?oldid=32989#Big_Billy.27s_circus_award).
    const ROPE_USE_STAT_INDEX: usize = 0;
    record.weapon_category_use_counts[ROPE_USE_STAT_INDEX] =
        record.weapon_category_use_counts[ROPE_USE_STAT_INDEX].wrapping_add(1);
    record.weapon_action_in_progress = 0;
    if worm.body.remaining_rope_swings > 0 {
        worm.body.remaining_rope_swings -= 1;
    }
    worm.replace_runtime_state(NinjaRope, ctx, id)?;
    worm.animation.reset();
    queue(worm, ctx, 147)?;
    if options(ctx, 37).to_le_bytes()[0].cast_signed() > 0 {
        let left = worm.body.remaining_rope_swings;
        crate::round_manager::lines::say(
            ctx,
            17 + i32::from(worm.team_colour_index),
            left <= 1 || !ctx.state.participants.legacy_plural_status_line_variant,
            0,
            left,
        );
    }
    if worm.body.rope_use_registered == 0 {
        worm.body.shots_used += 1;
        weapons::report_used(ctx, id, worm)?;
        weapons::holster_weapon(ctx, id, worm)?;
    }
    worm.body.rope_use_registered = 1;
    Ok(())
}

fn set_rope_length(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    value: i32,
) -> Result<bool, StepError> {
    let result = crate::worms::runtime::with_committed(ctx, id, worm, |ctx| {
        let result = physics::try_set_rope_length(ctx.state, ctx.tasks, id, value)?;
        Ok(result)
    })?;
    Ok(result)
}

fn apply_impulse(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    dx: i32,
    dy: i32,
) -> Result<(), StepError> {
    crate::worms::runtime::with_committed(ctx, id, worm, |ctx| {
        physics::apply_mass_scaled_impulse(ctx, id, dx, dy, 0)?;
        Ok(())
    })?;
    Ok(())
}

fn gravity(ctx: &GameCtx<'_>) -> i32 {
    ctx.state.gravity.raw()
}

pub(super) fn input(ctx: &mut GameCtx<'_>, id: TaskId, worm: &mut Worm) -> Result<(), StepError> {
    let direction = worm
        .body
        .right_arrow_pressed
        .wrapping_sub(worm.body.left_arrow_pressed);
    let vertical = worm
        .body
        .down_arrow_pressed
        .wrapping_sub(worm.body.up_arrow_pressed);
    match worm.state() {
        WormState::NinjaRope => {
            worm.body.rope_horizontal_swing_input_active = i32::from(direction != 0);
            if direction != 0 {
                apply_impulse(ctx, id, worm, direction.wrapping_mul(6553), 6553)?;
            }
            let length = worm.entity.rope_length;
            if vertical < 0
                || (vertical > 0 && length < worm.body.maximum_ninja_rope_length_px << 16)
            {
                set_rope_length(ctx, id, worm, length.wrapping_add(vertical * 0x40000))?;
            }
        }
        WormState::Bungee => {
            worm.body.rope_horizontal_swing_input_active = i32::from(direction != 0);
            if direction != 0 {
                apply_impulse(ctx, id, worm, direction.wrapping_mul(3276), 0)?;
            }
            worm.body.bungee_length_velocity = worm
                .body
                .bungee_length_velocity
                .wrapping_add(vertical.wrapping_mul(3276));
        }
        WormState::JetPack => {
            let force = gravity(ctx).wrapping_mul(5) / 3;
            if direction != 0 {
                worm.facing = direction;
                worm.body.jetpack_horizontal_throttle = worm
                    .body
                    .jetpack_horizontal_throttle
                    .wrapping_add(19660)
                    .clamp(0, 65536);
            }
            if vertical < 0 {
                worm.body.jetpack_vertical_throttle = worm
                    .body
                    .jetpack_vertical_throttle
                    .wrapping_add(19660)
                    .clamp(0, 65536);
            }
            apply_impulse(
                ctx,
                id,
                worm,
                direction * (force / 2),
                if vertical < 0 {
                    force.wrapping_neg()
                } else {
                    0
                },
            )?;
            let limit = ctx
                .state
                .round_initialization
                .rules
                .extended
                .maximum_jetpack_speed;
            if limit > Fix16::ZERO {
                worm.entity.velocity_x = worm.entity.velocity_x.clamp(-limit, limit);
                worm.entity.velocity_y = worm.entity.velocity_y.clamp(-limit, limit);
            }
        }
        WormState::Parachute => {
            let force = gravity(ctx) / 2;
            apply_impulse(ctx, id, worm, direction * force, vertical * force)?;
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn tick(ctx: &mut GameCtx<'_>, id: TaskId, worm: &mut Worm) -> Result<(), StepError> {
    let facing_relative_rope_angle = worm
        .facing
        .wrapping_mul(worm.entity.orientation_angle_raw.cast_signed());
    let length = worm.entity.rope_length;
    match worm.state() {
        WormState::NinjaRopeFiring if worm.body.ninja_rope_projectile_flying == 0 => {
            if worm.body.selected_weapon_id != 0
                && let Some(w) = ctx
                    .state
                    .weapons
                    .get(WeaponCode(worm.body.selected_weapon_id))
                    .copied()
            {
                weapons::begin_weapon_aiming(ctx, id, worm, &w)?;
            } else {
                worm.replace_runtime_state(WormState::Idle, ctx, id)?
            }
        }
        WormState::NinjaRope => {
            if worm.animation.current[2] == 0 {
                worm.animation.current[1] =
                    (facing_relative_rope_angle.wrapping_neg() & 65535) - 0xbe00;
            }
            worm.entity.rope_damping_angle_threshold = 15073;
        }
        WormState::Bungee => {
            if worm.animation.current[2] == 0 {
                worm.animation.current[1] = (facing_relative_rope_angle & 65535) + 34304;
            }
            worm.body.bungee_length_velocity = worm
                .body
                .bungee_length_velocity
                .wrapping_add(worm.body.bungee_unstretched_length.wrapping_sub(length) / 300)
                .clamp(-0x40000, 0x40000);
            let requested = length.wrapping_add(worm.body.bungee_length_velocity);
            if !set_rope_length(ctx, id, worm, requested)? {
                worm.body.bungee_length_velocity =
                    worm.body.bungee_length_velocity.wrapping_mul(-3) / 5;
            }
            worm.body.bungee_length_velocity =
                low_i32((i64::from(worm.body.bungee_length_velocity) * 65208) >> 16);
        }
        WormState::JetPack => {
            let body = &mut worm.body;
            body.jetpack_target_tilt = if worm.facing >= 0 { 0x38000 } else { -0x38000 };
            body.jetpack_tilt +=
                (body.jetpack_target_tilt - body.jetpack_tilt).clamp(-65536, 65536);
            let tilt = (body.jetpack_tilt.wrapping_abs().saturating_sub(32768) >> 16).max(0);
            worm.animation.reset();
            queue(
                worm,
                ctx,
                usize::try_from(170 - tilt)
                    .map_err(|_| StepError::Fatal("invalid jetpack tilt"))?,
            )?;
            let body = &mut worm.body;
            if body.retreat_time_active == 0 {
                let fuel_cost = body
                    .jetpack_horizontal_throttle
                    .wrapping_add(body.jetpack_vertical_throttle)
                    / 10;
                if options(ctx, 62) & 255 == 0 {
                    body.jetpack_fuel_counter = body.jetpack_fuel_counter.wrapping_add(fuel_cost);
                } else if body.jetpack_fuel_counter != 0 {
                    body.jetpack_fuel_counter = body.jetpack_fuel_counter.wrapping_sub(fuel_cost);
                    if body.jetpack_fuel_counter <= 0 {
                        body.jetpack_fuel_counter = 0;
                        worm.replace_runtime_state(WormState::Idle, ctx, id)?;
                    }
                }
            }
            worm.body.jetpack_horizontal_throttle =
                (worm.body.jetpack_horizontal_throttle - 6553).max(0);
            worm.body.jetpack_vertical_throttle =
                (worm.body.jetpack_vertical_throttle - 6553).max(0);
        }
        _ => {}
    }
    if matches!(worm.state(), WormState::NinjaRope | WormState::Bungee)
        && ctx.state.participants.batty_rope_mode == 0
        && (worm.body.controls_current_turn == 0 || worm.body.worm_action_finished != 0)
    {
        worm.replace_runtime_state(WormState::Idle, ctx, id)?;
    }
    Ok(())
}

pub(super) fn start_jet_pack(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
) -> Result<(), StepError> {
    worm.replace_runtime_state(WormState::JetPack, ctx, id)?;
    worm.body.jetpack_target_tilt = if worm.facing >= 0 { 0x38000 } else { -0x38000 };
    worm.body.jetpack_tilt = worm.body.jetpack_target_tilt;
    worm.body.jetpack_horizontal_throttle = 0;
    worm.body.jetpack_vertical_throttle = 0;
    worm.body.jetpack_unknown_word_0x234 = 0;
    worm.body.jetpack_unknown_word_0x238 = 0;
    worm.body.jetpack_fuel_counter = (options(ctx, 62) & 255) << 16;
    Ok(())
}

pub(super) fn bungee_from_ledge(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
) -> Result<(), StepError> {
    let Some(def) = weapons::held_by_worm(ctx, worm) else {
        return Ok(());
    };
    if def.activation_type() != crate::weapons::WeaponActivationType::Spacebar
        || def.subtype() != 7
        || worm.body.controls_current_turn == 0
        || worm.body.worm_action_finished != 0
    {
        return Ok(());
    }
    let Some(distance) = release_distance(gravity(ctx), worm.entity.velocity_y.raw()) else {
        return Ok(());
    };
    let (x, y) = (worm.entity.x, worm.entity.y);
    let water = Fix16::from_pixels(ctx.state.water_surface_y_px);
    let mut probe_y = y + Fix16::from_pixels(6);
    let control = ctx.state.participants.batty_rope_mode;
    let layers =
        0x20406 | if control >= 3 { 0x20 } else { 0 } | if control >= 8 { 0x10 } else { 0 };
    while probe_y < water
        && physics::query_first_collision(
            ctx.state,
            ctx.tasks,
            id,
            x,
            probe_y,
            worm.entity.collision_shape_id,
            layers,
        )
        .is_none()
    {
        probe_y += Fix16::from_pixels(6);
    }
    if probe_y >= water {
        probe_y = water;
    } else {
        for _ in 0..5 {
            probe_y -= Fix16::ONE;
            if physics::query_first_collision(
                ctx.state,
                ctx.tasks,
                id,
                x,
                probe_y,
                worm.entity.collision_shape_id,
                layers,
            )
            .is_none()
            {
                break;
            }
        }
    }
    let drop = (probe_y - y).raw();
    if drop < distance.wrapping_sub(0x60000) {
        return Ok(());
    }
    let rest = if ctx.logic() >= 71 {
        low_i32((i64::from(drop) * 0xe000) >> 16)
    } else {
        drop.wrapping_mul(7) / 8
    };
    worm.body.bungee_unstretched_length = rest.wrapping_sub(0x320000);
    worm.body.burst_shot_index = 1;
    worm.body.burst_shot_count = 1;
    let layers = worm.entity.collision_layer_mask;
    if ctx.logic() >= 114 {
        worm.entity.collision_layer_mask = 2;
    }
    let moved = crate::worms::runtime::with_committed(ctx, id, worm, |ctx| {
        let moved = physics::relocate_to(ctx.state, ctx.tasks, id, x, y + Fix16::from_pixels(12));
        Ok(moved)
    })?;
    worm.entity.collision_layer_mask = layers;
    if !moved {
        return Ok(());
    }
    physics::attach_rope_or_bungee(
        ctx.state,
        &mut worm.entity,
        x.raw(),
        y.raw(),
        0xc0000,
        0x8000,
    )?;
    worm.replace_runtime_state(WormState::Bungee, ctx, id)?;
    worm.animation.reset();
    queue(worm, ctx, 0x1000092)?;
    worm.entity.rope_damping_angle_threshold = 30146;
    if ctx.logic() >= 168 {
        ctx.state.delay_turn_resolution(12);
    }
    worm.body.shots_used += 1;
    worm.queue_sound(ctx, id, worm.team_speech_line(5), 3);
    weapons::fire(ctx, id, worm, &def)?;
    weapons::holster_weapon(ctx, id, worm)
}

// Advance to the first qualifying speed, including the wrap at i32::MIN
// under reversed gravity. Sum each monotone run as an arithmetic series.
fn release_distance(gravity: i32, initial: i32) -> Option<i32> {
    let limit = 0x80000i32.wrapping_sub(gravity);
    let mut velocity = initial.wrapping_add(gravity);
    let mut distance = initial;
    if velocity >= limit {
        return Some(distance);
    }
    if gravity == 0 {
        return None;
    }
    let mut remaining = (1i64 << (32 - gravity.trailing_zeros())) - 1;
    let g = i64::from(gravity);
    while remaining > 0 {
        let v = i64::from(velocity);
        let n = if g > 0 {
            (i64::from(limit) - v + g - 1) / g
        } else {
            (v - i64::from(i32::MIN)) / (-g) + 1
        };
        if n > remaining {
            return None;
        }
        let delta = i128::from(n) * (2 * i128::from(v) + i128::from(n - 1) * i128::from(g)) / 2;
        distance = distance.wrapping_add(low_i32(i64::from_le_bytes(
            delta.to_le_bytes()[..8].try_into().unwrap(),
        )));
        velocity = low_i32(v + n * g);
        if velocity >= limit {
            return Some(distance);
        }
        remaining -= n;
    }
    None
}
