// SPDX-License-Identifier: 0BSD
use crate::{CheckStats, ChecksumVerifier, FeedError, ReplayDivergence, feed::FeedCursor};
use ow_formats::Replay;
use ow_setup::LoadedReplay;
use ow_sim::{
    EventSink, FrameContext, GameEvent, RoundEndPhase, RoundWorld, StepError, StepInput, StepResult,
};
use ow_types::GameInputEvent;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlaybackEnd {
    /// Validate the recorded stream and stop when it runs out.
    #[default]
    StopAtStreamEnd,
    /// After the input ends, continue stepping the round until it stops.
    /// A round without further input may never finish; callers can stop stepping at any time.
    CompleteRoundAfterReplay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplayAdvanceResult {
    FrameAdvanced(StepResult),
    /// A recorded clock boundary, with the battle left at its final state.
    RecordedTail,
    Fading,
    PlaybackEnded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackError {
    ReplayFeedError(FeedError),
    Simulation(StepError),
    ReplayChecksumError(ReplayDivergence),
}
impl std::fmt::Display for PlaybackError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ReplayFeedError(error) => error.fmt(out),
            Self::Simulation(error) => write!(out, "replay simulation failed ({error:?})"),
            Self::ReplayChecksumError(error) => error.fmt(out),
        }
    }
}
impl std::error::Error for PlaybackError {}

use std::{
    ops::{Deref, DerefMut},
    sync::Arc,
};

/// One headless playback engine, borrowing the recording and advancing its loaded world in place.
pub type ReplayPlayer<'a> = Player<&'a mut RoundWorld, &'a Replay>;

/// An independent playback instance that can outlive a call to its host.
pub type PlaybackSession = Player<Box<RoundWorld>, Arc<Replay>>;

/// Shared advancement and verification for borrowed and owned playback.
pub struct Player<W, R> {
    world: W,
    replay: R,
    origin: Arc<()>,
    feed: FeedCursor,
    checks: ChecksumVerifier,
    end: PlaybackEnd,
    synthesize_implicit_frames: bool,
    eof_verified: bool,
    ended: bool,
    position: PlaybackPosition,
    failure: Option<PlaybackError>,
    events: Vec<GameEvent>,
}

impl<'a> ReplayPlayer<'a> {
    /// Watch a recording: report absent in-stream sync records without dropping game input.
    /// A recorded checksum that disagrees still stops playback.
    pub fn playback(loaded: &'a mut LoadedReplay, end: PlaybackEnd) -> Self {
        let mut player = Self::new(loaded, end);
        player.checks.stop_on_missing_sync = false;
        player
    }

    /// Audit a recording: also stop at the first missing sync record.
    pub fn new(loaded: &'a mut LoadedReplay, end: PlaybackEnd) -> Self {
        let checks = ChecksumVerifier::new(loaded);
        Self::start(&mut loaded.world, &loaded.replay, checks, end)
    }
}

impl PlaybackSession {
    /// Audit the stream, including missing synchronisation records.
    pub fn new(loaded: LoadedReplay, end: PlaybackEnd) -> Self {
        let checks = ChecksumVerifier::new(&loaded);
        Self::start(Box::new(loaded.world), Arc::new(loaded.replay), checks, end)
    }

    /// Report missing sync records without dropping input.
    pub fn playback(loaded: LoadedReplay, end: PlaybackEnd) -> Self {
        let mut player = Self::new(loaded, end);
        player.checks.stop_on_missing_sync = false;
        player
    }

    pub fn scan(&self, point: &PlaybackPoint, end: PlaybackEnd) -> Option<Self> {
        if self.end != end || !self.accepts(point) {
            return None;
        }
        Some(self.branch(point.clone()))
    }
    /// Share the recording while copying the world and pending input independently.
    pub fn fork(&self) -> Result<Self, PlaybackError> {
        Ok(self.branch(self.checkpoint()?))
    }
    fn branch(&self, point: PlaybackPoint) -> Self {
        Self {
            world: Box::new(point.world),
            replay: self.replay.clone(),
            origin: point.origin,
            feed: point.feed,
            checks: point.checks,
            end: self.end,
            synthesize_implicit_frames: self.synthesize_implicit_frames,
            eof_verified: point.eof_verified,
            ended: point.ended,
            position: point.position,
            failure: None,
            events: Vec::new(),
        }
    }
}

impl<W: DerefMut<Target = RoundWorld>, R: Deref<Target = Replay>> Player<W, R> {
    fn start(world: W, replay: R, checks: ChecksumVerifier, end: PlaybackEnd) -> Self {
        Self {
            world,
            origin: Arc::new(()),
            feed: FeedCursor::from_replay(&replay),
            checks,
            end,
            synthesize_implicit_frames: replay
                .header
                .requires_implicit_replay_frames(replay.replay_container_version),
            replay,
            eof_verified: false,
            ended: false,
            position: PlaybackPosition(0),
            failure: None,
            events: Vec::new(),
        }
    }

