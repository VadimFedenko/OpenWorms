use super::*;
use crate::{RoundAnnouncement, worms::WormState};
fn clocks(ctx: &mut GameCtx<'_>) {
    let mut expired = false;
    let s = &mut *ctx.state;
    s.turn_control.round_elapsed_ms.0 = s.turn_control.round_elapsed_ms.0.wrapping_add(20);
    if s.turn_timer_running() {
        let t = &mut s.turn;
        if t.remaining_turn_time_ms != 0 {
            t.remaining_turn_time_ms = t.remaining_turn_time_ms.wrapping_sub(20).max(0);
            expired = t.remaining_turn_time_ms == 0;
        }
        s.turn_control.total_active_turn_time_ms.0 =
            s.turn_control.total_active_turn_time_ms.0.wrapping_add(20);
        if t.round_time_remaining_ms.0 != 0 && !t.placing {
            t.round_time_remaining_ms.0 = t.round_time_remaining_ms.0.wrapping_sub(20).max(0);
            if t.round_time_remaining_ms.0 == 0
                && !s
                    .round_initialization
                    .rules
                    .base
                    .round_ends_when_timer_expires
            {
                let roll = ctx.game_random() & 255;
                ctx.state.turn.turns_until_sudden_death =
                    roll % ctx.state.turn.number_of_teams.max(1) + 1;
            }
        }
    }
    let s = &mut *ctx.state;
    if expired {
        ctx.events.emit(GameEvent::Audio(crate::AudioCue::effect(
            93,
            8,
            crate::SoundOrigin::Screen,
        )))
    }
    if let Some(row) = s.team(s.turn.turn_statistics_team_number) {
        let target = row.crate_bonus_score;
        let t = &mut s.turn;
        t.crate_bonus_score_target = target;
        if t.displayed_crate_bonus_score < target {
            t.displayed_crate_bonus_score = t.displayed_crate_bonus_score.wrapping_add(
                target
                    .wrapping_sub(t.displayed_crate_bonus_score)
                    .wrapping_add(9)
                    / 10,
            )
        }
    }
    let t = &mut s.turn;
    let ms = t.remaining_turn_time_ms;
    let shown = t.smoothed_turn_timer_ms.cast_signed();
    let gap = ms.wrapping_sub(shown);
    t.smoothed_turn_timer_ms = if gap >= 0 {
        shown.wrapping_add(gap.wrapping_add(9) / 10)
    } else {
        ms
    }
    .cast_unsigned();
    let warn = ms < 5000 && t.active_team_number != 0;
    let play_turn_warning = warn && t.turn_warning_sound_played == 0;
    t.turn_timer_warning_phase = t.turn_timer_warning_phase.wrapping_add(1638);
    let tick = warn && !play_turn_warning && t.previous_timer_second != (ms / 1000).cast_unsigned();
    if warn {
        t.turn_warning_sound_played = 1;
        t.previous_timer_second = (ms / 1000).cast_unsigned();
        let tenths = 50i32.wrapping_sub(ms.wrapping_add(999) / 100);
        t.turn_timer_warning_phase = t
            .turn_timer_warning_phase
            .wrapping_add(((tenths << 16) / 500).cast_unsigned());
    }
    let gap = t
        .turn_timer_visibility_target
        .wrapping_sub(t.turn_timer_visibility)
        .cast_signed();
    t.turn_timer_visibility = t
        .turn_timer_visibility
        .wrapping_add_signed(gap.clamp(-3276, 3276));
    let team = t.active_team_number;
    if play_turn_warning {
        lines::voice(ctx, team, 22)
    } else if tick {
        let seconds = ms.wrapping_add(999) / 1000;
        ctx.emit(GameEvent::Audio(crate::AudioCue {
            pitch: Fix16::from_raw(65536 - seconds.wrapping_mul(65536) / 20),
            ..crate::AudioCue::effect(93, 8, crate::SoundOrigin::Screen)
        }));
    }
}
fn terminate_round_update(ctx: &mut GameCtx<'_>, id: TaskId) -> Result {
    ctx.state.delay_turn_resolution(12);
    end::finish_current_turn(ctx, id)?;
    ctx.state.turn.end_of_turn_phase = 1;
    Ok(())
}
fn timeout(ctx: &mut GameCtx<'_>, id: TaskId, state: WormState) -> Result {
    let v = ctx.logic();
    let t = &ctx.state.turn;
    let (team, slot) = (t.active_team_number, t.active_worm_slot);
    if state == WormState::ManualPlacementPending {
        let (x, y) = crate_drops::timeout_point(ctx)?;
        // Direction and mask index are distinct words with the same versioned default.
        let placement_target_default = i32::from(v >= 2);
        let target = crate::messages::TargetClick {
            team,
            slot,
            coordinates: ow_types::pack_target_pixels(x.floor_pixels(), y.floor_pixels()),
            direction: placement_target_default,
            placement_mask_index: placement_target_default,
        };
        ctx.round_manager(&mut target.message(id))?;
        for kind in [M::SPACE_KEY_DOWN, M::SPACE_KEY_UP] {
            ctx.round_manager(&mut Message::new(id, kind, &[team]))?
        }
        if y.floor_pixels() < ctx.state.bounds.bottom_despawn_y {
            ctx.state.set_camera_target(x, y)
        }
        return Ok(());
    }
    if ctx
        .state
        .round_initialization
        .rules
        .extended
        .automatic_end_of_turn_retreat
        == 0
    {
        let speaker = lines::nearest(ctx, team, t.reaction_reference_x, t.reaction_reference_y)
            .unwrap_or(team);
        lines::voice(ctx, speaker, 2);
        return terminate_round_update(ctx, id);
    }
    if v >= 487 && state == WormState::Dead {
        return terminate_round_update(ctx, id);
    }
    let r = &ctx.state.round_initialization.rules.base;
    let sec = if matches!(
        state,
        WormState::RopeRoll
            | WormState::JetPack
            | WormState::NinjaRope
            | WormState::Bungee
            | WormState::Parachute
    ) {
        r.rope_retreat_time_seconds
    } else {
        r.retreat_time_seconds
    };
    let t = &mut ctx.state.turn;
    t.retreat_time_active = 1;
    t.total_retreat_duration_ms = u32::from(sec) * 1000;
    t.turn_timer_visibility_target = 0;
    if v >= 485 {
        for (k, key) in [(21, team), (2, team * 16 + slot)] {
            ctx.send_to_registered_object(
                k,
                key.to_le_bytes()[0],
                &mut Message::new(id, M::TURN_TIMEOUT, &[]),
            )?;
        }
    }
    Ok(())
}
fn active_utilities(ctx: &mut GameCtx<'_>, id: TaskId) -> Result {
    let v = ctx.logic();
    let s = &mut *ctx.state;
    if s.turn.placing && v >= 484 {
        return Ok(());
    }
    let team = s.turn.active_team_number;
    let i = usize::try_from(team - 1).map_err(|_| StepError::Fatal("invalid utility user"))?;
    let record = &mut s.teams.roster[i];
    let a = record.alliance_index;
    let allow = s.teams.manual_worm_placement_phase_pending && v >= 484;
    let inv = &mut s.teams.inventories[a];
    let conserve_instant_utilities = s
        .round_initialization
        .rules
        .extended
        .conserve_instant_utilities
        != 0;
    for w in [67usize, 68] {
        if !allow && inv.weapon_delay_turns_or_lock[w] != 0 || inv.weapon_ammo_counts[w] == 0 {
            continue;
        }
        let bit = 1i32.wrapping_shl(
            s.weapons.weapon_definitions()[w]
                .activation_parameter_word()
                .cast_unsigned(),
        );
        if conserve_instant_utilities && record.active_utility_flags & bit != 0 {
            continue;
        }
        record.active_utility_flags |= bit;
        if !conserve_instant_utilities {
            inv.weapon_ammo_counts[w] = 0
        } else if inv.weapon_ammo_counts[w] > 0 {
            inv.weapon_ammo_counts[w] -= 1
        }
    }
    let t = &mut s.turn;
    let n = inv.weapon_ammo_counts[69];
    if (allow || inv.weapon_delay_turns_or_lock[69] == 0) && n != 0 {
        if !conserve_instant_utilities {
            inv.weapon_ammo_counts[69] = 0
        }
        let limit = i32::from(
            s.round_initialization
                .rules
                .extended
                .double_time_stack_limit,
        );
        let prior = t.double_time_activations.cast_signed();
        if limit == 0 || prior < limit {
            let amount = if v < 494 {
                1
            } else if limit != 0 && (n < 0 || n > limit - prior) {
                limit - prior
            } else {
                n
            };
            t.double_time_activations = t.double_time_activations.wrapping_add(1);
            let count = t.double_time_activations;
            if count == 0 {
                return Err(StepError::Fatal("utility count overflow"));
            }
            if amount >= 0 {
                if v >= 210 {
                    t.retreat_time_remaining_ms = t.retreat_time_remaining_ms.wrapping_add(
                        amount
                            .cast_unsigned()
                            .wrapping_mul(t.retreat_time_remaining_ms)
                            / count,
                    )
                }
                if v < 43 || t.smoothed_turn_timer_ms.cast_signed() < 32768000 {
                    let ms = t.remaining_turn_time_ms;
                    t.remaining_turn_time_ms =
                        ms.wrapping_add(amount.wrapping_mul(ms).wrapping_div(count.cast_signed()))
                }
            } else {
                if t.retreat_time_remaining_ms.cast_signed() > 0 {
                    t.retreat_time_remaining_ms = 0x7fffffff
                }
                t.remaining_turn_time_ms = i32::MAX
            }
            if v >= 484 {
                ctx.round_manager(
                    &mut crate::messages::TimerScale {
                        team,
                        numerator: amount,
                        denominator: count.cast_signed(),
                    }
                    .message(id),
                )?
            }
            let s = &mut *ctx.state;
            s.turn.double_time_activations = s
                .turn
                .double_time_activations
                .wrapping_add_signed(amount.wrapping_sub(1));
            if conserve_instant_utilities && n >= amount {
                s.teams.inventories[a].weapon_ammo_counts[69] = n.wrapping_sub(amount)
            }
        }
    }
    let s = &mut *ctx.state;
    let inv = &mut s.teams.inventories[a];
    let t = &mut s.turn;
    if (allow || inv.weapon_delay_turns_or_lock[70] == 0) && inv.weapon_ammo_counts[70] != 0 {
        if !conserve_instant_utilities {
            inv.weapon_ammo_counts[70] = 0
        }
        if t.crate_shower_utility_activated == 0 {
            t.crate_shower_utility_drop_timer_ms = 0;
            t.remaining_crate_shower_utility_crates =
                u32::from(s.round_initialization.rules.extended.maximum_crates_on_map);
            t.crate_shower_utility_activated = 1;
            if conserve_instant_utilities && inv.weapon_ammo_counts[70] > 0 {
                inv.weapon_ammo_counts[70] -= 1
            }
        }
    }
    Ok(())
}
fn run(ctx: &mut GameCtx<'_>, id: TaskId) -> Result<bool> {
    let team = ctx.state.turn.active_team_number;
    let slot = ctx.state.turn.active_worm_slot;
    if team != 0 {
        if turn::uncontrolled(ctx.state, team, slot) {
            let sync = &mut ctx.state.transient.turn_checksum_checkpoint;
            if !sync.checksum_expected {
                sync.arm_pending = true
            }
        }
        active_utilities(ctx, id)?;
        let active_utility_flags = ctx.state.team(team).unwrap().active_utility_flags;
        if active_utility_flags & crate::state::Team::UTILITY_DAMAGE_X2 != 0 {
            ctx.state.turn_control.damage_multiplier = 2
        }
        if active_utility_flags & crate::state::Team::UTILITY_LOW_GRAVITY != 0 {
            ctx.state.turn_control.gravity_percentage = 50
        } else if ctx.logic() >= 29 {
            ctx.state.turn_control.gravity_percentage = 100
        }
    }
    let s = &mut *ctx.state;
    s.gravity = Fix16::from_raw(
        s.turn_control
            .gravity_percentage
            .wrapping_mul(s.round_initialization.rules.extended.gravity.raw())
            / 100,
    );
    if team == 0 {
        return Ok(false);
    }
    if s.turn.control_of_worm_ended == 0 && s.turn.remaining_crate_shower_utility_crates != 0 {
        crate_drops::update_crate_shower_utility(ctx, id)?
    }
    let s = &mut *ctx.state;
    let w = s
        .worm(team, slot)
        .ok_or(StepError::Fatal("active worm missing"))?;
    let lost_control_ends_turn = (w.unsettled_damage != 0 || turn::uncontrolled(s, team, slot))
        && s.round_initialization
            .rules
            .extended
            .loss_of_control_keeps_turn
            == 0;
    if lost_control_ends_turn || w.state() == WormState::Dead {
        if lost_control_ends_turn && s.transient.turn_checksum_checkpoint.checksum_expected {
            s.transient.turn_checksum_checkpoint.arm_pending = true
        }
        terminate_round_update(ctx, id)?;
        return Ok(true);
    }
    let free = w.weapon_action_in_progress == 0;
    let t = &mut s.turn;
    if t.retreat_time_active != 0 && free {
        t.retreat_time_active = 0;
        t.retreat_timer_expired = 0;
        t.retreat_time_remaining_ms = t
            .total_retreat_duration_ms
            .cast_signed()
            .max(1)
            .cast_unsigned();
        ctx.send_to_registered_object(
            21,
            team.to_le_bytes()[0],
            &mut Message::new(id, M::DISABLE_WORM_ACTIONS, &[]),
        )?;
        ctx.round_manager(&mut Message::new(id, M::BEGIN_RETREAT_TIME, &[team]))?;
        return Ok(true);
    }
    if t.retreat_time_remaining_ms != 0 {
        t.retreat_time_remaining_ms = t.retreat_time_remaining_ms.wrapping_sub(20);
        if t.retreat_time_remaining_ms.cast_signed() <= 0 {
            ctx.round_manager(&mut Message::new(id, M::WORM_ACTION_COMPLETE, &[team]))?;
            let t = &mut ctx.state.turn;
            t.retreat_timer_expired = 1;
            t.retreat_time_remaining_ms = 0;
            t.control_of_worm_ended = 1;
            return Ok(true);
        }
    }
    if t.retreat_timer_expired != 0 && s.team(team).is_some_and(|r| r.active_projectile_count == 0)
    {
        terminate_round_update(ctx, id)?;
        return Ok(true);
    }
    Ok(false)
}
fn clear_damage(s: &mut RoundSimulationState) {
    s.teams.checkpoint_invalidation_kills = 0;
    s.teams.checkpoint_invalidation_damage = 0
}
fn sudden_death_update(ctx: &mut GameCtx<'_>, id: TaskId) -> Result {
    let v = ctx.logic();
    let r = &ctx.state.round_initialization.rules.base;
    let nuclear = r.sudden_death_nuclear_strike;
    let rise = i32::from(r.sudden_death_water_rise_px_per_turn);
    let health_loss = i32::from(r.sudden_death_damage_per_turn_or_one_hp);
    ctx.emit(GameEvent::Audio(crate::AudioCue::effect(
        94,
        8,
        crate::SoundOrigin::Screen,
    )));
    lines::random(ctx, 23, 1699);
    ctx.deliver_task_message(id, &mut Message::new(id, M::SUDDEN_DEATH, &[]))?;
    if nuclear {
        ctx.round_manager(&mut Message::new(id, M::SET_CAMERA_FOCUS_HOLD, &[]))?;
        let x = Fix16::from_raw(
            Fix16::from_pixels(i32::from(ctx.state.landscape.collision_mask.width())).raw() / 2,
        );
        ctx.state
            .set_camera_target(x, Fix16::from_pixels(ctx.state.water_surface_y_px));
        ctx.round_manager(
            &mut crate::messages::WaterRise {
                pixels: rise,
                seconds: 8,
            }
            .message(id),
        )?;
        ctx.round_manager(&mut Message::new(id, M::SCREEN_FLASH, &[8]))?;
        ctx.emit(GameEvent::Audio(crate::AudioCue::effect(
            7,
            8,
            crate::SoundOrigin::Screen,
        )));
        if health_loss > 0 {
            ctx.round_manager(
                &mut crate::messages::Poison {
                    amount: health_loss,
                    mask: if v >= 168 { 4 } else { 2 },
                    source: 0,
                }
                .message(id),
            )?
        }
    } else if health_loss < 0 {
        ctx.deliver_task_message(
            id,
            &mut Message::new(id, M::REDUCE_WORM_ENERGY, &[health_loss]),
        )?;
        clear_damage(ctx.state)
    }
    let s = &mut *ctx.state;
    if v < 2
        && s.round_initialization
            .rules
            .extended
            .sudden_death_disables_worm_select
            != 0
    {
        s.round_initialization.rules.base.worm_selection_mode = 0
    }
    s.turn.turns_until_sudden_death = 0;
    s.turn.sudden_death = 1;
    if !nuclear {
        s.turn.pending_water_rise = 1
    }
    s.turn.poison_health_tick_pending = 1;
    s.turn.round_time_remaining_ms.0 = 0;
    ctx.events.emit(GameEvent::Audio(crate::AudioCue {
        clip: crate::AudioClip::LoopTrack(if nuclear { 12 } else { 13 }),
        ..Default::default()
    }));
    s.delay_turn_resolution(50);
    Ok(())
}
fn before(ctx: &mut GameCtx<'_>, id: TaskId) -> Result {
    if end::announce_pending_enemy_kills(ctx)? {
        return Ok(());
    }
    if end::react_to_game_event(ctx)? {
        ctx.state.delay_turn_resolution(100);
        return Ok(());
    }
    let v = ctx.logic();
    let s = &mut *ctx.state;
    s.turn.turn_statistics_team_number = 0;
    s.turn.turn_statistics_worm_slot = 0;
    s.turn_control.damage_multiplier = 1;
    if s.turn.end_of_turn_phase.cast_signed() <= 1 {
        ctx.deliver_task_message(id, &mut Message::new(id, M::END_CURRENT_TURN, &[]))?
    }
    let t = &mut ctx.state.turn;
    if v >= 92 {
        t.end_of_turn_phase = t.end_of_turn_phase.wrapping_add(1)
    }
    if t.poison_health_tick_pending != 0
        && (!(168..392).contains(&v) || t.turns_until_sudden_death == 0)
    {
        ctx.round_manager(&mut Message::new(id, M::APPLY_POISON_HEALTH_TICK, &[]))?;
        ctx.state.turn.poison_health_tick_pending = 0;
        return Ok(());
    }
    let r = &ctx.state.round_initialization.rules.base;
    if t.pending_water_rise != 0 && (v < 121 || r.sudden_death_water_rise_px_per_turn != 0) {
        let health_loss = r.sudden_death_damage_per_turn_or_one_hp;
        let nuclear = r.sudden_death_nuclear_strike;
        let pixels = i32::from(r.sudden_death_water_rise_px_per_turn);
        ctx.round_manager(&mut crate::messages::WaterRise { pixels, seconds: 1 }.message(id))?;
        ctx.state.turn.pending_water_rise = 0;
        if health_loss > 0 && !nuclear {
            ctx.deliver_task_message(
                id,
                &mut Message::new(id, M::REDUCE_WORM_ENERGY, &[i32::from(health_loss)]),
            )?;
            clear_damage(ctx.state)
        }
        return Ok(());
    }
    let placing = turn::has_unplaced_worms(ctx.state);
    let s = &mut *ctx.state;
    if s.turn.turns_until_sudden_death != 0 && !placing {
        s.turn.turns_until_sudden_death -= 1;
        if s.turn.turns_until_sudden_death.cast_signed() <= 0 {
            return sudden_death_update(ctx, id);
        }
    }
    if s.turn.pending_crate_drop && !placing {
        let next = turn::select_next_team(s, turn::CursorUpdate::SaveCurrent);
        let e = &s.round_initialization.rules.extended;
        let n = if e.rubberworm_crate_rate == 0 {
            1
        } else if e.rubberworm_crate_shower == 0 {
            e.rubberworm_crate_rate
        } else {
            0
        };
        let announce_drop =
            e.rubberworm_crate_rate == 0 || s.round_initialization.rules.version.emulation == 4;
        let mut dropped = false;
        for i in 0..n {
            dropped |= crate_drops::release_supply_crate(ctx, id, next, i == 0 && announce_drop)?
        }
        if dropped {
            let s = &mut *ctx.state;
            s.turn.pending_crate_drop = false;
            s.turn.turn_start_crate_drop_pending = 1;
            s.turn_control.gravity_percentage = 100;
            return Ok(());
        }
    }
    let s = &mut *ctx.state;
    if !placing {
        s.turn.setup_pending = false;
        if s.turn.round_initialization_pending {
            ctx.events.emit(GameEvent::Audio(crate::AudioCue::effect(
                45,
                8,
                crate::SoundOrigin::Screen,
            )));
            s.turn.round_initialization_pending = false;
            s.delay_turn_resolution(50)
        }
    }
    s.turn.end_of_turn_phase = 0;
    let team = turn::select_next_team(s, turn::CursorUpdate::ApplyScheduled);
    if team == 0 {
        return Err(StepError::Fatal("no team eligible to play"));
    }
    turn::start(ctx, id, team)?;
    let t = &mut ctx.state.turn;
    if t.sudden_death != 0 {
        t.pending_water_rise = 1
    }
    t.poison_health_tick_pending = 1;
    t.pending_crate_drop = true;
    Ok(())
}
fn show_standings_and_wait(s: &mut RoundSimulationState) -> bool {
    s.turn.standings_slide_target = 65536;
    s.turn.standings_slide == 65536
}
pub(super) fn advance_turn_state(ctx: &mut GameCtx<'_>, id: TaskId) -> Result {
    clocks(ctx);
    let t = &ctx.state.turn;
    if t.active_team_number != 0
        && t.remaining_turn_time_ms == 0
        && t.control_of_worm_ended == 0
        && t.retreat_time_active == 0
        && t.retreat_time_remaining_ms == 0
        && t.timer_paused == 0
        && let Some(w) = ctx.state.active_worm_record()
        && w.weapon_action_in_progress == 0
    {
        return timeout(ctx, id, w.state());
    }
    if run(ctx, id)? {
        return Ok(());
    }
    if ctx.state.turn_control.turn_resolution_delay_frames.0 != 0 {
        return Ok(());
    }
    ctx.state.turn.turn_start_crate_drop_pending = 0;
    let s = &*ctx.state;
    let t = &s.turn;
    if t.active_team_number != 0 {
        if end::round_finished(s) {
            return end::finish_current_turn(ctx, id);
        }
        if t.control_of_worm_ended == 0 {
            if t.retreat_time_active == 0
                && t.retreat_time_remaining_ms == 0
                && turn::damaged(s)
                && let Some(w) = s.active_worm_record()
                && w.weapon_action_in_progress == 0
                && (ctx.logic() < 231 || !w.state().uses_transport_controls())
            {
                let team = t.active_team_number;
                ctx.round_manager(&mut Message::new(id, M::WORM_ACTION_COMPLETE, &[team]))?;
                ctx.state.turn.control_of_worm_ended = 1
            }
            return Ok(());
        }
    }
    if t.retreat_time_remaining_ms != 0 {
        return Ok(());
    }
    end::invalidate_turn_checkpoint(ctx.state);
    if end::surrender_loss_recorded(ctx, id)? || end::surrendered_without_protection(ctx, id)? {
        return Ok(());
    }
    if turn::damaged(ctx.state) {
        if show_standings_and_wait(ctx.state) {
            end::display_damage(ctx, id)?;
            clear_damage(ctx.state)
        }
        return Ok(());
    }
    if let Some(swap) = team_standings::find_health_bar_swap(ctx.state) {
        if show_standings_and_wait(ctx.state) {
            team_standings::start_health_bar_swap(ctx.state, swap);
        }
        return Ok(());
    }
    if turn::standing_dead(ctx.state) {
        let s = &mut *ctx.state;
        s.random
            .suppress_grouped_camera_tracking_for_global_weapon_event = 0;
        if s.turn.active_team_number == 0 {
            s.turn_control.damage_multiplier = 1;
            s.turn_control.gravity_percentage = 100
        }
        s.transient.turn_checksum_checkpoint.checksum_expected = false;
        clear_damage(s);
        s.turn.standings_slide_target = 65536;
        return end::collapse_worm_body(ctx, id);
    }
    if !ctx.state.transient.lines.is_empty() {
        return Ok(());
    }
    if let Some(removal) = team_standings::find_removable_health_bar(ctx.state) {
        if show_standings_and_wait(ctx.state) {
            team_standings::start_health_bar_removal(ctx.state, removal);
        }
        return Ok(());
    }
    if ctx.state.turn.round_finished != 0 {
        return Ok(());
    }
    if end::round_finished(ctx.state) {
        if end::announce_pending_enemy_kills(ctx)? {
            return Ok(());
        }
        if end::surrender_absent(ctx, id)? {
            ctx.state.delay_turn_resolution(50);
            return Ok(());
        }
        if ctx.state.turn.victory_announcement_team_cursor != 0 {
            ctx.round_manager(&mut Message::new(id, M::ROUND_FINISHED, &[]))?;
            if !end::announce_standing(ctx, id)? {
                ctx.state.turn.round_finished = 1
            }
            return Ok(());
        }
        let t = &mut ctx.state.turn;
        t.victory_announcement_team_cursor = 1;
        t.end_of_turn_phase = 0;
        t.control_of_worm_ended = 0;
        let team = t.turn_reaction_team_number.cast_signed();
        if end::surviving_alliance_count(ctx.state) == 0 {
            if team != 0 {
                lines::voice(ctx, team, 2)
            }
            lines::random(ctx, 23, 1697);
            ctx.emit(GameEvent::RoundAnnouncement(RoundAnnouncement::Draw));
            ctx.state.delay_turn_resolution(150)
        }
        return Ok(());
    }
    if ctx.state.turn.end_of_turn_phase != 0 {
        return before(ctx, id);
    }
    if ctx.state.turn.control_of_worm_ended != 0 {
        let team = ctx.state.turn.active_team_number;
        ctx.state.turn.control_of_worm_ended = 0;
        ctx.round_manager(&mut Message::new(id, M::WORM_ACTION_AVAILABLE, &[team]))?;
        ctx.state
            .transient
            .turn_checksum_checkpoint
            .checksum_expected = false;
    }
    Ok(())
}
