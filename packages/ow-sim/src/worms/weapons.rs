// SPDX-License-Identifier: 0BSD
use super::{Worm, WormState, rope, runtime, sound, teleport};
use crate::{
    AudioAction, AudioClip, AudioCue, GameCtx, GameEvent, GameMessageCode, Message, SoundOrigin,
    StepError,
    tasks::TaskId,
    weapons::{
        ProjectileLaunchParameters, WeaponActivationType, WeaponDefinition,
        execute_weapon_activation,
    },
};
use ow_math::{Angle, cosine, sine};
use ow_types::{Fix16, WeaponCode};

fn weapon_definition(ctx: &GameCtx<'_>, weapon: i32) -> Option<WeaponDefinition> {
    if weapon == 0 {
        return None;
    }
    // The roof restriction is handled by team weapon availability.
    ctx.state.weapons.get(WeaponCode(weapon)).copied()
}

pub(super) fn held_by_worm(ctx: &GameCtx<'_>, worm: &Worm) -> Option<WeaponDefinition> {
    weapon_definition(ctx, worm.body.selected_weapon_id)
}

pub(super) fn anim(
    ctx: &GameCtx<'_>,
    worm: &mut Worm,
    sprite_code: usize,
    target: i32,
) -> Result<(), StepError> {
    if sprite_code == 0 {
        return Ok(());
    }
    worm.animation
        .queue_at(&ctx.state.round_game_resources, sprite_code, target)
        .map_err(|_| StepError::Fatal("missing worm weapon sprite"))
}

pub(super) fn crosshair_sprite(weapon: &WeaponDefinition) -> usize {
    let sprite = || {
        weapon
            .launch()
            .map_or(0, |launch| launch.primary_projectile().sprite())
    };
    match weapon.activation_type() {
        WeaponActivationType::Crosshair => match weapon.subtype() {
            1 => 564,
            2 => match sprite() {
                50 => 576,
                51 => 582,
                53 => 579,
                55 => 585,
                56 => 588,
                _ => 0,
            },
            3 => 525,
            4 => 570,
            5 => 543,
            6 => 558,
            7 => 531,
            8 => 534,
            9 => 528,
            10 => 516,
            11 => 685,
            12 => 688,
            _ => 0,
        },
        WeaponActivationType::Throw => match weapon.activation_options_word() {
            1 => 388,
            2 => match sprite() & 65535 {
                74 => 337,
                78 => 334,
                153 => 343,
                162 => 346,
                163 => 355,
                164 => 340,
                166 => 352,
                173 => 349,
                _ => 0,
            },
            _ => 0,
        },
        WeaponActivationType::AirStrike => 412,
        WeaponActivationType::Spacebar => match weapon.subtype() {
            1 | 3 | 4 => 409,
            2 => 519,
            5 | 19 | 21..=24 => 328,
            6 => 537,
            8 => 358,
            9 => 362,
            10 => 418,
            11 => 143,
            13 => 242,
            14 => 263,
            15 => 266,
            16 => 310,
            17 => 307,
            18 => 397,
            20 => 469,
            _ => 0,
        },
        WeaponActivationType::None => 0,
    }
}

