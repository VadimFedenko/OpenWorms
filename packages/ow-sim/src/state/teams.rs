use super::{ReloadError, stream::Reader};
use crate::{init::RoundInitialization, sync::ByteSink};
use alloc::vec::Vec;

#[derive(Clone, Default)]
pub struct WormRosterEntry {
    pub survival_required: bool,
    pub weapon_category_use_counts: [u32; 5],
    /// Legacy award statistic: Teleport +1, Drill +3, Blow Torch +5, Girder +10.
    /// The exact post-game award associated with this weighted counter is unverified.
    pub legacy_weighted_teleport_and_terrain_tool_uses: i32,
    /// Rounded active turn seconds plus historical weapon-specific credits.
    pub weighted_turn_time_seconds: i32,
    pub last_alive_active_time_seconds: i32,
    pub highest_turn_kill_count: i32,
    pub highest_turn_damage: i32,
    pub weapon_crates_collected: i32,
    pub utility_crates_collected: i32,
    pub health_crates_collected: i32,
    pub donor_cards_collected: i32,
    pub max_height_above_map_top: i32,
    pub max_distance_beyond_map_edge: i32,
    pub baseball_bat_home_runs: u32,
    pub number_of_turns_played: u32,
    /// Increments when accumulated attack statistics are processed, not on each projectile or shot.
    pub recorded_attack_count: u32,
    pub recorded_attacks_without_damage: u32,
    /// Health already subtracted, awaiting its end-of-turn damage presentation.
    pub unsettled_damage: u32,
    pub enemy_worms_killed: u32,
    pub enemy_damage_inflicted: u32,
    pub allied_worms_killed: u32,
    pub allied_damage_inflicted: u32,
    pub recorded_damage_received: u32,
    /// Enemy kills awaiting the corresponding end-of-action announcement.
    pub pending_enemy_kill_announcements: u32,
    pub last_enemy_attacker_team: u32,
    pub last_enemy_attacker_worm: u32,
    /// Weapon actions can pause the clock under Pause Timer While Firing.
    pub weapon_action_in_progress: u32,
    pub name: [u8; 20],
    pub starting_worm_energy: u32,
    pub health: i32,
    /// Exact roster word. Unknown codes must survive snapshot restoration.
    pub state_code: i32,
    pub remembered_weapon_id: u32,
}
#[derive(Clone, Default)]
pub struct Team {
    pub eliminated: bool,
    pub worm_selection_bag_size: usize,
    pub spent_worm_selection_bag: Vec<u32>,
    pub spent_worm_selection_count: usize,
    pub traits: crate::team::WeaponBehaviourFlags,
    pub controls_current_turn: i32,
    pub worm_action_finished: i32,
    pub selected_worm_slot: i32,
    pub pending_ammunition_debit: i32,
    pub cpu_turn_without_spacebar_action: i32,
    pub auto_reselection_blocked_during_retreat: i32,
    pub number_of_turns_taken: i32,
    pub selected_weapon_id: i32,
    pub restore_selected_weapon: i32,
    pub weapon_homing_sound_requested: i32,
    pub active_projectile_count: i32,
    pub active_roaming_flight_count: i32,
    pub registered_remote_trigger_count: i32,
    pub hot_seat_timer_ms: i32,
    pub previous_hot_seat_timer_ms: i32,
    pub weapon_selection_enabled: i32,
    /// Decreased by 15 on CPU turn start and increased by 40 on qualifying end.
    /// The native AI meaning of this accumulator is unverified.
    pub legacy_cpu_turn_adjustment: i32,
    pub placement_cursor_mask_index: i32,
    pub weapon_target_x: i32,
    pub weapon_target_y: i32,
    pub weapon_target_marked: i32,
    pub retain_weapon_target_marker: i32,
    pub worm_in_control: i32,
    /// Active Low Gravity, Fast Walk, Laser Sight, Invisibility, Damage x2 and Crate Spy bits.
    pub active_utility_flags: i32,
    pub crate_bonus_score: i32,
    /// Incremented on landed and decremented on removal notifications. Native use is unverified.
    pub legacy_landed_projectile_notification_balance: i32,
    pub polled_weapon_selection: i32,
    pub crosshair_visible: i32,
    pub owner_participant_or_cpu_code: i32,
    pub alliance_index: usize,
    pub team_colour_index: u8,
    pub non_playing_team_flag: u8,
    pub name: [u8; 16],
    pub worms: Vec<WormRosterEntry>,
    /// Initial worm energy summed over the roster. Current energy is calculated from worm state.
    pub initial_team_energy_total: i32,
    pub worm_selection_bag: Vec<u32>,
    pub strike_aimer_direction: i32,
}
#[derive(Clone)]
pub struct Inventory {
    pub weapon_ammo_counts: [i32; 71],
    pub weapon_delay_turns_or_lock: [i32; 71],
}
#[derive(Clone)]
pub struct RoundTeamRoster {
    pub checkpoint_invalidation_kills: u32,
    pub checkpoint_invalidation_damage: u32,
    pub roster: Vec<Team>,
    pub inventories: Vec<Inventory>,
    pub alliance_turn_counts: [u32; 6],
    pub team_standings: Vec<Vec<u8>>,
    pub manual_worm_placement_phase_pending: bool,
}
fn field<const N: usize>(raw: &[u8; 17], logic: i32) -> [u8; N] {
    let mut name = [0; N];
    let width = if logic >= 10 { 16 } else { 17 };
    let len = ow_types::bytes_before_nul(&raw[..width]).len();
    if len < 17 {
        name[..len.min(N)].copy_from_slice(&raw[..len.min(N)])
    }
    name
}
impl RoundTeamRoster {
    pub fn new(pre: &RoundInitialization) -> Self {
        let v = pre.rules.version.logic.0;
        let inventories = pre.alliances[..pre.teams.number_of_alliances]
            .iter()
            .map(|row| Inventory {
                weapon_ammo_counts: row.ammo.map(i32::from),
                weapon_delay_turns_or_lock: core::array::from_fn(|i| {
                    if v < 406 && row.ammo[i] == 0 {
                        0
                    } else {
                        i32::from(row.delays[i])
                    }
                }),
            })
            .collect();
        let mut team_standings = alloc::vec![Vec::new();pre.teams.number_of_alliances];
        let roster = pre
            .teams
            .roster
            .iter()
            .enumerate()
            .map(|(i, r)| {
                team_standings[r.alliance_index].push(u8::try_from(i + 1).unwrap());
                let worms = r.worms[..usize::from(r.number_of_worms)]
                    .iter()
                    .map(|w| WormRosterEntry {
                        name: field(w, v),
                        starting_worm_energy: r.initial_worm_energy.into(),
                        health: r.initial_worm_energy.into(),
                        state_code: crate::worms::WormState::ManualPlacementPending.code(),
                        ..Default::default()
                    })
                    .collect();
                Team {
                    owner_participant_or_cpu_code: r.owner_participant_or_cpu_code.into(),
                    alliance_index: r.alliance_index,
                    team_colour_index: r.team_colour_index,
                    non_playing_team_flag: r.non_playing_team_flag,
                    name: field(&r.name, v),
                    worms,
                    initial_team_energy_total: i32::from(r.initial_worm_energy)
                        * i32::from(r.number_of_worms),
                    worm_selection_bag: Vec::new(),
                    strike_aimer_direction: 1,
                    ..Default::default()
                }
            })
            .collect();
        Self {
            roster,
            checkpoint_invalidation_kills: 0,
            checkpoint_invalidation_damage: 0,
            inventories,
            alliance_turn_counts: [0; 6],
            team_standings,
            manual_worm_placement_phase_pending: false,
        }
    }
    pub fn write(&self, out: &mut impl ByteSink, include_alliance_turn_counts: bool) {
        out.dword(self.checkpoint_invalidation_kills);
        // The wire layout places each alliance number at the start of the next record.
        let mut previous = self.checkpoint_invalidation_damage;
        for i in 0..6 {
            out.dword(previous);
            let Some(t) = self.roster.get(i) else {
                out.write(&[0; 0x518]);
                previous = 0;
                continue;
            };
            previous = u32::try_from(t.alliance_index).unwrap();
            out.write(&t.name);
            out.dword(0);
            out.dword(t.initial_team_energy_total.cast_unsigned());
            for w in &t.worms {
                out.dword(w.state_code.cast_unsigned());
                for value in [
                    w.legacy_weighted_teleport_and_terrain_tool_uses,
                    w.weighted_turn_time_seconds,
                    w.last_alive_active_time_seconds,
                    w.highest_turn_kill_count,
                    w.highest_turn_damage,
                    w.weapon_crates_collected,
                    w.utility_crates_collected,
                    w.health_crates_collected,
                    w.donor_cards_collected,
                    w.max_height_above_map_top,
                    w.max_distance_beyond_map_edge,
                ] {
                    out.dword(value.cast_unsigned())
                }
                out.dword(w.baseball_bat_home_runs);
                out.dword(w.number_of_turns_played);
                for count in w.weapon_category_use_counts {
                    out.dword(count)
                }
                out.dword(w.recorded_attack_count);
                out.dword(w.recorded_attacks_without_damage);
                out.dword(w.unsettled_damage);
                out.dword(w.starting_worm_energy);
                out.dword(w.health.cast_unsigned());
                for n in [
                    w.enemy_worms_killed,
                    w.enemy_damage_inflicted,
                    w.allied_worms_killed,
                    w.allied_damage_inflicted,
                    w.recorded_damage_received,
                    w.pending_enemy_kill_announcements,
                ] {
                    out.dword(n)
                }
                out.write(&w.name);
                out.dword(w.remembered_weapon_id);
                out.dword(w.last_enemy_attacker_team);
                out.dword(w.last_enemy_attacker_worm);
                out.dword(w.weapon_action_in_progress);
            }
            for _ in t.worms.len()..8 {
                out.write(&[0; 156]);
            }
            for x in [
                t.crate_bonus_score.cast_unsigned(),
                t.non_playing_team_flag.into(),
                0,
                t.eliminated.into(),
                t.owner_participant_or_cpu_code.cast_unsigned(),
                t.worm_in_control.cast_unsigned(),
                u32::try_from(t.worms.len()).unwrap(),
                t.active_utility_flags.cast_unsigned(),
            ] {
                out.dword(x)
            }
        }
        out.dword(previous);
        out.dword(u32::try_from(self.roster.len()).unwrap());
        for inv in &self.inventories {
            for &x in inv
                .weapon_ammo_counts
                .iter()
                .chain(&inv.weapon_delay_turns_or_lock)
            {
                out.dword(x.cast_unsigned())
            }
        }
        for _ in self.inventories.len()..6 {
            out.write(&[0; 568])
        }
        out.dword(u32::try_from(self.inventories.len()).unwrap());
        out.dword(0);
        out.dword(u32::from(self.manual_worm_placement_phase_pending));
        if include_alliance_turn_counts {
            for x in self.alliance_turn_counts {
                out.dword(x)
            }
        }
    }
}
impl Team {
    pub(crate) fn is_playing_team(&self) -> bool {
        self.non_playing_team_flag == 0
    }

