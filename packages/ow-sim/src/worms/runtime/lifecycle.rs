// SPDX-License-Identifier: 0BSD
//! Ordered stages of one simulation tick. A terminal transition can remove the task.
use super::*;
use crate::worms::damage::die;
use crate::worms::sound::{
    self, BASEBALL_BAT_HOME_RUN, ENTITY_SOUND_SLOT, JETPACK_HORIZONTAL_LOOP_SLOT,
    JETPACK_VERTICAL_LOOP_SLOT, WEAPON_ACTION_SOUND_SLOT, WORM_VOICE_SOUND_SLOT,
};
use crate::{AudioAction, AudioCue, GameEvent, SoundOrigin};

pub(super) fn frame(ctx: &mut GameCtx<'_>, id: TaskId, worm: &mut Worm) -> Result<bool, StepError> {
    sound::slot(ctx, id, ENTITY_SOUND_SLOT, AudioAction::Release);
    let y = worm.entity.y;
    let velocity_y = worm.entity.velocity_y;
    update_presentation(ctx, id, worm)?;
    process_contacts(ctx, id, worm)?;
    prepare_action(ctx, id, worm)?;
    if !check_collapse(ctx, id, worm, y)? {
        return Ok(false);
    }
    let old_animation = worm.animation.current;
    if let Some(alive) = advance_death(ctx, id, worm, y, old_animation)? {
        return Ok(alive);
    }
    if !advance_action(ctx, id, worm, velocity_y, old_animation)? {
        return Ok(false);
    }
    finish_turn_activity(ctx, id, worm)?;
    Ok(true)
}

fn update_presentation(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
) -> Result<(), StepError> {
    health_display(ctx, worm);
    let delta = (worm.facing << 16).wrapping_sub(worm.body.interpolated_facing_direction);
    let step = low_i32((i64::from(delta) * 6553) >> 16)
        .wrapping_abs()
        .max(655);
    worm.body.interpolated_facing_direction = worm
        .body
        .interpolated_facing_direction
        .wrapping_add(delta.clamp(-step, step));
    if active_physics_object(worm) {
        let width = i32::from(ctx.state.landscape.collision_mask.width());
        let x = worm.entity.x.floor_pixels();
        let beyond_x = if x < 0 {
            x.wrapping_neg()
        } else {
            x.wrapping_sub(width)
        };
        let beyond_y = worm.entity.y.floor_pixels().wrapping_neg();
        let record = record_mut(ctx.state, worm);
        record.max_distance_beyond_map_edge = record.max_distance_beyond_map_edge.max(beyond_x);
        record.max_height_above_map_top = record.max_height_above_map_top.max(beyond_y);
    }
    let now = ctx.state.turn_control.total_active_turn_time_ms.0 / 1000;
    if !ctx.state.teams.roster[usize::from(worm.team - 1)].eliminated {
        let record = record_mut(ctx.state, worm);
        if record.health != 0 {
            record.last_alive_active_time_seconds = now;
        }
    }
    if worm.body.selected_weapon_id != 0 && record(ctx, worm).health <= 0 {
        weapons::release_weapon(ctx, id, worm)?;
    }
    if worm.entity.legacy_water_effects_flag || worm.entity.submerged {
        worm.body.impact_dust_accumulator = 0;
        worm.body.fire_hit_dust_accumulator = 0;
    } else {
        update_impact_dust(ctx, id, worm);
    }
    worm.body.knockback_message_handled_this_frame = 0;
    for (sample, field, level) in [
        (
            37,
            JETPACK_HORIZONTAL_LOOP_SLOT,
            worm.body.jetpack_horizontal_throttle,
        ),
        (
            36,
            JETPACK_VERTICAL_LOOP_SLOT,
            worm.body.jetpack_vertical_throttle,
        ),
    ] {
        ctx.emit(GameEvent::Audio(AudioCue {
            action: AudioAction::Hold,
            slot: Some((id, field)),
            looping: true,
            volume: Fix16::from_raw(level),
            ..AudioCue::effect(sample, 5, worm.audio_origin(id))
        }));
    }
    if matches!(worm.state(), WormState::DeathState131 | WormState::Drowning) {
        let ahead = Fix16::from_pixels(worm.facing.wrapping_mul(3));
        crate::objects::runtime::bubble(
            ctx,
            id,
            &mut worm.body.water_bubble_emission_accumulator,
            [
                worm.entity.x + ahead,
                worm.entity.y - Fix16::from_pixels(5),
                ahead,
            ],
            crate::objects::WaterBubbleSizeSampling::LowBitsFourSizes,
        );
    }
    let action = if worm.state().retains_equipped_weapon() {
        AudioAction::Release
    } else {
        AudioAction::Stop
    };
    sound::slot(ctx, id, WEAPON_ACTION_SOUND_SLOT, action);
    sound::slot(ctx, id, WORM_VOICE_SOUND_SLOT, AudioAction::Release);
    weapons::smooth_crosshair_motion(ctx, worm);
    crate::worms::rope::fly(ctx, id, worm)?;
    weapons::update_repeating_weapon(ctx, id, worm)?;
    if worm.body.thought_bubble_state == 1 && worm.body.thought_bubble_animation < 45875 {
        worm.body.thought_bubble_animation += 1310;
    } else if worm.body.thought_bubble_state == 2 {
        if worm.body.thought_bubble_animation >= 65536 {
            worm.body.thought_bubble_state = 0;
        } else {
            worm.body.thought_bubble_animation += 1310;
        }
    }

    Ok(())
}