pub(super) fn begin_weapon_aiming(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    weapon: &WeaponDefinition,
) -> Result<(), StepError> {
    let previous = worm.state();
    worm.replace_runtime_state(WormState::Aiming, ctx, id)?;
    worm.body.shot_power = 0;
    if previous == WormState::WeaponBurstDelay {
        return Ok(());
    }
    worm.animation.reset();
    worm.body.crosshair_motion_ramp = 0;
    let sprite_code = crosshair_sprite(weapon);
    if matches!(
        previous,
        WormState::Idle | WormState::PlacedAwaitingTurn | WormState::EmbeddedInTerrain
    ) {
        let draw = match sprite_code {
            143 => 304,
            242 => 448,
            263 => 391,
            266 => 394,
            516 => 494,
            519 => 430,
            525 => 436,
            528 => 439,
            531 => 442,
            534 => 445,
            537 => 482,
            543 => 491,
            558 => 500,
            564 => 488,
            570 => 503,
            576 => 313,
            579 => 316,
            582 => 319,
            585 => 322,
            588 => 325,
            685 => 691,
            688 => 694,
            _ => 0,
        };
        anim(ctx, worm, draw, 0)?;
        let a = worm.body.crosshair_angle;
        worm.body.crosshair_angle = match sprite_code {
            516 => a.clamp(16384, 49152),
            519 => a.clamp(32768, 55705),
            537 => rope::clamp_crosshair_angle(ctx, a),
            _ => a,
        };
    }
    if weapon.activation_type() == WeaponActivationType::Spacebar
        && matches!(weapon.subtype(), 4 | 11)
    {
        let (scale, lo, hi) = if weapon.subtype() == 4 {
            (4, i32::MIN, i32::MAX)
        } else if ctx.logic() < 56 {
            (6, 2, 4)
        } else {
            (8, 3, 5)
        };
        let n = (worm
            .body
            .crosshair_angle
            .wrapping_mul(scale)
            .wrapping_add(32768)
            >> 16)
            .clamp(lo, hi);
        worm.body.crosshair_angle = (n << 16) / scale;
    }
    worm.body.crosshair_visible = match (weapon.activation_type(), weapon.subtype()) {
        (WeaponActivationType::Crosshair, _) | (WeaponActivationType::Spacebar, 2 | 6 | 11) => 1,
        (WeaponActivationType::Spacebar, 4) => 2,
        _ => 0,
    };
    worm.body.crosshair_angle = quantize(worm.body.crosshair_angle);
    if weapon.id.0 == 3 {
        worm.body.crosshair_angle = worm.body.crosshair_angle.clamp(0, 0xfc00)
    }
    anim(
        ctx,
        worm,
        sprite_code,
        if worm.body.crosshair_visible == 1 {
            0x8000
        } else {
            0
        },
    )
}

fn power_sound(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &Worm,
    weapon: &WeaponDefinition,
    down: bool,
) {
    let sample = match weapon.subtype() {
        2 => {
            if down {
                125
            } else {
                72
            }
        }
        3 | 7 | 11 | 12 => {
            if down {
                126
            } else {
                74
            }
        }
        _ => return,
    };
    worm.action_sound(ctx, id, sample, false, Fix16::ONE);
}
fn begin_weapon_attack(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    weapon: &WeaponDefinition,
    placing: bool,
) -> Result<(), StepError> {
    worm.replace_runtime_state(
        if placing {
            WormState::WeaponBurstContinuation
        } else {
            WormState::Firing
        },
        ctx,
        id,
    )?;
    worm.body.anti_lock_aim_mode = ctx
        .state
        .round_initialization
        .rules
        .extended
        .anti_lock_aim_mode
        .cast_unsigned();
    worm.body.attack_delay_frames = 1;
    worm.body.burst_interval_ms = 0;
    let sprite_code = crosshair_sprite(weapon);
    if i32::try_from(sprite_code).ok() == Some(worm.animation.current[0]) {
        if worm.animation.current[2] == 0 {
            worm.animation.current[1] = worm.body.crosshair_angle;
        }
    } else {
        worm.animation.reset();
        anim(ctx, worm, sprite_code, worm.body.crosshair_angle)?;
    }
    match (weapon.activation_type(), weapon.subtype()) {
        (WeaponActivationType::Crosshair, subtype) => {
            if let Some(gun) = weapon.gun() {
                worm.body.burst_interval_ms = gun.reload_time.0;
            }
            if subtype == 5 {
                anim(ctx, worm, 546, worm.body.crosshair_angle)?;
                worm.body.attack_delay_frames = 20;
                worm.body.weapon_reload_sound_pending = 1;
            }
        }
        (WeaponActivationType::AirStrike, _) => {
            anim(ctx, worm, 415, 0)?;
            let incoming = ctx.game_random() & 0x10000 != 0;
            worm.queue_sound(
                ctx,
                id,
                worm.team_speech_line(if incoming { 24 } else { 42 }),
                if incoming { 5 } else { 3 },
            );
        }
        (WeaponActivationType::Spacebar, subtype) => {
            let replacement = match subtype {
                1 => 280,
                3 => 378,
                4 => 371,
                5 => 375,
                10 => 421,
                23 => 331,
                _ => 0,
            };
            if replacement != 0 {
                worm.animation.reset();
                anim(ctx, worm, replacement, 0)?;
            }
            if matches!(subtype, 4 | 5 | 23) {
                worm.body.crosshair_visible = 0;
            }
            if subtype == 9 {
                anim(ctx, worm, 365, 0)?;
            }
            match subtype {
                1 => worm.queue_sound(ctx, id, worm.team_speech_line(10), 3),
                3 => worm.queue_sound(ctx, id, worm.team_speech_line(15), 3),
                4 | 5 => worm.queue_sound(ctx, id, worm.team_speech_line(28), 3),
                10 if worm.entity.y.raw() <= -655360000 => {
                    ctx.emit(GameEvent::Audio(AudioCue::effect(
                        68,
                        3,
                        worm.target_sound_source(),
                    )));
                }
                10 => worm.queue_sound(ctx, id, AudioClip::Effect(68), 3),
                23 => worm.play_worm_effect(ctx, id, 26),
                _ => {}
            }
        }
        _ => {}
    }
    Ok(())
}

