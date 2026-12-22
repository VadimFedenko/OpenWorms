//! Match preparation and world construction.

mod alliances;
mod compat;
mod participants;
mod power;
mod prepare_following_round;
mod request;
mod rubberworm;
mod rules;
mod traits;
pub use prepare_following_round::*;
pub use traits::*;

use crate::landgen::{GeneratedLandscape, LandscapeBuildLimits};
pub use alliances::{AlliedColourGroup, roll};
pub use participants::*;
pub use request::*;
pub use rules::*;

#[derive(Clone, Debug)]
pub struct RoundInitialization {
    pub session: SessionRules,
    pub map: LandscapeSetupRequest,
    pub map_option_flag: u8,
    pub map_indestructible_border: bool,
    pub rules: RoundRuleSet,
    pub scheme: [u8; 402],
    pub teams: RoundTeamRoster,
    pub alliances: [AlliedColourGroup; 6],
    pub initial_alliance: i8,
    pub round_number: u32,
    pub setup_random_seed: u32,
    pub game_logic_seed: u32,
    /// [zero-wins rule supported, finish match after one round].
    pub legacy_single_round_match_flags: [bool; 2],
    pub omit_alliance_turn_counts_from_snapshot: bool,
    pub russian_voice_pack: [bool; 6],
}

pub fn initialize_game_settings(
    req: &RoundSetupRequest,
) -> Result<RoundInitialization, StartError> {
    let teams = RoundTeamRoster::select(req)?;
    let mut scheme = req.scheme;
    let rules = RoundRuleSet::expand(req, &teams, &mut scheme)?;
    let mut pre = RoundInitialization {
        teams,
        rules,
        scheme,
        map: req.map.clone(),
        session: req.session,
        map_option_flag: 0,
        map_indestructible_border: false,
        alliances: core::array::from_fn(|_| AlliedColourGroup::default()),
        initial_alliance: 0,
        round_number: 0,
        setup_random_seed: req.setup_random_seed,
        game_logic_seed: 0,
        legacy_single_round_match_flags: [false; 2],
        omit_alliance_turn_counts_from_snapshot: false,
        russian_voice_pack: [false; 6],
    };
    pre.fill_alliances(req)?;
    Ok(pre)
}

enum TiedVote {
    Accept,
    Reject,
}

impl RoundInitialization {
    pub(crate) const FINISH_MATCH_AFTER_ONE_ROUND_INDEX: usize = 1;
    pub fn landscape_build_constraints(&self) -> LandscapeBuildLimits {
        let version = self.rules.version.logic.0;
        let old = match self.teams.participants.first() {
            None => {
                self.session.replay_header_version < 15 || self.session.build.cast_unsigned() < 29
            }
            Some(first) if !self.session.playback => first.build < 29,
            Some(first) => match self.teams.local_machine_player() {
                None => true,
                Some(local) if local.build < 435 => local.build < 29,
                _ => first.build < 29,
            },
        };
        let worms = self
            .teams
            .roster
            .iter()
            .map(|t| u16::from(t.number_of_worms))
            .sum::<u16>();
        let raised = (version >= 59 && worms > 18)
            || (version >= 58
                && (self.scheme[17] >= 8
                    || !matches!(self.rules.base.hazard_placement.maximum_object_count, 0 | 8)));
        LandscapeBuildLimits {
            maximum_water_percentage: (version < 72 && old).then_some(50),
            placement_hole_capacity: if raised { 300 } else { 32 },
            quota_expands_placement_hole_capacity: version >= 72,
        }
    }

    fn vote_for_compatibility(
        &self,
        first_excluded_build: i32,
        tied_vote: TiedVote,
        predicate: fn(&Participant) -> bool,
    ) -> bool {
        let participants = &self.teams.participants;
        if self.session.playback
            && let Some(local) = self
                .teams
                .local_machine_player()
                .filter(|p| p.build < first_excluded_build)
        {
            return predicate(local);
        }
        if let Some(first) = participants
            .first()
            .filter(|p| p.build < first_excluded_build)
        {
            return predicate(first);
        }
        let vote_balance = participants
            .iter()
            .filter(|p| p.build < first_excluded_build)
            .fold(0i32, |a, p| a + if predicate(p) { 1 } else { -1 });
        vote_balance > 0 || (vote_balance == 0 && matches!(tied_vote, TiedVote::Accept))
    }
}

pub fn finalize_round_settings(pre: &mut RoundInitialization, land: &GeneratedLandscape) {
    if matches!(pre.map.kind, -2 | -1) {
        pre.setup_random_seed = land.setup_random_seed;
        pre.map_option_flag = if pre.map.kind == -1 {
            0xf8
        } else {
            u8::from(land.cavern_mode != 0)
        };
    }
    if let Some(flag) = land.map_indestructible_border {
        pre.map_indestructible_border = flag
    }
    let version = pre.rules.version.logic.0;
    let peers = !pre.teams.participants.is_empty();
    let seal = version >= -2
        || if peers {
            pre.vote_for_compatibility(1003, TiedVote::Reject, |p| {
                p.build >= 0 || p.game_engine_version >= -2
            })
        } else {
            pre.session.playback && pre.session.build < 1003
        };
    if seal {
        for row in &mut pre.alliances {
            let delay = &mut row.delays[55];
            if pre.map_indestructible_border {
                *delay = 99
            } else if peers && *delay == 99 {
                *delay = 0
            }
        }
    }
    let zero_wins_rule_supported = version >= 78
        || if peers {
            pre.vote_for_compatibility(1003, TiedVote::Accept, |p| p.build >= 47)
        } else {
            !pre.session.playback || pre.session.build >= 47
        };
    pre.legacy_single_round_match_flags = [
        zero_wins_rule_supported,
        zero_wins_rule_supported && pre.rules.base.number_of_wins == 0,
    ];
    pre.omit_alliance_turn_counts_from_snapshot = (301..308).contains(&version)
        && if peers {
            pre.vote_for_compatibility(1026, TiedVote::Reject, |p| {
                p.build == 450 && (301..308).contains(&p.game_engine_version)
            })
        } else {
            pre.session.build == 450
        };
}