fn process_contacts(ctx: &mut GameCtx<'_>, id: TaskId, worm: &mut Worm) -> Result<(), StepError> {
    let baseball_bat_home_run = ctx.tasks.root().map(|root| (root, BASEBALL_BAT_HOME_RUN));
    if let Some((owner, field)) = baseball_bat_home_run {
        sound::slot(ctx, owner, field, AudioAction::Release);
    }
    let width = i32::from(ctx.state.landscape.collision_mask.width());
    let x = worm.entity.x;
    if worm.body.hit_by_baseball_bat != 0
        && (x < Fix16::from_pixels(-128) || x > Fix16::from_pixels(width + 128))
    {
        worm.body.hit_by_baseball_bat = 0;
        ctx.emit(GameEvent::Audio(AudioCue {
            action: AudioAction::Start,
            slot: baseball_bat_home_run,
            ..AudioCue::effect(98, 3, SoundOrigin::Screen)
        }));
        crate::round_manager::lines::random(ctx, 23, 1740);
        crate::worms::runtime::with_committed(ctx, id, worm, |ctx| {
            ctx.round_manager(&mut Message::new(
                id,
                GameMessageCode::BASEBALL_BAT_HOME_RUN,
                &[],
            ))?;
            Ok(())
        })?;
    }
    if worm.body.crate_pickup_scan_pending != 0 {
        let (team, slot) = (i32::from(worm.team), i32::from(worm.slot));
        with_committed(ctx, id, worm, |ctx| {
            crate::worms::collect_crates_at(ctx, id, team, slot)
        })?;
        let state = worm.state();
        let moving = active_physics_object(worm);
        let continue_search = if worm.body.controls_current_turn != 0 {
            worm.body.pending_damage_popup_total == 0
        } else {
            !matches!(state, WormState::Idle | WormState::PlacedAwaitingTurn)
                && (state != WormState::Frozen || ctx.logic() < 315 || moving)
                && (worm.body.pending_damage_popup_total == 0
                    || ctx.state.participants.crate_pickups_after_damage)
                && (ctx.state.participants.batty_rope_mode < 10
                    || match state {
                        WormState::JetPack => moving,
                        WormState::NinjaRope | WormState::Bungee => false,
                        _ => true,
                    })
        };
        if !continue_search {
            worm.body.crate_pickup_scan_pending = 0;
        }
    }

    Ok(())
}