    pub(crate) const UTILITY_LOW_GRAVITY: i32 = 1;
    pub(crate) const UTILITY_FAST_WALK: i32 = 2;
    pub(crate) const UTILITY_LASER_SIGHT: i32 = 4;
    pub(crate) const UTILITY_INVISIBILITY: i32 = 8;
    pub(crate) const UTILITY_DAMAGE_X2: i32 = 16;
    pub(crate) const UTILITY_CRATE_SPY: i32 = 32;

    pub fn write_body(
        &self,
        id: u8,
        logic: i32,
        checksummed: &mut impl ByteSink,
        auxiliary: &mut impl ByteSink,
    ) {
        checksummed.write(&[2, 10]);
        checksummed.dword(id.into());
        for n in [
            self.controls_current_turn,
            self.owner_participant_or_cpu_code,
            self.worm_action_finished,
            self.selected_worm_slot,
            self.pending_ammunition_debit,
            i32::from(self.team_colour_index),
            self.cpu_turn_without_spacebar_action,
            self.auto_reselection_blocked_during_retreat,
            self.number_of_turns_taken,
            self.selected_weapon_id,
            self.restore_selected_weapon,
            self.weapon_homing_sound_requested,
            self.active_projectile_count,
            self.active_roaming_flight_count,
            self.registered_remote_trigger_count,
            self.hot_seat_timer_ms,
            self.previous_hot_seat_timer_ms,
            self.weapon_selection_enabled,
            self.legacy_cpu_turn_adjustment,
        ] {
            checksummed.dword(n.cast_unsigned())
        }
        if logic >= 77 {
            for (bag, left) in [
                (&self.worm_selection_bag, self.worm_selection_bag_size),
                (
                    &self.spent_worm_selection_bag,
                    self.spent_worm_selection_count,
                ),
            ] {
                for &entry in bag {
                    checksummed.dword(entry)
                }
                checksummed.write(&[0; 400][4 * bag.len()..]);
                checksummed.dword(u32::try_from(left).unwrap());
            }
        }
        for n in [
            self.strike_aimer_direction,
            self.placement_cursor_mask_index,
            self.weapon_target_x,
            self.weapon_target_y,
            self.weapon_target_marked,
            self.retain_weapon_target_marker,
        ] {
            auxiliary.dword(n.cast_unsigned())
        }
    }
}
impl Team {
    pub(super) fn read_body(
        &mut self,
        id: u8,
        logic: i32,
        checksummed: &mut Reader<'_>,
        auxiliary: &mut Reader<'_>,
    ) -> Result<(), ReloadError> {
        checksummed.expect(&[2, 10])?;
        if checksummed.word()? != u32::from(id) {
            return Err(ReloadError::InvalidRecord);
        }
        let player = self.owner_participant_or_cpu_code;
        self.controls_current_turn = checksummed.int()?;
        self.owner_participant_or_cpu_code = checksummed.int()?;
        self.worm_action_finished = checksummed.int()?;
        self.selected_worm_slot = checksummed.int()?;
        self.pending_ammunition_debit = checksummed.int()?;
        self.team_colour_index = checksummed.narrow()?;
        self.cpu_turn_without_spacebar_action = checksummed.int()?;
        self.auto_reselection_blocked_during_retreat = checksummed.int()?;
        self.number_of_turns_taken = checksummed.int()?;
        self.selected_weapon_id = checksummed.int()?;
        self.restore_selected_weapon = checksummed.int()?;
        self.weapon_homing_sound_requested = checksummed.int()?;
        self.active_projectile_count = checksummed.int()?;
        self.active_roaming_flight_count = checksummed.int()?;
        self.registered_remote_trigger_count = checksummed.int()?;
        self.hot_seat_timer_ms = checksummed.int()?;
        self.previous_hot_seat_timer_ms = checksummed.int()?;
        self.weapon_selection_enabled = checksummed.int()?;
        self.legacy_cpu_turn_adjustment = checksummed.int()?;
        if self.owner_participant_or_cpu_code != player {
            return Err(ReloadError::InvalidRecord);
        }
        if logic >= 77 {
            (self.worm_selection_bag, self.worm_selection_bag_size) =
                read_worm_bag(checksummed, self.worms.len())?;
            (
                self.spent_worm_selection_bag,
                self.spent_worm_selection_count,
            ) = read_worm_bag(checksummed, self.worms.len())?;
        }
        self.strike_aimer_direction = auxiliary.int()?;
        self.placement_cursor_mask_index = auxiliary.int()?;
        self.weapon_target_x = auxiliary.int()?;
        self.weapon_target_y = auxiliary.int()?;
        self.weapon_target_marked = auxiliary.int()?;
        self.retain_weapon_target_marker = auxiliary.int()?;
        Ok(())
    }
}

