// SPDX-License-Identifier: 0BSD
use super::*;
impl Session {
    pub(super) fn release_key(&mut self, code: u16) {
        self.camera_keys.release(code);
        if let Some(i) = self.held_keys.iter().position(|&(k, _)| k == code) {
            let (_, key) = self.held_keys.swap_remove(i);
            self.playback.game_key(key, false);
        }
    }

    pub(super) fn release_keys(&mut self) {
        if !self.held_keys.is_empty() {
            self.held_keys.clear();
            self.playback.release_game_keys();
        }
    }

    fn set_speed_shortcut(&mut self, index: usize, shortcut: SpeedShortcut) {
        self.clear_audio();
        self.playback.clock_mut().set_shortcut_rate(index, shortcut);
        self.playback.clock_mut().pause(false);
    }

    pub(super) fn command(
        &mut self,
        action: Action,
        window: &Window,
        root: &Path,
    ) -> Option<PathBuf> {
        match action {
            Action::TakeOver => {
                if self.playback.playing_locally() {
                    self.playback.return_to_replay();
                } else if !self.playback.take_over() {
                    return None;
                }
                self.apply_volume();
                self.help = false;
                self.help_scroll = 0;
                self.held_keys.clear();
                self.drag = None;
                self.clear_audio();
                self.viewer_notice = if self.playback.ended() {
                    self.end_caption()
                } else {
                    String::new()
                };
                self.last = Instant::now();
            }
            Action::Play => {
                self.held_keys.clear();
                self.toggle();
            }
            Action::SeekBackward => {
                self.clear_audio();
                self.playback.previous_turn();
                self.viewer_notice.clear();
                self.last = Instant::now();
            }
            Action::SeekForward => self.skip_turn(),
            Action::Volume => {
                self.drag = Some(CameraDrag::Volume);
                self.set_replay_volume(controls::volume_at(window.size().0, self.mouse.0));
            }
            Action::Mute => self.mute_replay(),
            Action::GraphicsPackChoice => self.switch_graphics(window),
            Action::ChooseCamera(free) => {
                if free != self.free_camera {
                    self.toggle_free_camera(window);
                }
            }
            Action::Settings | Action::GraphicsMenu | Action::CameraMenu => {
                self.release_keys();
                self.popup = Some(if action == Action::Settings {
                    controls::Popup::settings(
                        &self.language,
                        self.interpolation_enabled,
                        self.playback.chat_height(window.size().1).is_some(),
                    )
                } else if action == Action::CameraMenu {
                    controls::Popup::camera(&self.language, self.free_camera)
                } else {
                    controls::Popup::graphics(
                        &self.language,
                        &self.presentation.packs,
                        self.active_graphics_pack_index,
                    )
                });
            }
            Action::ChoosePack(index) => self.request_graphics(index, window, false),
            Action::Import => {
                if let Some(path) = platform::choose_file(
                    window.handle,
                    root,
                    platform::FileDialogPurpose::OpenGraphics,
                    &self.language,
                ) {
                    self.programs.start(path, &self.language);
                }
                self.last = Instant::now();
            }
            Action::Hud => self.playback.toggle_hud(),
            Action::Detail => self.toggle_background(),
            Action::Inventory => self.playback.toggle_inventory(),
            Action::Smooth => {
                self.interpolation_enabled = !self.interpolation_enabled;
                self.playback.clear_motion();
            }
            Action::FreeCamera => self.toggle_free_camera(window),
            Action::WormLabels => self.playback.cycle_worm_info(),
            Action::Extra => self.playback.toggle_extra_info(),
            Action::Chat => self
                .playback
                .set_chat_visible(self.playback.chat_height(window.size().1).is_none()),
            Action::Info => {
                let stats = self.playback.stats();
                let mut info = self.version_badge.details(&self.language);
                for line in [
                    self.language.message(
                        "toolbar.frame",
                        &[("frame", &self.playback.world().frame().0.to_string())],
                    ),
                    self.language.message(
                        "toolbar.checks",
                        &[("count", &stats.sync_matched.to_string())],
                    ),
                ] {
                    info.push('\n');
                    info.push_str(&line);
                }
                if let Some(warning) = stats.first_warning {
                    info.push('\n');
                    info.push_str(
                        &self.language.message(
                            "notice.sync_warning",
                            &[
                                ("count", &stats.warning_count.to_string()),
                                (
                                    "kind",
                                    self.language
                                        .text(ow_viewer::sync_warning_key(warning.kind)),
                                ),
                                ("frame", &warning.frame.0.to_string()),
                            ],
                        ),
                    );
                }
                platform::information(window.handle, &info, &self.language);
                self.last = Instant::now();
            }
            Action::Speed => {
                self.clear_audio();
                self.playback.clock_mut().cycle_toolbar_speed();
            }
            Action::Mapshot => self.save(window, root),

            Action::Open => {
                let path = platform::choose_file(
                    window.handle,
                    self.replay_folder.as_deref().unwrap_or(Path::new("")),
                    platform::FileDialogPurpose::OpenReplay,
                    &self.language,
                );
                self.last = Instant::now();
                return path;
            }
            Action::HelpOverlay => {
                self.release_keys();
                self.help = !self.help;
            }
        }
        None
    }

    pub(super) fn seek_origin(&self) -> usize {
        self.playback
            .target()
            .filter(|&x| x != usize::MAX)
            .unwrap_or(self.playback.position())
    }