fn prepare_action(ctx: &mut GameCtx<'_>, id: TaskId, worm: &mut Worm) -> Result<(), StepError> {
    worm.show_icon(ctx);
    if worm.body.controls_current_turn != 0
        && worm.body.worm_action_finished == 0
        && record(ctx, worm).weapon_action_in_progress == 0
        && !active_physics_object(worm)
    {
        worm.body.idle_frame_count = worm.body.idle_frame_count.wrapping_add(1);
        if worm.body.idle_frame_count >= 25
            && worm.body.selected_weapon_id != 0
            && worm.body.worm_actions_enabled != 0
            && matches!(
                worm.state(),
                WormState::Idle | WormState::PlacedAwaitingTurn
            )
            && ctx
                .state
                .weapons
                .get(ow_types::WeaponCode(worm.body.selected_weapon_id))
                .is_some_and(|w| {
                    w.activation_type() != crate::weapons::WeaponActivationType::Spacebar
                        || !matches!(w.subtype(), 7 | 12)
                })
        {
            let def = ctx
                .state
                .weapons
                .get(ow_types::WeaponCode(worm.body.selected_weapon_id))
                .copied()
                .unwrap();
            weapons::begin_weapon_aiming(ctx, id, worm, &def)?;
        }
    }
    if core::mem::take(&mut worm.shown.request_worm_camera_focus) {
        record_worm_camera_target(ctx, worm)
    }
    idle::idle_fidget_animation(worm, ctx, id)?;
    worm.animation.advance(1310)?;
    if worm.body.impact_speech_cooldown_frames != 0 {
        worm.body.impact_speech_cooldown_frames -= 1;
    }

    Ok(())
}

fn check_collapse(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    y: Fix16,
) -> Result<bool, StepError> {
    if y.floor_pixels() >= ctx.state.bounds.bottom_despawn_y {
        crate::worms::damage::drown(ctx, id, worm)?;
        return Ok(false);
    }
    if worm.body.controls_current_turn == 0 && record(ctx, worm).health <= 0 {
        if ctx.logic() >= 487
            && ctx.state.participants.batty_rope_mode != 0
            && worm.state().retains_weapon_control()
        {
            worm.replace_runtime_state(
                if active_physics_object(worm) {
                    WormState::Falling
                } else {
                    WormState::Idle
                },
                ctx,
                id,
            )?;
        } else if (484..487).contains(&ctx.logic()) && worm.entity.rope_attached {
            worm.replace_runtime_state(WormState::RopeRoll, ctx, id)?;
        }
    }
    if worm.body.pending_collapse_kind != 0
        && !active_physics_object(worm)
        && matches!(
            worm.state(),
            WormState::Idle | WormState::PlacedAwaitingTurn | WormState::Frozen
        )
    {
        worm.replace_runtime_state(
            if worm.body.pending_collapse_kind == 2 {
                WormState::AlternateDeathCollapse
            } else {
                WormState::CollapsedOnTerrain
            },
            ctx,
            id,
        )?;
        ctx.state.handles.touch(worm.handle);
        ctx.state.set_camera_target(worm.entity.x, y);
    }
    Ok(true)
}

