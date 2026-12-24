// SPDX-License-Identifier: 0BSD
use super::*;
impl Session {
    pub(super) fn clear_audio(&mut self) {
        if let Some(sound) = &mut self.sound {
            sound.clear()
        }
    }

    fn transport_changed(&mut self) {
        self.clear_audio();
        if !self.playback.ended() && self.playback.failed().is_none() {
            self.viewer_notice.clear();
        }
        self.last = Instant::now();
    }
    pub(super) fn seek_replay_frame(&mut self, step: usize) {
        self.playback.request_seek(step);
        self.transport_changed();
    }
    pub(super) fn seek_end(&mut self) {
        self.playback.request_end();
        self.transport_changed();
    }
    pub(super) fn dispatch(&mut self, action: Command, index: usize, shift: bool) {
        use ow_viewer::CommandEffect;
        match action {
            Command::PlayPause => self.release_keys(),
            Command::WeaponPanel | Command::PinWeaponPanel => self.pan_key = None,
            _ => {}
        }
        match self
            .playback
            .dispatch_command(action, index, self.seek_step, shift)
        {
            CommandEffect::Transport => self.transport_changed(),
            CommandEffect::Speed => self.clear_audio(),
            CommandEffect::ModeSwitch => self.finish_mode_switch(),
            CommandEffect::ShotReview => {
                self.release_keys();
                self.clear_audio();
                self.last = Instant::now();
            }
            CommandEffect::None => {}
        }
    }
}
