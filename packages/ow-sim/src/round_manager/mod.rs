//! Turn manager. Dispatch is synchronous including messages sent back from
//! a worm during a traversal of its team's children.
use crate::{
    GameCtx, GameEvent, GameMessageCode as M, Message, RoundSimulationState, StepError,
    tasks::TaskId, weapons::WeaponActivationType,
};
use ow_types::{Fix16, TeamNumber, WeaponCode};

mod end;
mod turn;
mod update;
pub(crate) use end::round_finished;
mod crate_drops;
mod frame;
pub(crate) mod lines;
mod scales;
pub(crate) mod team_standings;
pub(crate) use crate_drops::rubberworm_crate_shower;
pub(crate) use turn::next_owner;
type Result<T = ()> = core::result::Result<T, StepError>;

pub(crate) fn calculate_retreat_duration_ms(
    s: &RoundSimulationState,
    weapon: i32,
    previous: u32,
    state: Option<i32>,
) -> u32 {
    let Some(def) = s.weapons.get(WeaponCode(weapon)) else {
        return 0;
    };
    let v = s.round_initialization.rules.version.logic.0;
    let r = &s.round_initialization.rules.base;
    let time = def.retreat_duration().0;
    let mut length = if time < 0 {
        0
    } else {
        let floor = if v >= 31 {
            i32::from(r.retreat_time_seconds) * 1000
        } else {
            previous.cast_signed()
        };
        (time.wrapping_mul(1000) / 1000).max(floor)
    };
    if matches!(state, Some(120 | 123..=125))
        || state == Some(115)
            && v >= 371
            && s.round_initialization
                .rules
                .extended
                .rope_roll_drop_permissions
                != 0
    {
        length = length.max(i32::from(r.rope_retreat_time_seconds) * 1000)
    }
    length.cast_unsigned()
}
fn set_retreat(s: &mut RoundSimulationState, w: i32) {
    let t = &s.turn;
    s.turn.total_retreat_duration_ms = calculate_retreat_duration_ms(
        s,
        w,
        t.total_retreat_duration_ms,
        s.active_worm_record().map(|w| w.state_code),
    );
}
fn record_credited_turn_damage(ctx: &mut GameCtx<'_>, id: TaskId, msg: &mut Message) -> Result {
    let s = &mut *ctx.state;
    let (team, worm) = (
        s.turn.turn_statistics_team_number,
        s.turn.turn_statistics_worm_slot,
    );
    let loss = crate::messages::EnergyLoss::read(msg);
    let (victim_team, victim_worm_slot, amount) =
        (loss.team, loss.slot, loss.amount.cast_unsigned());
    if loss.credit == 0 || s.worm(team, worm).is_none() {
        return Ok(());
    }
    let ally =
        s.team(team).map(|t| t.alliance_index) == s.team(victim_team).map(|t| t.alliance_index);
    let Some(w) = s.worm_mut(victim_team, victim_worm_slot) else {
        return Ok(());
    };
    let dead = w.health == 0;
    w.recorded_damage_received = w.recorded_damage_received.wrapping_add(amount);
    if !ally {
        w.last_enemy_attacker_team = team.cast_unsigned();
        w.last_enemy_attacker_worm = worm.cast_unsigned()
    }
    s.teams.checkpoint_invalidation_kills = s
        .teams
        .checkpoint_invalidation_kills
        .wrapping_add(dead.into());
    s.teams.checkpoint_invalidation_damage =
        s.teams.checkpoint_invalidation_damage.wrapping_add(amount);
    let source = s.worm_mut(team, worm).unwrap();
    if ally {
        source.allied_damage_inflicted = source.allied_damage_inflicted.wrapping_add(amount);
        source.allied_worms_killed = source.allied_worms_killed.wrapping_add(dead.into())
    } else {
        source.enemy_damage_inflicted = source.enemy_damage_inflicted.wrapping_add(amount);
        source.enemy_worms_killed = source.enemy_worms_killed.wrapping_add(dead.into());
        source.pending_enemy_kill_announcements = source
            .pending_enemy_kill_announcements
            .wrapping_add(dead.into())
    }
    let revenge = source.last_enemy_attacker_team == victim_team.cast_unsigned()
        && source.last_enemy_attacker_worm == victim_worm_slot.cast_unsigned();
    let t = &mut s.turn;
    if t.largest_hit_victim_team == 0 || amount > t.largest_hit_damage {
        t.largest_hit_damage = amount;
        t.largest_hit_victim_team = victim_team.cast_unsigned()
    }
    if revenge {
        t.revenge_team = team.cast_unsigned()
    }
    if ally {
        if (team, worm) == (victim_team, victim_worm_slot) {
            t.self_damage_team = team.cast_unsigned()
        } else {
            t.friendly_fire_team = team.cast_unsigned()
        }
    }
    t.recorded_turn_damage = t.recorded_turn_damage.wrapping_add(amount);
    t.recorded_turn_kills = t.recorded_turn_kills.wrapping_add(dead.into());
    ctx.deliver_task_message(id, msg)
}
fn handle_weapon_turn_event(ctx: &mut GameCtx<'_>, id: TaskId, m: &mut Message) -> Result {
    let attack_was_used = m.kind == M::WEAPON_ATTACK_USED;
    let attack = crate::messages::WeaponAttack::read(m);
    let kind = if attack_was_used {
        attack.weapon
    } else {
        crate::messages::Holster::read(m).weapon
    };
    let Some(def) = ctx.state.weapons.get(WeaponCode(kind)) else {
        return Ok(());
    };
    let (ends_turn, starts_retreat, activation_type, weapon_subtype) = (
        def.normally_ends_turn(),
        def.starts_retreat_time(),
        def.activation_type(),
        def.subtype(),
    );
    let keep_turn_after_weapon_use = ctx
        .state
        .round_initialization
        .rules
        .extended
        .weapon_use_keeps_turn
        != 0;
    if !attack_was_used {
        if starts_retreat && (ctx.state.turn.placing || !keep_turn_after_weapon_use) {
            ctx.state.turn.retreat_time_active = 1;
            if activation_type != WeaponActivationType::Throw
                || weapon_subtype == 0
                || ctx.logic() < 371
            {
                set_retreat(ctx.state, kind)
            }
            ctx.state.turn.turn_timer_visibility_target = 0;
        }
        return ctx.deliver_task_message(id, m);
    }
    if attack.herd == 0 || ctx.logic() < 371 {
        set_retreat(ctx.state, kind)
    }
    if ends_turn {
        let team = ctx.state.turn.active_team_number;
        if let Some(row) = ctx.state.team_mut(team) {
            row.active_utility_flags &= !crate::state::Team::UTILITY_INVISIBILITY
        }
        let t = &ctx.state.turn;
        if t.control_of_worm_ended == 0
            && t.retreat_time_active == 0
            && attack.shots != attack.limit
            && !keep_turn_after_weapon_use
        {
            ctx.round_manager(&mut Message::new(id, M::WORM_ACTION_COMPLETE, &[team]))?;
            ctx.state.turn.control_of_worm_ended = 1;
        }
        ctx.state.turn.turn_ending_weapon_used = 1;
    }
    ctx.deliver_task_message(id, m)?;
    let s = &mut *ctx.state;
    if starts_retreat
        && (s.turn.placing || !keep_turn_after_weapon_use)
        && crate::messages::WeaponAttack::read(m).burst_index == 1
        && !s.transient.turn_checksum_checkpoint.checksum_expected
    {
        s.transient.turn_checksum_checkpoint.arm_pending = true
    }
    if ends_turn {
        s.turn.attack_statistics_pending = 1
    }
    if activation_type == WeaponActivationType::Spacebar && weapon_subtype == 15 {
        s.turn_control.worm_selection_enabled_this_turn = true
    }
    Ok(())
}
pub(crate) fn notify(ctx: &mut GameCtx<'_>, m: &Message) {
    ctx.emit(GameEvent::Notification {
        sender: m.sender,
        kind: m.kind,
        words: m.words.to_vec(),
    })
}
fn active_utility(ctx: &mut GameCtx<'_>, id: TaskId, m: &Message) -> Result {
    let command = crate::messages::WormCommand::read(m);
    let code = command.value;
    match code {
        67 | 68 => {
            if code == 67 {
                ctx.state.turn_control.damage_multiplier = 2
            } else {
                notify(ctx, m)
            }
            let bit = ctx
                .state
                .weapons
                .get(WeaponCode(code))
                .unwrap()
                .activation_parameter_word();
            if let Some(t) = ctx.state.team_mut(command.team) {
                t.active_utility_flags |= 1i32.wrapping_shl(bit.cast_unsigned())
            }
        }
        69 => {
            let limit = ctx
                .state
                .round_initialization
                .rules
                .extended
                .double_time_stack_limit;
            let n = ctx.state.turn.double_time_activations;
            if limit == 0 || n < u32::from(limit) {
                let n = n.wrapping_add(1);
                ctx.state.turn.double_time_activations = n;
                if ctx.logic() >= 484 {
                    ctx.round_manager(
                        &mut crate::messages::TimerScale {
                            team: ctx.state.turn.active_team_number,
                            numerator: 1,
                            denominator: n.cast_signed(),
                        }
                        .message(id),
                    )?
                }
            }
        }
        _ => {}
    }
    Ok(())
}
pub(crate) fn handle_message(ctx: &mut GameCtx<'_>, id: TaskId, m: &mut Message) -> Result {
    let v = ctx.logic();
    // Deliver public events once at the manager, before a nested handler
    // can change the payload or remove the sender.
    if matches!(
        m.kind,
        M::WORM_ENERGY_LOST
            | M::WEAPON_ATTACK_USED
            | M::WEAPON_HOLSTERED
            | M::BEGIN_WORM_TURN
            | M::WORM_TURN_BEGAN
            | M::FINISH_WORM_TURN
            | M::BEGIN_RETREAT_TIME
            | M::RETREAT_TIME_EXPIRED
            | M::WORM_ACTION_COMPLETE
            | M::WORM_ACTION_AVAILABLE
            | M::TEAM_FORCED_OUT
            | M::UPDATE_WIND_STRENGTH
            | M::RAISE_WATER_LEVEL
            | M::ROUND_FINISHED
            | M::DISPLAY_DAMAGE_NUMBER
            | M::WORM_DEATH
            | M::CRATE_PICKUP
    ) {
        notify(ctx, m)
    }
    let a = m.word(0);
    let s = &mut *ctx.state;
    let t = &mut s.turn;
    match m.kind {
        M::BEFORE_PHYSICS_TICK => {
            t.during_simulation_frame = 1;
            ctx.deliver_task_message(id, m)?;
            crate::physics::step(ctx)?
        }
        M::SIMULATION_FRAME_END => {
            let session = s.round_initialization.session;
            if session.playback && t.turn_start_crate_drop_pending != 0 && !session.online_replay {
                t.crate_drop_occurred_since_input_poll = 0
            }
            ctx.deliver_task_message(id, m)?;
            frame::update_frame_effects_and_standings(ctx, id)?;
            ctx.state.turn.during_simulation_frame = 0;
            update::advance_turn_state(ctx, id)?;
            if ctx.state.turn_control.turn_resolution_delay_frames.0 == 0
                && ctx.state.transient.online_settle_delay_frames.0 == 0
                && !session.suppress_online_settle_auto_finish
                && session.playback
                && session.online_replay
            {
                ctx.state.random.round_end_result_code = 8
            }
        }
        M::WORM_DEATH => {
            if t.turn_statistics_team_number != 0 {
                t.worm_death_recorded = 1
            }
        }
        M::BASEBALL_BAT_HOME_RUN => {
            let pair = (t.turn_statistics_team_number, t.turn_statistics_worm_slot);
            if let Some(w) = s.worm_mut(pair.0, pair.1) {
                w.baseball_bat_home_runs = w.baseball_bat_home_runs.wrapping_add(1)
            }
        }
        M::APPLY_EXPLOSION => {
            let blast = crate::physics::BlastParameters::from_message(m);
            t.reaction_reference_x = blast.x;
            t.reaction_reference_y = blast.y;
            ctx.deliver_task_message(id, m)?
        }
        M::REPORT_BLAST_HIT_PERCENTAGE => {
            if t.turn_statistics_team_number != 0
                && v < 78
                && let Some(i) = [100, 80, 65, 50].iter().position(|&n| a >= n)
            {
                t.legacy_blast_reaction_teams_by_hit_tier[i] =
                    t.turn_statistics_team_number.cast_unsigned()
            }
        }
        M::FINISH_TURN_REQUEST => {
            if t.active_team_number != 0 {
                if t.turn_ending_weapon_used == 0 {
                    let team = t.active_team_number;
                    lines::play_coward_taunt(ctx, team)
                }
                ctx.state.delay_turn_resolution(12);
                end::finish_current_turn(ctx, id)?;
                ctx.state.turn.end_of_turn_phase = 1
            }
        }
        M::TEAM_FORCED_OUT => {
            let playing = t.active_team_number == a;
            ctx.deliver_task_message(id, m)?;
            if playing {
                end::finish_current_turn(ctx, id)?;
                ctx.state.turn.end_of_turn_phase = 1;
                ctx.state.delay_turn_resolution(12)
            }
            lines::play_coward_taunt(ctx, a)
        }
        M::WEAPON_SELECTION if t.retreat_time_active != 0 && v >= 487 => {}
        M::SUDDEN_DEATH => {
            if !s
                .round_initialization
                .rules
                .base
                .round_ends_when_timer_expires
            {
                t.turns_until_sudden_death = 1
            }
            t.round_time_remaining_ms.0 = 0
        }
        M::CONTROL_NEXT_WORM => {
            if !s.turn_control.worm_selection_enabled_this_turn
                || a != t.active_team_number
                || v >= 484 && t.placing
            {
                return Ok(());
            }
            let slot = t.active_worm_slot;
            if s.worm(a, slot)
                .is_none_or(|w| w.weapon_action_in_progress != 0)
            {
                return Ok(());
            }
            ctx.emit(GameEvent::CameraFocusHold(0));
            ctx.deliver_task_message(id, m)?;
            if ctx.state.random.round_end_result_code != 6 {
                let slot = ctx.state.team(a).map_or(0, |t| t.worm_in_control);
                ctx.state.turn.active_worm_slot = slot;
                turn::locate_team_turn(ctx, a, slot);
                ctx.state.turn.turn_statistics_team_number = a;
                ctx.state.turn.turn_statistics_worm_slot = slot;
            }
        }
        M::DISPLAY_DAMAGE_NUMBER => {
            ctx.deliver_task_message(id, m)?;
            if end::react_to_game_event(ctx)? && v >= 168 {
                let s = &mut *ctx.state;
                s.turn_control.turn_resolution_delay_frames.0 =
                    s.turn_control.turn_resolution_delay_frames.0.min(-100);
                s.transient.online_settle_delay_frames.0 =
                    s.transient.online_settle_delay_frames.0.min(-100)
            }
            ctx.state.turn.reaction_processed = 1;
        }
        M::GAME_KEY_DOWN => {
            if t.standings_hide_delay_frames == 0 {
                t.standings_hide_delay_frames = 50
            }
            if s.round_initialization
                .rules
                .extended
                .worm_selection_never_cancelled
                == 0
            {
                s.turn_control.worm_selection_enabled_this_turn = false
            }
            ctx.deliver_task_message(id, m)?
        }
        M::WORM_ENERGY_LOST => record_credited_turn_damage(ctx, id, m)?,
        M::WEAPON_ATTACK_USED | M::WEAPON_HOLSTERED => handle_weapon_turn_event(ctx, id, m)?,
        M::CRATE_PICKUP_BONUS => {
            let bonus = crate::messages::CrateBonus::read(m);
            let team = t.turn_statistics_team_number;
            if let Some(record) = s.team_mut(team) {
                record.crate_bonus_score = record.crate_bonus_score.wrapping_add(bonus.points);
                ctx.deliver_task_message(id, m)?;
                let time = &mut ctx.state.turn.remaining_turn_time_ms;
                *time = time.wrapping_add(bonus.extra_seconds.wrapping_mul(1000))
            }
        }
        M::PAUSE_TURN_TIMER_FOR_HOT_SEAT => t.timer_paused = 1,
        M::TEAM_IS_READY => t.timer_paused = 0,
        M::UTILITY_ACTIVATED => active_utility(ctx, id, m)?,
        M::TURN_TIMER_EXTENDED => {
            let projectiles = ctx
                .tasks
                .projectile_listener()
                .ok_or(StepError::Fatal("missing projectile listener"))?;
            ctx.deliver_task_message(projectiles, m)?;
        }
        M::LEGACY_CHEAT_ACTIVATED if v < -1 => match a {
            1 => ctx.state.random.sheep_heaven_enabled = 1,
            3 => ctx.state.random.blood_enabled = 1,
            4 => ctx.state.random.god_worms_enabled = 1,
            _ => {}
        },
        M::SET_CAMERA_FOCUS_HOLD => ctx.emit(GameEvent::CameraFocusHold(a.wrapping_neg())),
        M::WEAPON_SELECTION | M::BEGIN_WORM_TURN | M::WORM_SELECTION => {
            ctx.emit(GameEvent::CameraFocusHold(0));
            ctx.deliver_task_message(id, m)?
        }
        M::ROUND_FINISHED => {
            ctx.deliver_task_message(id, m)?;
            ctx.state.turn.round_end_crowd_loop_active = 1
        }
        M::UPDATE_WIND_STRENGTH => {
            s.wind = Fix16::from_raw(crate::messages::WindChange::read(m).strength);
            ctx.deliver_task_message(id, m)?
        }
        M::HUD_STATUS_MESSAGE => lines::receive_task_message(ctx, m),
        M::RAISE_WATER_LEVEL => {
            let rise = crate::messages::WaterRise::read(m);
            t.water_rise_duration_seconds = rise.seconds;
            t.water_rise_start_y_fixed = Fix16::from_pixels(s.water_surface_y_px);
            t.water_rise_target_y_fixed =
                Fix16::from_pixels(s.water_surface_y_px.wrapping_sub(rise.pixels)).max(Fix16::ZERO);
            t.water_rise_phase_fixed_or_inactive = 0;
            s.delay_turn_resolution(12)
        }
        M::SCREEN_FLASH => {
            notify(ctx, m);
            lines::queue_radiation_status(ctx);
            ctx.state.turn.flash_duration_seconds = a;
            ctx.state.turn.screen_flash_phase_fixed_or_inactive = 0
        }
        M::WEAPON_RAIN_EVENT | M::EARTHQUAKE => {
            notify(ctx, m);
            ctx.state
                .random
                .suppress_grouped_camera_tracking_for_global_weapon_event = 1;
            if ctx
                .state
                .participants
                .announce_global_weapon_events_in_status_queue
            {
                lines::event(ctx, m.kind == M::EARTHQUAKE)
            }
            let t = &mut ctx.state.turn;
            if m.kind == M::WEAPON_RAIN_EVENT {
                let rain = crate::messages::WeaponRain::read(m);
                t.weapon_rain_owner_team = rain.team;
                t.remaining_rain_projectiles = rain.count;
                t.time_until_next_rain_projectile_ms = 0;
                t.weapon_rain_interval_ms = rain.interval_ms;
                t.weapon_rain_weapon_id = rain.weapon
            } else {
                let quake = crate::messages::Earthquake::read(m);
                t.earthquake_duration_seconds = quake.seconds;
                t.earthquake_phase_fixed_or_inactive = 0;
                ctx.state.random.earthquake_source_team = TeamNumber(quake.team)
            }
        }
        M::SCALES_OF_JUSTICE => {
            scales::equalize_team_health(ctx, id)?;
            ctx.deliver_task_message(id, m)?;
            ctx.emit(GameEvent::Audio(crate::AudioCue::effect(
                31,
                5,
                crate::SoundOrigin::Screen,
            )));
            notify(ctx, m)
        }
        _ => ctx.deliver_task_message(id, m)?,
    }
    Ok(())
}
