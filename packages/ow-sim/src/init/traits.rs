// SPDX-License-Identifier: 0BSD
use super::{Participant, RoundInitialization};

mod presence;
pub use presence::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SpriteChecksumCompatibilityProfile {
    CurrentSpriteIds,
    Legacy,
    #[default]
    RecordedChecksumLog,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParticipantRules {
    pub peers_have_pre_560_build: bool,
    pub local_build_560_through_1130: bool,
    pub select_worm_counts_as_super_weapon: bool,
    pub participant_build_57_to_72: [bool; 13],
    pub checksum_resync_disabled: bool,
    pub sprite_checksum_profile: SpriteChecksumCompatibilityProfile,
    /// Stored as -1 or 0 here; native log semantics are still unverified.
    pub legacy_checksum_log_marker: i32,
    pub skip_legacy_roster_token_filter: bool,
    pub prioritize_health_in_alliance_ranking: bool,
    /// Version-derived compatibility metadata; no current consumer or confirmed native semantics.
    pub legacy_frame_turn_flag: bool,
    pub validate_message_lengths: bool,
    pub exclude_inactive_super_sheep_variant_from_weapon_eligibility: bool,
    pub announce_global_weapon_events_in_status_queue: bool,
    pub legacy_plural_status_line_variant: bool,
    pub legacy_poison_gas_inverted_velocity_retention: bool,
    /// Version-derived compatibility metadata; no current consumer or confirmed native semantics.
    pub legacy_team_activity_flag: bool,
    pub skip_legacy_launch_cleanup_settle_delay: bool,
    pub disable_legacy_bang_name_status_reactions: bool,
    pub legacy_status_phrase_set_id: u8,
    pub legacy_short_status_marker_mask: bool,
    pub crate_pickups_after_damage: bool,
    pub batty_rope_mode: u8,
    pub legacy_teleport_target_poll_enabled_by_participant: [bool; 13],
    pub enforce_legacy_minimum_round_duration: bool,
}

struct Session<'a> {
    participants: &'a [Participant],
    local: Option<(usize, &'a Participant)>,
    playback: bool,
    build: i32,
    logic: i32,
    header: u16,
    peers: u8,
}

impl<'a> Session<'a> {
    fn from_pre_match(pre: &'a RoundInitialization) -> Self {
        Self {
            participants: &pre.teams.participants[..pre.teams.participants.len().min(13)],
            local: pre
                .teams
                .local
                .filter(|&index| index < 13)
                .zip(pre.teams.local_machine_player()),
            playback: pre.session.playback,
            build: pre.session.build,
            logic: pre.rules.version.logic.0,
            header: pre.session.replay_header_version,
            peers: pre.session.network_recording_mode,
        }
    }

    fn first_or_majority_vote(
        &self,
        eligible: impl Fn(&Participant) -> bool,
        supports_option: impl Fn(&Participant) -> bool,
        tie: bool,
    ) -> bool {
        if let Some(first) = self.participants.first().filter(|p| eligible(p)) {
            return supports_option(first);
        }
        let vote_balance: i32 = self
            .participants
            .iter()
            .filter(|p| eligible(p))
            .map(|p| if supports_option(p) { 1 } else { -1 })
            .sum();
        vote_balance > 0 || (vote_balance == 0 && tie)
    }

    fn local_or_peer_vote(
        &self,
        eligible: impl Fn(&Participant) -> bool,
        supports_option: impl Fn(&Participant) -> bool,
    ) -> bool {
        if self.playback
            && let Some((_, player)) = self.local
            && eligible(player)
        {
            return supports_option(player);
        }
        self.first_or_majority_vote(eligible, supports_option, false)
    }

    fn vote_with_missing_local_default(
        &self,
        eligible: impl Fn(&Participant) -> bool,
        supports_option: impl Fn(&Participant) -> bool,
        missing_local_vote: bool,
    ) -> bool {
        if self.playback && self.local.is_none() {
            missing_local_vote
        } else {
            self.local_or_peer_vote(eligible, supports_option)
        }
    }

    fn local_build(&self) -> i32 {
        self.local.map_or(self.build, |(_, player)| player.build)
    }

    fn local_client_window(&self, value: bool, low: i32, high: i32) -> bool {
        if !self.playback {
            value
        } else {
            let build = self.local_build();
            build >= low && (build < high || value)
        }
    }

    fn old_art(&self) -> bool {
        let header_matches = self.header == 10 && self.logic >= 33;
        if self.logic >= 343 {
            return false;
        }
        if self.participants.is_empty() {
            return self.playback
                && ((0..560).contains(&self.build)
                    || header_matches
                    || (11..16).contains(&self.header));
        }
        let known = |p: &Participant| p.build >= 0 || p.game_engine_version >= 33;
        if self.playback {
            match self.local {
                None => return false,
                Some((_, p)) if p.build < 560 => {
                    return known(p)
                        || header_matches
                        || ((11..16).contains(&self.header) && self.peers == 0);
                }
                _ => {}
            }
        }
        self.first_or_majority_vote(|p| p.build < 560, known, false)
    }

    fn classify_select_worm_as_super_weapon(&self) -> bool {
        if self.logic >= -2 {
            return false;
        }
        if self.participants.is_empty() {
            return !self.playback || self.build >= 1003;
        }
        let old = |p: &Participant| p.build < 0 && p.game_engine_version < -2;
        if self.playback
            && let Some((_, local)) = self.local.filter(|(_, p)| p.build < 1003)
        {
            return old(local);
        }
        self.first_or_majority_vote(|p| p.build < 1003, old, true)
    }

    fn legacy_status_line_profile(&self) -> (bool, u8) {
        if self.logic >= 217 {
            return (true, 7);
        }
        let Some(first) = self.participants.first() else {
            return (
                self.logic >= 210 && (!self.playback || self.build >= 222),
                7,
            );
        };
        let set = |p: &Participant| {
            u8::try_from(p.legacy_status_phrase_set_id)
                .ok()
                .filter(|&value| value < 9)
        };
        let (mut plain, mut message) = if first.build < 533 {
            (first.build >= 222, set(first).unwrap_or(7))
        } else {
            let (
                mut plain_style_votes,
                mut legacy_style_votes,
                mut highest_phrase_vote_count,
                mut message,
            ) = (0, 0, 0, 7);
            let mut votes = [0; 9];
            for player in self.participants {
                match player.build {
                    i32::MIN..=221 => legacy_style_votes += 1,
                    222..=532 => plain_style_votes += 1,
                    _ => {}
                }
                if let Some(id) = set(player).filter(|_| player.build < 222) {
                    let tally = &mut votes[usize::from(id)];
                    *tally += 1;
                    if *tally > highest_phrase_vote_count {
                        highest_phrase_vote_count = *tally;
                        message = id;
                    }
                }
            }
            (plain_style_votes >= legacy_style_votes, message)
        };
        if self.playback {
            match self.local {
                None => plain = false,
                Some((_, local)) if local.build < 533 => {
                    plain = local.build >= 222;
                    if let Some(id) = set(local) {
                        message = id;
                    }
                }
                _ => {}
            }
        }
        (plain, message)
    }

    fn legacy_plural_status_line_variant(&self) -> bool {
        let Some(first) = self.participants.first() else {
            return false;
        };
        if self.playback
            && let Some((_, local)) = self
                .local
                .filter(|(_, p)| p.build < 222 && p.legacy_status_phrase_set_id != -1)
        {
            return local.legacy_status_phrase_set_id == 3;
        }
        let tally = || {
            self.participants
                .iter()
                .map(|p| match (p.build, p.legacy_status_phrase_set_id) {
                    (255.., _) | (..222, -1) => 0,
                    (..222, 3) => 1,
                    _ => -1,
                })
                .sum::<i32>()
                > 0
        };
        match (first.build, first.legacy_status_phrase_set_id) {
            (..222, 3) => true,
            (..222, -1) | (255.., _) => tally(),
            _ => false,
        }
    }
}

impl ParticipantRules {
    pub fn initial(pre: &RoundInitialization) -> Self {
        let session = Session::from_pre_match(pre);
        let old_art = session.old_art();
        Self {
            peers_have_pre_560_build: old_art,
            local_build_560_through_1130: session.playback
                && old_art
                && session
                    .local
                    .is_some_and(|(_, p)| (560..=1130).contains(&p.build)),
            select_worm_counts_as_super_weapon: session.classify_select_worm_as_super_weapon(),
            ..Self::default()
        }
    }

    pub fn new(pre: &RoundInitialization) -> Self {
        let mut result = Self::initial(pre);
        result.resolve_participant_rules(pre);
        result
    }

    pub fn resolve_participant_rules(&mut self, pre: &RoundInitialization) {
        let session = Session::from_pre_match(pre);
        let version = session.logic;
        let build = session.build;
        let playback = session.playback;
        let first = session.participants.first();
        let peers = first.is_some();
        let first_build = first.map_or(build, |p| p.build);
        let local = session.local;
        let sprite_profile = if uses_legacy_animation_ids(version) {
            SpriteChecksumCompatibilityProfile::Legacy
        } else if version < 33 && playback && peers && local.is_none_or(|(_, p)| p.build < 0) {
            SpriteChecksumCompatibilityProfile::RecordedChecksumLog
        } else {
            SpriteChecksumCompatibilityProfile::CurrentSpriteIds
        };
        let announcement_window = |build| (217..222).contains(&build);
        let announces = if peers {
            let older = session.participants.iter().any(|p| p.build < 217);
            let can_announce = session
                .participants
                .iter()
                .any(|p| announcement_window(p.build));
            session.local_client_window(
                can_announce && (!older || announcement_window(first_build)),
                217,
                222,
            )
        } else {
            announcement_window(build)
        };
        let (disable_legacy_bang_name_status_reactions, legacy_status_phrase_set_id) =
            session.legacy_status_line_profile();
        let uses_short_reaction_markers =
            |p: &Participant| p.build >= 375 || (51..153).contains(&p.build);
        let use_legacy_short_status_marker_mask = if version >= 168 {
            false
        } else if peers {
            if playback && local.is_none() {
                false
            } else if playback && let Some((_, player)) = local.filter(|(_, p)| p.build < 533) {
                uses_short_reaction_markers(player)
            } else {
                session.first_or_majority_vote(
                    |p| p.build < 533 && (first_build < 533 || p.legacy_status_phrase_set_id == 8),
                    uses_short_reaction_markers,
                    false,
                )
            }
        } else {
            playback && build < 153
        };
        let mut legacy_participant = [false; 13];
        if version < 364 {
            if playback && let Some((index, _)) = local.filter(|(_, p)| p.build < 583) {
                legacy_participant[index] = true;
            } else if first_build < 583 {
                legacy_participant[0] = playback || peers;
            } else {
                let mut older = session
                    .participants
                    .iter()
                    .enumerate()
                    .skip(1)
                    .filter(|(_, p)| p.build < 583);
                if let Some((index, _)) = older.next()
                    && older.next().is_none()
                {
                    legacy_participant[index] = true;
                }
            }
        }
        let known_at_minus_two = |p: &Participant| p.build >= 0 || p.game_engine_version >= -2;
        let enforce_legacy_minimum_round_duration = version < 132
            && (version >= -2
                || if peers {
                    session.local_or_peer_vote(|p| p.build < 1003, known_at_minus_two)
                } else {
                    playback && build < 1003
                });
        let old_timer = matches!(
            version,
            36 | 63 | 73 | 86 | 96 | 102 | 108 | 115 | 122 | 138 | 145 | 154 | 162
        ) || ((183..=337).contains(&version) && (version - 183) % 7 == 0);
        let subtract_control_rule = old_timer
            && if peers {
                session.vote_with_missing_local_default(
                    |p| p.build < 560,
                    |p| p.build >= 314,
                    false,
                )
            } else {
                playback && (314..560).contains(&build)
            };
        *self = Self {
            peers_have_pre_560_build: self.peers_have_pre_560_build,
            local_build_560_through_1130: self.local_build_560_through_1130,
            select_worm_counts_as_super_weapon: self.select_worm_counts_as_super_weapon,
            participant_build_57_to_72: core::array::from_fn(|index| {
                session
                    .participants
                    .get(index)
                    .is_some_and(|p| (57..=72).contains(&p.build))
            }),
            checksum_resync_disabled: pre.teams.legacy_client_record_profile
                && version >= 72
                && pre
                    .teams
                    .roster
                    .iter()
                    .all(|team| team.owner_participant_or_cpu_code != 0),
            sprite_checksum_profile: sprite_profile,
            legacy_checksum_log_marker: if sprite_profile
                == SpriteChecksumCompatibilityProfile::RecordedChecksumLog
            {
                -1
            } else {
                0
            },
            skip_legacy_roster_token_filter: version >= 90
                || (peers && session.local_client_window(first_build >= 68, 68, 144)),
            prioritize_health_in_alliance_ranking: version >= 130
                || if peers {
                    session.local_client_window(first_build >= 121, 121, 137)
                } else {
                    version >= 129 && (!playback || build >= 121)
                },
            legacy_frame_turn_flag: peers
                && version < 136
                && session.local_client_window((109..138).contains(&first_build), 109, 138),
            validate_message_lengths: !playback || !peers || session.local_build() >= 104,
            exclude_inactive_super_sheep_variant_from_weapon_eligibility: version >= 182
                || (version >= 175
                    && if peers {
                        session.local_client_window(first_build >= 180, 180, 183)
                    } else {
                        !playback || build >= 180
                    }),
            announce_global_weapon_events_in_status_queue: announces,
            legacy_plural_status_line_variant: session.legacy_plural_status_line_variant(),
            legacy_poison_gas_inverted_velocity_retention: version < 84
                && if peers {
                    session.vote_with_missing_local_default(
                        |p| p.build < 304,
                        |p| p.build == 58,
                        false,
                    )
                } else {
                    version == 83
                },
            legacy_team_activity_flag: version < 259
                && (version >= -1
                    || if peers {
                        session.vote_with_missing_local_default(
                            |p| (p.build ^ 1) < 369,
                            |p| p.build >= 0 || p.game_engine_version >= -1,
                            true,
                        )
                    } else {
                        playback && (build ^ 1) < 369
                    }),
            skip_legacy_launch_cleanup_settle_delay: version < 266
                && (version >= 52
                    || if peers {
                        session.vote_with_missing_local_default(
                            |p| p.build < 370,
                            |p| p.build >= 6 || p.game_engine_version >= 52,
                            false,
                        )
                    } else {
                        session.header == 15 || (6..370).contains(&build)
                    }),
            disable_legacy_bang_name_status_reactions,
            legacy_status_phrase_set_id,
            legacy_short_status_marker_mask: use_legacy_short_status_marker_mask,
            crate_pickups_after_damage: version < 329
                && if peers {
                    session.vote_with_missing_local_default(
                        |p| p.build < 547,
                        |p| p.build >= 507,
                        false,
                    )
                } else {
                    playback && (507..547).contains(&build)
                },
            batty_rope_mode: pre
                .rules
                .extended
                .batty_rope_mode
                .wrapping_sub(u8::from(subtract_control_rule)),
            legacy_teleport_target_poll_enabled_by_participant: legacy_participant,
            enforce_legacy_minimum_round_duration,
        };
    }
}

pub(crate) fn uses_legacy_animation_ids(logic: i32) -> bool {
    (33..43).contains(&logic)
}
