//! A round snapshot owns the state streams and extra state needed to resume a round.
use super::*;
use crate::{
    round_manager::team_standings::RoundHealthBarOrder,
    sync::{Checksum, SerializedRoundState},
    tasks::TaskData,
    worms::SmoothedValue,
};
use alloc::{collections::BTreeMap, vec::Vec};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ReloadError {
    Faulted,
    WrongMatch,
    InvalidRecord,
    UnsupportedTag(u8),
}

#[derive(Clone, Copy)]
struct WormIdleVisibility {
    label_fade: SmoothedValue,
    crosshair_opacity: SmoothedValue,
}

#[derive(Clone)]
struct StandingsSnapshot {
    health_bar_order: RoundHealthBarOrder,
    teams: Vec<Vec<u8>>,
    pending_elimination: i32,
}

#[derive(Clone, Copy)]
struct ReplayTimingSnapshot {
    frame_accounting: EngineFrameAccounting,
    checkpoint: TurnCheckpoint,
    checkpoint_invalidation_hint: bool,
}

#[derive(Clone)]
pub struct RoundSnapshot {
    origin: Arc<()>,
    // Match-local state omitted from the native streams. Do not inherit these
    // values from the later world into which the snapshot is loaded.
    presence: ParticipantPresence,
    active_control: crate::init::ActiveTeamControl,
    camera: CameraViewTarget,
    online_settle: Frames,
    reaim_reset: bool,
    pending_parachute_cut: bool,
    conclude_round_after_turn: bool,
    manual_worm_placement_mode: u8,
    alliance_turn_counts: [u32; 6],
    weapons: Box<WeaponInventoryTable>,
    serialized_round_state: SerializedRoundState,
    logic: i32,
    seed: u32,
    scheme: [u8; 402],
    round: u32,
    frame: GameFrame,
    landscape: Landscape,
    lines: crate::round_manager::lines::StatusLineQueue,
    round_conclusion: crate::RoundConclusion,
    // Early logic can disable worm selection at sudden death; the native streams omit it.
    worm_selection_mode: u8,
    // These can affect turn progression but are not part of the native streams.
    standings: StandingsSnapshot,
    replay_timing: ReplayTimingSnapshot,
    cursor: [Fix16; 2],
    // These fades drive the idle reminder but are absent from both native streams.
    worm_idle_visibility: BTreeMap<[u8; 2], WormIdleVisibility>,
}
impl RoundSnapshot {
    pub fn serialized_round_state(&self) -> &SerializedRoundState {
        &self.serialized_round_state
    }
    pub fn frame(&self) -> GameFrame {
        self.frame
    }
    pub fn checksum(&self) -> Checksum {
        let mut sum = Checksum::default();
        sum.write(&self.serialized_round_state.checksummed_bytes);
        self.landscape.contribution(sum, self.logic)
    }
}
impl RoundWorld {
    pub fn capture_round_snapshot(&self) -> Result<RoundSnapshot, Faulted> {
        let s = &self.state;
        let image = self.serialize_round_state()?;
        let worm_idle_visibility = self
            .tasks
            .iter()
            .filter_map(|(_, task)| {
                let TaskData::Worm(worm) = task else {
                    return None;
                };
                Some((
                    task.task_registration_keys(),
                    WormIdleVisibility {
                        label_fade: worm.shown.label_fade,
                        crosshair_opacity: worm.shown.crosshair_opacity,
                    },
                ))
            })
            .collect();
        Ok(RoundSnapshot {
            origin: self.origin.clone(),
            presence: s.presence.clone(),
            active_control: s.transient.active_worm_control_counts,
            camera: s.transient.camera_view_target.clone(),
            online_settle: s.transient.online_settle_delay_frames,
            reaim_reset: s.transient.reaim_reset_done_between_turns,
            pending_parachute_cut: s.transient.pending_parachute_cut,
            conclude_round_after_turn: s.turn_control.conclude_round_after_turn,
            manual_worm_placement_mode: s.manual_worm_placement_mode,
            alliance_turn_counts: s.teams.alliance_turn_counts,
            weapons: s.weapons.clone(),
            serialized_round_state: image,
            logic: s.round_initialization.rules.version.logic.0,
            seed: s.round_initialization.game_logic_seed,
            scheme: s.round_initialization.scheme,
            round: s.round_initialization.round_number,
            frame: s.frame,
            landscape: s.landscape.clone(),
            lines: s.transient.lines.clone(),
            round_conclusion: self.round_conclusion,
            worm_selection_mode: s.round_initialization.rules.base.worm_selection_mode,
            standings: StandingsSnapshot {
                health_bar_order: s.transient.standings_board.clone(),
                teams: s.teams.team_standings.clone(),
                pending_elimination: s.transient.pending_eliminated_team_announcement,
            },
            replay_timing: ReplayTimingSnapshot {
                frame_accounting: s.transient.engine_frame_count,
                checkpoint: s.transient.turn_checksum_checkpoint,
                checkpoint_invalidation_hint: s.transient.checkpoint_invalidation_hint,
            },
            cursor: s.cursor,
            worm_idle_visibility,
        })
    }
    fn deserialize_round_state(&self, p: &RoundSnapshot) -> Result<Self, ReloadError> {
        if self.faulted {
            return Err(ReloadError::Faulted);
        }
        let s = &self.state;
        if !Arc::ptr_eq(&self.origin, &p.origin)
            || s.round_initialization.rules.version.logic.0 != p.logic
            || s.round_initialization.round_number != p.round
            || s.round_initialization.game_logic_seed != p.seed
            || s.round_initialization.scheme != p.scheme
            || s.landscape.collision_mask.width() != p.landscape.collision_mask.width()
            || s.landscape.collision_mask.height() != p.landscape.collision_mask.height()
        {
            return Err(ReloadError::WrongMatch);
        }
        let mut next = self.restore_record(&p.serialized_round_state, p.round_conclusion)?;
        let worm_count = next
            .tasks
            .iter()
            .filter(|(_, task)| matches!(task, TaskData::Worm(_)))
            .count();
        if worm_count != p.worm_idle_visibility.len() {
            return Err(ReloadError::InvalidRecord);
        }
        for (&[kind, key], saved) in &p.worm_idle_visibility {
            let id = next
                .tasks
                .registered(kind, key)
                .ok_or(ReloadError::InvalidRecord)?;
            let Some(TaskData::Worm(worm)) = next.tasks.get_mut(id) else {
                return Err(ReloadError::InvalidRecord);
            };
            worm.shown.label_fade = saved.label_fade;
            worm.shown.crosshair_opacity = saved.crosshair_opacity;
        }
        let state = &mut next.state;
        state.round_initialization.rules.base.worm_selection_mode = p.worm_selection_mode;
        state.presence.clone_from(&p.presence);
        state.turn_control.conclude_round_after_turn = p.conclude_round_after_turn;
        state.manual_worm_placement_mode = p.manual_worm_placement_mode;
        state.teams.alliance_turn_counts = p.alliance_turn_counts;
        state.weapons.clone_from(&p.weapons);
        let runtime = &mut state.transient;
        runtime.active_worm_control_counts = p.active_control;
        runtime.camera_view_target.clone_from(&p.camera);
        runtime.online_settle_delay_frames = p.online_settle;
        runtime.reaim_reset_done_between_turns = p.reaim_reset;
        runtime.pending_parachute_cut = p.pending_parachute_cut;
        runtime.lines.clone_from(&p.lines);
        runtime
            .standings_board
            .clone_from(&p.standings.health_bar_order);
        state.teams.team_standings.clone_from(&p.standings.teams);
        runtime.pending_eliminated_team_announcement = p.standings.pending_elimination;
        runtime.engine_frame_count = p.replay_timing.frame_accounting;
        runtime.turn_checksum_checkpoint = p.replay_timing.checkpoint;
        runtime.checkpoint_invalidation_hint = p.replay_timing.checkpoint_invalidation_hint;
        state.cursor = p.cursor;
        Ok(next)
    }
    /// Restore a snapshot captured from this world or one of its clones.
    /// Independently initialized worlds have different origins.
    pub fn reload(&mut self, point: &RoundSnapshot) -> Result<(), ReloadError> {
        let mut next = self.deserialize_round_state(point)?;
        next.state.landscape = point.landscape.clone();
        *self = next;
        Ok(())
    }
}
