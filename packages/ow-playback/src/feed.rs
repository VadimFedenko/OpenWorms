// SPDX-License-Identifier: 0BSD

use crate::action::translate_replay_message;
use ow_formats::{Replay, ReplayMessage};
use ow_input::{Batch, Command, QueueError};
use ow_sim::{FrameContext, InputPreparation, RoundSimulationState, StepInput, StepResult};
use ow_types::GameInputEvent;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeedError {
    InvalidCommand {
        opcode: u8,
        offset_in_file: usize,
        reason: &'static str,
    },
    UnsupportedCommand {
        offset: usize,
        id: u8,
    },
    StepPending,
    WrongStep,
    InvalidConsumption {
        messages_delivered: usize,
        consumed: usize,
    },
}

impl std::fmt::Display for FeedError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidCommand {
                opcode,
                offset_in_file,
                reason,
            } => {
                write!(
                    out,
                    "replay command {opcode} at file byte {offset_in_file}: {reason}"
                )
            }
            Self::UnsupportedCommand { offset, id } => {
                write!(out, "unsupported replay command {id} at byte {offset}")
            }
            Self::StepPending => out.write_str("the previous replay step has no result"),
            Self::WrongStep => out.write_str("the replay step does not match the pending step"),
            Self::InvalidConsumption {
                messages_delivered,
                consumed,
            } => {
                write!(
                    out,
                    "the world consumed {consumed} of {messages_delivered} replay commands"
                )
            }
        }
    }
}

impl std::error::Error for FeedError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandOrigin {
    RecordedMessage { index: usize, offset: usize },
    Generated { offset: Option<usize> },
}

impl CommandOrigin {
    pub fn offset(self) -> Option<usize> {
        match self {
            Self::RecordedMessage { offset, .. } => Some(offset),
            Self::Generated { offset } => offset,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueuedCommand {
    /// Identifier after the replay pump's timing-report conversion.
    pub id: u8,
    pub action: GameInputEvent,
    pub origin: CommandOrigin,
}

impl QueuedCommand {
    fn is_replay_frame_boundary(self) -> bool {
        matches!(
            self.action,
            GameInputEvent::FrameEnd | GameInputEvent::ExtraFrameBoundary
        )
    }
}

impl Command for QueuedCommand {
    fn event(self) -> GameInputEvent {
        self.action
    }
}
pub type CommandQueue = ow_input::CommandQueue<QueuedCommand>;

impl From<QueueError> for FeedError {
    fn from(error: QueueError) -> Self {
        match error {
            QueueError::Pending => Self::StepPending,
            QueueError::WrongBatch => Self::WrongStep,
            QueueError::InvalidConsumption { offered, consumed } => Self::InvalidConsumption {
                messages_delivered: offered,
                consumed,
            },
        }
    }
}

#[derive(Clone, Debug)]
pub struct ReplayStep {
    pub(crate) batch: Batch<QueuedCommand>,
    /// This step ends at a recorded Frame End or at a synthesized implicit frame boundary.
    pub has_frame_end: bool,
    pub context: FrameContext,
}

impl ReplayStep {
    pub fn sequence(&self) -> usize {
        self.batch.sequence()
    }

    /// Number of leading commands returned after a previous submission.
    pub fn returned_prefix_len(&self) -> usize {
        self.batch.returned_prefix_len()
    }

    pub fn commands(&self) -> &[QueuedCommand] {
        self.batch.commands()
    }

    pub fn input(&self) -> StepInput<'_> {
        self.batch.input(self.context)
    }
}

#[derive(Clone, Copy)]
struct FeedState {
    frame: i32,
    human_worm_control_active: bool,
    round_finished: bool,
    local_frame_run_count_override: i32,
    queued_frames: i32,
    cut_crate_parachutes: bool,
}

impl FeedState {
    fn read(state: &RoundSimulationState) -> Self {
        Self {
            frame: state.frame.0.cast_signed(),
            human_worm_control_active: state.human_control_active(),
            round_finished: state.turn.round_finished != 0,
            local_frame_run_count_override: state
                .transient
                .engine_frame_count
                .signed_local_frame_run_count,
            queued_frames: state.transient.engine_frame_count.pending_implicit_frames,
            cut_crate_parachutes: state.turn.turn_start_crate_drop_pending != 0
                && state.turn.crate_drop_occurred_since_input_poll != 0
                && !(state.round_initialization.session.playback
                    && state.round_initialization.session.online_replay),
        }
    }
}

#[derive(Clone)]
pub struct ReplayFeed<'a> {
    recorded: &'a [ReplayMessage],
    state: FeedCursor,
}

impl<'a> ReplayFeed<'a> {
    pub fn new(recorded: &'a [ReplayMessage], engine_frame_count: bool) -> Self {
        Self {
            recorded,
            state: FeedCursor::new(recorded, engine_frame_count),
        }
    }
    pub fn from_replay(replay: &'a Replay) -> Self {
        Self {
            recorded: &replay.replay_events,
            state: FeedCursor::from_replay(replay),
        }
    }
    /// Index of the next unread command in the recorded input.
    pub fn next_record_index(&self) -> usize {
        self.state.next_record_index()
    }

