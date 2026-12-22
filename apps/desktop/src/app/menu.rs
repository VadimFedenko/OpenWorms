// SPDX-License-Identifier: 0BSD
use super::*;
use ow_themes::menu::Item;

pub(super) struct GameMenu {
    pub(super) open: bool,
    dirty: bool,
    pressed: Option<Item>,
    pub(super) volume: u32,
    music: u32,
    pub(super) replay_volume: u32,
    replay_dirty: bool,
    unmute: u32,
}

impl GameMenu {
    pub(super) fn new(settings: &AppSettings) -> Self {
        Self {
            open: false,
            dirty: false,
            pressed: None,
            volume: settings.audio.volume,
            music: settings.audio.music_volume,
            replay_volume: settings
                .audio
                .replay_volume
                .unwrap_or(settings.audio.volume),
            replay_dirty: false,
            unmute: 100,
        }
    }
    pub(super) fn save_volume(&mut self, assets: &Assets, window: &Window, language: &Language) {
        if std::mem::take(&mut self.replay_dirty)
            && let Err(error) = assets.save_replay_volume(self.replay_volume)
        {
            platform::alert(
                window.handle,
                &language.message("notice.volume_not_saved", &[("error", &error.to_string())]),
                language,
            );
        }
        if std::mem::take(&mut self.dirty)
            && let Err(error) = assets.save_volume(self.volume)
        {
            platform::alert(
                window.handle,
                &language.message("notice.volume_not_saved", &[("error", &error.to_string())]),
                language,
            );
        }
    }

    // Player popups can overlap the game. A drag belongs to the control
    // where it started, even if the pointer crosses the toolbar boundary.
    pub(super) fn owns_event(
        &self,
        event: &Event,
        top: i32,
        popup: bool,
        drag: Option<CameraDrag>,
    ) -> bool {
        match *event {
            Event::Down(_, _, y) => !popup && y < top,
            Event::Up(..) => self.pressed.is_some(),
            Event::MouseMove(_, y, _) => {
                self.pressed.is_some() || (!popup && drag.is_none() && y < top)
            }
            _ => true,
        }
    }

    fn toggle(&mut self) {
        self.open = !self.open;
        self.pressed = None;
    }
}

impl Session {
    fn menu_pointer(&self, w: i32, h: i32) -> (i32, i32) {
        if self.popup.is_some() || self.drag.is_some() {
            return (-1, -1);
        }
        let size = self.playback.hud_size();
        let scale = |x: i32, units: usize, len: i32| {
            (i64::from(x) * units as i64 / i64::from(len.max(1))) as i32
        };
        (
            scale(self.mouse.0, size.0, w),
            scale(self.mouse.1, size.1, h),
        )
    }

    pub(super) fn prepare_menu(&mut self, w: i32, h: i32) {
        let progress = if self.menu.open { u16::MAX } else { 0 };
        let visible = self.menu.open
            || self
                .playback
                .hud_feedback()
                .menu_progress
                .is_some_and(|p| p > 0);
        self.playback.set_menu(visible.then(|| ow_scene::MenuFrame {
            progress,
            volume: self.menu.volume,
            pointer: self.menu_pointer(w, h),
            can_issue_commands: self.playback.playing_locally()
                && !self.playback.reviewing_shot()
                && !self.playback.ended()
                && self.playback.world().state().turn.round_finished == 0
                && self.playback.world().state().turn.sudden_death == 0,
            hide_other_hud: false,
        }));
    }

    fn set_menu_volume(&mut self, volume: u32) {
        self.menu.dirty |= self.menu.volume != volume;
        self.menu.volume = volume;
        self.apply_volume();
    }

    pub(super) fn set_replay_volume(&mut self, volume: u32) {
        self.menu.replay_dirty |= self.menu.replay_volume != volume;
        self.menu.replay_volume = volume;
        self.apply_volume();
    }

