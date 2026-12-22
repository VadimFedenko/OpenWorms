// SPDX-License-Identifier: 0BSD
use super::{Worm, WormState, idle, low_i32, movement, weapons};
use crate::{
    GameCtx, GameMessageCode, Message, StepError,
    state::WormRosterEntry,
    tasks::{TaskData, TaskId},
};
mod display;
use display::{health_display, pin_thought_bubble, write_decimal_c_string};
use ow_types::Fix16;

pub(super) fn take_view(ctx: &GameCtx<'_>, id: TaskId) -> Result<Worm, StepError> {
    match ctx.tasks.get(id) {
        Some(TaskData::Worm(worm)) => Ok(worm.as_ref().clone()),
        _ => Err(StepError::Fatal("worm handler has no worm task")),
    }
}

pub(super) fn commit(ctx: &mut GameCtx<'_>, id: TaskId, mut worm: Worm) -> Result<(), StepError> {
    publish(ctx, id, &mut worm)
}

/// Nested handlers must see the latest state. Move it into the task and
/// read back only once, after all synchronous recipients have finished.
pub(super) fn with_committed<T>(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    action: impl FnOnce(&mut GameCtx<'_>) -> Result<T, StepError>,
) -> Result<T, StepError> {
    publish(ctx, id, worm)?;
    let result = action(ctx)?;
    *worm = take_view(ctx, id)?;
    Ok(result)
}
pub(super) fn synchronize(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
) -> Result<(), StepError> {
    with_committed(ctx, id, worm, |_| Ok(()))
}
fn publish(ctx: &mut GameCtx<'_>, id: TaskId, worm: &mut Worm) -> Result<(), StepError> {
    let Some(TaskData::Worm(current)) = ctx.tasks.get(id) else {
        return Ok(());
    };
    let layer = worm.entity.layer;
    let layer_changed = current.entity.layer != layer;
    let previous = current.state();
    let state_changed = worm.entity.object_state_code != current.entity.object_state_code;
    if previous == WormState::BlowTorch && state_changed {
        super::tools::leave_torch(ctx, id, worm)?;
    }
    let entered_water = state_changed && worm.state() == WormState::Drowning;
    let holster_weapon = previous.retains_equipped_weapon()
        && previous != WormState::NinjaRopeFiring
        && !worm.state().retains_equipped_weapon()
        && worm.body.selected_weapon_id != 0
        && worm.body.shots_used == worm.body.weapon_use_shot_limit
        && worm.body.planned_herd_size == 0;
    let holster = crate::messages::Holster {
        team: i32::from(worm.team),
        slot: i32::from(worm.slot),
        weapon: worm.body.selected_weapon_id,
    };
    if holster_weapon {
        worm.body.selected_weapon_id = 0;
        worm.body.shots_used = 0;
        worm.body.weapon_use_shot_limit = 0;
    }
    if state_changed {
        let running = worm.state().retains_equipped_weapon()
            || worm.body.ninja_rope_projectile_flying != 0
            || worm.body.planned_herd_size != 0;
        let record = record_mut(ctx.state, worm);
        record.state_code = worm.entity.object_state_code;
        record.weapon_action_in_progress = u32::from(running);
        if running && worm.state() != WormState::WaitingForNuclearStrike {
            ctx.state.delay_turn_resolution(12);
        }
    }
    if layer_changed {
        crate::physics::migrate_physics_layer(ctx.state, ctx.tasks, id, layer)?;
    }
    if let Some(TaskData::Worm(current)) = ctx.tasks.get_mut(id) {
        core::mem::swap(current.as_mut(), worm);
    }
    if entered_water {
        ctx.reset_camera_target(9);
        let mut worm = take_view(ctx, id)?;
        let health = record(ctx, &worm).health;
        if health != 0 {
            // W:A spends health before publishing the new drowning state.
            let credit = previous != WormState::Kamikaze;
            spend_health_with_credit(ctx, id, &mut worm, health, GodWormsImmunity::Bypass, credit)?;
        }
        write_decimal_c_string(
            worm.body.pending_damage_popup_total,
            &mut worm.body.energy_label[9..],
        );
        if ctx.logic() < 77 || worm.body.drowning_registered == 0 {
            ctx.state.transient.registered_drowning_worm_count = ctx
                .state
                .transient
                .registered_drowning_worm_count
                .wrapping_add(1);
        }
        worm.body.drowning_registered = 1;
        commit(ctx, id, worm)?;
    }
    if holster_weapon {
        ctx.round_manager(&mut holster.message(id))?;
    }
    Ok(())
}

pub(super) fn record_mut<'a>(
    state: &'a mut crate::state::RoundSimulationState,
    worm: &Worm,
) -> &'a mut WormRosterEntry {
    &mut state.teams.roster[usize::from(worm.team - 1)].worms[usize::from(worm.slot - 1)]
}

