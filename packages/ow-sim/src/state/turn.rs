use super::{ReloadError, stream::Reader};
use crate::{init::RoundInitialization, sync::ByteSink};
use ow_types::{Fix16, TimerMs};

#[derive(Clone, Default)]
pub struct RoundManagerState {
    pub during_simulation_frame: u32,
    pub round_end_crowd_loop_active: u32,
    pub water_rise_start_y_fixed: Fix16,
    pub water_rise_target_y_fixed: Fix16,
    pub water_rise_phase_fixed_or_inactive: i32,
    pub water_rise_duration_seconds: i32,
    pub screen_flash_intensity: i32,
    pub flash_target_value: i32,
    pub screen_flash_phase_fixed_or_inactive: i32,
    pub flash_duration_seconds: i32,
    pub earthquake_strength: Fix16,
    pub earthquake_target_strength: Fix16,
    pub earthquake_phase_fixed_or_inactive: i32,
    pub earthquake_duration_seconds: i32,
    pub standings_slide: i32,
    pub standings_slide_target: i32,
    pub standings_hide_delay_frames: i32,
    pub number_of_teams: u32,
    pub weapon_rain_owner_team: i32,
    pub remaining_rain_projectiles: i32,
    pub time_until_next_rain_projectile_ms: i32,
    pub weapon_rain_interval_ms: i32,
    pub weapon_rain_weapon_id: i32,
    pub long_status_message_active: u32,
    pub regular_weapon_and_utility_crate_count: i32,
    pub super_weapon_crate_count: i32,
    pub last_super_weapon_crate_frame: u32,
    pub next_alliance_cursor: u32,
    pub next_team_cursor_by_alliance: [u32; 6],
    pub placing: bool,
    pub saved_alliance_cursor: u32,
    pub saved_next_team_by_alliance: [u32; 6],
    pub saved_manual_placement_phase: bool,
    pub active_team_number: i32,
    pub active_worm_slot: i32,
    pub turn_statistics_team_number: i32,
    pub turn_statistics_worm_slot: i32,
    pub turn_reaction_team_number: u32,
    pub round_initialization_pending: bool,
    pub round_finished: u32,
    pub victory_announcement_team_cursor: u32,
    pub end_of_turn_phase: u32,
    pub control_of_worm_ended: u32,
    pub turns_until_sudden_death: u32,
    pub sudden_death: u32,
    pub pending_water_rise: u32,
    pub poison_health_tick_pending: u32,
    pub timer_paused: u32,
    /// Records a weapon normally ending the turn, even when Shot Does Not End Turn is enabled.
    pub turn_ending_weapon_used: u32,
    pub turn_warning_sound_played: u32,
    pub retreat_timer_expired: u32,
    pub retreat_time_active: u32,
    pub retreat_time_remaining_ms: u32,
    pub total_retreat_duration_ms: u32,
    pub previous_timer_second: u32,
    pub round_time_remaining_ms: TimerMs,
    pub smoothed_turn_timer_ms: u32,
    pub remaining_turn_time_ms: i32,
    pub turn_timer_visibility: u32,
    pub turn_timer_visibility_target: u32,
    pub turn_timer_warning_phase: u32,
    pub pending_crate_drop: bool,
    pub turn_start_crate_drop_pending: u32,
    pub recorded_turn_kills: u32,
    pub recorded_turn_damage: u32,
    pub attack_statistics_pending: u32,
    pub legacy_blast_reaction_teams_by_hit_tier: [u32; 4],
    pub revenge_team: u32,
    pub friendly_fire_team: u32,
    pub self_damage_team: u32,
    pub worm_death_recorded: u32,
    pub reaction_processed: u32,
    pub largest_hit_damage: u32,
    pub largest_hit_victim_team: u32,
    /// Instant Crate Shower utility countdown; the RubberWorm continuous crate shower is separate.
    pub crate_shower_utility_drop_timer_ms: i32,
    pub remaining_crate_shower_utility_crates: u32,
    pub double_time_activations: u32,
    pub crate_shower_utility_activated: u32,
    /// Position used to select nearby worms for reactions, updated at turn start and on explosions.
    pub reaction_reference_x: Fix16,
    pub reaction_reference_y: Fix16,
    pub crate_drop_occurred_since_input_poll: u32,
    pub current_turn_index: i32,
    pub event_queue_cursor: i32,
    pub initialization_queue_cursor: i32,
    pub initialization_queue_blocked: u32,
    pub setup_pending: bool,
    pub displayed_crate_bonus_score: i32,
    pub crate_bonus_score_target: i32,
}
impl RoundManagerState {
    pub(crate) fn opening_turn_cursors(pre: &RoundInitialization) -> (u32, [u32; 6]) {
        let mut next_team_cursor_by_alliance = [0; 6];
        for (i, cursor) in next_team_cursor_by_alliance
            .iter_mut()
            .enumerate()
            .take(pre.teams.number_of_alliances)
        {
            let opening = pre.alliances[i].first_turn_team;
            *cursor = if pre.rules.version.logic.0 < 22 {
                (i32::from(opening) + 1).cast_unsigned()
            } else {
                let mut left = i32::from(opening);
                let idx = pre
                    .teams
                    .roster
                    .iter()
                    .position(|t| {
                        if t.alliance_index != i {
                            return false;
                        }
                        left -= 1;
                        left == -1
                    })
                    .unwrap_or(pre.teams.roster.len());
                u32::try_from(idx + 1).unwrap()
            };
        }
        (
            i32::from(pre.initial_alliance).cast_unsigned(),
            next_team_cursor_by_alliance,
        )
    }

