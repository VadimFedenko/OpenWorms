// SPDX-License-Identifier: 0BSD
use crate::{
    EventSink, GameCtx, RoundSimulationState, RoundWorld, StepError,
    init::{
        RoundSetupRequest, RoundStandings, RoundStatistics, TeamRoundStatistics,
        WormRoundStatistics,
    },
    round_manager,
    state::{Inventory, WormRosterEntry},
};
use ow_types::{Fix16, GameInputEvent, ReplayEndState, WeaponCode};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RoundEndPhase {
    #[default]
    Playing,
    WaitingForSettledObjects,
    AwaitingOnlineQuit,
    Fading,
    Stopped,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RoundConclusion {
    result_code: i32,
    phase: RoundEndPhase,
    fade: Fix16,
}

impl RoundConclusion {
    pub fn state(self) -> ReplayEndState {
        replay_completion_state(self.result_code)
    }

    pub fn wire_state(self) -> i32 {
        self.result_code
    }

    pub fn phase(self) -> RoundEndPhase {
        self.phase
    }

    pub fn fade(self) -> Fix16 {
        self.fade
    }

    pub fn ending(self) -> bool {
        matches!(self.phase, RoundEndPhase::Fading | RoundEndPhase::Stopped)
    }

    pub fn engine_frame_steps(self) -> bool {
        !matches!(self.state(), ReplayEndState::Quit | ReplayEndState::Draw)
            && self.phase != RoundEndPhase::Stopped
    }

    fn begin(&mut self, kind: i32) {
        self.result_code = kind;
        if self.phase != RoundEndPhase::Stopped {
            self.phase = RoundEndPhase::Fading;
        }
        self.fade = Fix16::ZERO;
    }

    pub fn observed_replay_message(&mut self, actions: &[GameInputEvent]) {
        if self.result_code != 0 || self.ending() {
            return;
        }
        for action in actions {
            let (reason_code, confirmation_flag_raw) = match *action {
                GameInputEvent::Quit => (1, 1),
                GameInputEvent::Draw => (2, 1),
                GameInputEvent::GameEnd {
                    reason_code,
                    confirmation_flag_raw,
                } => (reason_code, confirmation_flag_raw),
                _ => continue,
            };
            if confirmation_flag_raw == 0 || (0..=2).contains(&reason_code) {
                self.begin(reason_code);
                break;
            }
        }
    }

    pub(crate) fn check_manager(&mut self, round_finished_seen: bool, online: bool) -> bool {
        if self.phase == RoundEndPhase::Stopped || self.result_code != 0 || !round_finished_seen {
            return false;
        }
        if online {
            self.result_code = 3;
            self.phase = RoundEndPhase::WaitingForSettledObjects;
        } else {
            self.begin(3);
        }
        true
    }

    pub fn quit(&mut self, online: bool) {
        if online {
            self.result_code = 1;
            self.phase = RoundEndPhase::AwaitingOnlineQuit;
        } else {
            self.begin(1);
        }
    }

    pub fn draw(&mut self) {
        self.begin(2);
    }

    pub fn ending_wait_state(&mut self) {
        self.begin(self.result_code);
    }

    /// Advances one presentation frame and returns whether the engine is still running.
    pub fn fading_frame(&mut self) -> bool {
        if self.phase == RoundEndPhase::Fading {
            if self.fade >= Fix16::ONE {
                self.phase = RoundEndPhase::Stopped;
            } else {
                self.fade += Fix16::from_raw(1310);
            }
        }
        self.phase != RoundEndPhase::Stopped
    }
}

pub(super) fn replay_completion_state(kind: i32) -> ReplayEndState {
    match kind {
        0 => ReplayEndState::Playing,
        1 => ReplayEndState::Quit,
        2 => ReplayEndState::Draw,
        3 => ReplayEndState::RoundFinished,
        4 => ReplayEndState::GameOver,
        5 => ReplayEndState::UndocumentedResult5,
        6 => ReplayEndState::Fault,
        7 => ReplayEndState::UndocumentedResult7,
        8 => ReplayEndState::PlaybackObjectsSettled,
        _ => ReplayEndState::UnrecognizedResult,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RoundConclusionQuery {
    pub round_finished_seen: bool,
    pub decided: bool,
    pub sudden_death: bool,
}

#[derive(Clone, Debug)]
pub enum RoundTransition {
    Quit(RoundSetupRequest),
    BattleCompleted(RoundSetupRequest),
    FollowingRound(RoundSetupRequest),
}

impl RoundWorld {
    pub fn round_conclusion(&self) -> &RoundConclusion {
        &self.round_conclusion
    }

    /// Presentation and network drivers control the fade and acknowledgment clock.
    pub fn round_end_mut(&mut self) -> &mut RoundConclusion {
        &mut self.round_conclusion
    }

    /// Once the network has acknowledged an ending round, starts its fade and notifies the manager.
    pub fn complete_round_wait(&mut self, events: &mut impl EventSink) -> Result<bool, StepError> {
        if self.faulted {
            return Err(StepError::Faulted);
        }
        if !matches!(
            self.round_conclusion.phase(),
            RoundEndPhase::WaitingForSettledObjects | RoundEndPhase::AwaitingOnlineQuit
        ) {
            return Ok(false);
        }
        let root = self
            .tasks
            .root()
            .ok_or(StepError::PreStep("no turn manager"))?;
        self.round_conclusion.ending_wait_state();
        let mut context = GameCtx {
            state: &mut self.state,
            tasks: &mut self.tasks,
            events,
        };
        context
            .start_round_conclusion(root)
            .inspect_err(|_| self.faulted = true)?;
        Ok(true)
    }

    pub fn round_conclusion_query(&self) -> RoundConclusionQuery {
        let turn = &self.state.turn;
        RoundConclusionQuery {
            round_finished_seen: turn.round_finished != 0,
            decided: round_manager::round_finished(&self.state),
            sudden_death: turn.turns_until_sudden_death != 0 || turn.sudden_death != 0,
        }
    }

    pub fn round_statistics(&self) -> RoundStatistics {
        round_result_entries(&self.state, self.round_conclusion.state())
    }

    /// Counts the finished round and prepares a fresh request with carried inventories.
    pub fn round_transition(
        &self,
        completed_round_request: &RoundSetupRequest,
        upcoming_team_roster: Option<&RoundSetupRequest>,
    ) -> RoundTransition {
        let state = &self.state;
        let result = resolved_state(state, self.round_conclusion.state());
        round_standings(state, result).transition(
            completed_round_request,
            &state.round_initialization,
            upcoming_team_roster,
            |alliance| state.teams.inventories.get(alliance).map(round_stock),
        )
    }
}

pub(super) fn round_standings(
    state: &RoundSimulationState,
    result: ReplayEndState,
) -> RoundStandings {
    RoundStandings {
        result,
        leading_team: round_manager::team_standings::leader(state),
        legacy_times_ms: state
            .participants
            .enforce_legacy_minimum_round_duration
            .then_some((
                state.turn_control.round_elapsed_ms.0,
                state.turn_control.total_active_turn_time_ms.0,
            )),
    }
}

fn round_stock(inventory: &Inventory) -> [i16; WeaponCode::COUNT] {
    inventory.weapon_ammo_counts.map(|count| {
        let [a, b, ..] = count.to_le_bytes();
        i16::from_le_bytes([a, b])
    })
}

pub(super) fn resolved_state(
    state: &RoundSimulationState,
    reported_result: ReplayEndState,
) -> ReplayEndState {
    if reported_result == ReplayEndState::RoundFinished && state.random.round_end_result_code != 0 {
        replay_completion_state(state.random.round_end_result_code.cast_signed())
    } else {
        reported_result
    }
}

fn round_result_entries(
    state: &RoundSimulationState,
    reported_result: ReplayEndState,
) -> RoundStatistics {
    RoundStatistics {
        replay_completion_state: resolved_state(state, reported_result),
        round_elapsed_ms: state.turn_control.round_elapsed_ms.0.cast_unsigned(),
        total_active_turn_time_ms: state
            .turn_control
            .total_active_turn_time_ms
            .0
            .cast_unsigned(),
        highest_ranked_team: round_manager::team_standings::leader(state),
        enforce_legacy_minimum_round_duration: state
            .participants
            .enforce_legacy_minimum_round_duration,
        teams: state
            .teams
            .roster
            .iter()
            .map(|team| TeamRoundStatistics {
                eliminated: team.eliminated,
                crate_bonus_score: team.crate_bonus_score,
                worms: team.worms.iter().map(WormRoundStatistics::from).collect(),
            })
            .collect(),
        allied_weapon_stock: state.teams.inventories.iter().map(round_stock).collect(),
        players: state.round_initialization.teams.participants.len(),
    }
}

impl From<&WormRosterEntry> for WormRoundStatistics {
    fn from(worm: &WormRosterEntry) -> Self {
        Self {
            unsettled_damage: worm.unsettled_damage,
            starting_worm_energy: worm.starting_worm_energy,
            health: worm.health,
            recorded_damage_received: worm.recorded_damage_received,
            enemy_worms_killed: worm.enemy_worms_killed,
            enemy_damage_inflicted: worm.enemy_damage_inflicted,
            allied_worms_killed: worm.allied_worms_killed,
            allied_damage_inflicted: worm.allied_damage_inflicted,
            legacy_weighted_teleport_and_terrain_tool_uses: worm
                .legacy_weighted_teleport_and_terrain_tool_uses,
            weighted_turn_time_seconds: worm.weighted_turn_time_seconds,
            last_alive_active_time_seconds: worm.last_alive_active_time_seconds,
            highest_turn_kill_count: worm.highest_turn_kill_count,
            highest_turn_damage: worm.highest_turn_damage,
            weapon_crates_collected: worm.weapon_crates_collected,
            utility_crates_collected: worm.utility_crates_collected,
            health_crates_collected: worm.health_crates_collected,
            donor_cards_collected: worm.donor_cards_collected,
            max_height_above_map_top: worm.max_height_above_map_top,
            max_distance_beyond_map_edge: worm.max_distance_beyond_map_edge,
            baseball_bat_home_runs: worm.baseball_bat_home_runs,
            number_of_turns_played: worm.number_of_turns_played,
            weapon_category_use_counts: worm.weapon_category_use_counts,
            recorded_attack_count: worm.recorded_attack_count,
            recorded_attacks_without_damage: worm.recorded_attacks_without_damage,
        }
    }
}