    pub(super) fn mute_replay(&mut self) {
        if self.menu.replay_volume == 0 {
            self.set_replay_volume(self.menu.unmute);
        } else {
            self.menu.unmute = self.menu.replay_volume;
            self.set_replay_volume(0);
        }
    }

    pub(super) fn apply_volume(&mut self) {
        let volume = if self.playback.playing_locally() {
            self.menu.volume
        } else {
            self.menu.replay_volume
        };
        if let Some(audio) = self.playback.audio_mut() {
            audio.set_levels(volume, self.menu.music);
        }
    }

    pub(super) fn toggle_menu(&mut self) {
        self.drag = None;
        self.release_keys();
        self.menu.toggle();
    }

    // Consume menu gestures so a click cannot also pan the map or seek.
    pub(super) fn menu_event(
        &mut self,
        event: &Event,
        window: &mut Window,
        w: i32,
        h: i32,
    ) -> bool {
        let progress = self
            .playback
            .hud_feedback()
            .menu_progress
            .unwrap_or(u16::MAX);
        // Use the pack's last rendered button bounds, including translation and slide offset.
        let Some(layout) = self.playback.hud_feedback().menu_layout else {
            self.menu.pressed = None;
            return false;
        };
        match *event {
            Event::Down(chord, x, y) if chord.primary_button() => {
                self.mouse = (x, y);
                let pointer = self.menu_pointer(w, h);
                let item = layout.hit(pointer);
                self.menu.pressed = Some(item);
                if item == Item::Volume {
                    self.set_menu_volume(layout.volume(pointer.0));
                }
                if item == Item::Outside {
                    self.toggle_menu();
                }
            }
            Event::MouseMove(x, y, _) => {
                self.mouse = (x, y);
                if self.menu.pressed == Some(Item::Volume) {
                    self.set_menu_volume(layout.volume(self.menu_pointer(w, h).0));
                }
            }
            Event::Up(chord, x, y) if chord.primary_button() => {
                self.mouse = (x, y);
                let pointer = self.menu_pointer(w, h);
                let pressed = self.menu.pressed.take();
                if pressed == Some(Item::Volume) {
                    self.set_menu_volume(layout.volume(pointer.0));
                } else if progress == 65535 && pressed == Some(layout.hit(pointer)) {
                    match pressed {
                        Some(Item::Quit) => return true,
                        Some(Item::Draw | Item::SuddenDeath) => {
                            if self.playback.request_round_end(pressed == Some(Item::Draw)) {
                                self.toggle_menu();
                            }
                        }
                        Some(Item::Minimize) => {
                            self.toggle_menu();
                            window.minimize();
                        }
                        _ => {}
                    }
                }
            }
            Event::Key(chord, false)
                if self
                    .bindings
                    .replay(chord)
                    .is_some_and(|(a, _)| a == Command::Minimize) =>
            {
                window.minimize()
            }
            _ => {}
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_LBUTTON;

    #[test]
    fn player_controls_do_not_click_through_to_escape_menu() {
        let mut menu = GameMenu::new(&AppSettings::default());
        menu.toggle();
        let left = crate::bindings::current_chord(VK_LBUTTON);
        let down = |y| Event::Down(left, 50, y);
        assert!(menu.owns_event(&down(399), 400, false, None));
        assert!(!menu.owns_event(&down(400), 400, false, None));
        assert!(!menu.owns_event(&down(350), 400, true, None));
        let up = Event::Up(left, 50, 350);
        assert!(!menu.owns_event(&up, 400, false, None));
        for drag in [CameraDrag::Volume, CameraDrag::Scrub] {
            assert!(!menu.owns_event(&Event::MouseMove(50, 350, 1), 400, false, Some(drag)));
            assert!(!menu.owns_event(&up, 400, false, Some(drag)));
        }
        menu.pressed = Some(Item::Volume);
        assert!(menu.owns_event(&Event::Up(left, 50, 450), 400, false, None));
    }
}
