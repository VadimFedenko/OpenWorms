// SPDX-License-Identifier: 0BSD
use super::*;
impl Session {
    pub(super) fn clear_audio(&mut self) {
        if let Some(sound) = &mut self.sound {
            sound.clear()
        }
    }
    pub(super) fn seek_replay_frame(&mut self, step: usize) {
        self.clear_audio();
        self.playback.request_seek(step);
        if !self.playback.ended() && self.playback.failed().is_none() {
            self.viewer_notice.clear();
        }
        self.last = Instant::now();
    }
    pub(super) fn toggle(&mut self) {
        self.clear_audio();
        self.playback.toggle_playback();
        if !self.playback.ended() && self.playback.failed().is_none() {
            self.viewer_notice.clear();
        }
        self.last = Instant::now();
    }
    pub(super) fn restart(&mut self) {
        self.clear_audio();
        self.playback.restart_from_bookmark();
        if !self.playback.ended() && self.playback.failed().is_none() {
            self.viewer_notice.clear();
        }
        self.last = Instant::now();
    }
    pub(super) fn skip_turn(&mut self) {
        self.clear_audio();
        self.playback.skip_turn();
        if !self.playback.ended() && self.playback.failed().is_none() {
            self.viewer_notice.clear();
        }
        self.last = Instant::now();
    }
    pub(super) fn pause_step(&mut self, at: usize) {
        self.clear_audio();
        self.playback.pause_step(at);
        if !self.playback.ended() && self.playback.failed().is_none() {
            self.viewer_notice.clear();
        }
        self.last = Instant::now();
    }
}
