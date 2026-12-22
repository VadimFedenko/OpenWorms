// SPDX-License-Identifier: 0BSD

use super::{RoundInitialization, RoundSetupRequest};
use crate::RoundTransition;
use alloc::vec::Vec;
use ow_types::{ReplayEndState, TeamNumber, WeaponCode};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoundStatistics {
    pub replay_completion_state: ReplayEndState,
    pub round_elapsed_ms: u32,
    pub total_active_turn_time_ms: u32,
    /// Position in the launched roster, starting at one. Zero indicates empty standings.
    pub highest_ranked_team: i32,
    pub enforce_legacy_minimum_round_duration: bool,
    pub teams: Vec<TeamRoundStatistics>,
    pub allied_weapon_stock: Vec<[i16; WeaponCode::COUNT]>,
    pub players: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TeamRoundStatistics {
    pub worms: Vec<WormRoundStatistics>,
    pub eliminated: bool,
    pub crate_bonus_score: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WormRoundStatistics {
    pub unsettled_damage: u32,
    pub starting_worm_energy: u32,
    pub health: i32,
    pub recorded_damage_received: u32,
    pub enemy_worms_killed: u32,
    pub enemy_damage_inflicted: u32,
    pub allied_worms_killed: u32,
    pub allied_damage_inflicted: u32,
    pub legacy_weighted_teleport_and_terrain_tool_uses: i32,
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
    pub weapon_category_use_counts: [u32; 5],
    pub recorded_attack_count: u32,
    pub recorded_attacks_without_damage: u32,
}

/// Only legacy results impose minimum round and active-turn times.
pub(crate) struct RoundStandings {
    pub result: ReplayEndState,
    pub leading_team: i32,
    pub legacy_times_ms: Option<(i32, i32)>,
}
impl RoundStandings {
    fn leader_after(&self, minimum_round_ms: i32, minimum_turn_ms: i32) -> Option<TeamNumber> {
        if self.leading_team <= 0
            || !matches!(
                self.result,
                ReplayEndState::RoundFinished
                    | ReplayEndState::GameOver
                    | ReplayEndState::UndocumentedResult5
            )
            || self
                .legacy_times_ms
                .is_some_and(|(round, active)| round < minimum_round_ms || active < minimum_turn_ms)
        {
            return None;
        }
        Some(TeamNumber(self.leading_team))
    }
    pub(crate) fn winner(&self) -> Option<TeamNumber> {
        self.leader_after(15_000, 5_000)
    }
}
impl RoundStatistics {
    fn standings(&self) -> RoundStandings {
        RoundStandings {
            result: self.replay_completion_state,
            leading_team: self.highest_ranked_team,
            legacy_times_ms: self.enforce_legacy_minimum_round_duration.then_some((
                self.round_elapsed_ms.cast_signed(),
                self.total_active_turn_time_ms.cast_signed(),
            )),
        }
    }

    /// Settle the completed round and build only the request its outcome needs.
    /// A lobby may supply an updated roster; otherwise the scored teams carry over.
    pub fn transition(
        &self,
        completed: &RoundSetupRequest,
        launched: &RoundInitialization,
        replacement_roster: Option<&RoundSetupRequest>,
    ) -> RoundTransition {
        self.standings()
            .transition(completed, launched, replacement_roster, |alliance| {
                self.allied_weapon_stock.get(alliance).copied()
            })
    }
}

impl RoundStandings {
    pub(crate) fn transition(
        self,
        completed: &RoundSetupRequest,
        launched: &RoundInitialization,
        replacement_roster: Option<&RoundSetupRequest>,
        stock_by_alliance: impl Fn(usize) -> Option<[i16; WeaponCode::COUNT]>,
    ) -> RoundTransition {
        let mut request = completed.clone();
        if matches!(self.result, ReplayEndState::Playing | ReplayEndState::Quit) {
            return RoundTransition::Quit(request);
        }
        if launched.legacy_single_round_match_flags
            [RoundInitialization::FINISH_MATCH_AFTER_ONE_ROUND_INDEX]
            || credit_round_winner_and_check_match_end(&mut request, launched, &self)
        {
            return RoundTransition::BattleCompleted(request);
        }

        if let Some(roster) = replacement_roster {
            request.players.clone_from(&roster.players);
            request.teams.clone_from(&roster.teams);
            request.local_machine_slot = roster.local_machine_slot;
            request
                .recorded_game_id
                .clone_from(&roster.recorded_game_id);
        }
        prepare_next_round(&mut request, launched, stock_by_alliance);
        RoundTransition::FollowingRound(request)
    }
}

fn credit_round_winner_and_check_match_end(
    request: &mut RoundSetupRequest,
    launched: &RoundInitialization,
    standings: &RoundStandings,
) -> bool {
    if standings.leader_after(2_000, 2_000).is_none() {
        return false;
    }
    let wins_required = i32::from(launched.scheme[0x18].cast_signed());
    let Some(winner) = standings
        .winner()
        .and_then(|team| usize::try_from(team.0 - 1).ok())
    else {
        // A legacy short round with no qualifying winner does not add a series win.
        return wins_required <= 0;
    };
    let Some(winner) = launched.teams.roster.get(winner) else {
        return false;
    };
    let alliance = winner.team_colour_index.cast_signed();
    for team in request
        .teams
        .iter_mut()
        .flatten()
        .filter(|team| team.alliance_colour_index == alliance)
    {
        team.wins = team.wins.wrapping_add(1);
    }
    i32::from(winner.wins.wrapping_add(1)) >= wins_required
}

fn prepare_next_round(
    next: &mut RoundSetupRequest,
    launched: &RoundInitialization,
    stock_by_alliance: impl Fn(usize) -> Option<[i16; WeaponCode::COUNT]>,
) {
    let mut alliance_numbers = [None; 6];
    let mut following_identifier = 0;
    let mut numbered = [None; 6];
    let mut team_counts = [0; 6];
    for (team, alliance) in next.teams.iter().zip(&mut numbered) {
        let Some(team) = team else { continue };
        let Some(number) = usize::try_from(team.alliance_colour_index)
            .ok()
            .and_then(|id| alliance_numbers.get_mut(id))
        else {
            continue;
        };
        let number = *number.get_or_insert_with(|| {
            let id = following_identifier;
            following_identifier += 1;
            id
        });
        team_counts[number] += 1;
        *alliance = Some(number);
    }

    let [low, high, _, _] = launched.round_number.to_le_bytes();
    next.alliances.previous_round_count_or_legacy_selector = u16::from_le_bytes([low, high]);
    next.alliances.starting_alliance_index = rotate_turn_order(
        launched.initial_alliance,
        i8::try_from(following_identifier).expect("six alliances"),
    );
    next.alliances.rows = (0..following_identifier)
        .map(|id| {
            (
                rotate_turn_order(launched.alliances[id].first_turn_team, team_counts[id]),
                None,
            )
        })
        .collect();
    if launched.scheme[0x08] != 0 && launched.round_number.cast_signed() > 0 {
        for (team, alliance) in next.teams.iter().zip(numbered) {
            let (Some(team), Some(alliance)) = (team, alliance) else {
                continue;
            };
            let Some(previous_team) = launched
                .teams
                .roster
                .iter()
                .find(|previous_team| {
                    ow_types::bytes_before_nul(&previous_team.name)
                        == ow_types::bytes_before_nul(&team.name)
                })
                .filter(|previous_team| previous_team.non_playing_team_flag == 0)
            else {
                continue;
            };
            next.alliances.rows[alliance].1.get_or_insert_with(|| {
                stock_by_alliance(previous_team.alliance_index).unwrap_or([0; WeaponCode::COUNT])
            });
        }
    }

    next.alliances.worm_selection_mode = ((-1..=1).contains(&next.session.logic.0)
        && launched.scheme[9] != 0)
        .then_some(launched.rules.base.worm_selection_mode);
    next.scheme = launched.scheme;
    next.setup_random_seed = launched.setup_random_seed;
}

fn rotate_turn_order(current: i8, count: i8) -> i8 {
    // The widened addition retains the special negative starting indices.
    let next = i16::from(current) + 1;
    if next >= i16::from(count) {
        0
    } else {
        i8::try_from(next).expect("team count is at most six")
    }
}
