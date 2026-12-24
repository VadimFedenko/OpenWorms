// SPDX-License-Identifier: 0BSD
use super::{GraphicsPack, PlaybackClock, Presentation, RoundWorld};
use ow_playback::{PlaybackError, ReplayAdvanceResult};
use std::time::Duration;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SeekRequest(u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SeekTarget {
    Position(usize),
    NextTurn(i32),
    End,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PendingSeek {
    id: SeekRequest,
    target: SeekTarget,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Progress {
    Idle,
    Advanced,
    Seeking(SeekRequest),
    Reached(SeekRequest),
    Cancelled,
    Returned,
    Ended,
    Failed(PlaybackError),
}

#[derive(Default)]
pub(super) struct Transport {
    pub clock: PlaybackClock,
    pub bookmark: Option<usize>,
    serial: u64,
    request: Option<PendingSeek>,
}

impl<
    G: GraphicsPack,
    W: std::ops::DerefMut<Target = RoundWorld>,
    R: std::ops::Deref<Target = ow_formats::Replay>,
> Presentation<G, W, R>
{
    pub fn clock(&self) -> &PlaybackClock {
        &self.transport.clock
    }
    pub fn clock_mut(&mut self) -> &mut PlaybackClock {
        &mut self.transport.clock
    }
    pub fn set_bookmark(&mut self, value: Option<usize>) {
        self.transport.bookmark = value;
    }
    pub fn target(&self) -> Option<SeekTarget> {
        self.transport.request.map(|r| r.target)
    }
    pub fn seek_origin(&self) -> usize {
        match self.target() {
            Some(SeekTarget::Position(step)) => step,
            _ => self.position,
        }
    }
    pub fn failed(&self) -> Option<PlaybackError> {
        self.failed
    }
    pub fn cancel_seek(&mut self) -> Progress {
        if self.transport.request.take().is_none() {
            return Progress::Idle;
        }
        self.align_chat_notification();
        self.clear_motion();
        self.clock_mut().reset_elapsed();
        Progress::Cancelled
    }
    pub fn request_seek(&mut self, step: usize) -> SeekRequest {
        self.begin_seek(SeekTarget::Position(step))
    }
    pub fn request_end(&mut self) -> SeekRequest {
        self.begin_seek(SeekTarget::End)
    }
    pub fn previous_turn(&mut self) {
        if self.live.is_none() {
            let at = self.seek_origin();
            self.request_seek(self.timeline.previous(at));
        }
    }
    pub fn skip_turn(&mut self) {
        if self.live.is_none() && !self.ended && self.failed.is_none() {
            let at = self.seek_origin();
            if let Some(next) = self.timeline.next(at) {
                self.request_seek(next);
                return;
            }
            self.begin_seek(SeekTarget::NextTurn(
                self.world().state().turn.current_turn_index,
            ));
        }
    }
    fn reached(&self, target: SeekTarget) -> bool {
        let turn = match target {
            SeekTarget::Position(step) => return self.position >= step,
            SeekTarget::End => return false,
            SeekTarget::NextTurn(turn) => turn,
        };
        self.world().state().turn.current_turn_index != turn
            || self
                .timeline
                .turns
                .binary_search_by_key(&self.position, |t| t.start)
                .is_ok()
    }
    fn begin_seek(&mut self, target: SeekTarget) -> SeekRequest {
        self.cancel_seek();
        self.transport.serial = self.transport.serial.wrapping_add(1);
        let id = SeekRequest(self.transport.serial);
        self.clear_motion();
        self.clock_mut().reset_elapsed();
        #[cfg(feature = "sound")]
        if let Some(audio) = self.audio_mut() {
            audio.reset();
        }
        self.prepare_target(target);
        self.transport.request = Some(PendingSeek { id, target });
        id
    }
    pub fn toggle_playback(&mut self) {
        self.cancel_seek();
        if self.ended || self.failed.is_some() {
            if self.live.is_none() {
                self.restart_from_bookmark();
            }
        } else {
            if self.live.is_some() {
                self.release_game_keys();
                self.clock_mut().reset_elapsed();
            }
            self.clear_motion();
            let paused = self.clock().playback_paused();
            self.clock_mut().pause(!paused);
        }
    }
    pub fn restart_from_bookmark(&mut self) {
        self.restart();
        self.request_seek(self.transport.bookmark.unwrap_or(0));
        self.clock_mut().pause(false);
    }
    pub fn pause_step(&mut self, at: usize) {
        if self.live.is_some() {
            return;
        }
        if self.clock().playback_paused() {
            self.request_seek(at.saturating_add(1));
        } else {
            self.cancel_seek();
            self.clear_motion();
            self.clock_mut().pause(true);
        }
    }

    /// The host can stop after each accepted step. Unspent real-time credit
    /// stays on the clock. Seeking never spends or accrues that credit.
    pub fn update(
        &mut self,
        elapsed: Duration,
        budget: usize,
        interpolate: bool,
        mut after_step: impl FnMut(&mut Self) -> bool,
    ) -> Progress {
        if let Some(err) = self.failed {
            return Progress::Failed(err);
        }
        let request = self.transport.request;
        let local = self.playing_locally();
        let count = if let Some(PendingSeek { target, .. }) = request {
            // New checkpoints can arrive between updates.
            self.prepare_target(target);
            match target {
                SeekTarget::Position(step) => budget.min(step.saturating_sub(self.position)),
                _ => budget,
            }
        } else {
            if self.ended {
                return Progress::Ended;
            }
            self.clock_mut().due(elapsed, budget)
        };
        let animate = interpolate && request.is_none() && !self.clock().playback_paused();
        let mut status = Progress::Idle;
        for i in 0..count {
            let result = if animate && i + 1 == count {
                self.step_for_display()
            } else {
                self.step()
            };
            match result {
                Err(e) => {
                    status = Progress::Failed(e);
                    break;
                }
                Ok(ReplayAdvanceResult::PlaybackEnded) => {
                    if local {
                        self.return_to_replay();
                        // Automatic return resumes at the fork. A truncated recording
                        // may already be at EOF, where there is nothing to resume.
                        if !self.ended {
                            self.clock_mut().pause(false);
                        }
                        return Progress::Returned;
                    }
                    status = Progress::Ended;
                    break;
                }
                _ => status = Progress::Advanced,
            }
            let proceed = after_step(self);
            if self.playing_locally() != local {
                return Progress::Cancelled;
            }
            if self.transport.request != request {
                status = Progress::Cancelled;
                break;
            }
            if request.is_some_and(|r| self.reached(r.target)) {
                break;
            }
            if !proceed {
                if request.is_none() {
                    self.clock_mut().return_steps(count - i - 1);
                }
                break;
            }
        }
        if self.ended {
            status = Progress::Ended;
        }
        if matches!(status, Progress::Ended | Progress::Failed(_)) {
            self.cancel_seek();
            self.clock_mut().pause(true);
        } else if let Some(PendingSeek { id, target }) = request {
            if self.transport.request != request {
                return Progress::Cancelled;
            }
            self.align_chat_notification();
            if self.reached(target) {
                self.cancel_seek();
                status = Progress::Reached(id);
            } else {
                status = Progress::Seeking(id);
            }
        }
        status
    }
}