pub(super) fn record<'a>(ctx: &'a GameCtx<'_>, worm: &Worm) -> &'a WormRosterEntry {
    &ctx.state.teams.roster[usize::from(worm.team - 1)].worms[usize::from(worm.slot - 1)]
}

fn exhausted_control(ctx: &GameCtx<'_>, worm: &Worm) -> bool {
    ctx.logic() >= 487 && record(ctx, worm).health <= 0
}

fn state_after_action(logic: i32, worm: &Worm) -> WormState {
    if logic >= 487 && !active_physics_object(worm) {
        WormState::Idle
    } else {
        WormState::Falling
    }
}

pub(super) fn active_physics_object(worm: &Worm) -> bool {
    let entity = &worm.entity;
    entity.velocity_x != Fix16::ZERO
        || entity.velocity_y != Fix16::ZERO
        || entity.submerged
        || entity.legacy_activity_flag
        || entity.environmental_motion_active_this_step
}

pub(super) fn record_worm_camera_target(ctx: &mut GameCtx<'_>, worm: &Worm) {
    let entity = &worm.entity;
    let (x, y) = (entity.x, entity.y);
    if y < Fix16::from_pixels(-9999) || y.floor_pixels() >= ctx.state.bounds.bottom_despawn_y {
        return;
    }
    let reason = if worm.body.controls_current_turn != 0 {
        let team = &ctx.state.teams.roster[usize::from(worm.team - 1)];
        // The local continuation owns each active team, even when its replay
        // origin has no local participant. Keep the recording's lower priority.
        let session = &ctx.state.round_initialization.session;
        if !session.playback
            && (!session.network
                || team.owner_participant_or_cpu_code == ctx.state.local_machine_player)
        {
            1
        } else {
            11
        }
    } else if worm.state() == WormState::Drowning {
        9
    } else if active_physics_object(worm) {
        2
    } else if x >= ctx.state.bounds.left && x <= ctx.state.bounds.right && y >= ctx.state.bounds.top
    {
        4
    } else {
        3
    };
    ctx.state.record_camera_target(x, y, reason);
}

fn pressed_key(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    focus_worm: bool,
) -> Result<(), StepError> {
    ctx.state.handles.touch(worm.handle);
    worm.body.idle_frame_count = 0;
    worm.shown.set_visibility_targets(0, 0);
    pin_thought_bubble(worm);
    if worm.body.turn_count_recorded_on_input == 0 {
        let record = record_mut(ctx.state, worm);
        record.number_of_turns_played = record.number_of_turns_played.wrapping_add(1);
        worm.body.turn_count_recorded_on_input = 1;
    }
    if focus_worm {
        record_worm_camera_target(ctx, worm);
    }
    let words = [i32::from(worm.team), i32::from(worm.slot)];
    crate::worms::runtime::with_committed(ctx, id, worm, |ctx| {
        ctx.round_manager(&mut Message::new(
            id,
            GameMessageCode::GAME_KEY_DOWN,
            &words,
        ))?;
        Ok(())
    })?;
    Ok(())
}

#[derive(Clone, Copy)]
pub(super) enum GodWormsImmunity {
    Respect,
    Bypass,
}

