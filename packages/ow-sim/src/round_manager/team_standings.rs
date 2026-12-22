use super::*;
use crate::state::RoundTeamRoster;
use alloc::vec::Vec;
#[derive(Clone, Default)]
struct StandingsMotion {
    swap: Option<(usize, i32)>,
    removal_animation: Option<(i32, i32, bool)>,
}
impl StandingsMotion {
    fn tick(&mut self, rows: &mut Vec<u8>) -> i32 {
        let mut bounce = 0;
        if let Some((i, progress)) = &mut self.swap {
            *progress += 0xf5c;
            if *progress >= 65536 {
                rows.swap(*i, *i + 1);
                self.swap = None
            }
        }
        if let Some((height, speed, came_to_rest)) = &mut self.removal_animation {
            *speed += 0x20c;
            *height += *speed;
            if *height >= 65536 {
                if *came_to_rest {
                    if rows.len() > 1 {
                        bounce = 4 * speed.abs()
                    }
                    rows.pop();
                    self.removal_animation = None
                } else {
                    *came_to_rest = true;
                    *speed = 0;
                    *height = 0
                }
            }
        }
        bounce
    }
}
#[derive(Clone, Default)]
pub(crate) struct RoundHealthBarOrder {
    order: Vec<u8>,
    bounce: i32,
    velocity: i32,
    motion: [StandingsMotion; 7],
}
impl RoundHealthBarOrder {
    pub(crate) fn new(teams: &RoundTeamRoster) -> Self {
        let mut standings_board = Self::default();
        for t in &teams.roster {
            let a = u8::try_from(t.alliance_index).unwrap();
            if !standings_board.order.contains(&a) {
                standings_board.order.push(a)
            }
        }
        standings_board
    }
}
impl RoundSimulationState {
    /// Team id and fractional row offset, in display order.
    pub fn standing_rows(&self) -> Vec<(u8, i32)> {
        let board = &self.transient.standings_board;
        let mut rows = Vec::new();
        let offset = |slot: usize, i: usize, len: usize| {
            let motion = &board.motion[slot];
            match (motion.swap, motion.removal_animation) {
                (Some((a, q)), _) if i == a => q,
                (Some((a, q)), _) if i == a + 1 => -q,
                (_, Some((h, _, second))) if i + 1 == len => {
                    if second {
                        65536 + h
                    } else {
                        h
                    }
                }
                _ => 0,
            }
        };
        for (i, &alliance) in board.order.iter().enumerate() {
            let a = usize::from(alliance);
            let teams = &self.teams.team_standings[a];
            let mut travel = offset(6, i, board.order.len());
            if let Some((at, _)) = board.motion[6].swap
                && (i == at || i == at + 1)
            {
                let other = board.order[if i == at { at + 1 } else { at }];
                travel *=
                    i32::try_from(self.teams.team_standings[usize::from(other)].len()).unwrap();
            }
            for (j, &team) in teams.iter().enumerate() {
                rows.push((team, travel + board.bounce + offset(a, j, teams.len())));
            }
        }
        rows
    }
}
fn team_score(s: &RoundSimulationState, team_number: u8) -> i32 {
    let team = &s.teams.roster[usize::from(team_number - 1)];
    let health = turn::health(team);
    if team.eliminated || health == 0 {
        0
    } else if !team.is_playing_team() {
        1
    } else {
        health
            .wrapping_mul(if s.participants.prioritize_health_in_alliance_ranking {
                8
            } else {
                1
            })
            .wrapping_add(1)
    }
}
#[derive(Clone, Copy)]
pub(super) enum StandingsGroup {
    TeamsOf(u8),
    Alliances,
}

impl StandingsGroup {
    const ALLIANCE_BOARD_SLOT: usize = 6;

    fn from_slot(slot: u8) -> Self {
        if usize::from(slot) == Self::ALLIANCE_BOARD_SLOT {
            Self::Alliances
        } else {
            Self::TeamsOf(slot)
        }
    }

    fn motion_slot(self) -> usize {
        match self {
            Self::TeamsOf(alliance) => usize::from(alliance),
            Self::Alliances => Self::ALLIANCE_BOARD_SLOT,
        }
    }

    fn entries(self, state: &RoundSimulationState) -> &[u8] {
        match self {
            Self::TeamsOf(alliance) => &state.teams.team_standings[usize::from(alliance)],
            Self::Alliances => &state.transient.standings_board.order,
        }
    }

    fn score(self, state: &RoundSimulationState, entry: u8) -> i32 {
        match self {
            Self::TeamsOf(_) => team_score(state, entry),
            Self::Alliances => state.teams.team_standings[usize::from(entry)]
                .iter()
                .fold(0i32, |total, &team| {
                    total.wrapping_add(team_score(state, team))
                }),
        }
    }
}