    pub fn start(
        pre: &RoundInitialization,
        water: i32,
        crate_cooldown_draw: u32,
        placing: bool,
    ) -> Self {
        let (next_alliance_cursor, next_team_cursor_by_alliance) = Self::opening_turn_cursors(pre);
        let round_time_remaining_ms =
            TimerMs(i32::from(pre.rules.base.round_duration_seconds) * 1000);
        Self {
            next_alliance_cursor,
            next_team_cursor_by_alliance,
            number_of_teams: u32::try_from(pre.teams.roster.len()).unwrap(),
            placing,
            last_super_weapon_crate_frame: !((crate_cooldown_draw & 0xffff) % 9000),
            round_time_remaining_ms,
            turns_until_sudden_death: u32::from(
                round_time_remaining_ms.0 == 0 && !pre.rules.base.round_ends_when_timer_expires,
            ),
            water_rise_start_y_fixed: Fix16::from_pixels(water),
            round_initialization_pending: true,
            end_of_turn_phase: 1,
            pending_crate_drop: true,
            setup_pending: true,
            water_rise_target_y_fixed: Fix16::from_pixels(water),
            water_rise_phase_fixed_or_inactive: -1,
            screen_flash_phase_fixed_or_inactive: -1,
            earthquake_phase_fixed_or_inactive: -1,
            ..Default::default()
        }
    }
    pub fn write_body(&self, logic: i32, checksummed: &mut impl ByteSink) {
        checksummed.write(&[2, 5]);
        checksummed.dword(self.during_simulation_frame);
        checksummed.dword(self.round_end_crowd_loop_active);
        checksummed.dword(self.water_rise_start_y_fixed.raw().cast_unsigned());
        checksummed.dword(self.water_rise_target_y_fixed.raw().cast_unsigned());
        checksummed.dword(self.water_rise_phase_fixed_or_inactive.cast_unsigned());
        checksummed.dword(self.water_rise_duration_seconds.cast_unsigned());
        checksummed.dword(self.screen_flash_intensity.cast_unsigned());
        checksummed.dword(self.flash_target_value.cast_unsigned());
        checksummed.dword(self.screen_flash_phase_fixed_or_inactive.cast_unsigned());
        checksummed.dword(self.flash_duration_seconds.cast_unsigned());
        checksummed.dword(self.earthquake_strength.raw().cast_unsigned());
        checksummed.dword(self.earthquake_target_strength.raw().cast_unsigned());
        checksummed.dword(self.earthquake_phase_fixed_or_inactive.cast_unsigned());
        checksummed.dword(self.earthquake_duration_seconds.cast_unsigned());
        checksummed.dword(self.standings_slide.cast_unsigned());
        checksummed.dword(self.standings_slide_target.cast_unsigned());
        checksummed.dword(self.standings_hide_delay_frames.cast_unsigned());
        checksummed.dword(self.number_of_teams);
        if logic >= 101 {
            checksummed.dword(self.weapon_rain_owner_team.cast_unsigned());
        }
        checksummed.dword(self.remaining_rain_projectiles.cast_unsigned());
        checksummed.dword(self.time_until_next_rain_projectile_ms.cast_unsigned());
        checksummed.dword(self.weapon_rain_interval_ms.cast_unsigned());
        checksummed.dword(self.weapon_rain_weapon_id.cast_unsigned());
        checksummed.dword(self.long_status_message_active);
        checksummed.write(&[6]);
        checksummed.dword(self.regular_weapon_and_utility_crate_count.cast_unsigned());
        checksummed.dword(self.super_weapon_crate_count.cast_unsigned());
        checksummed.dword(self.last_super_weapon_crate_frame);
        checksummed.dword(self.number_of_teams);
        checksummed.dword(self.next_alliance_cursor);
        for n in self.next_team_cursor_by_alliance {
            checksummed.dword(n)
        }
        checksummed.dword(self.placing.into());
        checksummed.dword(self.saved_alliance_cursor);
        for n in self.saved_next_team_by_alliance {
            checksummed.dword(n)
        }
        checksummed.dword(self.saved_manual_placement_phase.into());
        checksummed.dword(self.active_team_number.cast_unsigned());
        checksummed.dword(self.active_worm_slot.cast_unsigned());
        checksummed.dword(self.turn_statistics_team_number.cast_unsigned());
        checksummed.dword(self.turn_statistics_worm_slot.cast_unsigned());
        checksummed.dword(self.turn_reaction_team_number);
        checksummed.dword(self.round_initialization_pending.into());
        checksummed.dword(self.round_finished);
        checksummed.dword(self.victory_announcement_team_cursor);
        checksummed.dword(self.end_of_turn_phase);
        checksummed.dword(self.control_of_worm_ended);
        checksummed.dword(self.turns_until_sudden_death);
        checksummed.dword(self.sudden_death);
        checksummed.dword(self.pending_water_rise);
        checksummed.dword(self.poison_health_tick_pending);
        checksummed.dword(self.timer_paused);
        checksummed.dword(self.turn_ending_weapon_used);
        checksummed.dword(self.turn_warning_sound_played);
        checksummed.dword(self.retreat_timer_expired);
        checksummed.dword(self.retreat_time_active);
        checksummed.dword(self.retreat_time_remaining_ms);
        checksummed.dword(self.total_retreat_duration_ms);
        checksummed.dword(self.previous_timer_second);
        checksummed.dword(self.round_time_remaining_ms.0.cast_unsigned());
        checksummed.dword(self.smoothed_turn_timer_ms);
        checksummed.dword(self.remaining_turn_time_ms.cast_unsigned());
        checksummed.dword(self.turn_timer_visibility);
        checksummed.dword(self.turn_timer_visibility_target);
        checksummed.dword(self.turn_timer_warning_phase);
        checksummed.dword(self.pending_crate_drop.into());
        checksummed.dword(self.turn_start_crate_drop_pending);
        checksummed.dword(self.recorded_turn_kills);
        checksummed.dword(self.recorded_turn_damage);
        checksummed.dword(self.attack_statistics_pending);
        for n in self.legacy_blast_reaction_teams_by_hit_tier {
            checksummed.dword(n)
        }
        checksummed.dword(self.revenge_team);
        checksummed.dword(self.friendly_fire_team);
        checksummed.dword(self.self_damage_team);
        checksummed.dword(self.worm_death_recorded);
        checksummed.dword(self.reaction_processed);
        checksummed.dword(self.largest_hit_damage);
        checksummed.dword(self.largest_hit_victim_team);
        checksummed.dword(self.crate_shower_utility_drop_timer_ms.cast_unsigned());
        checksummed.dword(self.remaining_crate_shower_utility_crates);
        checksummed.dword(self.double_time_activations);
        checksummed.dword(self.crate_shower_utility_activated);
        checksummed.dword(self.reaction_reference_x.raw().cast_unsigned());
        checksummed.dword(self.reaction_reference_y.raw().cast_unsigned());
        checksummed.dword(self.crate_drop_occurred_since_input_poll);
        checksummed.dword(self.current_turn_index.cast_unsigned());
        checksummed.dword(self.event_queue_cursor.cast_unsigned());
        checksummed.dword(self.initialization_queue_cursor.cast_unsigned());
        checksummed.dword(self.initialization_queue_blocked);
        checksummed.dword(self.setup_pending.into());
        checksummed.dword(self.displayed_crate_bonus_score.cast_unsigned());
        checksummed.dword(self.crate_bonus_score_target.cast_unsigned());
    }
}
impl RoundManagerState {
    pub(super) fn read_body(logic: i32, checksummed: &mut Reader<'_>) -> Result<Self, ReloadError> {
        checksummed.expect(&[2, 5])?;
        let during_simulation_frame = checksummed.word()?;
        let round_end_crowd_loop_active = checksummed.word()?;
        let water_rise_start_y_fixed = checksummed.fixed()?;
        let water_rise_target_y_fixed = checksummed.fixed()?;
        let water_rise_phase_fixed_or_inactive = checksummed.int()?;
        let water_rise_duration_seconds = checksummed.int()?;
        let screen_flash_intensity = checksummed.int()?;
        let flash_target_value = checksummed.int()?;
        let screen_flash_phase_fixed_or_inactive = checksummed.int()?;
        let flash_duration_seconds = checksummed.int()?;
        let earthquake_strength = checksummed.fixed()?;
        let earthquake_target_strength = checksummed.fixed()?;
        let earthquake_phase_fixed_or_inactive = checksummed.int()?;
        let earthquake_duration_seconds = checksummed.int()?;
        let standings_slide = checksummed.int()?;
        let standings_slide_target = checksummed.int()?;
        let standings_hide_delay_frames = checksummed.int()?;
        let number_of_teams = checksummed.word()?;
        let weapon_rain_owner_team = if logic >= 101 { checksummed.int()? } else { 0 };
        let remaining_rain_projectiles = checksummed.int()?;
        let time_until_next_rain_projectile_ms = checksummed.int()?;
        let weapon_rain_interval_ms = checksummed.int()?;
        let weapon_rain_weapon_id = checksummed.int()?;
        let long_status_message_active = checksummed.word()?;
        checksummed.expect(&[6])?;
        let regular_weapon_and_utility_crate_count = checksummed.int()?;
        let super_weapon_crate_count = checksummed.int()?;
        let last_super_weapon_crate_frame = checksummed.word()?;
        if checksummed.word()? != number_of_teams {
            return Err(ReloadError::InvalidRecord);
        }
        let alliance = checksummed.word()?;
        let next_team_cursor_by_alliance = checksummed.words()?;
        let placing = checksummed.boolean()?;
        let saved_alliance_cursor = checksummed.word()?;
        let saved_next_team_by_alliance = checksummed.words()?;
        let saved_manual_placement_phase = checksummed.boolean()?;
        let team = checksummed.int()?;
        let worm = checksummed.int()?;
        let turn_statistics_team_number = checksummed.int()?;
        let turn_statistics_worm_slot = checksummed.int()?;
        let turn_reaction_team_number = checksummed.word()?;
        let round_initialization_pending = checksummed.boolean()?;
        let round_finished = checksummed.word()?;
        let victory_announcement_team_cursor = checksummed.word()?;
        let end_of_turn_phase = checksummed.word()?;
        let control_of_worm_ended = checksummed.word()?;
        let turns_until_sudden_death = checksummed.word()?;
        let sudden_death = checksummed.word()?;
        let pending_water_rise = checksummed.word()?;
        let poison_health_tick_pending = checksummed.word()?;
        let timer_paused = checksummed.word()?;
        let turn_ending_weapon_used = checksummed.word()?;
        let turn_warning_sound_played = checksummed.word()?;
        let retreat_timer_expired = checksummed.word()?;
        let retreat_time_active = checksummed.word()?;
        let retreat_time_remaining_ms = checksummed.word()?;
        let total_retreat_duration_ms = checksummed.word()?;
        let previous_timer_second = checksummed.word()?;
        let round_time_remaining_ms = TimerMs(checksummed.int()?);
        let smoothed_turn_timer_ms = checksummed.word()?;
        let remaining_turn_time_ms = checksummed.int()?;
        let turn_timer_visibility = checksummed.word()?;
        let turn_timer_visibility_target = checksummed.word()?;
        let turn_timer_warning_phase = checksummed.word()?;
        let pending_crate_drop = checksummed.boolean()?;
        let turn_start_crate_drop_pending = checksummed.word()?;
        let kills = checksummed.word()?;
        let recorded_turn_damage = checksummed.word()?;
        let attack_statistics_pending = checksummed.word()?;
        let legacy_blast_reaction_teams_by_hit_tier = checksummed.words()?;
        let revenge_team = checksummed.word()?;
        let friendly_fire_team = checksummed.word()?;
        let self_damage_team = checksummed.word()?;
        let worm_death_recorded = checksummed.word()?;
        let reaction_processed = checksummed.word()?;
        let largest_hit_damage = checksummed.word()?;
        let largest_hit_victim_team = checksummed.word()?;
        let crate_shower_utility_drop_timer_ms = checksummed.int()?;
        let remaining_crate_shower_utility_crates = checksummed.word()?;
        let double_time_activations = checksummed.word()?;
        let crate_shower_utility_activated = checksummed.word()?;
        let reaction_reference_x = checksummed.fixed()?;
        let reaction_reference_y = checksummed.fixed()?;
        let crate_drop_occurred_since_input_poll = checksummed.word()?;
        let current_turn_index = checksummed.int()?;
        let event_queue_cursor = checksummed.int()?;
        let initialization_queue_cursor = checksummed.int()?;
        let initialization_queue_blocked = checksummed.word()?;
        let setup_pending = checksummed.boolean()?;
        let displayed_crate_bonus_score = checksummed.int()?;
        let crate_bonus_score_target = checksummed.int()?;
        Ok(Self {
            during_simulation_frame,
            round_end_crowd_loop_active,
            water_rise_start_y_fixed,
            water_rise_target_y_fixed,
            water_rise_phase_fixed_or_inactive,
            water_rise_duration_seconds,
            screen_flash_intensity,
            flash_target_value,
            screen_flash_phase_fixed_or_inactive,
            flash_duration_seconds,
            earthquake_strength,
            earthquake_target_strength,
            earthquake_phase_fixed_or_inactive,
            earthquake_duration_seconds,
            standings_slide,
            standings_slide_target,
            standings_hide_delay_frames,
            number_of_teams,
            weapon_rain_owner_team,
            remaining_rain_projectiles,
            time_until_next_rain_projectile_ms,
            weapon_rain_interval_ms,
            weapon_rain_weapon_id,
            long_status_message_active,
            regular_weapon_and_utility_crate_count,
            super_weapon_crate_count,
            last_super_weapon_crate_frame,
            next_alliance_cursor: alliance,
            next_team_cursor_by_alliance,
            placing,
            saved_alliance_cursor,
            saved_next_team_by_alliance,
            saved_manual_placement_phase,
            active_team_number: team,
            active_worm_slot: worm,
            turn_statistics_team_number,
            turn_statistics_worm_slot,
            turn_reaction_team_number,
            round_initialization_pending,
            round_finished,
            victory_announcement_team_cursor,
            end_of_turn_phase,
            control_of_worm_ended,
            turns_until_sudden_death,
            sudden_death,
            pending_water_rise,
            poison_health_tick_pending,
            timer_paused,
            turn_ending_weapon_used,
            turn_warning_sound_played,
            retreat_timer_expired,
            retreat_time_active,
            retreat_time_remaining_ms,
            total_retreat_duration_ms,
            previous_timer_second,
            round_time_remaining_ms,
            smoothed_turn_timer_ms,
            remaining_turn_time_ms,
            turn_timer_visibility,
            turn_timer_visibility_target,
            turn_timer_warning_phase,
            pending_crate_drop,
            turn_start_crate_drop_pending,
            recorded_turn_kills: kills,
            recorded_turn_damage,
            attack_statistics_pending,
            legacy_blast_reaction_teams_by_hit_tier,
            revenge_team,
            friendly_fire_team,
            self_damage_team,
            worm_death_recorded,
            reaction_processed,
            largest_hit_damage,
            largest_hit_victim_team,
            crate_shower_utility_drop_timer_ms,
            remaining_crate_shower_utility_crates,
            double_time_activations,
            crate_shower_utility_activated,
            reaction_reference_x,
            reaction_reference_y,
            crate_drop_occurred_since_input_poll,
            current_turn_index,
            event_queue_cursor,
            initialization_queue_cursor,
            initialization_queue_blocked,
            setup_pending,
            displayed_crate_bonus_score,
            crate_bonus_score_target,
        })
    }
}