pub(super) fn consume_worm_energy(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    amount: i32,
    immunity: GodWormsImmunity,
) -> Result<(), StepError> {
    let credit = worm.state() != WormState::Kamikaze;
    spend_health_with_credit(ctx, id, worm, amount, immunity, credit)
}

fn spend_health_with_credit(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    amount: i32,
    immunity: GodWormsImmunity,
    credit: bool,
) -> Result<(), StepError> {
    if matches!(immunity, GodWormsImmunity::Respect) && ctx.state.random.god_worms_enabled != 0 {
        return Ok(());
    }
    worm.body.pending_damage_popup_total =
        worm.body.pending_damage_popup_total.wrapping_add(amount);
    let health = record(ctx, worm).health;
    if amount <= 0 || health <= 0 {
        return Ok(());
    }
    let next = health.wrapping_sub(amount).max(0);
    let loss = health - next;
    let record = record_mut(ctx.state, worm);
    record.unsettled_damage = record.unsettled_damage.wrapping_add(loss.cast_unsigned());
    record.health = next;
    if worm.body.damage_number_visible != 0 {
        worm.body.damage_number_animation = 0;
    }
    let info = crate::messages::EnergyLoss {
        team: i32::from(worm.team),
        slot: i32::from(worm.slot),
        amount: loss,
        credit: i32::from(credit),
    };
    crate::worms::runtime::with_committed(ctx, id, worm, |ctx| {
        ctx.round_manager(&mut info.message(id))?;
        Ok(())
    })?;
    Ok(())
}

fn beginning_of_turn(ctx: &mut GameCtx<'_>, id: TaskId, worm: &mut Worm) -> Result<(), StepError> {
    if worm.state() == WormState::PlacedAwaitingTurn {
        worm.replace_runtime_state(WormState::Idle, ctx, id)?;
    }
    ctx.state.set_camera_target(worm.entity.x, worm.entity.y);
    ctx.state.handles.touch(worm.handle);
    worm.body.turn_count_recorded_on_input = 0;
    worm.body.shots_used = 0;
    worm.body.weapon_use_shot_limit = 0;
    worm.body.worm_actions_enabled = 1;
    worm.body.controls_current_turn = 1;
    ctx.state
        .assign_controlled_worm(i32::from(worm.team), i32::from(worm.slot));
    crate::round_manager::lines::emit_status_reaction(
        ctx,
        1,
        17 + i32::from(worm.team_colour_index),
        &worm.name,
        1693,
    );
    if worm.body.selected_weapon_id != 0 {
        weapons::post_status(ctx, id, worm)?;
    }
    worm.shown.show();
    worm.body.idle_frame_count = 0;
    worm.body.turn_start_active_clock_ms = ctx.state.turn_control.total_active_turn_time_ms.0;
    if ctx.logic() >= 259 {
        worm.body.target_direction_or_unset = 0;
    } else if ctx.logic() >= -1 {
        worm.body.target_pos_x =
            i32::from(ctx.state.landscape.collision_mask.width()).wrapping_shl(16) / 2;
        worm.body.target_pos_y =
            i32::from(ctx.state.landscape.collision_mask.height()).wrapping_shl(16) / 2;
        worm.body.target_direction_or_unset = -1;
        worm.body.placement_cursor_mask_index = 1;
    }
    Ok(())
}

fn start_team_turn(worm: &mut Worm) {
    let body = &mut worm.body;
    body.burst_hit_count = 0;
    body.hit_by_baseball_bat = 0;
    body.poison_kind_mask_this_turn = 0;
    body.circular_aim_input_reversed = 0;
    if body.anti_lock_aim_mode != 0 {
        body.anti_lock_aim_mode = 0;
        body.crosshair_angle = match body.crosshair_angle {
            0x4000..=0x7fff => 0,
            0x8000..=0xbfff => 0x10000,
            _ => 0x8000,
        };
    }
    body.poison_strength_already_applied_this_turn = 0;
}

