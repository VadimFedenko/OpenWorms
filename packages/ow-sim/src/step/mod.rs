//! One invocation of the deterministic simulation. An engine boundary need
//! not advance the game frame, even when some tasks already received input.
mod action;
mod round;
use crate::{
    EventSink, GameCtx, GameEvent, GameMessageCode as M, Message, RoundSimulationState, RoundWorld,
    StepError, StepInput, StepProgress, StepResult,
    init::TeamPresence,
    round_manager,
    tasks::{TaskData, TaskId},
};
use alloc::vec::Vec;
use ow_types::{FrameChecksumRecord, GameInputEvent, MatchOutcome, ReplayEndState};
pub use round::{RoundConclusion, RoundConclusionQuery, RoundEndPhase, RoundTransition};

impl RoundWorld {
    fn dispatch<T>(
        &mut self,
        events: &mut dyn EventSink,
        operation: impl FnOnce(&mut GameCtx<'_>) -> T,
    ) -> T {
        operation(&mut GameCtx {
            state: &mut self.state,
            tasks: &mut self.tasks,
            events,
        })
    }
    /// Record a peer's end-of-round acknowledgement without stepping the match.
    pub fn acknowledge_replay_round_finish(&mut self, peer: i32) {
        self.state.acknowledge_replay_round_finish(peer);
    }

    pub fn step(
        &mut self,
        mut input: StepInput<'_>,
        events: &mut impl EventSink,
    ) -> Result<StepResult, StepError> {
        if self.faulted {
            return Err(StepError::Faulted);
        }
        if self.state.round_initialization.session.playback
            && self.round_conclusion.ending()
            && !input.actions.is_empty()
        {
            input.context.held_engine_frame = true;
        }
        let c = input.context;
        if c.prepare.consume_queued_frames < 0
            || c.prepare.consume_queued_frames
                > self
                    .state
                    .transient
                    .engine_frame_count
                    .pending_implicit_frames
            || c.local_ticks < 0
            || c.ends_at_message_index
                .is_some_and(|i| i >= input.actions.len())
        {
            return Err(StepError::PreStep("invalid frame context"));
        }
        let root = self
            .tasks
            .root()
            .ok_or(StepError::PreStep("no turn manager"))?;
        let result = self.dispatch(events, |ctx| ctx.play(root, input));
        self.state.local_player_input = Default::default();
        let (consumed, progress) = result.inspect_err(|_| self.faulted = true)?;
        let sync = self.state.transient.turn_checksum_checkpoint;
        let sync_due = if matches!(progress, StepProgress::FrameFinished { .. })
            && sync.checksum_expected
            && sync.armed_at_frame == self.state.frame.0
        {
            Some(FrameChecksumRecord {
                frame: self.state.frame,
                hash: self.checksum().map_err(|_| StepError::Faulted)?.0,
            })
        } else {
            None
        };
        // The engine hears the supplied command buffer, including a tail kept after a boundary.
        self.round_conclusion.observed_replay_message(input.actions);
        let live_network_match = self.state.round_initialization.session.network
            && !self.state.round_initialization.session.playback;
        if matches!(progress, StepProgress::FrameFinished { .. })
            && self
                .round_conclusion
                .check_manager(self.state.turn.round_finished != 0, live_network_match)
            && !live_network_match
        {
            self.dispatch(events, |ctx| ctx.start_round_conclusion(root))
                .inspect_err(|_| self.faulted = true)?;
        }
        let reported_result = self.round_conclusion.state();
        let state = if reported_result == ReplayEndState::Playing {
            round::replay_completion_state(self.state.random.round_end_result_code.cast_signed())
        } else {
            round::resolved_state(&self.state, reported_result)
        };
        let outcome = (state != ReplayEndState::Playing).then(|| {
            let standings = round::round_standings(&self.state, state);
            MatchOutcome {
                state,
                winner: standings.winner(),
            }
        });
        Ok(StepResult {
            consumed,
            progress,
            sync_due,
            outcome,
        })
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum InputMessageRoute {
    RoundManagerRoute,
    Engine,
    ReturnWithoutAdvancingFrame,
    Finish,
}
impl RoundSimulationState {
    pub(crate) fn presence_teams(&self) -> Vec<TeamPresence> {
        self.teams
            .roster
            .iter()
            .map(|t| TeamPresence {
                owner: t.owner_participant_or_cpu_code.to_le_bytes()[0].cast_signed(),
                alliance: t.alliance_index,
                active: t.worm_in_control != 0,
                eliminated: t.eliminated,
                recorded_initial_team_energy: t.initial_team_energy_total,
            })
            .collect()
    }
    fn acknowledge_replay_round_finish(&mut self, peer: i32) {
        if self.round_initialization.session.playback {
            self.presence.register_machine_departure(peer);
        }
    }

    fn dispatch_input_route(&mut self, m: &Message) -> InputMessageRoute {
        let session = self.round_initialization.session;
        let (a, b) = m.first_two_words();
        let active = self.transient.active_worm_control_counts;
        match m.kind {
            M::DISCONNECTION_INFO => {
                if session.playback {
                    self.presence.register_player_status(a, b)
                }
                if session.network_recording_mode != 0
                    && active.controlled_by_player != 0
                    && a == i32::from(active.previous_player)
                {
                    return InputMessageRoute::ReturnWithoutAdvancingFrame;
                }
            }
            M::ROUND_FINISH_ACKNOWLEDGEMENT => self.acknowledge_replay_round_finish(a),
            M::PLAYER_DISCONNECTED => {
                if session.playback {
                    self.presence.player_departure(
                        a,
                        u8::try_from(b).ok().filter(|&x| x <= 5).unwrap_or_default(),
                    )
                }
            }
            M::TEAM_FORCED_OUT => {
                if !self.presence.team_quit_requests(
                    a.to_le_bytes()[0],
                    false,
                    self.frame.0.cast_signed(),
                    active,
                    &self.presence_teams(),
                ) {
                    return InputMessageRoute::RoundManagerRoute;
                }
            }
            M::PLAYER_INFORMATION_BLOCK => {
                let info = crate::messages::PlayerInfo::read(m);
                let [kind, peer, ..] = info.subject.to_le_bytes();
                let limit = match kind {
                    2 => 18,
                    3 => 14,
                    4 => 10,
                    _ => return InputMessageRoute::Engine,
                };
                let n = self.round_initialization.teams.participants.len();
                if session.playback
                    && usize::try_from(info.machine).is_ok_and(|i| i < n)
                    && usize::from(peer) < n
                    && info.length.cast_unsigned() >= limit
                {
                    return InputMessageRoute::ReturnWithoutAdvancingFrame;
                }
            }
            M::CONTROL_SPACER
            | M::FRAME_CHECKSUM
            | M::FRAME_ZERO_CHECKSUM
            | M::LOAD_PROGRESS
            | M::CHAT_MESSAGE
            | M::DESYNC_STATUS
            | M::REPLAY_EVENT_66
            | M::TEAM_MESSAGE_ROUTING
            | M::REPLAY_EVENT_6B
            | M::INVALID_NETWORK_PACKET
            | M::INVALID_INPUT_MESSAGES
            | M::PACKET_INDEX_JUMP
            | M::REPLAY_BLOCK_67 => {}
            M::GAME_END_REQUEST if b != 0 && !(0..=2).contains(&a) => {}
            M::PLAYER_QUIT_REQUEST => {
                let next = round_manager::next_owner(self);
                return if self.presence.player_quit_requests(a, active, next) {
                    InputMessageRoute::Finish
                } else {
                    InputMessageRoute::RoundManagerRoute
                };
            }
            _ => return InputMessageRoute::RoundManagerRoute,
        }
        InputMessageRoute::Engine
    }
    fn count_own(&mut self, k: M) {
        let f = &mut self.transient.engine_frame_count;
        match k {
            M::CONTROL_SPACER
                if f.signed_local_frame_run_count == 0
                    && self
                        .transient
                        .active_worm_control_counts
                        .controlled_by_player
                        == 0 =>
            {
                f.pending_implicit_frames = f.pending_implicit_frames.wrapping_add(1);
                f.signed_local_frame_run_count = -1
            }
            M::CONTROL_SPACER if f.signed_local_frame_run_count >= 1 => {
                f.signed_local_frame_run_count = -1
            }
            M::SIMULATION_FRAME_END if f.signed_local_frame_run_count > 1 => {
                f.signed_local_frame_run_count = -1
            }
            _ => {}
        }
    }
}
impl GameCtx<'_> {
    fn play(
        &mut self,
        root: TaskId,
        input: StepInput<'_>,
    ) -> Result<(usize, StepProgress), StepError> {
        let c = input.context;
        let s = &mut *self.state;
        if c.prepare.consume_queued_frames != 0 {
            s.transient.engine_frame_count.pending_implicit_frames -=
                c.prepare.consume_queued_frames
        }
        if let Some(n) = c.prepare.local_frame_run_count_override {
            s.transient.engine_frame_count.signed_local_frame_run_count = n
        }
        if c.prepare.poll_local_controls
            && s.turn.turn_start_crate_drop_pending != 0
            && s.turn.crate_drop_occurred_since_input_poll != 0
        {
            s.turn.crate_drop_occurred_since_input_poll = 0;
            if s.round_initialization.session.playback
                && s.round_initialization.session.online_replay
            {
                s.transient.pending_parachute_cut = true
            }
        }
        s.local_player_input = c;
        if let Some(cursor) = c.cursor {
            s.cursor = cursor
        }
        for _ in 0..c.local_ticks {
            self.round_manager(&mut Message::new(root, M::UPDATE_PRESENTATION, &[]))?
        }
        let mut initial_step_dispatched = false;
        let mut held = c.held_engine_frame;
        let mut ending = held;
        let mut frame_finished = false;
        let mut taken = 0;
        let mut last = M::CONTROL_SPACER;
        loop {
            let index = taken;
            let rest = &input.actions[index..];
            let mut m = if let Some(&a) = rest.first() {
                taken += 1;
                action::message(root, a)
            } else {
                let q = &mut self
                    .state
                    .transient
                    .engine_frame_count
                    .pending_implicit_frames;
                if *q <= 0 {
                    break;
                }
                *q -= 1;
                Message::new(root, M::SIMULATION_FRAME_END, &[])
            };
            last = m.kind;
            if m.kind != M::TEAM_FORCED_OUT {
                if self.state.presence.last_queued_departing_team_number != 0 {
                    if !initial_step_dispatched {
                        self.initial_simulation_step(root, m.kind, rest)?;
                        initial_step_dispatched = true
                    }
                    self.flush_quits(root)?;
                }
                self.state.presence.validate_round_end_prediction(
                    m.kind.0.to_le_bytes()[0],
                    m.words.first().copied(),
                    self.state.transient.active_worm_control_counts,
                    self.state.frame.0.cast_signed(),
                );
            }
            // The host closes this frame.
            if m.kind == M::EXTRA_FRAME_BOUNDARY {
                break;
            }
            self.aim_reset();
            let dispatch_input_route = self.state.dispatch_input_route(&m);
            self.state.count_own(m.kind);
            if m.kind == M::GAME_END_REQUEST
                && dispatch_input_route == InputMessageRoute::RoundManagerRoute
                && !ending
            {
                ending = true;
                held = self.state.round_initialization.session.playback;
                self.start_round_conclusion(root)?;
            }
            if dispatch_input_route == InputMessageRoute::ReturnWithoutAdvancingFrame
                || c.ends_at_message_index == Some(index)
            {
                return Ok((taken, StepProgress::BoundaryOnly));
            }
            if dispatch_input_route == InputMessageRoute::Finish {
                break;
            }
            if dispatch_input_route == InputMessageRoute::RoundManagerRoute {
                if !initial_step_dispatched {
                    self.initial_simulation_step(root, m.kind, rest)?;
                    initial_step_dispatched = true
                }
                self.state
                    .transient
                    .turn_checksum_checkpoint
                    .account_input(m.size);
                self.round_manager(&mut m)?;
            }
            if last == M::SIMULATION_FRAME_END {
                frame_finished = true;
                break;
            }
        }
        if !frame_finished {
            if !initial_step_dispatched {
                self.initial_simulation_step(root, last, &[])?
            }
            if !held {
                self.round_manager(&mut Message::new(root, M::SIMULATION_FRAME_END, &[]))?;
                self.state
                    .transient
                    .turn_checksum_checkpoint
                    .account_input(0);
                frame_finished = true
            }
        }
        self.tasks.complete_simulation_frame();
        self.state.turn_control.frame_in_progress = false;
        self.state.frame.0 = self.state.frame.0.wrapping_add(1);
        self.state
            .transient
            .turn_checksum_checkpoint
            .finish_frame(self.state.frame.0);
        Ok((
            taken,
            StepProgress::FrameFinished {
                delivered_frame: frame_finished,
            },
        ))
    }
    fn start_round_conclusion(&mut self, root: TaskId) -> Result<(), StepError> {
        if self.logic() >= 77 {
            self.round_manager(&mut Message::new(root, M::ROUND_END_SEQUENCE_START, &[]))?;
        }
        self.emit(GameEvent::RoundConclusionStarted);
        Ok(())
    }
    fn aim_reset(&mut self) {
        if self
            .state
            .round_initialization
            .rules
            .extended
            .rubberworm_anti_lock_aim
            == 0
        {
            return;
        }
        if self.state.turn_control.team_taking_turn.0 != 0 {
            self.state.transient.reaim_reset_done_between_turns = false;
            return;
        }
        if core::mem::replace(
            &mut self.state.transient.reaim_reset_done_between_turns,
            true,
        ) {
            return;
        }
        for i in 0..self.tasks.physics_slot_count() {
            if let Some(TaskData::Worm(w)) = self
                .tasks
                .physics_id_at(i)
                .and_then(|id| self.tasks.get_mut(id))
            {
                w.reset_crosshair_to_horizontal()
            }
        }
    }
    fn flush_quits(&mut self, root: TaskId) -> Result<(), StepError> {
        self.state
            .presence
            .activate_departure_queue(&self.state.presence_teams());
        for i in 1..=self.state.presence.last_queued_departing_team_number {
            if !self.state.presence.pending_team_forced_out_flags[usize::from(i - 1)] {
                continue;
            }
            let s = &mut *self.state;
            s.presence.team_quit_requests(
                i,
                true,
                s.frame.0.cast_signed(),
                s.transient.active_worm_control_counts,
                &s.presence_teams(),
            );
            let mut m = Message::new(root, M::TEAM_FORCED_OUT, &[i.into()]);
            s.transient.turn_checksum_checkpoint.account_input(m.size);
            self.round_manager(&mut m)?;
        }
        self.state.presence.last_queued_departing_team_number = 0;
        Ok(())
    }
    fn initial_simulation_step(
        &mut self,
        root: TaskId,
        current: M,
        tail: &[GameInputEvent],
    ) -> Result<(), StepError> {
        if current != M::SIMULATION_FRAME_END {
            self.round_manager(&mut Message::new(
                root,
                M::SNAPSHOT_TEAM_WEAPON_SELECTION,
                &[],
            ))?;
            for &a in tail {
                let k = match a {
                    GameInputEvent::FrameEnd | GameInputEvent::ExtraFrameBoundary => break,
                    GameInputEvent::WeaponSelection { .. } => M::TRACK_PENDING_WEAPON_SELECTION,
                    GameInputEvent::ClickWeaponTarget { .. } => M::POLL_TARGET_SELECTION,
                    _ => continue,
                };
                let mut m = action::message(root, a);
                m.kind = k;
                self.round_manager(&mut m)?
            }
        }
        let f = self.state.frame.0;
        if f == 0 {
            if let Some(t) = &mut self.state.rubberworm_collision_pair_history {
                t.fill((0, 0, 0))
            }
        } else if f.cast_signed() % 250 == 0
            && self
                .state
                .round_initialization
                .rules
                .extended
                .rubberworm_crate_shower
                != 0
        {
            round_manager::rubberworm_crate_shower(self, root)?
        }
        let s = &mut *self.state;
        if s.random.sheep_heaven_enabled != 0
            && s.round_initialization
                .rules
                .extended
                .sheep_heavens_gate_flags
                & 2
                != 0
        {
            s.weapons.extend_sheep_fuses_for_sheep_heaven()
        }
        for counter in [
            &mut s.turn_control.turn_resolution_delay_frames.0,
            &mut s.transient.online_settle_delay_frames.0,
        ] {
            *counter -= counter.signum()
        }
        s.transient.camera_view_target.clear_bounds();
        s.turn_control.frame_in_progress = true;
        self.round_manager(&mut Message::new(root, M::BEFORE_PHYSICS_TICK, &[]))?;
        if self.state.transient.pending_parachute_cut {
            let mut msg = Message::new(root, M::CUT_CRATE_PARACHUTES, &[]);
            self.round_manager(&mut msg)?;
            self.state
                .transient
                .turn_checksum_checkpoint
                .account_input(msg.size);
            self.state.transient.pending_parachute_cut = false
        }
        Ok(())
    }
}
