use super::*;
use crate::state::{RoundManagerState, Team};
use crate::worms::WormState;
pub(crate) fn health(t: &Team) -> i32 {
    t.worms.iter().fold(0i32, |h, w| h.wrapping_add(w.health))
}
pub(crate) fn has_unplaced_worms(s: &RoundSimulationState) -> bool {
    s.teams.roster.iter().any(|t| {
        !t.eliminated
            && t.worms
                .iter()
                .any(|w| w.state() == WormState::ManualPlacementPending)
    })
}
pub(crate) fn standing_dead(s: &RoundSimulationState) -> bool {
    s.teams.roster.iter().any(|t| {
        t.worms
            .iter()
            .any(|w| w.health == 0 && w.state() != WormState::Dead)
    })
}
pub(crate) fn damaged(s: &RoundSimulationState) -> bool {
    s.teams
        .roster
        .iter()
        .any(|t| t.worms.iter().any(|w| w.unsettled_damage != 0))
}
pub(crate) fn uncontrolled(s: &RoundSimulationState, team: i32, slot: i32) -> bool {
    s.worm(team, slot).is_some_and(|w| {
        matches!(
            w.state(),
            WormState::UncontrolledFlight
                | WormState::UncontrolledRoll
                | WormState::CollapsedOnTerrain
                | WormState::DeathState131
                | WormState::Drowning
                | WormState::UncontrolledSkimmingRoll
        )
    })
}
pub(super) fn locate_team_turn(ctx: &mut GameCtx<'_>, team: i32, slot: i32) -> Option<Fix16> {
    if ctx.state.worm(team, slot)?.state() == WormState::ManualPlacementPending {
        return None;
    }
    let id = ctx
        .tasks
        .registered(2, u8::try_from(team * 16 + slot).ok()?)?;
    let e = ctx.tasks.get(id)?.physics_body()?;
    ctx.state.turn.reaction_reference_x = e.x;
    ctx.state.turn.reaction_reference_y = e.y;
    Some(e.x)
}

fn schedule(s: &RoundSimulationState) -> (i32, u32, [u32; 6], bool) {
    let placing = has_unplaced_worms(s);
    let (mut alliance, mut order) = if !placing && s.turn.placing {
        RoundManagerState::opening_turn_cursors(&s.round_initialization)
    } else {
        (
            s.turn.next_alliance_cursor,
            s.turn.next_team_cursor_by_alliance,
        )
    };
    let alliances = u32::try_from(s.teams.inventories.len()).unwrap();
    if alliances != 0 && s.turn.number_of_teams != 0 {
        for _ in 0..6 {
            let a = usize::try_from(alliance).unwrap();
            alliance = alliance.wrapping_add(1) % alliances;
            let Some(cursor) = order.get_mut(a) else {
                break;
            };
            for _ in 0..6 {
                let id = cursor.cast_signed();
                *cursor = *cursor % s.turn.number_of_teams + 1;
                let Some(t) = s.team(id) else { continue };
                if t.alliance_index == a
                    && !t.eliminated
                    && health(t) > 0
                    && if placing {
                        t.worms
                            .iter()
                            .any(|w| w.state() == WormState::ManualPlacementPending)
                    } else {
                        t.is_playing_team()
                    }
                {
                    return (id, alliance, order, placing);
                }
            }
        }
    }
    (0, alliance, order, placing)
}
pub(crate) fn next_owner(s: &RoundSimulationState) -> Option<i8> {
    let id = schedule(s).0;
    s.team(id)
        .map(|t| t.owner_participant_or_cpu_code.to_le_bytes()[0].cast_signed())
}
pub(super) enum CursorUpdate {
    SaveCurrent,
    ApplyScheduled,
}

