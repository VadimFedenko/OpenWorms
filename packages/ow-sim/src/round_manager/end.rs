use super::*;
use crate::worms::WormState;
use crate::{RoundAnnouncement, state::Team};
fn alive(row: &Team) -> bool {
    !row.eliminated && turn::health(row) > 0
}
pub(super) fn surviving_alliance_count(s: &RoundSimulationState) -> usize {
    let mut groups = [false; 6];
    for row in s.teams.roster.iter().filter(|row| alive(row)) {
        groups[row.alliance_index] = true
    }
    groups.into_iter().filter(|&b| b).count()
}
pub(crate) fn round_finished(s: &RoundSimulationState) -> bool {
    s.random.round_end_result_code != 0
        || s.round_initialization
            .rules
            .base
            .round_ends_when_timer_expires
            && s.turn.round_time_remaining_ms.0 == 0
            && s.turn.active_team_number == 0
        || surviving_alliance_count(s)
            < if s.round_initialization.rules.version.logic.0 >= 52
                && s.teams.inventories.len() == 1
            {
                1
            } else {
                2
            }
}
pub(super) fn finish_current_turn(ctx: &mut GameCtx<'_>, id: TaskId) -> Result {
    let team = ctx.state.turn.active_team_number;
    for kind in [
        M::FINISH_WORM_TURN,
        M::WORM_CONTROL_ENDED,
        M::RETREAT_TIME_EXPIRED,
    ] {
        ctx.round_manager(&mut Message::new(id, kind, &[team]))?
    }
    let t = &mut ctx.state.turn;
    t.retreat_timer_expired = 0;
    t.retreat_time_active = 0;
    t.retreat_time_remaining_ms = 0;
    t.active_team_number = 0;
    t.active_worm_slot = 0;
    t.control_of_worm_ended = 0;
    t.remaining_crate_shower_utility_crates = 0;
    t.turn_timer_visibility_target = 0;
    ctx.reset_camera_target(14);
    if ctx.state.turn_control.conclude_round_after_turn {
        ctx.state.random.round_end_result_code = 4
    }
    ctx.state.turn_control.team_taking_turn = TeamNumber(0);
    Ok(())
}
// Even without playing the turn again, W:A's checkpoint invalidation can
// change when the next recorded checksum is expected.
pub(super) fn invalidate_turn_checkpoint(s: &mut RoundSimulationState) {
    let sync = s.transient.turn_checksum_checkpoint;
    if s.round_initialization.session.network
        || !sync.checksum_expected
        || s.turn.turn_statistics_team_number == 0
    {
        return;
    }
    let r = &s.round_initialization.rules.base;
    if s.teams.checkpoint_invalidation_kills < u32::from(r.checkpoint_kill_threshold)
        && s.teams.checkpoint_invalidation_damage < u32::from(r.checkpoint_damage_threshold)
        && (s.teams.checkpoint_invalidation_damage.cast_signed() <= 0
            || !s.transient.checkpoint_invalidation_hint
                && (!round_finished(s) || r.checkpoint_kill_threshold >= 20))
    {
        return;
    }
    if !s.transient.checkpoint_invalidation_hint
        && s.frame.0.wrapping_sub(sync.armed_at_frame) > 1000
    {
        return;
    }
    s.transient.turn_checksum_checkpoint.checksum_expected = false;
    s.transient.checkpoint_invalidation_hint = false;
}
fn surrender(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    lost: impl Fn(&[Team], &Team) -> bool,
) -> Result<bool> {
    let mut any = false;
    for i in 0..ctx.state.teams.roster.len() {
        let rows = &ctx.state.teams.roster;
        let team = &rows[i];
        if team.eliminated || !lost(rows, team) {
            continue;
        }
        let net = team.worms.iter().fold(0i32, |h, w| {
            h.wrapping_add(w.health)
                .wrapping_sub(w.unsettled_damage.cast_signed())
        });
        if net > 0 {
            ctx.round_manager(&mut Message::new(
                id,
                M::TEAM_FORCED_OUT,
                &[i32::try_from(i + 1).unwrap()],
            ))?;
            any = true
        }
    }
    Ok(any)
}
pub(super) fn surrender_loss_recorded(ctx: &mut GameCtx<'_>, id: TaskId) -> Result<bool> {
    surrender(ctx, id, |rows, t| {
        rows.iter().any(|r| {
            r.alliance_index == t.alliance_index
                && r.worms.iter().any(|w| w.survival_required && w.health <= 0)
        })
    })
}
pub(super) fn surrendered_without_protection(ctx: &mut GameCtx<'_>, id: TaskId) -> Result<bool> {
    surrender(ctx, id, |rows, t| {
        rows.iter()
            .any(|r| r.alliance_index == t.alliance_index && !r.is_playing_team() && !alive(r))
            || !t.is_playing_team()
                && !rows.iter().any(|r| {
                    r.alliance_index == t.alliance_index && r.is_playing_team() && alive(r)
                })
    })
}
pub(super) fn surrender_absent(ctx: &mut GameCtx<'_>, id: TaskId) -> Result<bool> {
    let session = ctx.state.round_initialization.session;
    if if session.playback {
        ctx.state.round_initialization.teams.participants.len() <= 1
    } else {
        !session.network
    } {
        return Ok(false);
    }
    let mut any = false;
    for i in 0..ctx.state.teams.roster.len() {
        let s = &*ctx.state;
        let t = &s.teams.roster[i];
        let Ok(slot) = usize::try_from(t.owner_participant_or_cpu_code) else {
            continue;
        };
        if t.eliminated
            || slot >= 13
            || s.presence.departure_registered[slot]
            || if session.network {
                s.local_player_input.peers.present[slot]
            } else {
                s.presence.in_active_round[slot]
            }
        {
            continue;
        }
        let set = s.participants.legacy_status_phrase_set_id;
        let kind = 17 + i32::from(t.team_colour_index);
        let clear = !s.participants.disable_legacy_bang_name_status_reactions
            && t.name[0] == b'!'
            && set != 6
            && (set != 3 || ctx.logic() >= 107);
        ctx.round_manager(&mut Message::new(
            id,
            M::TEAM_FORCED_OUT,
            &[i32::try_from(i + 1).unwrap()],
        ))?;
        lines::say(ctx, kind, clear, 1719, 0);
        any = true
    }
    Ok(any)
}
pub(super) fn display_damage(ctx: &mut GameCtx<'_>, id: TaskId) -> Result {
    ctx.round_manager(&mut Message::new(id, M::DISPLAY_DAMAGE_NUMBER, &[]))?;
    for w in ctx.state.teams.roster.iter_mut().flat_map(|t| &mut t.worms) {
        if w.state() == WormState::Dead {
            w.unsettled_damage = 0
        }
    }
    Ok(())
}
pub(super) fn collapse_worm_body(ctx: &mut GameCtx<'_>, id: TaskId) -> Result {
    let mut best = None;
    for (i, t) in ctx.state.teams.roster.iter().enumerate() {
        for (j, w) in t.worms.iter().enumerate() {
            if w.health != 0 || w.state() == WormState::Dead {
                continue;
            }
            let key = u8::try_from(16 * (i + 1) + j + 1).unwrap();
            if let Some(target) = ctx.tasks.registered(2, key)
                && let Some(e) = ctx.tasks.get(target).and_then(|d| d.physics_body())
                && best.is_none_or(|(x, _)| e.x < x)
            {
                best = Some((e.x, target))
            }
        }
    }
    if let Some((_, target)) = best {
        let mut msg = Message::new(id, M::WORM_COLLAPSE, &[]);
        msg.size = 1032;
        ctx.send(target, &mut msg)?
    }
    Ok(())
}
pub(super) fn announce_pending_enemy_kills(ctx: &mut GameCtx<'_>) -> Result<bool> {
    let (team, slot) = (
        ctx.state.turn.turn_statistics_team_number,
        ctx.state.turn.turn_statistics_worm_slot,
    );
    let Some(w) = ctx.state.worm_mut(team, slot) else {
        return Ok(false);
    };
    let count = core::mem::take(&mut w.pending_enemy_kill_announcements);
    if count == 0 {
        return Ok(false);
    }
    let name = w.name;
    let index = (count.min(14) - 1).cast_signed();
    let kind = 17 + i32::from(ctx.state.team(team).unwrap().team_colour_index);
    lines::emit_status_reaction(ctx, !(index + 5), kind, &name, 1700 + index);
    Ok(true)
}
fn choose_turn_end_speech(ctx: &mut GameCtx<'_>) -> Option<(i32, i32)> {
    let s = &*ctx.state;
    let t = &s.turn;
    let present = |team: u32| s.team(team.cast_signed()).is_some_and(alive);
    let nearest = |team| {
        lines::nearest(ctx, team, t.reaction_reference_x, t.reaction_reference_y).unwrap_or(team)
    };
    if t.self_damage_team != 0 {
        let team = t.self_damage_team.cast_signed();
        if !present(t.self_damage_team) || t.turn_ending_weapon_used == 0 {
            return None;
        }
        let other = nearest(team);
        return Some(match (ctx.game_random() >> 16) % 3 {
            0 => (other, 47),
            1 => (other, 34),
            _ => (team, 4),
        });
    }
    if t.reaction_processed == 0 && t.recorded_turn_damage != 0 && t.turn_reaction_team_number != 0
    {
        let team = t.turn_reaction_team_number.cast_signed();
        ctx.state.turn.reaction_processed = 1;
        return Some((team, 16));
    }
    if present(t.friendly_fire_team) {
        return Some((t.friendly_fire_team.cast_signed(), 49));
    }
    for (team, kind) in t
        .legacy_blast_reaction_teams_by_hit_tier
        .into_iter()
        .zip([44, 1, 12, 3])
    {
        if team != 0 {
            return Some((team.cast_signed(), kind));
        }
    }
    if present(t.revenge_team) {
        return Some((t.revenge_team.cast_signed(), 45));
    }
    if t.worm_death_recorded != 0 && t.turn_statistics_team_number != 0 {
        return Some((t.turn_statistics_team_number, 13));
    }
    if t.recorded_turn_damage != 0 && present(t.largest_hit_victim_team) {
        let team = t.largest_hit_victim_team.cast_signed();
        return Some((
            team,
            [23, 27, 56][usize::try_from((ctx.game_random() >> 16) % 3).unwrap()],
        ));
    }
    if t.recorded_turn_damage == 0
        && t.attack_statistics_pending != 0
        && t.turn_reaction_team_number != 0
    {
        let team = t.turn_reaction_team_number.cast_signed();
        let other = nearest(team);
        return Some(if ctx.game_random() & 65536 != 0 {
            (other, 31)
        } else {
            (team, 41)
        });
    }
    None
}
pub(super) fn react_to_game_event(ctx: &mut GameCtx<'_>) -> Result<bool> {
    let t = &ctx.state.turn;
    let (kills, damage) = (t.recorded_turn_kills, t.recorded_turn_damage);
    let (team, slot) = (t.turn_statistics_team_number, t.turn_statistics_worm_slot);
    let self_damage_occurred = t.self_damage_team != 0;
    if t.attack_statistics_pending != 0
        && let Some(w) = ctx.state.worm_mut(team, slot)
    {
        w.recorded_attack_count = w.recorded_attack_count.wrapping_add(1);
        w.recorded_attacks_without_damage = w
            .recorded_attacks_without_damage
            .wrapping_add(u32::from(damage == 0));
        w.highest_turn_kill_count = kills
            .max(w.highest_turn_kill_count.cast_unsigned())
            .cast_signed();
        w.highest_turn_damage = damage
            .max(w.highest_turn_damage.cast_unsigned())
            .cast_signed();
    }
    let turn_end_speech = choose_turn_end_speech(ctx);
    if let Some((speaker_team, speech_category)) = turn_end_speech {
        lines::voice(ctx, speaker_team, speech_category)
    }
    let t = &mut ctx.state.turn;
    t.recorded_turn_kills = 0;
    t.recorded_turn_damage = 0;
    t.attack_statistics_pending = 0;
    t.legacy_blast_reaction_teams_by_hit_tier.fill(0);
    t.revenge_team = 0;
    t.friendly_fire_team = 0;
    t.self_damage_team = 0;
    t.worm_death_recorded = 0;
    t.largest_hit_damage = 0;
    t.largest_hit_victim_team = 0;
    Ok(self_damage_occurred || turn_end_speech.is_some())
}
pub(super) fn announce_standing(ctx: &mut GameCtx<'_>, id: TaskId) -> Result<bool> {
    while ctx.state.turn.victory_announcement_team_cursor <= ctx.state.turn.number_of_teams {
        let s = &*ctx.state;
        let team = s.turn.victory_announcement_team_cursor.cast_signed();
        let row = s
            .team(team)
            .ok_or(StepError::Fatal("invalid results cursor"))?;
        let leader = s.team(team_standings::leader(s));
        if !alive(row)
            || s.round_initialization
                .rules
                .base
                .round_ends_when_timer_expires
                && leader.is_none_or(|t| t.alliance_index != row.alliance_index)
        {
            ctx.state.turn.victory_announcement_team_cursor += 1;
            continue;
        }
        let speech = if row
            .worms
            .iter()
            .fold(0u32, |a, w| a.wrapping_add(w.recorded_damage_received))
            != 0
        {
            51
        } else {
            17
        };
        let active = row.is_playing_team();
        lines::voice(ctx, team, speech);
        if active {
            lines::team(ctx, team, 1694, -2);
            ctx.emit(GameEvent::RoundAnnouncement(RoundAnnouncement::TeamWon(
                TeamNumber(team),
            )));
        }
        ctx.send_to_registered_object(
            21,
            team.to_le_bytes()[0],
            &mut Message::new(id, M::VICTORY_CELEBRATION, &[]),
        )?;
        ctx.state.delay_turn_resolution(150);
        ctx.state.turn.victory_announcement_team_cursor += 1;
        return Ok(true);
    }
    Ok(false)
}