fn end_of_turn(ctx: &mut GameCtx<'_>, id: TaskId, worm: &mut Worm) -> Result<(), StepError> {
    let state = worm.state();
    if state.retains_equipped_weapon() || state == WormState::Aiming {
        worm.replace_runtime_state(WormState::Idle, ctx, id)?;
    }
    if worm.body.shots_used == 0 && worm.body.planned_herd_size == 0 {
        weapons::release_weapon(ctx, id, worm)?;
    } else {
        weapons::holster_weapon(ctx, id, worm)?;
    }
    worm.shown.set_visibility_targets(65536, 0);
    worm.body.shots_used = -1;
    worm.body.weapon_use_shot_limit = -1;
    worm.body.worm_actions_enabled = 0;
    pin_thought_bubble(worm);
    worm.body.worm_action_finished = 0;
    worm.body.controls_current_turn = 0;
    ctx.state.assign_controlled_worm(i32::from(worm.team), 0);
    if worm.state().retains_weapon_control() {
        let exhausted = exhausted_control(ctx, worm);
        let control = ctx.state.participants.batty_rope_mode;
        if exhausted || control < 4 {
            if !active_physics_object(worm) {
                worm.replace_runtime_state(WormState::Idle, ctx, id)?;
            } else if exhausted || control == 0 {
                worm.replace_runtime_state(WormState::UncontrolledFlight, ctx, id)?;
            }
        }
    }
    ctx.reset_camera_target(0);
    if ctx.state.participants.batty_rope_mode == 0 {
        worm.body.rope_use_registered = 0;
    }
    worm.body.ninja_rope_projectile_flying = 0;
    worm.body.turn_end_active_clock_ms = ctx.state.turn_control.total_active_turn_time_ms.0;
    let played = worm
        .body
        .turn_end_active_clock_ms
        .wrapping_sub(worm.body.turn_start_active_clock_ms)
        .wrapping_add(999)
        / 1000;
    let record = record_mut(ctx.state, worm);
    record.weighted_turn_time_seconds = record.weighted_turn_time_seconds.wrapping_add(played);
    Ok(())
}

fn wounded(ctx: &mut GameCtx<'_>, worm: &mut Worm) {
    if worm.body.pending_damage_popup_total == 0 {
        return;
    }
    let record = record_mut(ctx.state, worm);
    worm.body.target_health_display_fixed = record.health << 16;
    write_decimal_c_string(
        worm.body.pending_damage_popup_total,
        &mut worm.body.energy_label[9..],
    );
    worm.body.pending_damage_popup_total = 0;
    worm.body.damage_number_animation = 0;
    worm.body.damage_number_visible = 1;
    record.unsettled_damage = 0;
    ctx.state.handles.touch(worm.handle);
}

fn before_physics_update(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
) -> Result<(), StepError> {
    let extended_options = &ctx.state.round_initialization.rules.extended;
    if extended_options.rubberworm_anti_sink != 0 {
        if matches!(
            worm.state(),
            WormState::Idle | WormState::PlacedAwaitingTurn
        ) {
            if worm.anti_sink_checkpoint.restore_state <= 0
                || ctx
                    .state
                    .round_initialization
                    .rules
                    .version
                    .legacy_rubberworm_emulation
            {
                worm.anti_sink_checkpoint.x = worm.entity.x.raw();
                worm.anti_sink_checkpoint.y = worm.entity.y.raw();
            }
            worm.anti_sink_checkpoint.restore_state = 0;
        } else if worm.entity.rope_attached {
            worm.anti_sink_checkpoint.restore_state = 0;
        }
    }
    let wind = extended_options.rubberworm_gravity_type != 0
        || extended_options.rubberworm_wind_influence != Fix16::ZERO
        || extended_options.rubberworm_air_viscosity != Fix16::ZERO;
    if !wind || worm.state() == WormState::Bungee {
        return Ok(());
    }
    worm.entity.gravity_multiplier = Fix16::ONE;
    if !worm.entity.rope_attached {
        return Ok(());
    }
    crate::worms::runtime::with_committed(ctx, id, worm, |ctx| {
        crate::physics::initialize_default_forces(ctx.state, ctx.tasks, id);
        Ok(())
    })?;
    let field = crate::physics::physics_force_field(ctx.state);
    let pull = field.pull(&crate::physics::field_body(&worm.entity, Some(18)), false);
    let (add_x, add_y) = if pull.force_direction_defined {
        (pull.x, pull.y)
    } else {
        // At the radial centre W:A leaves the force outputs holding the saved, opposite-axis speeds.
        (worm.entity.velocity_y, worm.entity.velocity_x)
    };
    let raw_scale = i64::from(worm.entity.per_step_velocity_retention.raw());
    let early = ctx
        .state
        .round_initialization
        .rules
        .version
        .legacy_rubberworm_emulation;
    let scale = |speed: Fix16| {
        let product = i64::from(speed.raw()) * raw_scale;
        Fix16::from_raw(low_i32(if early {
            product >> 16
        } else {
            product / 65536
        }))
    };
    worm.entity.velocity_x = scale(worm.entity.velocity_x + add_x);
    worm.entity.velocity_y = scale(worm.entity.velocity_y + add_y);
    worm.entity.gravity_multiplier = Fix16::ZERO;
    Ok(())
}