mod selection;
use selection::uses_herd_size_setting;
pub(super) use selection::{holster_weapon, post_status, receive_task_message, release_weapon};

mod aiming;
use aiming::quantize;
pub(super) use aiming::{
    aim_needs_point, beep_at_target, girder_placement_valid, mark_team_ready_for_turn,
    play_warning_beep, smooth_crosshair_motion, update_weapon_aim,
};

fn spacebar_input(ctx: &mut GameCtx<'_>, id: TaskId, worm: &mut Worm) -> Result<(), StepError> {
    use WormState::*;
    let state = worm.state();
    if matches!(state, PneumaticDrill | BlowTorch) {
        return worm.replace_runtime_state(Idle, ctx, id);
    }
    if state == RopeRoll {
        if worm.body.rope_use_registered != 0
            && worm.body.ninja_rope_projectile_flying == 0
            && worm.body.remaining_rope_swings != 0
        {
            rope::fire_ninja_rope(ctx, id, worm, false)?;
        }
        return Ok(());
    }
    if ctx.logic() >= 487 && ctx.state.turn.retreat_time_active != 0 {
        return Ok(());
    }
    match state {
        JumpPreparation | Jumping | Landing | Falling | EmbeddedInTerrain => {
            return rope::attack_while_airborne(ctx, id, worm);
        }
        JetPack | NinjaRope | Bungee | Parachute => {
            return rope::attack_while_suspended(ctx, id, worm);
        }
        ManualPlacementPending | Idle | Walking | Aiming | PlacedAwaitingTurn => {}
        _ => return Ok(()),
    }
    let direction = if ctx.logic() >= 29 && worm.body.facing_direction_locked == 0 {
        worm.body.right_arrow_pressed - worm.body.left_arrow_pressed
    } else {
        0
    };
    let weapon = held_by_worm(ctx, worm);
    if worm.body.worm_actions_enabled == 0
        || runtime::record(ctx, worm).weapon_action_in_progress != 0
        || weapon.is_none()
    {
        if direction != 0 && ctx.logic() < 48 {
            worm.facing = direction;
        }
        return Ok(());
    }
    let weapon = weapon.expect("the shot has a weapon");
    let (style, subtype) = (weapon.activation_type(), weapon.subtype());
    if style == WeaponActivationType::Spacebar && subtype == 6 {
        if direction != 0 {
            worm.facing = direction;
        }
        worm.body.shot_power = 0;
        worm.body.burst_shot_index = 1;
        worm.body.burst_shot_count = 1;
        mark_team_ready_for_turn(ctx);
        return rope::fire_ninja_rope(ctx, id, worm, true);
    }
    let mut requires_weapon_target = aim_needs_point(&weapon);
    let mut refused = false;
    if style == WeaponActivationType::Spacebar {
        match subtype {
            7 | 12 => refused = true,
            10 => {
                if ctx.logic() >= -1 && !teleport::pick_target(ctx, id, worm)? {
                    beep_at_target(ctx, worm);
                    refused = true;
                }
                requires_weapon_target = true;
            }
            17 if ctx.logic() < 33 || worm.body.placement_cursor_mask_index != 0 => {
                if ctx.logic() >= -1 && !girder_placement_valid(ctx, id, worm)? {
                    beep_at_target(ctx, worm);
                    refused = true;
                }
                requires_weapon_target = true;
            }
            _ => {}
        }
    }
    if !refused
        && requires_weapon_target
        && ctx.logic() >= 259
        && worm.body.target_direction_or_unset == 0
    {
        beep_at_target(ctx, worm);
        refused = true;
    }
    if direction != 0 && (!refused || ctx.logic() < 48) {
        worm.facing = direction;
    }
    if refused {
        return Ok(());
    }
    let placing = state == ManualPlacementPending && ctx.logic() >= 448;
    if state != Aiming && !placing {
        begin_weapon_aiming(ctx, id, worm, &weapon)?;
    }
    worm.body.shots_used += 1;
    if style != WeaponActivationType::AirStrike && weapon.id.0 != 36 {
        runtime::record_worm_camera_target(ctx, worm);
    }
    worm.body.shot_power = 0;
    worm.body.burst_shot_index = 1;
    worm.body.burst_shot_count = 1;
    mark_team_ready_for_turn(ctx);
    match style {
        WeaponActivationType::Crosshair if matches!(weapon.activation_options_word(), 1 | 2) => {
            worm.body.burst_shot_count = weapon.activation_parameter_word()
        }
        WeaponActivationType::Crosshair if weapon.activation_options_word() == 3 => {
            let shoot_trajectory = ctx.game_random() & 0x10000 != 0;
            worm.say(
                ctx,
                id,
                worm.team_speech_line(if shoot_trajectory { 14 } else { 52 }),
            );
            power_sound(ctx, id, worm, &weapon, false);
            let fixed = weapon
                .launch()
                .map_or(0, |launch| launch.fixed_launch_speed_percent());
            if fixed == 0 {
                return worm.replace_runtime_state(Charging, ctx, id);
            }
            worm.body.shot_power = fixed.wrapping_shl(16) / 100;
        }
        WeaponActivationType::Throw => {
            if subtype != 0 {
                worm.body.burst_shot_count = worm.body.herd_size_setting;
            }
            worm.body.shot_power = match weapon.activation_options_word() {
                1 | 3 => 3276,
                _ => {
                    weapon
                        .launch()
                        .map_or(0, |launch| launch.fixed_launch_speed_percent())
                        .wrapping_shl(16)
                        / 100
                }
            };
        }
        _ => {}
    }
    begin_weapon_attack(ctx, id, worm, &weapon, placing)
}