    #[deprecated(note = "use next_record_index")]
    pub fn read_until_endpoint(&self) -> usize {
        self.next_record_index()
    }

    /// No more timed input. Service messages and pending commands may still remain.
    pub fn timed_input_exhausted(&self) -> bool {
        self.state.timed_input_exhausted(self.recorded)
    }

    /// All input has been read and every submitted action accepted.
    pub fn replay_completed(&self) -> bool {
        self.state.command_error.is_none()
            && self.state.cursor == self.recorded.len()
            && !self.state.queue.outstanding()
            && self.state.queue.is_empty()
    }
    pub fn next(&mut self, state: &RoundSimulationState) -> Result<Option<ReplayStep>, FeedError> {
        self.state.next(self.recorded, state)
    }
    pub fn complete(&mut self, step: &ReplayStep, result: &StepResult) -> Result<(), FeedError> {
        self.state.complete(step, result)
    }
}

/// A checkpoint includes the unconsumed queue and the outstanding submission.
/// The immutable messages are borrowed only while preparing input.
#[derive(Clone)]
pub(crate) struct FeedCursor {
    command_error: Option<FeedError>,
    synthesize_implicit_frames: bool,
    cursor: usize,
    end_of_timed_records: usize,
    end_of_last_frame_marker: usize,
    finished: bool,
    // Short records leave the last word intact; a quit record supplies its decoded machine slot.
    latest_control_word: i32,
    queue: CommandQueue,
}

impl FeedCursor {
    pub fn new(recorded: &[ReplayMessage], engine_frame_count: bool) -> Self {
        let end_of_timed_records = recorded
            .iter()
            .rposition(|command| matches!(command.engine_message_code, 2 | 8 | 108))
            .map_or(0, |index| index + 1);
        let end_of_last_frame_marker = recorded
            .iter()
            .rposition(|command| matches!(command.engine_message_code, 2 | 108))
            .map_or(0, |index| index + 1);
        Self {
            command_error: None,
            synthesize_implicit_frames: engine_frame_count,
            end_of_timed_records,
            end_of_last_frame_marker,
            cursor: 0,
            finished: false,
            latest_control_word: 0,
            queue: CommandQueue::default(),
        }
    }

    pub fn from_replay(replay: &Replay) -> Self {
        let mut feed = Self::new(
            &replay.replay_events,
            replay
                .header
                .requires_implicit_replay_frames(replay.replay_container_version),
        );
        feed.command_error =
            replay
                .command_error
                .as_ref()
                .map(|(opcode, error)| FeedError::InvalidCommand {
                    opcode: *opcode,
                    offset_in_file: error.offset,
                    reason: error.reason,
                });
        feed
    }

