//! Firing in a jump and firing from an attached line have different
//! eligibility, target validation and power rules.
use super::{Worm, WormState, queue, rope, teleport, weapons};
use crate::{
    GameCtx, StepError,
    tasks::TaskId,
    weapons::{WeaponActivationType, WeaponDefinition},
};
use ow_types::Fix16;
type Result<T = ()> = core::result::Result<T, StepError>;
/// Point-target validation when firing from a jump or the rope, including the legacy Spacebar subtypes.
fn requires_valid_point_target(d: &WeaponDefinition) -> bool {
    weapons::aim_needs_point(d)
        || d.activation_type() == WeaponActivationType::Spacebar && matches!(d.subtype(), 10 | 17)
}
fn valid_target(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    w: &mut Worm,
    d: &WeaponDefinition,
) -> Result<bool> {
    let v = ctx.logic();
    let valid = if v >= 378
        && w.body.target_direction_or_unset == 0
        && (v < 385 || requires_valid_point_target(d))
    {
        false
    } else if d.activation_type() != WeaponActivationType::Spacebar {
        true
    } else {
        match d.subtype() {
            10 => teleport::pick_target(ctx, id, w)?,
            17 if v < 33 || w.body.placement_cursor_mask_index != 0 => {
                weapons::girder_placement_valid(ctx, id, w)?
            }
            _ => true,
        }
    };
    if !valid {
        weapons::beep_at_target(ctx, w)
    }
    Ok(valid)
}
fn begin_airborne_shot(w: &mut Worm) {
    w.body.shots_used = w.body.shots_used.wrapping_add(1);
    w.body.crosshair_visible = 0;
    w.body.burst_shot_index = 1;
    w.body.burst_shot_count = 1;
    w.body.shot_power = 0;
}
fn launch_from_worm_velocity(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    w: &mut Worm,
    d: &WeaponDefinition,
) -> Result {
    begin_airborne_shot(w);
    let (mut dx, mut dy) = (w.entity.velocity_x, w.entity.velocity_y);
    let power = ow_math::normalize(
        &mut dx,
        &mut dy,
        ctx.state.round_initialization.rules.version.logic,
    )
    .unwrap_or_default()
    .raw()
        / 24;
    w.body.shot_power = power;
    if power < 655 {
        dx = Fix16::ZERO;
        dy = Fix16::ONE
    }
    let offset = if matches!(d.subtype(), 3 | 7 | 11 | 12) {
        14
    } else {
        0
    };
    let position = |p: Fix16, dir: Fix16| p + Fix16::from_raw(dir.raw().wrapping_mul(offset));
    let speed = |dir: Fix16| Fix16::from_raw((Fix16::from_raw(power) * dir).raw().wrapping_mul(24));
    let launch_parameters = weapons::projectile_launch_parameters(
        ctx,
        w,
        [position(w.entity.x, dx), position(w.entity.y, dy)],
        [speed(dx), speed(dy)],
    );
    weapons::projectile_origin(ctx, id, w, d, launch_parameters)?;
    weapons::holster_weapon(ctx, id, w)
}
fn placed(ctx: &mut GameCtx<'_>, id: TaskId, w: &mut Worm, d: &WeaponDefinition) -> Result<bool> {
    let repeat = d.subtype() != 0;
    let enforce_herd_shot_limit = repeat
        && ctx
            .state
            .round_initialization
            .rules
            .extended
            .herd_doubling_glitch
            == 0;
    if enforce_herd_shot_limit
        && ctx.logic() >= 52
        && w.body.shots_used >= w.body.weapon_use_shot_limit
    {
        return Ok(false);
    }
    begin_airborne_shot(w);
    if enforce_herd_shot_limit && w.body.shots_used > w.body.weapon_use_shot_limit {
        return Ok(false);
    }
    if repeat {
        w.body.burst_shot_count = w.body.herd_size_setting
    }
    w.body.shot_power = match d.activation_options_word() {
        1 | 3 => 3276,
        2 => d
            .launch()
            .map_or(0, |l| l.fixed_launch_speed_percent().wrapping_shl(16) / 100),
        _ => 0,
    };
    weapons::fire(ctx, id, w, d)?;
    weapons::begin_repetitions(ctx, w);
    if w.body.burst_shot_count == 1 {
        weapons::holster_weapon(ctx, id, w)?
    }
    Ok(true)
}
fn at_current_position(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    w: &mut Worm,
    d: &WeaponDefinition,
) -> Result {
    begin_airborne_shot(w);
    if d.subtype() == 3 && w.state() == WormState::Jumping {
        w.animation.reset();
        queue(w, ctx, 384)?
    }
    match d.subtype() {
        10 => w.queue_sound(ctx, id, crate::AudioClip::Effect(68), 3),
        1 => w.queue_sound(ctx, id, w.team_speech_line(10), 3),
        3 => w.queue_sound(ctx, id, w.team_speech_line(15), 3),
        4 | 5 => w.queue_sound(ctx, id, w.team_speech_line(28), 3),
        _ => {}
    }
    let keep = matches!(d.subtype(), 13 | 14) && ctx.logic() >= 101;
    let before = w.state();
    weapons::fire(ctx, id, w, d)?;
    if !keep && before == w.state() && w.body.shots_used == w.body.weapon_use_shot_limit {
        weapons::holster_weapon(ctx, id, w)?
    }
    Ok(())
}
pub(super) fn open_held(ctx: &mut GameCtx<'_>, id: TaskId, w: &mut Worm) -> Result {
    if w.body.controls_current_turn != 0
        && w.body.worm_action_finished == 0
        && let Some(d) = weapons::held_by_worm(ctx, w)
        && d.activation_type() == WeaponActivationType::Spacebar
        && d.subtype() == 12
    {
        open(ctx, id, w, &d)?;
    }
    Ok(())
}
fn open(ctx: &mut GameCtx<'_>, id: TaskId, w: &mut Worm, d: &WeaponDefinition) -> Result {
    begin_airborne_shot(w);
    w.replace_runtime_state(WormState::Parachute, ctx, id)?;
    weapons::fire(ctx, id, w, d)?;
    weapons::holster_weapon(ctx, id, w)
}
fn use_air(ctx: &mut GameCtx<'_>, id: TaskId, w: &mut Worm, d: &WeaponDefinition) -> Result<bool> {
    if w.body.worm_actions_enabled == 0 {
        return Ok(false);
    }
    match (d.activation_type(), d.subtype()) {
        (WeaponActivationType::Throw, _) => {
            weapons::mark_team_ready_for_turn(ctx);
            return placed(ctx, id, w, d);
        }
        (WeaponActivationType::Spacebar, 6) => {
            if w.body.ninja_rope_projectile_flying != 0 {
                return Ok(true);
            }
            if ctx
                .state
                .round_initialization
                .rules
                .extended
                .rope_roll_drop_permissions
                != 0
                && ctx.logic() >= 49
            {
                w.body.rope_use_registered = 0
            }
            if w.body.rope_use_registered != 0 {
                return Ok(true);
            }
            if ctx
                .state
                .round_initialization
                .rules
                .extended
                .indian_rope_glitch
                == 0
            {
                w.body.crosshair_angle = rope::clamp_crosshair_angle(ctx, w.body.crosshair_angle)
            }
            w.body.ninja_rope_angle = if w.facing < 0 {
                0x20000i32.wrapping_sub(w.body.crosshair_angle)
            } else {
                w.body.crosshair_angle
            } / 2;
            weapons::mark_team_ready_for_turn(ctx);
            rope::fire_ninja_rope(ctx, id, w, false)?;
        }
        (WeaponActivationType::Spacebar, 12) => {
            weapons::mark_team_ready_for_turn(ctx);
            open(ctx, id, w, d)?
        }
        (WeaponActivationType::Spacebar, 1 | 3 | 4 | 8 | 19) => {
            weapons::mark_team_ready_for_turn(ctx);
            at_current_position(ctx, id, w, d)?
        }
        _ => return Ok(false),
    }
    Ok(true)
}
fn use_hanging(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    w: &mut Worm,
    d: &WeaponDefinition,
) -> Result<bool> {
    if w.body.worm_actions_enabled == 0 {
        return Ok(false);
    }
    match (d.activation_type(), d.subtype()) {
        (WeaponActivationType::Crosshair, _) if d.activation_options_word() == 3 => {
            weapons::mark_team_ready_for_turn(ctx);
            launch_from_worm_velocity(ctx, id, w, d)?
        }
        (WeaponActivationType::Throw, _) => {
            weapons::mark_team_ready_for_turn(ctx);
            return placed(ctx, id, w, d);
        }
        (WeaponActivationType::AirStrike, _) => {
            weapons::mark_team_ready_for_turn(ctx);
            begin_airborne_shot(w);
            weapons::fire(ctx, id, w, d)?;
            weapons::holster_weapon(ctx, id, w)?
        }
        (WeaponActivationType::Spacebar, 13..=15) if ctx.state.participants.batty_rope_mode < 2 => {
            return Ok(false);
        }
        (WeaponActivationType::Spacebar, 8 | 10 | 13..=17 | 19 | 21 | 22 | 24) => {
            weapons::mark_team_ready_for_turn(ctx);
            at_current_position(ctx, id, w, d)?
        }
        _ => return Ok(false),
    }
    Ok(true)
}
pub(super) fn attack_while_airborne(ctx: &mut GameCtx<'_>, id: TaskId, w: &mut Worm) -> Result {
    if let Some(d) = weapons::held_by_worm(ctx, w)
        && use_air(ctx, id, w, &d)?
    {
        return Ok(());
    }
    weapons::play_warning_beep(ctx, w.audio_origin(id));
    Ok(())
}
pub(super) fn attack_while_suspended(ctx: &mut GameCtx<'_>, id: TaskId, w: &mut Worm) -> Result {
    let v = ctx.logic();
    let Some(d) = weapons::held_by_worm(ctx, w) else {
        if !(2..462).contains(&v) {
            weapons::play_warning_beep(ctx, w.audio_origin(id))
        } else if v < 43 {
            ctx.state.random.round_end_result_code = 6
        }
        return Ok(());
    };
    if v >= 2 && !valid_target(ctx, id, w, &d)? {
        return Ok(());
    }
    if !use_hanging(ctx, id, w, &d)? {
        weapons::play_warning_beep(ctx, w.audio_origin(id))
    }
    Ok(())
}
pub(super) fn try_rope_roll_weapon_drop(ctx: &mut GameCtx<'_>, id: TaskId, w: &mut Worm) -> Result {
    let mode = ctx
        .state
        .round_initialization
        .rules
        .extended
        .rope_roll_drop_permissions;
    if mode == 0 {
        return Ok(());
    }
    let v = ctx.logic();
    if v >= 49 && w.body.ninja_rope_projectile_flying != 0 {
        weapons::play_warning_beep(ctx, w.audio_origin(id));
        return Ok(());
    }
    if let Some(d) = weapons::held_by_worm(ctx, w) {
        if v >= 385 && !valid_target(ctx, id, w, &d)? {
            return Ok(());
        }
        if use_hanging(ctx, id, w, &d)? {
            return Ok(());
        }
        if mode >= 2 && use_air(ctx, id, w, &d)? {
            if (41..85).contains(&v) {
                w.body.rope_use_registered = 0
            }
            return Ok(());
        }
    } else if (385..462).contains(&v) {
        ctx.state.random.round_end_result_code = 6;
        return Ok(());
    }
    weapons::play_warning_beep(ctx, w.audio_origin(id));
    Ok(())
}