fn read_worm_bag(input: &mut Reader<'_>, worms: usize) -> Result<(Vec<u32>, usize), ReloadError> {
    let (tokens, active_len) = super::random::read_selection_bag(input)?;
    // Older versions use an eight-entry bag even for a shorter roster.
    let max_worm_slot = u32::try_from(worms.max(8)).map_err(|_| ReloadError::InvalidRecord)?;
    if tokens[..active_len]
        .iter()
        .any(|&n| n == 0 || n > max_worm_slot)
    {
        return Err(ReloadError::InvalidRecord);
    }
    Ok((tokens, active_len))
}

impl RoundTeamRoster {
    pub(super) fn read(pre: &RoundInitialization, h: &mut Reader<'_>) -> Result<Self, ReloadError> {
        let v = pre.rules.version.logic.0;
        let mut teams = Self::new(pre);
        teams.checkpoint_invalidation_kills = h.word()?;
        teams.checkpoint_invalidation_damage = h.word()?;
        for team in &mut teams.roster {
            team.name = h.bytes()?;
            if h.word()? != 0 {
                return Err(ReloadError::InvalidRecord);
            }
            team.initial_team_energy_total = h.int()?;
            for worm in &mut team.worms {
                worm.read(h)?;
            }
            for _ in team.worms.len()..8 {
                h.expect(&[0; 156])?;
            }
            team.crate_bonus_score = h.int()?;
            team.non_playing_team_flag = h.narrow()?;
            if h.word()? != 0 {
                return Err(ReloadError::InvalidRecord);
            }
            team.eliminated = h.boolean()?;
            if h.int()? != team.owner_participant_or_cpu_code {
                return Err(ReloadError::WrongMatch);
            }
            team.worm_in_control = h.int()?;
            if usize::try_from(h.word()?).ok() != Some(team.worms.len()) {
                return Err(ReloadError::WrongMatch);
            }
            team.active_utility_flags = h.int()?;
            if usize::try_from(h.word()?).ok() != Some(team.alliance_index) {
                return Err(ReloadError::WrongMatch);
            }
        }
        for _ in teams.roster.len()..6 {
            h.expect(&[0; 0x518 + 4])?;
        }
        if usize::try_from(h.word()?).ok() != Some(teams.roster.len()) {
            return Err(ReloadError::WrongMatch);
        }
        for inventory in &mut teams.inventories {
            inventory.weapon_ammo_counts = h.ints()?;
            inventory.weapon_delay_turns_or_lock = h.ints()?;
        }
        for _ in teams.inventories.len()..6 {
            h.expect(&[0; 568])?;
        }
        if usize::try_from(h.word()?).ok() != Some(teams.inventories.len()) {
            return Err(ReloadError::WrongMatch);
        }
        if h.word()? != 0 {
            return Err(ReloadError::InvalidRecord);
        }
        teams.manual_worm_placement_phase_pending = h.boolean()?;
        if v >= 301 && !pre.omit_alliance_turn_counts_from_snapshot {
            teams.alliance_turn_counts = h.words()?;
        }
        Ok(teams)
    }
}