    fn current<'a>(
        &self,
        recorded: &'a [ReplayMessage],
    ) -> Result<Option<&'a ReplayMessage>, FeedError> {
        match recorded.get(self.cursor) {
            Some(record) => Ok(Some(record)),
            None => self.command_error.map_or(Ok(None), Err),
        }
    }

    /// Index of the next unread command in the recorded input.
    pub fn next_record_index(&self) -> usize {
        self.cursor
    }

    fn timed_input_exhausted(&self, recorded: &[ReplayMessage]) -> bool {
        self.command_error.is_none()
            && self.cursor
                >= if self.synthesize_implicit_frames {
                    self.end_of_timed_records
                } else {
                    recorded.len()
                }
    }

    pub fn next(
        &mut self,
        recorded: &[ReplayMessage],
        state: &RoundSimulationState,
    ) -> Result<Option<ReplayStep>, FeedError> {
        self.next_from(recorded, FeedState::read(state), |a, b| {
            state.presence.decode_replay_quit_marker(a, b)
        })
    }

    fn next_from(
        &mut self,
        recorded: &[ReplayMessage],
        state: FeedState,
        decode_replay_quit_marker: impl Fn(i32, i32) -> Option<i32>,
    ) -> Result<Option<ReplayStep>, FeedError> {
        if self.queue.outstanding() {
            return Err(FeedError::StepPending);
        }
        let mut preparation = InputPreparation {
            consume_queued_frames: state.queued_frames.max(0),
            ..InputPreparation::default()
        };
        if self.synthesize_implicit_frames {
            for _ in 0..preparation.consume_queued_frames {
                self.synthesize_frame_end(recorded);
            }
        }
        if self.finished && self.queue.is_empty() {
            return Ok(None);
        }

        let direct = self.queue.is_empty() && !self.synthesize_implicit_frames;
        if self.synthesize_implicit_frames {
            if self.queue.is_empty() && self.current(recorded)?.is_none() {
                self.finished = true;
                return Ok(None);
            }
            if state.human_worm_control_active {
                self.pump_replay_input(recorded, true, state.frame, &decode_replay_quit_marker)?;
                preparation.local_frame_run_count_override = Some(0);
            } else {
                let before = self.cursor;
                self.pump_replay_input(recorded, false, state.frame, &decode_replay_quit_marker)?;
                if self.cursor == before
                    && self.queue.is_empty()
                    && state.round_finished
                    && recorded
                        .get(self.cursor)
                        .is_some_and(|command| command.engine_message_code != 8)
                {
                    self.finished = true;
                    return Ok(None);
                }
                preparation.local_frame_run_count_override =
                    Some(if state.local_frame_run_count_override < 0 {
                        state.local_frame_run_count_override.wrapping_sub(1)
                    } else {
                        state.local_frame_run_count_override.wrapping_add(1)
                    });
                preparation.poll_local_controls = true;
                if state.cut_crate_parachutes {
                    self.synthesize(recorded, 23, GameInputEvent::CutCrateParachutes);
                }
                self.synthesize_frame_end(recorded);
            }
        } else if direct {
            // Read to the recorded end. An earlier extra boundary may
            // cause the simulation to return a suffix for the next step.
            while self.current(recorded)?.is_some() {
                let command = self.replay_input_processed(recorded, &decode_replay_quit_marker)?;
                self.cursor += 1;
                self.queue.push(command);
                if command.id == 2 {
                    break;
                }
            }
        }
        if self.queue.is_empty() {
            self.finished = true;
            return Ok(None);
        }
        let implicit = self.synthesize_implicit_frames;
        let batch = self
            .queue
            .offer_until(|c| c.id == 2 || (implicit && c.is_replay_frame_boundary()))?;
        let has_frame_end = implicit
            || batch
                .commands()
                .last()
                .is_some_and(|c| c.is_replay_frame_boundary());
        if direct {
            self.finished = !has_frame_end && self.cursor == recorded.len();
        }
        let context = FrameContext {
            prepare: preparation,
            ..FrameContext::default()
        };
        Ok(Some(ReplayStep {
            batch,
            has_frame_end,
            context,
        }))
    }

    /// Keep the recorded clock when the battle no longer needs engine frames.
    /// The normal input pump may have stopped before the remaining service records.
    pub(crate) fn next_recorded_tail(
        &mut self,
        recorded: &[ReplayMessage],
    ) -> Result<Option<ReplayStep>, FeedError> {
        if self.queue.outstanding() {
            return Err(FeedError::StepPending);
        }
        let mut has_frame_end = false;
        let mut count = 0;
        // Only recorded messages are meaningful after the simulation stops.
        self.queue.retain(|c| {
            if has_frame_end {
                return true;
            }
            if !matches!(c.origin, CommandOrigin::RecordedMessage { .. }) {
                return false;
            }
            count += 1;
            has_frame_end = c.is_replay_frame_boundary();
            true
        });
        // Keep untimed end-of-file records with the last frame rather than
        // asking the viewer to advance (or seek) one frame beyond the tape.
        while count == self.queue.len()
            && (!has_frame_end || self.cursor >= self.end_of_last_frame_marker)
        {
            if (has_frame_end && self.cursor == recorded.len()) || self.current(recorded)?.is_none()
            {
                break;
            }
            let command = self.replay_input_processed(recorded, &|_, _| None)?;
            self.cursor += 1;
            has_frame_end |= command.is_replay_frame_boundary();
            self.queue.push(command);
            count += 1;
        }
        if count == 0 {
            self.finished = true;
            return Ok(None);
        }
        let batch = self.queue.offer_until(|_| {
            count -= 1;
            count == 0
        })?;
        Ok(Some(ReplayStep {
            batch,
            has_frame_end,
            context: FrameContext::default(),
        }))
    }

    pub(crate) fn recycle(&mut self, step: ReplayStep) {
        self.queue.recycle(step.batch);
    }

    pub fn complete(&mut self, step: &ReplayStep, result: &StepResult) -> Result<(), FeedError> {
        self.complete_commands(step, result.consumed)
    }

    pub(crate) fn complete_commands(
        &mut self,
        step: &ReplayStep,
        consumed: usize,
    ) -> Result<(), FeedError> {
        self.queue
            .complete(&step.batch, consumed)
            .map_err(Into::into)
    }

    fn replay_input_processed(
        &self,
        recorded: &[ReplayMessage],
        decode_replay_quit_marker: &impl Fn(i32, i32) -> Option<i32>,
    ) -> Result<QueuedCommand, FeedError> {
        let record = &recorded[self.cursor];
        let origin = CommandOrigin::RecordedMessage {
            index: self.cursor,
            offset: record.offset,
        };
        if record.engine_message_code == 12 {
            let first = record.zero_padded_word(0);
            if let Some(player) = decode_replay_quit_marker(first, record.zero_padded_word(1)) {
                return Ok(QueuedCommand {
                    id: 119,
                    action: GameInputEvent::PeerQuitRequested(player, first & 0x00ff_ffff),
                    origin,
                });
            }
        }
        let action = translate_replay_message(record).ok_or(FeedError::UnsupportedCommand {
            offset: record.offset,
            id: record.engine_message_code,
        })?;
        Ok(QueuedCommand {
            id: record.engine_message_code,
            action,
            origin,
        })
    }

    fn pump_replay_input(
        &mut self,
        recorded: &[ReplayMessage],
        human_worm_control_active: bool,
        frame: i32,
        decode_replay_quit_marker: &impl Fn(i32, i32) -> Option<i32>,
    ) -> Result<(), FeedError> {
        while let Some(command) = self.implicit_command(recorded, decode_replay_quit_marker)? {
            if human_worm_control_active && command.id == 0 {
                self.cursor += 1;
                if let Some(next) = self.implicit_command(recorded, decode_replay_quit_marker)? {
                    self.finish_recorded_turn(recorded, frame, next);
                }
                break;
            }
            if matches!(command.action, GameInputEvent::ReplayBlock67 { .. }) {
                self.cursor += 1;
                continue;
            }
            if !human_worm_control_active {
                let ready = match command.id {
                    8 => self.latest_control_word <= frame,
                    id => engine_input_message(id),
                };
                if !ready {
                    break;
                }
            }
            self.queue_recorded(command);
            if human_worm_control_active && command.is_replay_frame_boundary() {
                break;
            }
        }
        Ok(())
    }

    fn implicit_command(
        &mut self,
        recorded: &[ReplayMessage],
        decode_replay_quit_marker: &impl Fn(i32, i32) -> Option<i32>,
    ) -> Result<Option<QueuedCommand>, FeedError> {
        let Some(record) = self.current(recorded)? else {
            return Ok(None);
        };
        let command = self.replay_input_processed(recorded, decode_replay_quit_marker)?;
        if let Some(word) = record.word(0) {
            self.latest_control_word = match command.action {
                GameInputEvent::PeerQuitRequested(player, _) => player,
                _ => word,
            };
        }
        Ok(Some(command))
    }

    fn finish_recorded_turn(
        &mut self,
        recorded: &[ReplayMessage],
        frame: i32,
        next: QueuedCommand,
    ) {
        // At the turn boundary, a checksum for this frame comes before the
        // synthetic frame end; a checksum for the next frame comes after it.
        let gap = self.latest_control_word.wrapping_sub(frame);
        match (gap, next.id) {
            (0, 8) => {
                self.queue_recorded(next);
                self.synthesize_frame_end(recorded);
            }
            (1, 8) => {
                self.synthesize_frame_end(recorded);
                self.queue_recorded(next);
            }
            (0.., _) => self.synthesize_frame_end(recorded),
            _ => {}
        }
        self.synthesize(recorded, 0, GameInputEvent::ControlSpacer);
    }

    fn queue_recorded(&mut self, command: QueuedCommand) {
        self.queue.push(command);
        self.cursor += 1;
    }

    fn synthesize_frame_end(&mut self, recorded: &[ReplayMessage]) {
        self.synthesize(recorded, 2, GameInputEvent::FrameEnd);
    }

    fn synthesize(&mut self, recorded: &[ReplayMessage], id: u8, action: GameInputEvent) {
        self.queue.push(QueuedCommand {
            id,
            action,
            origin: CommandOrigin::Generated {
                offset: recorded.get(self.cursor).map(|c| c.offset),
            },
        });
    }
}

fn engine_input_message(id: u8) -> bool {
    matches!(
        id,
        0 | 6 | 9 | 10 | 13 | 15 | 99 | 102 | 107 | 109..=112 | 116 | 119
    )
}