pub(super) fn select_next_team(s: &mut RoundSimulationState, update: CursorUpdate) -> i32 {
    let (id, alliance, order, placing) = schedule(s);
    let t = &mut s.turn;
    if !placing && t.placing {
        s.teams.manual_worm_placement_phase_pending = false
    }
    match update {
        CursorUpdate::SaveCurrent => {
            t.saved_alliance_cursor = t.next_alliance_cursor;
            t.saved_next_team_by_alliance = t.next_team_cursor_by_alliance;
            t.saved_manual_placement_phase = t.placing;
        }
        CursorUpdate::ApplyScheduled => {
            t.next_alliance_cursor = alliance;
            t.next_team_cursor_by_alliance = order;
            t.placing = placing;
        }
    }
    id
}
fn wind(ctx: &mut GameCtx<'_>, id: TaskId, x: Fix16) -> Result {
    let r = &ctx.state.round_initialization.rules.extended;
    let max = i32::from(r.maximum_or_fixed_wind_strength);
    let target = if r.constant_wind_enabled != 0 {
        Fix16::from_pixels(max).raw() / 350
    } else {
        let width = i32::from(ctx.state.landscape.collision_mask.width());
        if width == 0 {
            return Err(StepError::Fatal("wind on an empty landscape"));
        }
        let bias = i32::from(r.wind_bias_setting) * (width / 2 - x.floor_pixels()) / width;
        let mut strength = 0;
        for _ in 0..10 {
            let sample = i32::from(ctx.game_random().to_le_bytes()[0]) % 21;
            strength = Fix16::from_pixels((sample + bias - 10).clamp(-10, 10)).raw() / 35;
            if strength.wrapping_sub(ctx.state.wind.raw()).wrapping_abs() >= 3276 {
                break;
            }
        }
        strength.wrapping_mul(max) / 100
    };
    ctx.round_manager(&mut crate::messages::WindChange { strength: target }.message(id))
}
pub(super) fn start(ctx: &mut GameCtx<'_>, id: TaskId, team: i32) -> Result {
    ctx.emit(GameEvent::Audio(crate::AudioCue {
        clip: crate::AudioClip::NextTrack,
        ..Default::default()
    }));
    ctx.state
        .random
        .suppress_grouped_camera_tracking_for_global_weapon_event = 0;
    ctx.state.turn.active_team_number = team;
    ctx.send_to_registered_object(
        21,
        team.to_le_bytes()[0],
        &mut Message::new(id, M::CONTROL_NEXT_WORM, &[team]),
    )?;
    let s = &mut *ctx.state;
    let t = &mut s.turn;
    let rules = &s.round_initialization.rules;
    t.turn_ending_weapon_used = 0;
    t.turn_warning_sound_played = 0;
    t.remaining_turn_time_ms = i32::from(rules.base.turn_duration_seconds.cast_unsigned()) * 1000;
    t.smoothed_turn_timer_ms = t.remaining_turn_time_ms.cast_unsigned();
    if rules.extended.fractional_round_timer == 0 {
        let ms = t
            .round_time_remaining_ms
            .0
            .cast_unsigned()
            .wrapping_add(999);
        t.round_time_remaining_ms.0 = (ms - ms % 1000).cast_signed()
    }
    t.retreat_timer_expired = 0;
    t.retreat_time_active = 0;
    t.retreat_time_remaining_ms = 0;
    t.total_retreat_duration_ms = u32::from(rules.base.retreat_time_seconds) * 1000;
    s.turn_control.worm_selection_enabled_this_turn = rules.base.worm_selection_mode == 1
        && (rules.version.logic.0 < 2
            || t.sudden_death == 0
            || rules.extended.sudden_death_disables_worm_select == 0)
        && s.team(team)
            .is_some_and(|t| t.worms.iter().filter(|w| w.health > 0).count() >= 2);
    ctx.round_manager(&mut Message::new(id, M::BEGIN_WORM_TURN, &[team]))?;
    if ctx.state.random.round_end_result_code == 6 {
        return Ok(());
    }
    ctx.round_manager(&mut Message::new(id, M::WORM_TURN_BEGAN, &[team]))?;
    let slot = ctx
        .state
        .team(team)
        .ok_or(StepError::Fatal("team turn outside roster"))?
        .worm_in_control;
    ctx.state.turn.active_worm_slot = slot;
    let x = locate_team_turn(ctx, team, slot);
    ctx.state.turn.standings_slide_target = 65536;
    ctx.state.turn.turn_timer_visibility_target = 65536;
    if let Some(x) = x {
        wind(ctx, id, x)?
    }
    let ms = ctx.state.turn.round_time_remaining_ms.0.cast_unsigned();
    if ms != 0 && ms / 1000 < 180 {
        lines::round_ending(ctx)
    }
    let s = &mut *ctx.state;
    s.teams.checkpoint_invalidation_kills = 0;
    s.teams.checkpoint_invalidation_damage = 0;
    let wait = s
        .worm(team, slot)
        .is_some_and(|w| w.state() == WormState::ManualPlacementPending);
    let record = s.team_mut(team).unwrap();
    record.active_utility_flags &= !(crate::state::Team::UTILITY_LOW_GRAVITY
        | crate::state::Team::UTILITY_FAST_WALK
        | crate::state::Team::UTILITY_LASER_SIGHT
        | crate::state::Team::UTILITY_DAMAGE_X2);
    let cpu_controlled = record.owner_participant_or_cpu_code < 0;
    let crate_bonus_score = record.crate_bonus_score;
    let still_placing = has_unplaced_worms(s);
    let t = &mut s.turn;
    t.turn_statistics_team_number = team;
    t.turn_statistics_worm_slot = slot;
    t.turn_reaction_team_number = team.cast_unsigned();
    if wait {
        t.remaining_turn_time_ms = 10000
    }
    s.turn_control.damage_multiplier = 1;
    s.turn_control.gravity_percentage = 100;
    s.transient.checkpoint_invalidation_hint = false;
    s.transient.turn_checksum_checkpoint = crate::state::TurnCheckpoint {
        armed_at_frame: s.transient.turn_checksum_checkpoint.armed_at_frame,
        cpu_turn: cpu_controlled,
        ..Default::default()
    };
    t.double_time_activations = 0;
    t.crate_shower_utility_activated = 0;
    t.displayed_crate_bonus_score = crate_bonus_score;
    t.crate_bonus_score_target = crate_bonus_score;
    if !t.placing {
        t.current_turn_index = t.current_turn_index.wrapping_add(1)
    }
    s.turn_control.team_taking_turn = TeamNumber(team);
    if !still_placing {
        t.setup_pending = false
    }
    Ok(())
}