pub(super) fn report_used(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
) -> Result<(), StepError> {
    let body = &worm.body;
    let attack = crate::messages::WeaponAttack {
        team: i32::from(worm.team),
        slot: i32::from(worm.slot),
        shots: body.shots_used,
        limit: body.weapon_use_shot_limit,
        burst_index: body.burst_shot_index,
        burst_count: body.burst_shot_count,
        herd: i32::from(body.planned_herd_size != 0),
        weapon: body.selected_weapon_id,
    };
    crate::worms::runtime::with_committed(ctx, id, worm, |ctx| {
        ctx.round_manager(&mut attack.message(id))?;
        Ok(())
    })?;
    Ok(())
}

mod launch;
pub(super) use launch::{
    build_launch_parameters, fire, projectile_launch_parameters, projectile_origin,
};

fn attack_delay_elapsed(frames: &mut i32) -> bool {
    let ready = *frames == 0;
    *frames = frames.wrapping_sub(1);
    ready
}

pub(super) fn tick(ctx: &mut GameCtx<'_>, id: TaskId, worm: &mut Worm) -> Result<(), StepError> {
    use WormState::*;
    let state = worm.state();
    if state == Teleporting {
        return teleport::tick(ctx, id, worm);
    }
    if matches!(
        state,
        FirePunchStrike | Kamikaze | SuicideBomber | PneumaticDrill | BlowTorch | BattleAxe
    ) {
        return super::tools::tick(ctx, id, worm);
    }
    let Some(weapon) = held_by_worm(ctx, worm) else {
        return Ok(());
    };
    let [sprite_code, animation, ..] = worm.animation.current;
    let (style, subtype) = (weapon.activation_type(), weapon.subtype());
    match state {
        Charging => {
            let body = &mut worm.body;
            if body.shot_power_decreasing != 0 {
                body.shot_power = body.shot_power.wrapping_sub(873);
                if body.shot_power >= 0 {
                    return Ok(());
                }
                body.shot_power = 0;
            } else {
                body.shot_power = body.shot_power.wrapping_add(873);
                if body.shot_power < 65536 {
                    return Ok(());
                }
                body.shot_power = 65536;
                if ctx
                    .state
                    .round_initialization
                    .rules
                    .extended
                    .anti_lock_power_enabled
                    != 0
                {
                    body.shot_power_decreasing = 1;
                    power_sound(ctx, id, worm, &weapon, true);
                    return Ok(());
                }
            }
            begin_weapon_attack(ctx, id, worm, &weapon, false)?;
        }
        Firing | WeaponBurstContinuation => {
            if style == WeaponActivationType::Crosshair
                && worm.body.weapon_reload_sound_pending != 0
            {
                worm.queue_sound(ctx, id, AudioClip::Effect(81), 3);
                worm.body.weapon_reload_sound_pending = 0;
            }
            if style == WeaponActivationType::Crosshair && subtype == 5 && sprite_code == 546 {
                if !attack_delay_elapsed(&mut worm.body.attack_delay_frames) {
                    return Ok(());
                }
                anim(ctx, worm, 543, animation)?;
                worm.body.attack_delay_frames = 25;
            }
            if (style == WeaponActivationType::AirStrike
                || (style == WeaponActivationType::Spacebar
                    && matches!(subtype, 1 | 3 | 4 | 9 | 10 | 23)))
                && animation < 65536
            {
                return Ok(());
            }
            if style == WeaponActivationType::Spacebar && subtype == 4 && sprite_code == 371 {
                return anim(ctx, worm, 374, 0);
            }
            if style == WeaponActivationType::Spacebar
                && subtype == 10
                && ctx.logic() >= 175
                && !teleport::pick_target(ctx, id, worm)?
            {
                beep_at_target(ctx, worm);
                worm.body.shots_used -= 1;
                if state == WeaponBurstContinuation {
                    worm.replace_runtime_state(ManualPlacementPending, ctx, id)?;
                } else {
                    begin_weapon_aiming(ctx, id, worm, &weapon)?;
                }
                return Ok(());
            }
            if style == WeaponActivationType::Spacebar
                && subtype == 17
                && ctx.logic() >= 175
                && !(worm.body.placement_cursor_mask_index == 0 && ctx.logic() >= 350)
                && !girder_placement_valid(ctx, id, worm)?
            {
                beep_at_target(ctx, worm);
                worm.body.shots_used -= 1;
                return begin_weapon_aiming(ctx, id, worm, &weapon);
            }
            if !attack_delay_elapsed(&mut worm.body.attack_delay_frames) {
                return Ok(());
            }
            fire(ctx, id, worm, &weapon)?;
            begin_repetitions(ctx, worm);
            if matches!(worm.state(), Firing | WeaponBurstContinuation) {
                worm.replace_runtime_state(PostFireRecovery, ctx, id)?;
                recoil(ctx, worm, &weapon, animation)?;
            }
        }
        PostFireRecovery => {
            if style == WeaponActivationType::Spacebar
                && matches!(subtype, 1 | 3)
                && animation < 65536
            {
                return Ok(());
            }
            if !attack_delay_elapsed(&mut worm.body.attack_delay_frames) {
                return Ok(());
            }
            let repeats = worm.body.planned_herd_size != 0;
            worm.replace_runtime_state(if repeats { Idle } else { WeaponBurstDelay }, ctx, id)?;
            let more_shots_remain = worm.body.burst_shot_index != worm.body.burst_shot_count
                || worm.body.shots_used != worm.body.weapon_use_shot_limit;
            if !repeats
                && (style == WeaponActivationType::Crosshair && (subtype != 2 || more_shots_remain)
                    || style == WeaponActivationType::Throw && more_shots_remain)
            {
                let aim = crosshair_sprite(&weapon);
                if usize::try_from(sprite_code).ok() != Some(aim) {
                    anim(ctx, worm, aim, animation)?
                }
            }
            if worm.body.anti_lock_aim_mode.cast_signed() >= if repeats { 2 } else { 3 } {
                worm.body.anti_lock_aim_mode = 0;
                worm.body.crosshair_angle = match worm.body.crosshair_angle {
                    0x4000..=0x7fff => 0,
                    0x8000..=0xbfff => 0x10000,
                    _ => 0x8000,
                };
            }
        }
        WeaponBurstDelay => {
            if worm.body.burst_shot_index >= worm.body.burst_shot_count {
                if worm.body.worm_actions_enabled != 0
                    && worm.body.shots_used < worm.body.weapon_use_shot_limit
                {
                    begin_weapon_aiming(ctx, id, worm, &weapon)?;
                } else {
                    worm.replace_runtime_state(Idle, ctx, id)?;
                }
            } else {
                worm.body.burst_interval_ms = worm.body.burst_interval_ms.wrapping_sub(20);
                if worm.body.burst_interval_ms <= 0 {
                    worm.body.burst_shot_index += 1;
                    begin_weapon_attack(ctx, id, worm, &weapon, false)?;
                }
            }
        }
        _ => {}
    }
    Ok(())
}

mod repetition;
use repetition::recoil;
pub(super) use repetition::{begin_repetitions, update_repeating_weapon};
