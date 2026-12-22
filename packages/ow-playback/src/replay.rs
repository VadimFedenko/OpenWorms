use crate::{CommandOrigin, QueuedCommand, ReplayStep};
use ow_formats::ReplayMessage;
use ow_setup::{LoadedReplay, ReplayOpening};
use ow_sim::{RoundSimulationState, StepResult, sync::Checksum};
use ow_types::{FrameChecksumRecord, GameFrame};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameZeroChecksum {
    NotRequired,
    ChecksumPending,
    ChecksumMatched {
        offset: usize,
    },
    ChecksumMissing {
        offset: usize,
        command: u8,
    },
    ChecksumMismatch {
        offset: usize,
        recorded: Checksum,
        computed: Checksum,
    },
    ChecksumDispute {
        offset: usize,
        recorded: Checksum,
        peer_offset: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DivergenceKind {
    FrameZeroCheckMissing,
    FrameZeroChecksum,
    ReplayChecksumMissing,
    MissingReplayCheckpoint,
    FrameChecksum,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplayDivergence {
    pub kind: DivergenceKind,
    pub step: usize,
    pub frame: GameFrame,
    pub replay_message_offset: Option<usize>,
    /// For missing checks this is the identifier of the command in its place.
    pub recorded: u32,
    pub computed: Checksum,
}

impl std::fmt::Display for ReplayDivergence {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            out,
            "{:?} at replay step {} frame {} offset {:?} (recorded {:08x}, computed {:08x})",
            self.kind,
            self.step,
            self.frame.0,
            self.replay_message_offset,
            self.recorded,
            self.computed.0
        )
    }
}

impl std::error::Error for ReplayDivergence {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CheckStats {
    pub sync_matched: usize,
    pub last_missing: Option<ReplayDivergence>,
    /// Non-fatal diagnostics belong to the playback position, even after chat scrolls.
    pub first_warning: Option<ReplayDivergence>,
    pub warning_count: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PendingCheck {
    Opening,
    Periodic(GameFrame),
}

#[derive(Clone)]
pub struct ChecksumVerifier {
    start: Checksum,
    opening: ReplayOpening,
    opening_checksum_status: FrameZeroChecksum,
    pending: Option<PendingCheck>,
    pub(crate) stop_on_missing_sync: bool,
    pub(crate) viewer_warnings: Option<Vec<ReplayDivergence>>,
    latest_replay_checksum: Option<FrameChecksumRecord>,
    arming_frame: Option<usize>,
    steps: usize,
    stats: CheckStats,
    replay_divergence: Option<ReplayDivergence>,
}

impl ChecksumVerifier {
    pub fn new(loaded: &LoadedReplay) -> Self {
        let opening = ReplayOpening::new(&loaded.world);
        let required = opening.required && loaded.world.frame().0 == 0;
        Self {
            start: loaded.frame_zero_checksum,
            opening,
            opening_checksum_status: if required {
                FrameZeroChecksum::ChecksumPending
            } else {
                FrameZeroChecksum::NotRequired
            },
            pending: required.then_some(PendingCheck::Opening),
            stop_on_missing_sync: true,
            viewer_warnings: None,
            latest_replay_checksum: None,
            arming_frame: None,
            steps: 0,
            stats: CheckStats::default(),
            replay_divergence: None,
        }
    }

    /// Re-arm once for each new step that still starts at frame zero.
    pub fn begin_frame_zero(&mut self) {
        if self.opening.required
            && !matches!(
                self.opening_checksum_status,
                FrameZeroChecksum::ChecksumMismatch { .. }
                    | FrameZeroChecksum::ChecksumMissing { .. }
            )
        {
            self.opening_checksum_status = FrameZeroChecksum::ChecksumPending;
        }
    }

    pub fn opening_checksum(&self) -> Checksum {
        self.start
    }

    /// Status of the initial checksum only.
    pub fn status(&self) -> FrameZeroChecksum {
        self.opening_checksum_status
    }

    pub fn stats(&self) -> CheckStats {
        self.stats
    }

    pub fn replay_divergence(&self) -> Option<ReplayDivergence> {
        self.replay_divergence
    }

    /// Check every offered command before the engine runs. Only new offers
    /// can supply a recorded checksum; returned commands can still expose a missing one.
    pub fn observed_replay_message(
        &mut self,
        state: &RoundSimulationState,
        step: &ReplayStep,
        recorded: &[ReplayMessage],
    ) -> Result<(), ReplayDivergence> {
        if let Some(error) = self.replay_divergence {
            return Err(error);
        }
        let frame = state.frame;
        if self.arming_frame != Some(step.sequence()) && frame.0 == 0 && self.opening.required {
            self.arming_frame = Some(step.sequence());
            self.begin_frame_zero();
            self.pending = Some(PendingCheck::Opening);
        }

        let session = state.round_initialization.session;
        let human_control_active = state.human_control_active();
        let check_context = CheckContext {
            frame,
            container_version: session.replay_container_version,
            is_network_recording: session.network_recording_mode != 0,
            human_control_active,
        };
        let returned_prefix_len = step.returned_prefix_len();
        for (position, &command) in step.commands().iter().enumerate() {
            let record = match command.origin {
                CommandOrigin::RecordedMessage { index, .. } => recorded.get(index),
                CommandOrigin::Generated { .. } => None,
            };
            if let Err(error) = self.check_pending_before(check_context, command, record) {
                self.report(error)?;
            }
            if position >= returned_prefix_len
                && let Some(record) = record
                && let Err(error) = self.read_recorded_check(check_context, command, record)
            {
                self.report(error)?;
            }
        }
        // A peer (command 107) can resolve a frame-zero dispute in this batch.
        if let Some(error) = self.replay_divergence {
            self.report(error)?;
        }
        Ok(())
    }

    pub(crate) fn report(&mut self, error: ReplayDivergence) -> Result<(), ReplayDivergence> {
        // Only the viewer consumes divergences as chat warnings. Keep checking
        // subsequent frames without changing the simulation or the audit result.
        let Some(warnings) = &mut self.viewer_warnings else {
            return Err(error);
        };
        self.stats.first_warning.get_or_insert(error);
        self.stats.warning_count = self.stats.warning_count.saturating_add(1);
        warnings.push(error);
        self.replay_divergence = None;
        Ok(())
    }

    fn check_pending_before(
        &mut self,
        check_context: CheckContext,
        command: QueuedCommand,
        record: Option<&ReplayMessage>,
    ) -> Result<(), ReplayDivergence> {
        let frame = check_context.frame;
        let offset = command.origin.offset();
        let id = command.id;
        if let Some(pending) = self.pending {
            if pending == PendingCheck::Opening {
                if !record.is_some_and(|record| self.opening.allowed_before_start(record)) {
                    self.pending = None;
                    self.opening_checksum_status = FrameZeroChecksum::ChecksumMissing {
                        offset: offset.unwrap_or(usize::MAX),
                        command: id,
                    };
                    return Err(self.record_divergence(
                        DivergenceKind::FrameZeroCheckMissing,
                        frame,
                        offset,
                        u32::from(id),
                        self.start,
                    ));
                }
            } else if !is_service(id) {
                self.pending = None;
                if check_context.container_version >= 9
                    && (!check_context.is_network_recording || check_context.human_control_active)
                {
                    // The stock player reports the absent check, then dispatches this command.
                    let missing = ReplayDivergence {
                        kind: DivergenceKind::ReplayChecksumMissing,
                        step: self.steps,
                        frame,
                        replay_message_offset: offset,
                        recorded: u32::from(id),
                        computed: Checksum(
                            self.latest_replay_checksum.map_or(0, |point| point.hash),
                        ),
                    };
                    self.stats.last_missing = Some(missing);
                    if self.stop_on_missing_sync {
                        self.replay_divergence = Some(missing);
                        return Err(missing);
                    }
                }
            }
        }

        Ok(())
    }

    fn read_recorded_check(
        &mut self,
        check_context: CheckContext,
        command: QueuedCommand,
        record: &ReplayMessage,
    ) -> Result<(), ReplayDivergence> {
        let frame = check_context.frame;
        let offset = command.origin.offset();
        let id = command.id;
        let wire_offset = record.offset;
        let first = record.zero_padded_word(0).cast_unsigned();
        match id {
            9 => {
                if frame.0 != 0 || self.pending != Some(PendingCheck::Opening) {
                    return Ok(());
                }
                self.pending = None;
                if first == self.start.0 {
                    self.opening_checksum_status = FrameZeroChecksum::ChecksumMatched {
                        offset: wire_offset,
                    };
                } else {
                    self.opening_checksum_status = FrameZeroChecksum::ChecksumMismatch {
                        offset: wire_offset,
                        recorded: Checksum(first),
                        computed: self.start,
                    };
                    self.record_divergence(
                        DivergenceKind::FrameZeroChecksum,
                        frame,
                        offset,
                        first,
                        self.start,
                    );
                }
            }
            8 => self.take_sync_check(check_context, record)?,
            107 if first == self.start.0
                && self
                    .replay_divergence
                    .is_some_and(|err| err.kind == DivergenceKind::FrameZeroChecksum) =>
            {
                if let FrameZeroChecksum::ChecksumMismatch {
                    offset, recorded, ..
                } = self.opening_checksum_status
                {
                    self.opening_checksum_status = FrameZeroChecksum::ChecksumDispute {
                        offset,
                        recorded,
                        peer_offset: wire_offset,
                    };
                }
                self.replay_divergence = None;
            }
            _ => {}
        }
        Ok(())
    }

    fn take_sync_check(
        &mut self,
        check_context: CheckContext,
        command: &ReplayMessage,
    ) -> Result<(), ReplayDivergence> {
        let frame = check_context.frame;
        let offset = command.offset;
        if check_context.is_network_recording && !check_context.human_control_active {
            if matches!(self.pending, Some(PendingCheck::Periodic(_))) {
                self.pending = None;
            }
            return Ok(());
        }
        let recorded = GameFrame(command.zero_padded_word(0).cast_unsigned());
        if recorded != frame {
            return Ok(());
        }
        let recorded_checksum = command.zero_padded_word(1).cast_unsigned();
        // A service message for a different frame must not discharge this checkpoint.
        if self.pending != Some(PendingCheck::Periodic(recorded)) {
            if self
                .latest_replay_checksum
                .is_some_and(|point| point.frame == frame)
            {
                return Ok(());
            }
            return Err(self.record_divergence(
                DivergenceKind::MissingReplayCheckpoint,
                frame,
                Some(offset),
                recorded_checksum,
                Checksum(0),
            ));
        }
        self.pending = None;
        let expected = self.latest_replay_checksum.map_or(0, |point| point.hash);
        if recorded_checksum != expected {
            return Err(self.record_divergence(
                DivergenceKind::FrameChecksum,
                frame,
                Some(offset),
                recorded_checksum,
                Checksum(expected),
            ));
        }
        self.stats.sync_matched += 1;
        Ok(())
    }

    fn record_divergence(
        &mut self,
        kind: DivergenceKind,
        frame: GameFrame,
        replay_message_offset: Option<usize>,
        recorded: u32,
        computed: Checksum,
    ) -> ReplayDivergence {
        let error = ReplayDivergence {
            kind,
            step: self.steps,
            frame,
            replay_message_offset,
            recorded,
            computed,
        };
        self.replay_divergence = Some(error);
        error
    }

    /// Install a computed sync point only when the simulation took the entire submission.
    pub fn stepped(&mut self, step: &ReplayStep, result: &StepResult) {
        self.steps = self.steps.wrapping_add(1);
        if result.consumed == step.commands().len()
            && let Some(point) = result.sync_due
        {
            self.latest_replay_checksum = Some(point);
            self.pending = Some(PendingCheck::Periodic(point.frame));
        }
    }

    pub fn finish(
        &mut self,
        state: &RoundSimulationState,
        offset: Option<usize>,
    ) -> Result<(), ReplayDivergence> {
        if let Some(error) = self.replay_divergence {
            return Err(error);
        }
        let Some(pending) = self.pending.take() else {
            return Ok(());
        };
        let frame = state.frame;
        if pending == PendingCheck::Opening {
            self.opening_checksum_status = FrameZeroChecksum::ChecksumMissing {
                offset: offset.unwrap_or(usize::MAX),
                command: 0,
            };
            return Err(self.record_divergence(
                DivergenceKind::FrameZeroCheckMissing,
                frame,
                offset,
                0,
                self.start,
            ));
        }
        let session = state.round_initialization.session;
        if session.replay_container_version >= 9
            && (session.network_recording_mode == 0 || state.human_control_active())
        {
            let expected = self.latest_replay_checksum.map_or(0, |point| point.hash);
            return Err(self.record_divergence(
                DivergenceKind::ReplayChecksumMissing,
                frame,
                offset,
                0,
                Checksum(expected),
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct CheckContext {
    frame: GameFrame,
    container_version: u16,
    is_network_recording: bool,
    human_control_active: bool,
}

fn is_service(id: u8) -> bool {
    matches!(id,6|8..=10|12|13|15|43|96|97|99|102|103|107|109..=112|116|119)
}