impl WormRosterEntry {
    pub fn state(&self) -> crate::worms::WormState {
        crate::worms::WormState::from_code(self.state_code)
    }

    fn read(&mut self, h: &mut Reader<'_>) -> Result<(), ReloadError> {
        self.state_code = h.int()?;
        [
            self.legacy_weighted_teleport_and_terrain_tool_uses,
            self.weighted_turn_time_seconds,
            self.last_alive_active_time_seconds,
            self.highest_turn_kill_count,
            self.highest_turn_damage,
            self.weapon_crates_collected,
            self.utility_crates_collected,
            self.health_crates_collected,
            self.donor_cards_collected,
            self.max_height_above_map_top,
            self.max_distance_beyond_map_edge,
        ] = h.ints()?;
        self.baseball_bat_home_runs = h.word()?;
        self.number_of_turns_played = h.word()?;
        self.weapon_category_use_counts = h.words()?;
        self.recorded_attack_count = h.word()?;
        self.recorded_attacks_without_damage = h.word()?;
        self.unsettled_damage = h.word()?;
        self.starting_worm_energy = h.word()?;
        self.health = h.int()?;
        [
            self.enemy_worms_killed,
            self.enemy_damage_inflicted,
            self.allied_worms_killed,
            self.allied_damage_inflicted,
            self.recorded_damage_received,
            self.pending_enemy_kill_announcements,
        ] = h.words()?;
        self.name = h.bytes()?;
        self.remembered_weapon_id = h.word()?;
        self.last_enemy_attacker_team = h.word()?;
        self.last_enemy_attacker_worm = h.word()?;
        self.weapon_action_in_progress = h.word()?;
        Ok(())
    }
}