    pub(super) fn input(
        &mut self,
        chord: Chord,
        repeated: bool,
        window: &mut Window,
        root: &Path,
    ) -> Option<PathBuf> {
        let local = self.playback.playing_locally();
        let (action, index) = self.bindings.resolve(chord, local)?;
        if local && self.help && !matches!(action, Command::Help | Command::Exit) {
            return None;
        }
        if repeated
            && !matches!(
                action,
                Command::Back
                    | Command::Forward
                    | Command::FrameBack
                    | Command::FrameForward
                    | Command::PauseStep
                    | Command::ChatGrow
                    | Command::ChatShrink
                    | Command::ZoomIn
                    | Command::ZoomOut
            )
        {
            return None;
        }
        let at = self.seek_origin();
        match action {
            Command::TakeOver => return self.command(Action::TakeOver, window, root),
            Command::PlayPause => return self.command(Action::Play, window, root),
            Command::PauseStep => self.pause_step(at),
            Command::NextTurn => self.skip_turn(),
            Command::Bookmark => self.playback.set_bookmark(Some(self.playback.position())),
            Command::ClearBookmark => self.playback.set_bookmark(None),
            Command::ReplayShot => {
                if self.playback.toggle_shot_replay() {
                    self.held_keys.clear();
                    self.clear_audio();
                    self.playback.clock_mut().pause(false);
                    self.last = Instant::now();
                }
            }
            Command::Restart => self.restart(),
            Command::Speed => self.set_speed_shortcut(index, SpeedShortcut::Normal),
            Command::SpeedFast => self.set_speed_shortcut(index, SpeedShortcut::Fast),
            Command::SpeedSlow => self.set_speed_shortcut(index, SpeedShortcut::Slow),
            Command::SpeedVerySlow => self.set_speed_shortcut(index, SpeedShortcut::VerySlow),
            Command::SpeedUp => {
                self.clear_audio();
                self.playback.clock_mut().faster();
            }
            Command::SpeedDown => {
                self.clear_audio();
                self.playback.clock_mut().slower();
            }
            Command::FrameBack | Command::FrameForward => {
                self.playback.clock_mut().pause(true);
                self.seek_replay_frame(if action == Command::FrameBack {
                    at.saturating_sub(1)
                } else {
                    at.saturating_add(1)
                });
            }
            Command::Back => self.seek_replay_frame(at.saturating_sub(self.seek_step)),
            Command::Forward => self.seek_replay_frame(at.saturating_add(self.seek_step)),
            Command::ReplayStart => self.seek_replay_frame(0),
            Command::ReplayEnd => self.seek_replay_frame(usize::MAX),
            Command::Interpolation => {
                self.interpolation_enabled = !self.interpolation_enabled;
                self.playback.clear_motion();
            }
            Command::Hud => self.playback.toggle_hud(),
            Command::Graphics => self.switch_graphics(window),
            Command::ChatTogglePlayer => {
                if let Some(chat) = self.playback.chat_ui() {
                    chat.toggle(index);
                }
            }
            Command::ChatShow => self.playback.set_chat_visible(true),
            Command::ChatHide => self.playback.set_chat_visible(false),
            Command::ChatGrow => self.playback.resize_chat(1),
            Command::ChatShrink => self.playback.resize_chat(-1),
            Command::ChatLock => self.playback.lock_chat(true),
            Command::ChatUnlock => self.playback.lock_chat(false),
            Command::WeaponPanel => {
                self.drag = None;
                self.playback.toggle_inventory();
            }
            Command::PinWeaponPanel => {
                self.drag = None;
                self.playback.toggle_inventory_pin();
            }
            Command::CenterWorm | Command::LockWorm => {
                self.camera_keys
                    .press_home(chord.key(), action == Command::LockWorm);
                self.motion = (0, 0);
                if !self.drag.is_some_and(CameraDrag::panning) {
                    self.playback.center_worm();
                    if !self.free_camera {
                        self.playback.home_cursor();
                    }
                    self.aim_remainder = (0, 0);
                }
            }
            Command::CameraFollow | Command::CameraLock => {
                self.camera_keys
                    .toggle_scroll(action == Command::CameraLock, chord.shift());
            }
            Command::FreeCamera => self.toggle_free_camera(window),
            Command::ZoomIn | Command::ZoomOut => {
                let view = self.playback.viewport();
                self.playback.zoom(
                    if action == Command::ZoomIn { 1 } else { -1 },
                    ((view.width / 2) as i32, (view.height / 2) as i32),
                );
            }
            Command::Help => return self.command(Action::HelpOverlay, window, root),
            Command::Exit => self.help = false,
            Command::Fullscreen => window.fullscreen(),
            Command::Minimize => window.minimize(),
            Command::Open => return self.command(Action::Open, window, root),
            Command::SaveMap => return self.command(Action::Mapshot, window, root),
            Command::Mapshot => self.capture_map(window, root),
            Command::Screenshot => self.capture_screen(window, root),
            Command::Background => self.toggle_background(),
            Command::WormInfo => self.playback.cycle_worm_info(),
            Command::WormInfoOpacity => self.playback.toggle_worm_info_opacity(),
            Command::TeamStatusAutohide => self.playback.toggle_team_status_autohide(),
            Command::ExtraInfo => self.playback.toggle_extra_info(),
            Command::Pan | Command::FreePan => {}
            Command::ImportGraphics => return self.command(Action::Import, window, root),
            game => {
                let key = game.game_key(index)?;
                if local && self.playback.reviewing_shot() && key == ow_viewer::GameKey::Fire {
                    self.playback.game_key(key, true);
                    self.held_keys.clear();
                    self.clear_audio();
                    self.last = Instant::now();
                } else if local
                    && !self.playback.reviewing_shot()
                    && !self.playback.clock().playback_paused()
                {
                    self.held_keys.push((chord.key(), key));
                    self.playback.game_key(key, true);
                }
            }
        }
        None
    }
}