fn update_impact_dust(ctx: &mut GameCtx<'_>, id: TaskId, worm: &mut Worm) {
    let body = &mut worm.body;
    let (x, y) = (worm.entity.x, worm.entity.y);
    for (large_puff, fraction, decay, accumulated, rate) in [
        (
            false,
            4,
            6553,
            &mut body.impact_dust_accumulator,
            &mut body.impact_dust_emission_rate,
        ),
        (
            true,
            2,
            3276,
            &mut body.fire_hit_dust_accumulator,
            &mut body.fire_hit_dust_emission_rate,
        ),
    ] {
        *accumulated = accumulated.wrapping_add(*rate / fraction);
        while *accumulated >= Fix16::FIXED16_UNIT_RAW {
            *accumulated -= Fix16::FIXED16_UNIT_RAW;
            crate::objects::runtime::effect(
                ctx,
                id,
                crate::objects::EffectEvent::Dust {
                    large_puff,
                    x,
                    y,
                    rate: *rate,
                },
            );
        }
        *rate = rate.wrapping_sub(decay).max(0);
    }
}
mod lifecycle;
use lifecycle::frame;

fn laser_frame_rng(ctx: &mut GameCtx<'_>, worm: &Worm) {
    if ctx.logic() >= 84
        && ctx.state.teams.roster[usize::from(worm.team - 1)].active_utility_flags
            & crate::state::Team::UTILITY_LASER_SIGHT
            != 0
    {
        ctx.game_random();
    }
}