    pub fn recording(&self) -> &Replay {
        &self.replay
    }
    pub fn world(&self) -> &RoundWorld {
        &self.world
    }
    /// The next unread record may follow a partially consumed queued batch.
    pub fn location(&self) -> PlaybackLocation {
        let index = self.feed.next_record_index();
        let offset = self
            .replay
            .replay_events
            .get(index)
            .map(|event| event.offset)
            .or_else(|| {
                self.replay.command_error.as_ref().and_then(|(_, error)| {
                    error.offset.checked_sub(self.replay.replay_message_offset)
                })
            });
        PlaybackLocation {
            position: self.position,
            frame: self.world.frame(),
            next: RecordIndex(index),
            offset: offset.map(StreamOffset),
        }
    }
    pub fn ended(&self) -> bool {
        self.ended
    }

    pub fn next_record_index(&self) -> usize {
        self.feed.next_record_index()
    }

    pub fn checks(&self) -> &ChecksumVerifier {
        &self.checks
    }

    pub fn stats(&self) -> CheckStats {
        self.checks.stats()
    }

    pub fn advance_replay_frame(
        &mut self,
        events: &mut impl EventSink,
    ) -> Result<ReplayAdvanceResult, PlaybackError> {
        self.next_observed(events, |_, _, _| {})
    }

    /// Only accepted commands belong to this frame. A queued tail can be
    /// delivered again, including a chat line just past a frame boundary.
    pub fn next_observed(
        &mut self,
        events: &mut impl EventSink,
        on_accepted_commands: impl FnOnce(&[crate::QueuedCommand], &Replay, bool),
    ) -> Result<ReplayAdvanceResult, PlaybackError> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        match self.advance(on_accepted_commands) {
            Ok(frame) => {
                if frame != ReplayAdvanceResult::PlaybackEnded {
                    self.position.0 = self.position.0.saturating_add(1);
                }
                for event in self.events.drain(..) {
                    events.emit(event);
                }
                Ok(frame)
            }
            Err(error) => {
                self.events.clear();
                self.failure = Some(error);
                Err(error)
            }
        }
    }

    fn advance(
        &mut self,
        on_accepted_commands: impl FnOnce(&[crate::QueuedCommand], &Replay, bool),
    ) -> Result<ReplayAdvanceResult, PlaybackError> {
        if self.ended {
            return Ok(ReplayAdvanceResult::PlaybackEnded);
        }
        if !self.eof_verified {
            if let Some(result) = self.advance_recorded(on_accepted_commands)? {
                return Ok(result);
            }
            self.verify_eof()?;
            self.eof_verified = true;
        }
        if self.end == PlaybackEnd::StopAtStreamEnd
            || self.world.round_conclusion().phase() == RoundEndPhase::Stopped
        {
            return Ok(self.end_playback());
        }

        let status = if self.world.round_conclusion().engine_frame_steps() {
            let advance_ending_frame =
                self.synthesize_implicit_frames && !self.world.state().human_control_active();
            let input = StepInput {
                actions: &[],
                context: FrameContext {
                    held_engine_frame: self.world.round_conclusion().ending()
                        && !advance_ending_frame,
                    ..FrameContext::default()
                },
            };
            ReplayAdvanceResult::FrameAdvanced(
                self.world
                    .step(input, &mut self.events)
                    .map_err(PlaybackError::Simulation)?,
            )
        } else {
            ReplayAdvanceResult::Fading
        };
        if !self.world.round_end_mut().fading_frame() && status == ReplayAdvanceResult::Fading {
            return Ok(self.end_playback());
        }
        Ok(status)
    }

    fn advance_recorded(
        &mut self,
        on_accepted_commands: impl FnOnce(&[crate::QueuedCommand], &Replay, bool),
    ) -> Result<Option<ReplayAdvanceResult>, PlaybackError> {
        let round_stopped = self.world.round_conclusion().phase() == RoundEndPhase::Stopped;
        if !round_stopped
            && let Some(step) = self
                .feed
                .next(&self.replay.replay_events, self.world.state())
                .map_err(PlaybackError::ReplayFeedError)?
        {
            self.checks
                .observed_replay_message(self.world.state(), &step, &self.replay.replay_events)
                .map_err(PlaybackError::ReplayChecksumError)?;
            let result = step
                .batch
                .run(&mut self.world, step.context, &mut self.events)
                .map_err(PlaybackError::Simulation)?;
            self.checks.stepped(&step, &result);
            self.feed
                .complete(&step, &result)
                .map_err(PlaybackError::ReplayFeedError)?;
            on_accepted_commands(&step.commands()[..result.consumed], &self.replay, true);
            self.feed.recycle(step);
            self.world.round_end_mut().fading_frame();
            return Ok(Some(ReplayAdvanceResult::FrameAdvanced(result)));
        }

        // A stopped engine does not imply a finished recording. Real time,
        // chat and network acknowledgements may still follow the match.
        if self.world.round_conclusion().ending()
            && let Some(step) = self
                .feed
                .next_recorded_tail(&self.replay.replay_events)
                .map_err(PlaybackError::ReplayFeedError)?
        {
            self.checks
                .observed_replay_message(self.world.state(), &step, &self.replay.replay_events)
                .map_err(PlaybackError::ReplayChecksumError)?;
            self.feed
                .complete_commands(&step, step.commands().len())
                .map_err(PlaybackError::ReplayFeedError)?;
            for command in step.commands() {
                if let GameInputEvent::RoundFinishAcknowledgement(peer) = command.action {
                    self.world.acknowledge_replay_round_finish(peer);
                }
            }
            let timed = step.has_frame_end;
            on_accepted_commands(step.commands(), &self.replay, timed);
            self.feed.recycle(step);
            if timed {
                self.world.round_end_mut().fading_frame();
                return Ok(Some(ReplayAdvanceResult::RecordedTail));
            }
        }
        Ok(None)
    }

    fn end_playback(&mut self) -> ReplayAdvanceResult {
        self.ended = true;
        ReplayAdvanceResult::PlaybackEnded
    }

    fn verify_eof(&mut self) -> Result<(), PlaybackError> {
        let offset = self
            .replay
            .replay_events
            .last()
            .map(|c| c.offset.saturating_add(c.encoded_byte_length));
        self.checks
            .finish(self.world.state(), offset)
            .or_else(|error| self.checks.report(error))
            .map_err(PlaybackError::ReplayChecksumError)
    }
}