fn advance_death(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    y: Fix16,
    old_animation: [i32; 5],
) -> Result<Option<bool>, StepError> {
    match worm.state() {
        WormState::CollapsedOnTerrain => {
            ctx.state.delay_turn_resolution(12);
            if old_animation[0] == 506 {
                if old_animation[1] >= 17246 && worm.body.death_voice_played == 0 {
                    let draw = ctx.game_random();
                    worm.queue_sound(
                        ctx,
                        id,
                        worm.team_speech_line(if draw & 0x10000 != 0 { 6 } else { 33 }),
                        3,
                    );
                    worm.body.death_voice_played = 1;
                }
                if old_animation[1] >= Fix16::FIXED16_UNIT_RAW {
                    die(ctx, id, worm)?;
                    return Ok(Some(false));
                }
            }
            laser_frame_rng(ctx, worm);
            return Ok(Some(true));
        }
        WormState::DeathState131 => {
            ctx.state.delay_turn_resolution(12);
            if old_animation[0] != 640 {
                return Ok(Some(true));
            }
            if worm.entity.legacy_water_effects_flag {
                let x = worm.entity.x;
                commit(ctx, id, worm.clone())?;
                if crate::physics::relocate_to(
                    ctx.state,
                    ctx.tasks,
                    id,
                    x,
                    y + Fix16::from_raw(52428),
                ) {
                    *worm = take_view(ctx, id)?;
                    return Ok(Some(true));
                }
            }
            die(ctx, id, worm)?;
            return Ok(Some(false));
        }
        WormState::AlternateDeathCollapse => ctx.state.delay_turn_resolution(12),
        _ => {}
    }
    Ok(None)
}

fn advance_action(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    velocity_y: Fix16,
    old_animation: [i32; 5],
) -> Result<bool, StepError> {
    if worm.entity.submerged && worm.state() != WormState::Drowning {
        worm.replace_runtime_state(WormState::Drowning, ctx, id)?;
        crate::worms::runtime::synchronize(ctx, id, worm)?;
    }
    if worm.state() != WormState::Walking {
        worm.body.walking_step_rate_fixed = 65536;
        worm.body.walking_step_accumulator = 0;
    }
    if matches!(
        worm.state(),
        WormState::FirePunchStrike | WormState::Jumping | WormState::Falling | WormState::Sliding
    ) {
        worm.body.fall_damage_scale =
            i32::from(ctx.state.round_initialization.rules.base.fall_damage_scale);
        if velocity_y.raw() >= 0x80000 {
            crate::worms::flight::open_held(ctx, id, worm)?;
            if worm.state() != WormState::Parachute {
                worm.replace_runtime_state(WormState::UncontrolledFlight, ctx, id)?
            }
        }
    }

    movement::input(ctx, id, worm)?;
    let activity_before_tick = worm.state();
    let (mut position_after_x, mut position_after_y) = (worm.entity.x, worm.entity.y);
    match activity_before_tick {
        WormState::NinjaRopeFiring
        | WormState::NinjaRope
        | WormState::Bungee
        | WormState::JetPack => {
            crate::worms::rope::tick(ctx, id, worm)?;
        }
        WormState::Charging
        | WormState::Firing
        | WormState::WeaponBurstContinuation
        | WormState::PostFireRecovery
        | WormState::WeaponBurstDelay
        | WormState::FirePunchStrike
        | WormState::Kamikaze
        | WormState::PneumaticDrill
        | WormState::BlowTorch
        | WormState::BattleAxe
        | WormState::Teleporting
        | WormState::SuicideBomber => {
            weapons::tick(ctx, id, worm)?;
            if ctx.tasks.get(id).is_none() {
                return Ok(false);
            }
            // Stop the tick when Kamikaze ends, including an Anti-Sink return to Idle.
            if activity_before_tick == WormState::Kamikaze && worm.state() != WormState::Kamikaze {
                commit(ctx, id, worm.clone())?;
                return Ok(false);
            }
        }
        _ => movement::tick(ctx, id, worm, old_animation)?,
    }
    if activity_before_tick == WormState::Teleporting && ctx.logic() >= 95 {
        (position_after_x, position_after_y) = (worm.entity.x, worm.entity.y);
    }
    match worm.state() {
        WormState::FirePunchStrike
        | WormState::Kamikaze
        | WormState::PneumaticDrill
        | WormState::Teleporting
        | WormState::WaitingForNuclearStrike
        | WormState::SuicideBomber
        | WormState::JetPack
        | WormState::NinjaRope
        | WormState::Bungee
        | WormState::Frozen => {}
        WormState::RopeRoll
        | WormState::Jumping
        | WormState::Parachute
        | WormState::Falling
        | WormState::Sliding
        | WormState::UncontrolledFlight
        | WormState::UncontrolledRoll
        | WormState::Drowning
        | WormState::UncontrolledSkimmingRoll => {
            if !active_physics_object(worm) {
                worm.replace_runtime_state(WormState::Idle, ctx, id)?;
                if ctx.logic() >= 44
                    && (ctx.logic() < 494 || worm.body.ninja_rope_projectile_flying == 0)
                {
                    worm.body.rope_use_registered = 0;
                }
            }
        }
        _ if active_physics_object(worm) => {
            worm.replace_runtime_state(WormState::Falling, ctx, id)?
        }
        _ => {}
    }
    // Leaving the torch requests a slope probe before this frame's ground update.
    if worm.state() != WormState::BlowTorch
        && matches!(ctx.tasks.get(id), Some(TaskData::Worm(w)) if w.state() == WormState::BlowTorch)
    {
        crate::worms::runtime::synchronize(ctx, id, worm)?;
    }
    movement::update_slope(ctx, id, worm, position_after_x, position_after_y);
    let x = position_after_x;
    if x < ctx.state.bounds.left - Fix16::from_pixels(8)
        || x > ctx.state.bounds.right + Fix16::from_pixels(8)
    {
        if worm.body.beyond_horizontal_bounds == 0 {
            worm.say(ctx, id, worm.team_speech_line(32));
        }
        if worm.state().retains_weapon_control() {
            worm.replace_runtime_state(WormState::Idle, ctx, id)?;
        }
        worm.body.beyond_horizontal_bounds = 1;
    } else {
        worm.body.beyond_horizontal_bounds = 0;
    }
    Ok(true)
}

