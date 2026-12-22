// SPDX-License-Identifier: 0BSD
use super::*;

pub(super) fn recoil(
    ctx: &GameCtx<'_>,
    worm: &mut Worm,
    weapon: &WeaponDefinition,
    frame: i32,
) -> Result<(), StepError> {
    let (sprite_code, value, delay, reset) = match (weapon.activation_type(), weapon.subtype()) {
        (WeaponActivationType::Crosshair, 1) => (567, frame, 2, false),
        (WeaponActivationType::Crosshair, 2) => (591, frame, 5, ctx.logic() >= 189),
        (WeaponActivationType::Crosshair, 4) => (573, frame, 0, false),
        (WeaponActivationType::Crosshair, 5) => (549, frame, 10, false),
        (WeaponActivationType::Crosshair, 6) => (561, frame, 2, false),
        (WeaponActivationType::Throw, _) => (591, 32768, 5, true),
        (WeaponActivationType::Spacebar, 1) => (284, 0, 0, false),
        (WeaponActivationType::Spacebar, 2) => (522, frame, 25, false),
        (WeaponActivationType::Spacebar, 3) => (381, 0, 0, false),
        _ => (0, 0, 0, false),
    };
    if reset {
        worm.animation.reset()
    }
    worm.body.attack_delay_frames = delay;
    anim(ctx, worm, sprite_code, value)
}

pub(in crate::worms) fn begin_repetitions(ctx: &mut GameCtx<'_>, worm: &mut Worm) {
    if !held_by_worm(ctx, worm).is_some_and(|weapon| uses_herd_size_setting(&weapon)) {
        return;
    }
    worm.body.planned_herd_size = worm.body.herd_size_setting;
    worm.body.next_herd_member_index = 2;
    worm.body.time_until_next_herd_release_ms = 500;
    worm.body.recorded_herd_weapon_id = worm.body.selected_weapon_id;
    if ctx.logic() >= 21 {
        runtime::record_mut(ctx.state, worm).weapon_action_in_progress = 1;
    }
}
pub(in crate::worms) fn update_repeating_weapon(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
) -> Result<(), StepError> {
    if worm.body.planned_herd_size == 0 {
        return Ok(());
    }
    worm.body.time_until_next_herd_release_ms =
        worm.body.time_until_next_herd_release_ms.wrapping_sub(20);
    if worm.body.time_until_next_herd_release_ms > 0 {
        return Ok(());
    }
    worm.body.time_until_next_herd_release_ms = 500;
    if worm.body.next_herd_member_index > worm.body.planned_herd_size {
        worm.body.next_herd_member_index = 0;
        worm.body.planned_herd_size = 0;
        return holster_weapon(ctx, id, worm);
    }
    worm.body.burst_shot_count = worm.body.planned_herd_size;
    worm.body.burst_shot_index = worm.body.next_herd_member_index;
    worm.body.shot_power = 0;
    let Some(weapon) = held_by_worm(ctx, worm) else {
        if ctx.logic() < 42 {
            ctx.state.random.round_end_result_code = 6;
        } else if ctx.logic() >= 130 {
            worm.body.next_herd_member_index += 1;
        }
        return Ok(());
    };
    if weapon.activation_type() == WeaponActivationType::Throw {
        worm.body.shot_power = match weapon.activation_options_word() {
            1 => 3276,
            2 => {
                weapon
                    .launch()
                    .map_or(0, |launch| launch.fixed_launch_speed_percent())
                    .wrapping_shl(16)
                    / 100
            }
            _ => 0,
        };
    }
    fire(ctx, id, worm, &weapon)?;
    worm.body.next_herd_member_index += 1;
    Ok(())
}