pub(super) fn find_health_bar_swap(s: &RoundSimulationState) -> Option<(StandingsGroup, usize)> {
    for group in s
        .transient
        .standings_board
        .order
        .iter()
        .copied()
        .map(StandingsGroup::from_slot)
        .chain([StandingsGroup::Alliances])
    {
        if let Some(i) = group
            .entries(s)
            .windows(2)
            .position(|p| group.score(s, p[0]) < group.score(s, p[1]))
        {
            return Some((group, i));
        }
    }
    None
}
pub(super) fn find_removable_health_bar(s: &RoundSimulationState) -> Option<(StandingsGroup, u8)> {
    for group in s
        .transient
        .standings_board
        .order
        .iter()
        .copied()
        .rev()
        .map(StandingsGroup::from_slot)
        .chain([StandingsGroup::Alliances])
    {
        if let Some(&n) = group.entries(s).last()
            && group.score(s, n) == 0
        {
            return Some((group, n));
        }
    }
    None
}
pub(super) fn start_health_bar_swap(
    s: &mut RoundSimulationState,
    (group, index): (StandingsGroup, usize),
) {
    let m = &mut s.transient.standings_board.motion[group.motion_slot()];
    if m.removal_animation.is_some() {
        return;
    }
    m.swap.get_or_insert((index, 0));
}
pub(super) fn start_health_bar_removal(
    s: &mut RoundSimulationState,
    (group, n): (StandingsGroup, u8),
) {
    let m = &mut s.transient.standings_board.motion[group.motion_slot()];
    if m.swap.is_some() {
        return;
    }
    if m.removal_animation.is_none() {
        m.removal_animation = Some((0, 0, false));
        if matches!(group, StandingsGroup::TeamsOf(_)) {
            s.transient.pending_eliminated_team_announcement = i32::from(n)
        }
    }
}
pub(crate) fn leader(s: &RoundSimulationState) -> i32 {
    s.transient
        .standings_board
        .order
        .first()
        .and_then(|&a| s.teams.team_standings[usize::from(a)].first())
        .copied()
        .map_or(0, i32::from)
}
pub(super) fn tick(ctx: &mut GameCtx<'_>, id: TaskId) {
    let v = ctx.logic();
    let s = &mut *ctx.state;
    let t = &mut s.turn;
    if t.standings_hide_delay_frames != 0 {
        t.standings_hide_delay_frames -= 1;
        if t.standings_hide_delay_frames == 0 {
            t.standings_slide_target = 0
        }
    }
    let totals: [i32; 6] = core::array::from_fn(|i| {
        let Some(team) = s.teams.roster.get(i) else {
            return 0;
        };
        let health = turn::health(team);
        let with_damage = if team.eliminated {
            health
        } else {
            team.worms.iter().fold(health, |v, w| {
                v.wrapping_add(w.unsettled_damage.cast_signed())
            })
        };
        let counted = if v >= 224 {
            with_damage
        } else if team.eliminated {
            0
        } else {
            health
        };
        s.team_health_bar_peak_energy = s.team_health_bar_peak_energy.max(counted);
        with_damage
    });
    let gap = t.standings_slide_target - t.standings_slide;
    if gap.abs() <= 0x1999 {
        t.standings_slide = t.standings_slide_target
    } else {
        t.standings_slide += gap.signum() * 0xccc
    }
    let mut hold = false;
    let standings_board = &mut s.transient.standings_board;
    let mut bounce = 0;
    let dropped = standings_board.motion[..StandingsGroup::ALLIANCE_BOARD_SLOT]
        .iter()
        .any(|m| m.removal_animation == Some((0, 0, false)));
    for &a in &standings_board.order {
        let group = usize::from(a);
        let teams = &mut s.teams.team_standings[group];
        for &n in teams.iter() {
            let i = usize::from(n - 1);
            let full = totals[i].wrapping_mul(65536);
            let target = if s.team_health_bar_peak_energy != 0 {
                full / s.team_health_bar_peak_energy
            } else if v >= 54 {
                full
            } else {
                continue;
            };
            s.random.team_health_bar_targets[i] = target;
            let gap = target.wrapping_sub(s.random.team_health_bar_fractions[i]);
            hold |= gap != 0;
            s.random.team_health_bar_fractions[i] =
                s.random.team_health_bar_fractions[i].wrapping_add(gap.clamp(-655, 655));
        }
        let collision_impact = standings_board.motion[group].tick(teams);
        if collision_impact != 0 {
            bounce = collision_impact
        }
    }
    standings_board.motion[StandingsGroup::ALLIANCE_BOARD_SLOT].tick(&mut standings_board.order);
    if bounce > 0 {
        standings_board.velocity = -(bounce / 8).min(8192);
    }
    if standings_board.velocity != 0 || standings_board.bounce != 0 {
        standings_board.velocity += 768;
        standings_board.bounce += standings_board.velocity;
        if standings_board.bounce >= 0 {
            standings_board.velocity = 0;
            standings_board.bounce = 0;
        }
    }
    if hold {
        s.delay_turn_resolution(12)
    }
    if dropped {
        ctx.emit(GameEvent::Sound {
            source: id,
            id: 122,
            x: 0,
            y: 0,
        })
    }
    if bounce != 0 {
        ctx.emit(GameEvent::Audio(crate::AudioCue {
            volume: Fix16::from_raw(bounce),
            ..crate::AudioCue::effect(123, 8, crate::SoundOrigin::Screen)
        }));
    }
    let team = ctx.state.transient.pending_eliminated_team_announcement;
    if ctx.state.team(team).is_some_and(|t| t.is_playing_team()) {
        lines::team(ctx, team, 1696, -4);
        ctx.state.transient.pending_eliminated_team_announcement = 0
    }
}