pub(super) fn receive_task_message(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    msg: &mut Message,
) -> Result<(), StepError> {
    let mut worm = take_view(ctx, id)?;
    let kind = msg.kind;
    // Aim keys also focus the worm before physics. The end-of-frame
    // position alone misses the start of the sweep on a moving rope.
    let focus_key = matches!(
        kind,
        GameMessageCode::LEFT_ARROW
            | GameMessageCode::RIGHT_ARROW
            | GameMessageCode::TURN_TO_FACE_LEFT
            | GameMessageCode::TURN_TO_FACE_RIGHT
            | GameMessageCode::JUMP_OR_DETACH
            | GameMessageCode::UPWARD_JUMP_OR_BACKFLIP
    ) || (matches!(
        kind,
        GameMessageCode::UP_ARROW | GameMessageCode::DOWN_ARROW
    ) && worm.body.worm_actions_enabled != 0);
    let counts = focus_key
        || kind == GameMessageCode::SPACE_KEY_DOWN
        || match kind {
            GameMessageCode::WEAPON_SELECTION => {
                worm.body.controls_current_turn != 0
                    && crate::messages::WeaponChoice::read(msg).announce != 0
            }
            GameMessageCode::CHANGE_WEAPON_FUSE
            | GameMessageCode::CHANGE_HERD_SIZE
            | GameMessageCode::CHANGE_BOUNCE_HEIGHT
            | GameMessageCode::MOUSE_TARGET_CLICK => worm.body.controls_current_turn != 0,
            _ => false,
        };
    if counts {
        pressed_key(ctx, id, &mut worm, focus_key)?;
    }
    match kind {
        GameMessageCode::BEFORE_PHYSICS_TICK => before_physics_update(ctx, id, &mut worm)?,
        GameMessageCode::SIMULATION_FRAME_END => {
            if !frame(ctx, id, &mut worm)? {
                return Ok(());
            }
        }
        GameMessageCode::UPDATE_PRESENTATION => worm.present(ctx, id),
        GameMessageCode::WEAPON_ATTACK_USED if matches!(crate::messages::WeaponAttack::read(msg), crate::messages::WeaponAttack {team,slot,weapon:59,..} if team==i32::from(worm.team) && slot==i32::from(worm.slot)) => {
            worm.shown.show()
        }
        GameMessageCode::DRAW_SCENE => {}
        GameMessageCode::LEFT_ARROW => worm.body.left_arrow_pressed = 1,
        GameMessageCode::RIGHT_ARROW => worm.body.right_arrow_pressed = 1,
        GameMessageCode::UP_ARROW => worm.body.up_arrow_pressed = 1,
        GameMessageCode::DOWN_ARROW => worm.body.down_arrow_pressed = 1,
        GameMessageCode::TURN_TO_FACE_LEFT => worm.facing = -1,
        GameMessageCode::TURN_TO_FACE_RIGHT => worm.facing = 1,
        GameMessageCode::JUMP_OR_DETACH | GameMessageCode::UPWARD_JUMP_OR_BACKFLIP => {
            movement::jump_key_pressed(
                ctx,
                id,
                &mut worm,
                kind == GameMessageCode::UPWARD_JUMP_OR_BACKFLIP,
            )?
        }
        GameMessageCode::KEEP_WORM_FACING => worm.body.facing_direction_locked = 1,
        GameMessageCode::POLL_TARGET_SELECTION => {
            super::teleport::check_teleport_target(ctx, id, &mut worm, msg)?
        }
        GameMessageCode::SHOW_THOUGHT_BUBBLE => {
            if worm.body.thought_bubble_state != 1 {
                worm.body.thought_bubble_animation = 0;
                worm.body.thought_bubble_state = 1;
            }
        }
        GameMessageCode::PIN_THOUGHT_BUBBLE => pin_thought_bubble(&mut worm),
        GameMessageCode::FREEZE_TEAM => worm.replace_runtime_state(WormState::Frozen, ctx, id)?,
        GameMessageCode::THAW_TEAM if worm.state() == WormState::Frozen => {
            worm.replace_runtime_state(WormState::Idle, ctx, id)?
        }
        GameMessageCode::TEAM_FORCED_OUT
            if record(ctx, &worm).weapon_action_in_progress != 0
                || worm.state() == WormState::Aiming =>
        {
            worm.replace_runtime_state(WormState::Idle, ctx, id)?
        }
        GameMessageCode::BEGIN_WORM_TURN => beginning_of_turn(ctx, id, &mut worm)?,
        GameMessageCode::WORM_TURN_BEGAN => start_team_turn(&mut worm),
        GameMessageCode::FINISH_WORM_TURN => end_of_turn(ctx, id, &mut worm)?,
        GameMessageCode::WORM_ACTION_COMPLETE => {
            worm.body.worm_action_finished = 1;
            if (ctx.state.participants.batty_rope_mode == 0 || exhausted_control(ctx, &worm))
                && worm.state().retains_weapon_control()
            {
                let state = state_after_action(ctx.logic(), &worm);
                worm.replace_runtime_state(state, ctx, id)?;
            }
        }
        GameMessageCode::WORM_ACTION_AVAILABLE => {
            if worm.body.selected_weapon_id != 36 {
                ctx.state.set_camera_target(worm.entity.x, worm.entity.y);
            }
            ctx.state.handles.touch(worm.handle);
            worm.body.worm_action_finished = 0;
        }
        GameMessageCode::WORM_CONTROL_ENDED => {
            if (78..83).contains(&ctx.logic()) {
                worm.body.poison_kind_mask_this_turn = 0;
            }
            commit(ctx, id, worm)?;
            return ctx.deliver_task_message(id, msg);
        }
        GameMessageCode::BEGIN_RETREAT_TIME => worm.body.retreat_time_active = 1,
        GameMessageCode::RETREAT_TIME_EXPIRED => worm.body.retreat_time_active = 0,
        GameMessageCode::REDUCE_WORM_ENERGY
        | GameMessageCode::ZERO_WORM_ENERGY
        | GameMessageCode::APPLY_POISON_HEALTH_TICK => {
            let health = record(ctx, &worm).health;
            let amount = match kind {
                GameMessageCode::ZERO_WORM_ENERGY => health,
                GameMessageCode::REDUCE_WORM_ENERGY => {
                    let health_loss = msg.word(0);
                    if health_loss < 0 {
                        health.wrapping_sub(1)
                    } else {
                        health
                            .wrapping_sub(health.wrapping_sub(health_loss).max(1))
                            .max(0)
                    }
                }
                _ if worm.state() == WormState::Frozen
                    || worm.body.accumulated_poison_strength_hp == 0 =>
                {
                    0
                }
                _ => {
                    let floor = health
                        .wrapping_add(
                            worm.body
                                .poison_strength_already_applied_this_turn
                                .wrapping_sub(worm.body.accumulated_poison_strength_hp),
                        )
                        .max(1);
                    let poison = health.wrapping_sub(floor).max(0);
                    if ctx.logic() >= 392 {
                        worm.body.poison_strength_already_applied_this_turn =
                            worm.body.accumulated_poison_strength_hp;
                    }
                    poison
                }
            };
            let immunity = if kind == GameMessageCode::ZERO_WORM_ENERGY {
                GodWormsImmunity::Bypass
            } else {
                GodWormsImmunity::Respect
            };
            consume_worm_energy(ctx, id, &mut worm, amount, immunity)?;
        }
        GameMessageCode::APPLY_EXPLOSION | GameMessageCode::GUN_IMPACT_TERRAIN_EFFECT => {
            super::damage::explosion(ctx, id, &mut worm, msg)?
        }
        GameMessageCode::APPLY_KNOCKBACK => super::damage::strike(ctx, id, &mut worm, msg)?,
        GameMessageCode::CRATE_PICKUP => {
            let pickup = crate::messages::CratePickup::read(msg);
            if pickup.kind != 2 {
                return ctx.deliver_task_message(id, msg);
            }
            let team = i32::from(worm.team);
            let should_cure_worm = match ctx
                .state
                .round_initialization
                .rules
                .extended
                .health_crates_cure_poison_mode
            {
                0 => pickup.team == team && pickup.slot == i32::from(worm.slot),
                1 => pickup.team == team,
                2 => ctx
                    .state
                    .team(pickup.team)
                    .is_some_and(|row| row.alliance_index == worm.alliance),
                _ => false,
            };
            if should_cure_worm {
                if worm.body.accumulated_poison_strength_hp != 0
                    && ctx.logic() >= 95
                    && (ctx.logic() < 134
                        || matches!(
                            worm.state(),
                            WormState::Idle | WormState::PlacedAwaitingTurn
                        ))
                {
                    worm.animation.reset();
                    super::queue(&mut worm, ctx, 0x80012d)?;
                }
                worm.body.accumulated_poison_strength_hp = 0;
                worm.body.poison_strength_already_applied_this_turn = 0;
                worm.body.poison_kind_mask_this_turn = 0;
            }
        }
        GameMessageCode::WORM_COLLAPSE => worm.body.pending_collapse_kind = 1,
        GameMessageCode::REQUEST_ALTERNATE_DEATH_COLLAPSE => worm.body.pending_collapse_kind = 2,
        GameMessageCode::DISPLAY_DAMAGE_NUMBER => wounded(ctx, &mut worm),
        GameMessageCode::ACTIVATE_WORM => worm.body.worm_actions_enabled = 1,
        GameMessageCode::DISABLE_WORM_ACTIONS => {
            if worm.state() == WormState::Aiming {
                worm.replace_runtime_state(WormState::Idle, ctx, id)?;
            }
            worm.body.worm_actions_enabled = 0;
        }
        GameMessageCode::GAME_KEY_DOWN
            if msg.first_two_words() == (i32::from(worm.team), i32::from(worm.slot)) =>
        {
            worm.body.crate_pickup_scan_pending = 1
        }
        GameMessageCode::FOCUS_ALL_WORMS => ctx.state.handles.touch(worm.handle),
        GameMessageCode::SCALES_OF_JUSTICE => {
            worm.body.target_health_display_fixed = record(ctx, &worm).health << 16
        }
        GameMessageCode::ROUND_END_SEQUENCE_START => {
            if worm.body.pending_manual_placement != 0 {
                let count = &mut ctx.state.teams.inventories[worm.alliance].weapon_ammo_counts[40];
                if *count > 0 {
                    *count -= 1;
                }
                worm.body.pending_manual_placement = 0;
            }
        }
        GameMessageCode::TURN_TIMEOUT => weapons::release_weapon(ctx, id, &mut worm)?,
        GameMessageCode::VICTORY_CELEBRATION => {
            worm.body.celebrating = 1;
            worm.body.legacy_death_or_victory_control_flag = 1;
            let control = ctx.state.participants.batty_rope_mode;
            if worm.state() != WormState::ManualPlacementPending {
                if !(control >= 5 && worm.state() == WormState::NinjaRope
                    || control >= 9 && worm.state() == WormState::Bungee)
                {
                    worm.replace_runtime_state(WormState::Idle, ctx, id)?;
                }
                ctx.state.set_camera_target(worm.entity.x, worm.entity.y);
            }
        }
        GameMessageCode::WORM_POISONED => {
            let poison = crate::messages::Poison::read(msg);
            let bit = if ctx.logic() >= 83 { poison.mask } else { 1 };
            let source = poison.source;
            let phasing = if (1..=6).contains(&source) {
                let ally = ctx
                    .state
                    .teams
                    .roster
                    .get(usize::try_from(source - 1).unwrap_or_default())
                    .is_some_and(|team| team.alliance_index == worm.alliance);
                if ally {
                    ctx.state
                        .round_initialization
                        .rules
                        .extended
                        .allied_worm_phasing
                } else {
                    ctx.state
                        .round_initialization
                        .rules
                        .extended
                        .enemy_worm_phasing
                }
            } else {
                0
            };
            if bit & worm.body.poison_kind_mask_this_turn != 0
                || worm.state() == WormState::Frozen
                || phasing >= 3
            {
                return ctx.deliver_task_message(id, msg);
            }
            let amount = poison.amount;
            worm.body.accumulated_poison_strength_hp = worm
                .body
                .accumulated_poison_strength_hp
                .wrapping_add(amount);
            worm.body.poison_kind_mask_this_turn |= bit;
            commit(ctx, id, worm.clone())?;
            ctx.round_manager(
                &mut crate::messages::EnergyLoss {
                    team: i32::from(worm.team),
                    slot: i32::from(worm.slot),
                    amount,
                    credit: 0,
                }
                .message(id),
            )?;
            crate::round_manager::lines::emit_status_reaction(ctx, -22, 23, &worm.name, 1743);
            return Ok(());
        }
        GameMessageCode::SPACE_KEY_DOWN
        | GameMessageCode::SPACE_KEY_UP
        | GameMessageCode::CHANGE_WEAPON_FUSE
        | GameMessageCode::CHANGE_HERD_SIZE
        | GameMessageCode::CHANGE_BOUNCE_HEIGHT
        | GameMessageCode::MOUSE_TARGET_CLICK
        | GameMessageCode::WEAPON_SELECTION => {
            weapons::receive_task_message(ctx, id, &mut worm, msg)?
        }
        _ => return ctx.deliver_task_message(id, msg),
    }
    commit(ctx, id, worm)
}
