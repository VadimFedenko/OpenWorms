// SPDX-License-Identifier: 0BSD
use super::*;

pub(super) struct PlayerVolume {
    pub(super) level: u32,
    music: u32,
    dirty: bool,
    unmute: u32,
}

impl PlayerVolume {
    pub(super) fn new(settings: &AppSettings) -> Self {
        Self {
            level: settings
                .audio
                .replay_volume
                .unwrap_or(settings.audio.volume),
            music: settings.audio.music_volume,
            dirty: false,
            unmute: 30,
        }
    }

    pub(super) fn save(&mut self, assets: &Assets, window: &Window, language: &Language) {
        if std::mem::take(&mut self.dirty) {
            report_save(assets.save_replay_volume(self.level), window, language);
        }
    }
}

impl Session {
    pub(super) fn set_replay_volume(&mut self, level: u32) {
        self.volume.dirty |= self.volume.level != level;
        self.volume.level = level;
        self.apply_volume();
    }

    pub(super) fn mute_replay(&mut self) {
        if self.volume.level == 0 {
            self.set_replay_volume(self.volume.unmute);
        } else {
            self.volume.unmute = self.volume.level;
            self.set_replay_volume(0);
        }
    }

    pub(super) fn apply_volume(&mut self) {
        if let Some(audio) = self.playback.audio_mut() {
            audio.set_levels(self.volume.level, self.volume.music);
        }
    }
}
