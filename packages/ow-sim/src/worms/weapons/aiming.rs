// SPDX-License-Identifier: 0BSD
use super::*;
use crate::weapons::ProjectileBehaviour;

pub(super) fn quantize(angle: i32) -> i32 {
    (angle.wrapping_shl(7) >> 16) * 512
}

fn snap_aim(angle: i32, step_count: i32, allowed_indices: core::ops::RangeInclusive<i32>) -> i32 {
    let index = (angle.wrapping_mul(step_count).wrapping_add(0x8000) >> 16)
        .clamp(*allowed_indices.start(), *allowed_indices.end());
    (index << 16) / step_count
}
pub(in crate::worms) fn update_weapon_aim(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
) -> Result<(), StepError> {
    if worm.body.worm_actions_enabled == 0 {
        return Ok(());
    }
    let Some(weapon) = held_by_worm(ctx, worm) else {
        return Ok(());
    };
    let running = runtime::record(ctx, worm).weapon_action_in_progress != 0;
    if !worm.state().is_standing()
        && (!running
            || !matches!(
                (weapon.activation_type(), weapon.subtype()),
                (WeaponActivationType::Crosshair, _) | (WeaponActivationType::Spacebar, 11)
            ))
    {
        return Ok(());
    }
    if worm.state().is_standing() && running {
        return Ok(());
    }
    let (style, subtype) = (weapon.activation_type(), weapon.subtype());
    if !matches!(
        (style, subtype),
        (
            WeaponActivationType::Crosshair | WeaponActivationType::Throw,
            _
        ) | (WeaponActivationType::Spacebar, 2 | 4 | 6 | 11)
    ) {
        return Ok(());
    }
    if !running && worm.state() != WormState::Aiming {
        begin_weapon_aiming(ctx, id, worm, &weapon)?;
    }
    if style == WeaponActivationType::Throw {
        return Ok(());
    }
    let reversed = worm.body.circular_aim_input_reversed != 0;
    let delta = worm.body.up_arrow_pressed - worm.body.down_arrow_pressed;
    let delta = if reversed { -delta } else { delta };
    let angle = worm.body.crosshair_angle;
    let mut angle = match (style, subtype) {
        (WeaponActivationType::Crosshair, 10) => (angle + delta * 512).clamp(0x4000, 0xc000),
        (WeaponActivationType::Spacebar, 2) => (angle + delta * 512).clamp(0x8000, 55705),
        (WeaponActivationType::Spacebar, 6) => {
            rope::clamp_crosshair_angle(ctx, angle + delta * 512)
        }
        (WeaponActivationType::Spacebar, 4 | 11) => {
            let cooldown = if worm.body.up_arrow_pressed != 0 {
                &mut worm.body.aim_up_repeat_delay_frames
            } else {
                &mut worm.body.aim_down_repeat_delay_frames
            };
            let delta = if delta != 0 && *cooldown == 0 {
                *cooldown = 16;
                delta
            } else {
                0
            };
            if subtype == 4 {
                snap_aim(angle.wrapping_add(delta * 0x4000), 4, i32::MIN..=i32::MAX)
            } else if ctx.logic() >= 56 {
                snap_aim(angle.wrapping_add(delta * 0x2000), 8, 3..=5)
            } else {
                let step = match delta {
                    -1 => -10922,
                    1 => 13107,
                    _ => 0,
                };
                snap_aim(angle.wrapping_add(step), 6, 2..=4)
            }
        }
        _ => angle.wrapping_add(delta * 512),
    };
    angle = quantize(angle);
    if ctx.state.round_initialization.rules.extended.circular_aim != 0 {
        if !(0..=65536).contains(&angle) {
            let reflect_aim_angle = |value: i32| {
                if angle < 0 {
                    value.wrapping_neg()
                } else {
                    0x20000_i32.wrapping_sub(value)
                }
            };
            worm.body.displayed_crosshair_angle =
                reflect_aim_angle(worm.body.displayed_crosshair_angle);
            angle = reflect_aim_angle(angle);
            worm.body.circular_aim_input_reversed ^= 1;
            worm.facing = -worm.facing;
        }
    } else {
        angle = angle.clamp(0, 65536);
    }
    worm.body.crosshair_angle = if weapon.id.0 == 3 {
        angle.min(64512)
    } else {
        angle
    };
    Ok(())
}

pub(in crate::worms) fn smooth_crosshair_motion(ctx: &GameCtx<'_>, worm: &mut Worm) {
    if worm.body.crosshair_visible == 0 {
        return;
    }
    let Some(weapon) = held_by_worm(ctx, worm) else {
        return;
    };
    let angle = worm.body.crosshair_angle;
    let [sprite_code, frame, speed, ..] = worm.animation.current;
    let mix = |value, weight| (Fix16::from_raw(value) * Fix16::from_raw(weight)).raw();
    if weapon.id.0 != 18
        && speed == 0
        && frame != angle
        && usize::try_from(sprite_code).ok() == Some(crosshair_sprite(&weapon))
    {
        worm.animation.current[1] = if frame.wrapping_sub(angle).wrapping_abs() < 364 {
            angle
        } else {
            mix(angle, 0x4ccc).wrapping_add(mix(frame, 0xb333))
        };
    }
    worm.body.crosshair_motion_ramp =
        mix(worm.body.crosshair_motion_ramp, 0xcccc).wrapping_add(0x3333);
    worm.body.displayed_crosshair_angle =
        mix(worm.body.displayed_crosshair_angle, 0xcccc).wrapping_add(mix(angle, 0x3333));
}

pub(in crate::worms) fn mark_team_ready_for_turn(ctx: &mut GameCtx<'_>) {
    let sync = &mut ctx.state.transient.turn_checksum_checkpoint;
    sync.checksum_expected = false;
    sync.arm_pending = true
}
pub(in crate::worms) fn aim_needs_point(weapon: &WeaponDefinition) -> bool {
    match (weapon.activation_type(), weapon.activation_options_word()) {
        (WeaponActivationType::Crosshair, 3) | (WeaponActivationType::Throw, 2) => {
            weapon.launch().is_some_and(|launch| {
                launch.primary_projectile().behaviour() == ProjectileBehaviour::Homing
            })
        }
        (WeaponActivationType::AirStrike, _) => true,
        _ => false,
    }
}

pub(in crate::worms) fn girder_placement_valid(
    ctx: &GameCtx<'_>,
    id: TaskId,
    worm: &Worm,
) -> Result<bool, StepError> {
    let pixel = |raw: i32| {
        let [_, _, lo, hi] = raw.to_le_bytes();
        i32::from(i16::from_le_bytes([lo, hi]))
    };
    crate::physics::girder_placement_valid(
        ctx.state,
        ctx.tasks,
        id,
        worm.body.placement_cursor_mask_index,
        pixel(worm.body.target_pos_x),
        pixel(worm.body.target_pos_y),
    )
}

pub(in crate::worms) fn play_warning_beep(ctx: &mut GameCtx<'_>, source: SoundOrigin) {
    ctx.emit(GameEvent::Audio(AudioCue {
        action: AudioAction::Start,
        ..AudioCue::effect(120, 8, source)
    }));
}

pub(in crate::worms) fn beep_at_target(ctx: &mut GameCtx<'_>, worm: &Worm) {
    play_warning_beep(ctx, worm.target_sound_source());
}