impl<W: DerefMut<Target = RoundWorld>, R: Deref<Target = Replay>> Player<W, R> {
    pub fn enable_checksum_warnings(&mut self) {
        if self.checks.viewer_warnings.is_none() {
            self.origin = Arc::new(());
            self.checks.viewer_warnings = Some(Vec::new());
        }
    }

    pub fn take_checksum_warnings(&mut self) -> impl Iterator<Item = ReplayDivergence> {
        self.checks
            .viewer_warnings
            .iter_mut()
            .flat_map(|warnings| warnings.drain(..))
    }
}
impl PlaybackPoint {
    pub fn world(&self) -> &RoundWorld {
        &self.world
    }
}

/// An accepted playback boundary, including task handles and the unconsumed queue.
#[derive(Clone)]
pub struct PlaybackPoint {
    origin: Arc<()>,
    world: RoundWorld,
    feed: FeedCursor,
    checks: ChecksumVerifier,
    eof_verified: bool,
    ended: bool,
    position: PlaybackPosition,
}

/// The point was created by a different playback instance or policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ForeignPlaybackPoint;

impl<W: DerefMut<Target = RoundWorld>, R: Deref<Target = Replay>> Player<W, R> {
    pub fn checkpoint(&self) -> Result<PlaybackPoint, PlaybackError> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        Ok(PlaybackPoint {
            origin: self.origin.clone(),
            world: self.world.clone(),
            feed: self.feed.clone(),
            checks: self.checks.clone(),
            eof_verified: self.eof_verified,
            ended: self.ended,
            position: self.position,
        })
    }

    pub fn accepts(&self, point: &PlaybackPoint) -> bool {
        Arc::ptr_eq(&self.origin, &point.origin)
    }
    pub fn restore(&mut self, point: &PlaybackPoint) -> Result<(), ForeignPlaybackPoint> {
        if !self.accepts(point) {
            return Err(ForeignPlaybackPoint);
        }
        self.apply(point);
        Ok(())
    }

    fn apply(&mut self, point: &PlaybackPoint) {
        self.world.clone_from(&point.world);
        self.feed.clone_from(&point.feed);
        self.checks.clone_from(&point.checks);
        self.eof_verified = point.eof_verified;
        self.ended = point.ended;
        self.position = point.position;
        self.failure = None;
        self.events.clear();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaybackPosition(pub usize);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordIndex(pub usize);
/// Byte offset relative to the start of the command stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamOffset(pub usize);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaybackLocation {
    pub position: PlaybackPosition,
    pub frame: ow_types::GameFrame,
    pub next: RecordIndex,
    pub offset: Option<StreamOffset>,
}
