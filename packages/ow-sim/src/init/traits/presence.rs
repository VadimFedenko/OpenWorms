// SPDX-License-Identifier: 0BSD
use super::{ParticipantRules, RoundInitialization};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HostStatusMarker {
    IneligibleToHost,
    MachineDeparted,
    #[default]
    HostCandidate,
    CurrentHost,
    ElectedHost,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd, Eq, Ord)]
pub enum RoundEndPrediction {
    Disproved,
    #[default]
    None,
    PredictedRoundEnd,
}

#[derive(Clone, Debug)]
pub struct ParticipantPresence {
    pub disconnection_reason: [u8; 13],
    pub in_active_round: [bool; 13],
    pub machine_connected: [bool; 13],
    pub departure_registered: [bool; 13],
    pub host_status_markers: [HostStatusMarker; 13],
    pub host: i8,
    pub pending_team_forced_out_flags: [bool; 6],
    pub last_queued_departing_team_number: u8,
    pub round_end_predicted: RoundEndPrediction,
    pub previously_in_round: [bool; 13],
    pub predicted_end_cancel_frame: i32,
    pub report_ignored_without_version_17: [bool; 13],
    pub legacy_quit_marker_supported_by_peer: [bool; 13],
    count: usize,
    playback: bool,
    logic: i32,
    replay_container: u16,
    header: u16,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TeamPresence {
    pub owner: i8,
    pub alliance: usize,
    pub active: bool,
    pub eliminated: bool,
    /// Receives the initial roster total in the current implementation.
    pub recorded_initial_team_energy: i32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ActiveTeamControl {
    pub count: usize,
    pub local: usize,
    pub remote_machine: usize,
    pub controlled_by_player: usize,
    pub previous_player: i8,
    /// One-based roster index, or zero when no team has played.
    pub last_controlling_team_number: u8,
}

impl ParticipantPresence {
    pub fn new(pre: &RoundInitialization, rules: &ParticipantRules) -> Self {
        let count = pre.teams.participants.len().min(13);
        let host = pre
            .teams
            .local
            .filter(|&index| index < 13)
            .and_then(|index| i8::try_from(index).ok())
            .unwrap_or(-1);
        let mut presence = Self {
            disconnection_reason: [0; 13],
            in_active_round: [false; 13],
            machine_connected: [false; 13],
            departure_registered: [false; 13],
            host_status_markers: [HostStatusMarker::HostCandidate; 13],
            host,
            pending_team_forced_out_flags: [false; 6],
            last_queued_departing_team_number: 0,
            round_end_predicted: RoundEndPrediction::None,
            previously_in_round: [false; 13],
            predicted_end_cancel_frame: -1,
            report_ignored_without_version_17: core::array::from_fn(|index| {
                pre.teams
                    .participants
                    .get(index)
                    .is_none_or(|p| p.game_engine_version != 17)
            }),
            legacy_quit_marker_supported_by_peer: rules.participant_build_57_to_72,
            count,
            playback: pre.session.playback,
            logic: pre.rules.version.logic.0,
            replay_container: pre.session.replay_container_version,
            header: pre.session.replay_header_version,
        };
        presence.in_active_round[..count].fill(true);
        presence.machine_connected[..count].fill(true);
        if let Some(host) = slot(i32::from(host)) {
            presence.host_status_markers[..count].fill(HostStatusMarker::MachineDeparted);
            presence.host_status_markers[host] = HostStatusMarker::CurrentHost;
        } else {
            presence.host_status_markers[..count].fill(HostStatusMarker::IneligibleToHost);
            for team in &pre.teams.roster {
                if let Some(owner) = slot(i32::from(team.owner_participant_or_cpu_code)) {
                    presence.host_status_markers[owner] = HostStatusMarker::HostCandidate;
                }
            }
        }
        presence
    }

    pub fn recount_host_teams(&self, active: &mut ActiveTeamControl, teams: &[TeamPresence]) {
        active.local = 0;
        active.remote_machine = 0;
        for team in teams.iter().filter(|team| team.active && team.owner >= 0) {
            if team.owner == self.host {
                active.local += 1;
            } else {
                active.remote_machine += 1;
            }
        }
        active.controlled_by_player = active.local + active.remote_machine;
    }

    pub fn register_machine_departure(&mut self, player: i32) {
        if let Some(player) = slot(player) {
            self.departure_registered[player] = true;
        }
    }

    pub fn register_player_status(&mut self, player: i32, code: i32) {
        let Some(index) =
            slot(player).filter(|&index| index < self.count && player != i32::from(self.host))
        else {
            return;
        };
        let reason = if self.logic < 17 {
            if self.header >= 10 {
                12
            } else if self.header >= 7 {
                11
            } else {
                6
            }
        } else {
            match code {
                0 if !self.report_ignored_without_version_17[index] => 6,
                -1 if self.header >= 7 => 1,
                1 => 6,
                2 if self.header >= 7 => 7,
                4 if self.header >= 7 => 8,
                _ => return,
            }
        };
        self.player_departure(player, reason);
    }

    pub fn player_departure(&mut self, player: i32, reason: u8) {
        let Some(index) = slot(player) else { return };
        if matches!(reason, 0 | 9) {
            return;
        }
        if self.disconnection_reason[index] == 0 || !matches!(reason, 1 | 2) {
            self.disconnection_reason[index] = reason;
        }
        if self.host_status_markers[index] == HostStatusMarker::HostCandidate {
            self.resolve_departure(index);
        }
        match reason {
            1 | 7 | 8 | 11 | 12 => self.mark_machine_out_of_round(index),
            4 | 5 => {
                if !(self.playback && self.header >= 18 && index != 0 && self.host != 0) {
                    self.mark_machine_out_of_round(index);
                }
            }
            2 | 3 => {}
            _ => return,
        }
        self.machine_connected[index] = false;
    }

    fn resolve_departure(&mut self, player: usize) {
        self.host_status_markers[player] = HostStatusMarker::MachineDeparted;
        let machines_with_marker = |marker| {
            self.host_status_markers[..self.count]
                .iter()
                .enumerate()
                .filter_map(move |(index, &current)| (current == marker).then_some(index))
        };
        let mut candidates = machines_with_marker(HostStatusMarker::HostCandidate);
        let mut ineligible = machines_with_marker(HostStatusMarker::IneligibleToHost);
        let choice = match (candidates.next(), ineligible.next()) {
            (Some(candidate), None)
                if candidates.next().is_none()
                    && !(self.replay_container == 1 && self.logic < 3) =>
            {
                Some((candidate, HostStatusMarker::ElectedHost))
            }
            (None, None) => Some((0, HostStatusMarker::CurrentHost)),
            (None, Some(candidate)) if ineligible.next().is_none() => {
                Some((candidate, HostStatusMarker::CurrentHost))
            }
            _ => None,
        };
        if let Some((index, mark)) = choice {
            self.host_status_markers[index] = mark;
            self.host = i8::try_from(index).expect("participant slot");
        }
    }

    fn mark_machine_out_of_round(&mut self, player: usize) {
        self.in_active_round[player] = false;
        if player == 0 {
            self.in_active_round[..self.count].fill(false);
            if let Some(host) = slot(i32::from(self.host)) {
                self.in_active_round[host] = true;
            }
        }
    }

    pub fn activate_departure_queue(&mut self, teams: &[TeamPresence]) {
        let all_non_host_teams_out_or_pending = teams
            .iter()
            .zip(self.pending_team_forced_out_flags)
            .all(|(team, forced_out_pending)| {
                team.owner == self.host || team.eliminated || forced_out_pending
            });
        if all_non_host_teams_out_or_pending {
            self.mark_machine_out_of_round(0);
        }
    }

    pub fn decode_legacy_quit_marker(
        &self,
        encoded_player_word: i32,
        quit_marker_code: i32,
    ) -> Option<i32> {
        let player = encoded_player_word >> 24;
        if quit_marker_code != 32
            || slot(player).is_none_or(|index| index >= self.count)
            || player == i32::from(self.host)
        {
            return None;
        }
        let peer = if player == 0 { i32::from(self.host) } else { 0 };
        slot(peer)
            .filter(|&index| self.legacy_quit_marker_supported_by_peer[index])
            .map(|_| player)
    }

    pub fn decode_replay_quit_marker(
        &self,
        encoded_player_word: i32,
        quit_marker_code: i32,
    ) -> Option<i32> {
        if self.replay_container < 12 {
            None
        } else {
            self.decode_legacy_quit_marker(encoded_player_word, quit_marker_code)
        }
    }

    /// The caller supplies the next team's owner from the turn order when between turns.
    pub fn player_quit_requests(
        &mut self,
        player: i32,
        active: ActiveTeamControl,
        next_owner: Option<i8>,
    ) -> bool {
        if player != 0 && self.host != 0 && (active.count == 0 || active.previous_player != 0) {
            return false;
        }
        self.player_departure(player, 1);
        if !self.playback || self.replay_container >= 17 {
            return false;
        }
        if active.count != 0 {
            i32::from(active.previous_player) == player && slot(player).is_some()
        } else {
            next_owner != Some(self.host)
        }
    }

    pub fn team_quit_requests(
        &mut self,
        team: u8,
        from_deferred_departure_queue: bool,
        frame: i32,
        active: ActiveTeamControl,
        teams: &[TeamPresence],
    ) -> bool {
        let Some(index) = team
            .checked_sub(1)
            .map(usize::from)
            .filter(|&index| index < self.pending_team_forced_out_flags.len())
        else {
            return false;
        };
        let Some(departing_team) = teams.get(index) else {
            return false;
        };
        if !self.playback || self.replay_container >= 17 {
            return false;
        }
        let player = departing_team.owner;
        let Some(slot) = slot(i32::from(player)) else {
            return false;
        };
        let reason = self.disconnection_reason[slot];
        let mut evaluate_round_result = true;
        if reason == 0 && self.replay_container < 7 {
            self.disconnection_reason[slot] = 11;
        } else if self.host != player && matches!(reason, 0 | 6) {
            if reason == 0 && self.host > 0 && player > 0 {
                if !from_deferred_departure_queue && self.in_active_round[0] {
                    if active.local != 0 {
                        self.pending_team_forced_out_flags.fill(false);
                        self.pending_team_forced_out_flags[index] = true;
                        self.last_queued_departing_team_number = team;
                        return true;
                    }
                    if remaining_alliances(teams, index) {
                        if team == active.last_controlling_team_number
                            && frame > self.predicted_end_cancel_frame
                        {
                            self.round_end_predicted = RoundEndPrediction::PredictedRoundEnd;
                            self.previously_in_round = self.in_active_round;
                            self.mark_machine_out_of_round(0);
                        } else if team != active.last_controlling_team_number
                            && self.round_end_predicted != RoundEndPrediction::None
                        {
                            self.revoke_predicted_round_end(frame);
                        }
                    } else {
                        self.round_end_predicted = RoundEndPrediction::Disproved;
                        self.mark_machine_out_of_round(0);
                        evaluate_round_result = false;
                    }
                }
            } else {
                if reason == 0 {
                    self.disconnection_reason[slot] = 1;
                }
                self.mark_machine_out_of_round(slot);
            }
        }
        if evaluate_round_result
            && self.round_end_predicted == RoundEndPrediction::PredictedRoundEnd
            && !remaining_alliances(teams, index)
        {
            self.round_end_predicted = RoundEndPrediction::Disproved;
        }
        false
    }

    pub fn revoke_predicted_round_end(&mut self, frame: i32) {
        self.round_end_predicted = RoundEndPrediction::None;
        self.in_active_round = self.previously_in_round;
        self.predicted_end_cancel_frame = frame;
    }

    pub fn validate_round_end_prediction(
        &mut self,
        command: u8,
        initial_word: Option<i32>,
        active: ActiveTeamControl,
        frame: i32,
    ) {
        if self.round_end_predicted == RoundEndPrediction::None {
            return;
        }
        match command {
            0 | 22 => return,
            2 | 108 if active.controlled_by_player == 0 => return,
            15 => {
                if initial_word.is_some_and(|sender| sender != i32::from(self.host)) {
                    self.revoke_predicted_round_end(frame);
                }
                return;
            }
            _ => {}
        }
        if self.round_end_predicted == RoundEndPrediction::PredictedRoundEnd
            || active.remote_machine != 0
        {
            self.revoke_predicted_round_end(frame);
        }
    }
}

fn slot(player: i32) -> Option<usize> {
    usize::try_from(player).ok().filter(|&index| index < 13)
}

fn remaining_alliances(teams: &[TeamPresence], departing_team: usize) -> bool {
    let mut team_standing = teams.iter().enumerate().filter(|&(index, team)| {
        index != departing_team && !team.eliminated && team.recorded_initial_team_energy > 0
    });
    team_standing
        .next()
        .is_some_and(|(_, first)| team_standing.any(|(_, team)| team.alliance != first.alliance))
}
