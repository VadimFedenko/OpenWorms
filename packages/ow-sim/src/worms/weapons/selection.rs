// SPDX-License-Identifier: 0BSD
use super::*;

pub(in crate::worms) fn holster_weapon(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
) -> Result<(), StepError> {
    let weapon = worm.body.selected_weapon_id;
    worm.body.selected_weapon_id = 0;
    worm.body.shots_used = 0;
    worm.body.weapon_use_shot_limit = 0;
    worm.body.planned_herd_size = 0;
    runtime::commit(ctx, id, worm.clone())?;
    ctx.round_manager(
        &mut crate::messages::Holster {
            team: i32::from(worm.team),
            slot: i32::from(worm.slot),
            weapon,
        }
        .message(id),
    )?;
    *worm = runtime::take_view(ctx, id)?;
    Ok(())
}

pub(in crate::worms) fn release_weapon(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
) -> Result<(), StepError> {
    if worm.body.selected_weapon_id == 0 {
        return Ok(());
    }
    if worm.state() == WormState::Aiming || worm.state().retains_equipped_weapon() {
        worm.replace_runtime_state(WormState::Idle, ctx, id)?;
        crate::worms::runtime::synchronize(ctx, id, worm)?;
    }
    worm.body.selected_weapon_id = 0;
    worm.body.crosshair_visible = 0;
    worm.body.shots_used = 0;
    worm.body.weapon_use_shot_limit = 0;
    if ctx.logic() >= 101 {
        worm.body.planned_herd_size = 0;
    }
    Ok(())
}
/// Mad Cows use the Throw subtype to select herd size. See <https://worms2d.info/index.php?oldid=36339>.
pub(super) fn uses_herd_size_setting(weapon: &WeaponDefinition) -> bool {
    weapon.activation_type() == WeaponActivationType::Throw && weapon.subtype() != 0
}

pub(in crate::worms) fn post_status(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &Worm,
) -> Result<(), StepError> {
    let traits = held_by_worm(ctx, worm)
        .map_or_else(crate::team::WeaponBehaviourFlags::default, |weapon| {
            crate::team::WeaponBehaviourFlags::new(&weapon)
        });
    let shown = i32::from(traits.display_weapon_fuse)
        | (i32::from(traits.display_grenade_bounce) << 1)
        | (i32::from(traits.displays_herd_size) << 2);
    let fuse =
        i32::from(worm.body.selected_fuse_seconds_minus_one.to_le_bytes()[0].wrapping_add(1));
    let words = [
        i32::from(worm.team),
        1,
        1,
        0,
        23,
        4,
        worm.body.selected_weapon_id,
        0,
        worm.body.selected_weapon_usable_ammo,
        0,
        shown,
        fuse,
        i32::from(worm.body.grenade_bounce_setting != 0),
        worm.body.herd_size_setting,
    ];
    let mut message = Message::new(id, GameMessageCode::HUD_STATUS_MESSAGE, &words);
    message.size = 1032;
    ctx.round_manager(&mut message)
}
fn select(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    kind: i32,
    announce_selection: bool,
) -> Result<(), StepError> {
    if worm.body.ninja_rope_projectile_flying != 0
        && (ctx.logic() < 26 || (ctx.logic() >= 28 && worm.body.rope_use_registered == 0))
    {
        return Ok(());
    }
    if runtime::record(ctx, worm).weapon_action_in_progress != 0
        || worm.body.shots_used > 0
        || worm.body.worm_action_finished != 0
    {
        return Ok(());
    }
    let Some(weapon) = weapon_definition(ctx, kind) else {
        if kind == 0 {
            worm.body.selected_weapon_id = 0;
        }
        return Ok(());
    };
    worm.body.selected_weapon_id = kind;
    worm.body.selected_weapon_usable_ammo =
        ctx.state.usable_weapon_ammo(i32::from(worm.team), kind);
    worm.body.crosshair_visible = 0;
    if uses_herd_size_setting(&weapon) && worm.body.selected_weapon_usable_ammo > 0 {
        worm.body.herd_size_setting = worm
            .body
            .herd_size_setting
            .min(worm.body.selected_weapon_usable_ammo);
    }
    worm.body.weapon_use_shot_limit = weapon.shots_per_use();
    if ctx
        .state
        .round_initialization
        .rules
        .extended
        .angle_cheat_glitch
        == 0
    {
        match (weapon.activation_type(), weapon.subtype()) {
            (WeaponActivationType::Crosshair, 10) => {
                worm.body.crosshair_angle = worm.body.crosshair_angle.clamp(0x4000, 0xc000)
            }
            (WeaponActivationType::Spacebar, 2) => {
                worm.body.crosshair_angle = worm.body.crosshair_angle.clamp(0x8000, 0xd999)
            }
            _ => {}
        }
    }
    if !announce_selection
        || worm.body.controls_current_turn == 0
        || worm.body.worm_actions_enabled == 0
        || weapon.activation_type() == WeaponActivationType::None
    {
        return Ok(());
    }
    post_status(ctx, id, worm)?;
    if !matches!(
        worm.state(),
        WormState::Idle | WormState::PlacedAwaitingTurn | WormState::Aiming
    ) {
        return Ok(());
    }
    if worm.state() == WormState::Aiming {
        worm.replace_runtime_state(WormState::Idle, ctx, id)?;
    }
    if weapon.activation_type() != WeaponActivationType::None
        && !(weapon.activation_type() == WeaponActivationType::Spacebar
            && matches!(weapon.subtype(), 7 | 12))
    {
        begin_weapon_aiming(ctx, id, worm, &weapon)?;
    }
    runtime::record_worm_camera_target(ctx, worm);
    ctx.state.handles.touch(worm.handle);
    Ok(())
}

