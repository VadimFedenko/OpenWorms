// SPDX-License-Identifier: 0BSD
//! Recording positions only. Rewinding and playing a local branch must never
//! append a second copy of a turn or a death to the recording's timeline.
use super::{OwnedViewer, RoundWorld};
use ow_playback::{PlaybackSession, ReplayAdvanceResult};
use ow_sim::worms::WormState;

#[derive(Debug, PartialEq, Eq)]
pub struct Turn {
    pub start: usize,
    pub color: u32,
    pub player: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loss {
    Kill,
    SelfKill,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Marker {
    pub at: usize,
    pub kind: Loss,
}

#[derive(Clone, Default)]
struct Cursor {
    through: usize,
    turn: Option<(i32, i32, i32)>,
    worms: Vec<Life>,
}

#[derive(Clone, Copy)]
enum Life {
    Alive,
    // Damage can deplete health well before a worm sinks or explodes.
    Fatal(i32),
    Gone,
}

#[derive(Default)]
pub struct Timeline {
    pub turns: Vec<Turn>,
    pub markers: Vec<Marker>,
    cursor: Cursor,
}

fn name(bytes: &[u8]) -> String {
    ow_scene::decode_label_bytes(ow_types::bytes_before_nul(bytes))
        .trim()
        .to_owned()
}

fn loss(victim_team: i32, acting_team: i32, team_count: usize) -> Loss {
    if team_count == 1 || victim_team == acting_team {
        Loss::SelfKill
    } else {
        Loss::Kill
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct Totals {
    pub kills: usize,
    pub self_kills: usize,
}

impl Timeline {
    /// Keep isolated events at their timestamps. Pool only overlapping groups,
    /// minimizing their squared displacement with a three-pixel minimum pitch.
    pub fn marker_centers(&self, width: i32, length: usize) -> Vec<i32> {
        // Subtract the required pitch first. The remaining offsets must be
        // nondecreasing (pool-adjacent-violators algorithm).
        let mut groups: Vec<(i64, i64)> = Vec::new();
        for (i, m) in self.markers.iter().enumerate() {
            let px =
                (width.max(0) as u128 * m.at.min(length) as u128 / length.max(1) as u128) as i64;
            let (mut sum, mut count) = (px - 3 * i as i64, 1);
            while let Some(&(prev, n)) = groups.last() {
                if prev * count <= sum * n {
                    break;
                }
                groups.pop();
                sum += prev;
                count += n;
            }
            groups.push((sum, count));
        }
        let limit = (width as i64 - 3 * (self.markers.len() as i64 - 1)).max(0);
        let mut centers = Vec::with_capacity(self.markers.len());
        for (sum, n) in groups {
            let base = ((sum + n / 2) / n).clamp(0, limit) as i32;
            for _ in 0..n {
                centers.push(base + 3 * centers.len() as i32);
            }
        }
        centers
    }

    /// The following turn owns events on its first frame. Derive totals after
    /// merging scan batches so a checkpoint inside a turn never splits a count.
    pub fn totals(&self, index: usize) -> Totals {
        let start = self.turns[index].start;
        let end = self.turns.get(index + 1).map_or(usize::MAX, |t| t.start);
        let first = self.markers.partition_point(|m| m.at < start);
        let last = self.markers.partition_point(|m| m.at < end);
        let losses = &self.markers[first..last];
        let self_kills = losses.iter().filter(|m| m.kind == Loss::SelfKill).count();
        Totals {
            kills: losses.len() - self_kills,
            self_kills,
        }
    }

    pub(super) fn new(world: &RoundWorld) -> Self {
        let mut timeline = Self::default();
        timeline.cursor.worms = world
            .state()
            .teams
            .roster
            .iter()
            .flat_map(|team| {
                team.worms.iter().map(|w| {
                    if w.health > 0 {
                        Life::Alive
                    } else {
                        Life::Gone
                    }
                })
            })
            .collect();
        timeline
    }

    pub fn through(&self) -> usize {
        self.cursor.through
    }

    pub fn previous(&self, at: usize) -> usize {
        self.turns
            .partition_point(|t| t.start <= at)
            .checked_sub(2)
            .map_or(0, |i| self.turns[i].start)
    }

    pub fn next(&self, at: usize) -> Option<usize> {
        self.turns
            .get(self.turns.partition_point(|t| t.start <= at))
            .map(|t| t.start)
    }

    pub(super) fn observe(&mut self, at: usize, world: &RoundWorld) {
        if at <= self.through() {
            return;
        }
        self.cursor.through = at;
        let s = world.state();
        let turn = &s.turn;
        let actor = (
            turn.turn_statistics_team_number,
            turn.turn_statistics_worm_slot,
        );
        // Placement can pass between worms without incrementing the game turn.
        let key = (
            turn.current_turn_index,
            actor.0,
            if turn.placing { actor.1 } else { 0 },
        );
        if let Some(team) = s.team(actor.0)
            && self.cursor.turn != Some(key)
        {
            self.cursor.turn = Some(key);
            let player = s
                .round_initialization
                .teams
                .participants
                .get(team.owner_participant_or_cpu_code as usize)
                .map(|p| name(&p.name))
                .filter(|n| !n.is_empty() && n != "Local")
                .unwrap_or_else(|| name(&team.name));
            let color = [0xfa7888, 0x4988ef, 0x42c850, 0xffd635, 0xda74e7, 0x46d5df]
                .get(team.team_colour_index as usize)
                .copied()
                .unwrap_or(0x93a4bd);
            self.turns.push(Turn {
                start: at,
                player,
                color,
            });
        }
        let mut lives = self.cursor.worms.iter_mut();
        for (i, team) in s.teams.roster.iter().enumerate() {
            for worm in &team.worms {
                let Some(life) = lives.next() else {
                    return;
                };
                if matches!(life, Life::Gone) {
                    continue;
                }
                let state = worm.state();
                if matches!(
                    state,
                    WormState::Dead | WormState::Drowning | WormState::DeathState131
                ) {
                    let responsible = match *life {
                        Life::Fatal(team) => team,
                        _ => actor.0,
                    };
                    *life = Life::Gone;
                    self.markers.push(Marker {
                        at,
                        kind: loss(i as i32 + 1, responsible, s.teams.roster.len()),
                    });
                } else if worm.health > 0 {
                    *life = Life::Alive;
                } else if matches!(life, Life::Alive) {
                    *life = Life::Fatal(actor.0);
                }
            }
        }
    }

    #[cfg(feature = "index")]
    pub(super) fn drain_batch(&mut self) -> Self {
        Self {
            turns: std::mem::take(&mut self.turns),
            markers: std::mem::take(&mut self.markers),
            cursor: self.cursor.clone(),
        }
    }

    #[cfg(feature = "index")]
    pub(super) fn merge(&mut self, batch: Self) {
        let through = self.through();
        if batch.through() <= through {
            return;
        }
        self.turns
            .extend(batch.turns.into_iter().filter(|t| t.start > through));
        self.markers
            .extend(batch.markers.into_iter().filter(|m| m.at > through));
        self.cursor = batch.cursor;
    }
}

/// A host without background threads can advance this scan in small idle slices.
pub struct TimelineScan(PlaybackSession);

impl OwnedViewer {
    pub fn timeline_scan(&self) -> Option<TimelineScan> {
        self.player.fork().ok().map(TimelineScan)
    }
    pub fn scan_slice(
        &mut self,
        scan: &mut TimelineScan,
        budget: usize,
    ) -> Result<Option<usize>, ow_playback::PlaybackError> {
        if !scan.0.accepts(&self.initial) {
            return Ok(None);
        }
        for _ in 0..budget {
            if scan.0.advance_replay_frame(&mut ())? == ReplayAdvanceResult::PlaybackEnded {
                return Ok(Some(scan.0.location().position.0));
            }
            self.timeline
                .observe(scan.0.location().position.0, scan.0.world());
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn navigation_uses_the_previous_turn_even_mid_turn() {
        let t = Timeline {
            turns: [5, 16, 30]
                .map(|start| Turn {
                    start,
                    color: 0,
                    player: String::new(),
                })
                .into(),
            ..Default::default()
        };
        assert_eq!((t.previous(4), t.next(4)), (0, Some(5)));
        assert_eq!((t.previous(16), t.next(16)), (5, Some(30)));
        assert_eq!((t.previous(19), t.next(19)), (5, Some(30)));
        assert_eq!((t.previous(30), t.next(30)), (16, None));
    }
    #[test]
    fn marker_spacing_preserves_sparse_events_and_centers_clusters() {
        let mut t = Timeline::default();
        for at in [0, 0, 20, 49, 50, 51, 80, 100, 100] {
            t.markers.push(Marker {
                at,
                kind: Loss::Kill,
            });
        }
        assert_eq!(
            t.marker_centers(100, 100),
            [0, 3, 20, 47, 50, 53, 80, 97, 100]
        );
        t.markers.clear();
        for _ in 0..8 {
            t.markers.push(Marker {
                at: 50,
                kind: Loss::Kill,
            });
        }
        assert_eq!(t.marker_centers(100, 100), [40, 43, 46, 49, 52, 55, 58, 61]);
    }
    #[test]
    fn multiple_losses_share_one_turn_summary() {
        let mut t = Timeline::default();
        for start in [1, 100] {
            t.turns.push(Turn {
                start,
                color: 0,
                player: String::new(),
            });
        }
        for _ in 0..20 {
            t.markers.push(Marker {
                at: 50,
                kind: Loss::Kill,
            });
        }
        t.markers.push(Marker {
            at: 99,
            kind: Loss::SelfKill,
        });
        t.markers.push(Marker {
            at: 100,
            kind: Loss::Kill,
        });
        assert_eq!(
            t.totals(0),
            Totals {
                kills: 20,
                self_kills: 1
            }
        );
        assert_eq!(
            t.totals(1),
            Totals {
                kills: 1,
                self_kills: 0
            }
        );
    }
    #[test]
    fn single_team_demo_has_only_a_self_kill() {
        let replay = ow_setup::ReplayLimits::NATIVE
            .parse(include_bytes!("../../../apps/web/site/demo.WAgame"))
            .unwrap();
        let (game, _) = ow_setup::prepare_replay(replay, Default::default(), |_| Ok(None)).unwrap();
        let mut viewer =
            OwnedViewer::open_unrendered(game, ow_playback::PlaybackEnd::StopAtStreamEnd);
        let mut scan = viewer.timeline_scan().unwrap();
        assert!(viewer.scan_slice(&mut scan, 1000).unwrap().is_some());
        assert_eq!(
            viewer.timeline().totals(0),
            Totals {
                kills: 0,
                self_kills: 1
            }
        );
    }

    #[test]
    fn only_other_teams_count_as_kills() {
        assert_eq!(loss(1, 1, 2), Loss::SelfKill);
        assert_eq!(loss(2, 1, 2), Loss::Kill);
        assert_eq!(loss(1, 0, 1), Loss::SelfKill);
    }
}