fn finish_turn_activity(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
) -> Result<(), StepError> {
    let state = worm.state();
    let control = ctx.state.participants.batty_rope_mode;
    let blocks_turn_resolution = match state {
        WormState::NinjaRope | WormState::Bungee | WormState::Frozen => {
            active_physics_object(worm)
                && (state == WormState::Frozen
                    || control == 0
                    || (control >= 7 && worm.body.controls_current_turn != 0))
        }
        WormState::JetPack => {
            control == 0
                || active_physics_object(worm)
                || (control < 6 && worm.body.controls_current_turn != 0)
        }
        WormState::ManualPlacementPending
        | WormState::Idle
        | WormState::Walking
        | WormState::Aiming
        | WormState::WaitingForNuclearStrike
        | WormState::EmbeddedInTerrain
        | WormState::PlacedAwaitingTurn => false,
        _ => true,
    };
    if blocks_turn_resolution
        || (state.retains_equipped_weapon() && state != WormState::WaitingForNuclearStrike)
    {
        ctx.state.delay_turn_resolution(12);
    }
    if blocks_turn_resolution && !state.retains_equipped_weapon() {
        record_worm_camera_target(ctx, worm);
    }
    if state == WormState::JetPack && !blocks_turn_resolution && control < 6 {
        record_worm_camera_target(ctx, worm);
        if ctx.state.turn_control.turn_resolution_delay_frames.0 >= -12 {
            ctx.state.turn_control.turn_resolution_delay_frames.0 = 12;
        }
    }
    if active_physics_object(worm) {
        ctx.state.handles.touch(worm.handle);
    }
    if !state.retains_equipped_weapon()
        && worm.body.ninja_rope_projectile_flying == 0
        && worm.body.planned_herd_size == 0
    {
        record_mut(ctx.state, worm).weapon_action_in_progress = 0;
    }
    if worm.body.controls_current_turn != 0 && state == WormState::Frozen {
        let team = i32::from(worm.team);
        with_committed(ctx, id, worm, |ctx| {
            ctx.round_manager(&mut Message::new(
                id,
                GameMessageCode::FINISH_TURN_REQUEST,
                &[team],
            ))
        })?;
    }
    laser_frame_rng(ctx, worm);
    Ok(())
}