pub(in crate::worms) fn receive_task_message(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    msg: &Message,
) -> Result<(), StepError> {
    match msg.kind {
        GameMessageCode::SPACE_KEY_DOWN => return spacebar_input(ctx, id, worm),
        GameMessageCode::SPACE_KEY_UP => {
            if worm.body.worm_actions_enabled != 0
                && worm.state() == WormState::Charging
                && let Some(weapon) = held_by_worm(ctx, worm)
                && weapon.activation_type() == WeaponActivationType::Crosshair
            {
                begin_weapon_attack(ctx, id, worm, &weapon, false)?;
            }
            return Ok(());
        }
        _ => {}
    }
    let command = crate::messages::WormCommand::read(msg);
    if command.slot != i32::from(worm.slot) || worm.body.planned_herd_size != 0 {
        return Ok(());
    }
    let options = &ctx.state.round_initialization.rules.extended;
    let emulation = ctx.state.round_initialization.rules.version.emulation;
    let value = command.value;
    let traits = held_by_worm(ctx, worm)
        .map_or_else(crate::team::WeaponBehaviourFlags::default, |weapon| {
            crate::team::WeaponBehaviourFlags::new(&weapon)
        });
    match msg.kind {
        GameMessageCode::CHANGE_WEAPON_FUSE if held_by_worm(ctx, worm).is_some() => {
            let (low, high) = if options.extended_fuses_and_herds == 0 {
                (0, 4)
            } else {
                (if emulation < 27 { 0 } else { -1 }, 8)
            };
            if ctx.logic() >= -1 && !(low..=high).contains(&value) {
                return Ok(());
            }
            worm.body.selected_fuse_seconds_minus_one = if value == -1 && emulation >= 32 {
                255
            } else if value == -1
                && (options.extended_fuses_and_herds == 0 || emulation <= 26 || emulation == 31)
            {
                worm.body.selected_fuse_seconds_minus_one.wrapping_add(1)
                    % if options.extended_fuses_and_herds == 0 || emulation == 31 {
                        5
                    } else {
                        10
                    }
            } else {
                value
            };
            if traits.display_weapon_fuse && worm.body.controls_current_turn != 0 {
                post_status(ctx, id, worm)?;
            }
        }
        GameMessageCode::CHANGE_HERD_SIZE if held_by_worm(ctx, worm).is_some() => {
            let cap = if options.extended_fuses_and_herds == 0 {
                5
            } else if emulation >= 27 {
                10
            } else {
                9
            };
            if ctx.logic() >= -1 && !(1..=cap).contains(&value) {
                return Ok(());
            }
            let value = if value == -1 {
                worm.body.herd_size_setting.wrapping_add(1) % cap
            } else {
                value
            };
            worm.body.herd_size_setting = if worm.body.selected_weapon_usable_ammo > 0 {
                value.min(worm.body.selected_weapon_usable_ammo)
            } else {
                value
            };
            if traits.displays_herd_size && worm.body.controls_current_turn != 0 {
                post_status(ctx, id, worm)?;
            }
        }
        GameMessageCode::CHANGE_BOUNCE_HEIGHT if held_by_worm(ctx, worm).is_some() => {
            worm.body.grenade_bounce_setting = if value == -1 {
                worm.body.grenade_bounce_setting ^ 1
            } else {
                value
            };
            if traits.display_grenade_bounce && worm.body.controls_current_turn != 0 {
                post_status(ctx, id, worm)?;
            }
        }
        GameMessageCode::MOUSE_TARGET_CLICK if worm.body.controls_current_turn != 0 => {
            let click = crate::messages::TargetClick::read(msg);
            let direction = click.direction;
            let mask_index = click.placement_mask_index;
            let lowest = if ctx.logic() >= 33
                && worm.body.weapon_use_shot_limit > 0
                && worm.body.shots_used > 0
            {
                0
            } else {
                1
            };
            if ctx.logic() >= -1
                && (direction.wrapping_abs() != 1 || !(lowest..=18).contains(&mask_index))
            {
                return Ok(());
            }
            worm.body.target_pos_x = value << 16;
            worm.body.target_pos_y = value & !65535;
            worm.body.target_direction_or_unset = direction;
            worm.body.placement_cursor_mask_index = mask_index;
            if worm.body.shots_used == worm.body.weapon_use_shot_limit.wrapping_sub(1) {
                runtime::record_worm_camera_target(ctx, worm);
            }
        }
        GameMessageCode::WEAPON_SELECTION => select(
            ctx,
            id,
            worm,
            value,
            crate::messages::WeaponChoice::read(msg).announce != 0,
        )?,
        _ => {}
    }
    Ok(())
}
