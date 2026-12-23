// SPDX-License-Identifier: 0BSD
use super::*;
impl Session {
    pub(super) fn refresh_hints(&mut self) {
        self.playback.set_hud_bindings(ow_scene::HudBindings {
            chat_show: self
                .bindings
                .display_hint(Command::ChatShow, false, &self.language)
                .unwrap_or_default(),
            chat_toggle_players: self.bindings.indexed_hints(
                Command::ChatTogglePlayer,
                false,
                &self.language,
            ),
            weapon_groups: self
                .bindings
                .indexed_hints(Command::WeaponGroup, true, &self.language),
        });
    }

    pub(super) fn save_binding(&mut self, action: Command, change: Option<(usize, Chord)>) {
        self.editor.modifier = None;
        let (next, swap) =
            match self
                .bindings
                .prepare_edit(action, self.editor.local, change, &self.language)
            {
                Ok(next) => next,
                Err(error) => {
                    self.editor.message = error.editor_message(action, &self.language);
                    return;
                }
            };
        self.editor.cancel();
        if let Some(preview) = swap {
            self.editor.swap = Some((next, preview));
        } else {
            self.commit_binding(next);
        }
    }

    pub(super) fn commit_binding(&mut self, next: Bindings) {
        if let Err(error) = self.assets.save_controls(next.source()) {
            self.editor.message = self.language.message(
                "notice.preference_not_saved",
                &[("error", &error.to_string())],
            );
            return;
        }
        self.bindings = Arc::new(next);
        self.refresh_hints();
        self.editor.message = self.language.text("controls.saved_hint").into();
    }

    pub(super) fn release_key(&mut self, code: u16) {
        if self.pan_key == Some(code) {
            self.pan_key = None;
            self.playback.camera_pan_button(false);
        }
        if self.home_key == Some(code) {
            self.home_key = None;
            self.playback.camera_home(false, false);
        }
        if let Some(i) = self.held_keys.iter().position(|&(k, _)| k == code) {
            let (_, key) = self.held_keys.swap_remove(i);
            self.playback.game_key(key, false);
        }
    }

    pub(super) fn release_keys(&mut self) {
        self.pan_key = None;
        self.home_key = None;
        self.playback.release_camera_input();
        self.held_keys.clear();
        self.playback.release_game_keys();
    }

    fn set_speed_shortcut(&mut self, index: usize, shortcut: SpeedShortcut) {
        self.clear_audio();
        self.playback.clock_mut().set_shortcut_rate(index, shortcut);
        self.playback.clock_mut().pause(false);
    }

    pub(super) fn finish_mode_switch(&mut self) {
        self.apply_volume();
        self.help = false;
        self.editor.cancel();
        self.unlock_pointer();
        self.drag = None;
        self.clear_audio();
        self.viewer_notice.clear();
        self.last = Instant::now();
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
                self.finish_mode_switch();
            }
            Action::Play => {
                self.release_keys();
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
                self.drag = Some(PlayerDrag::Volume);
                self.set_replay_volume(controls::volume_at(window.size().0, self.mouse.0));
            }
            Action::Mute => self.mute_replay(),
            Action::GraphicsPackChoice => self.switch_graphics(window),
            Action::Settings | Action::GraphicsMenu => {
                self.unlock_pointer();
                self.popup = Some(if action == Action::Settings {
                    controls::Popup::settings(
                        &self.language,
                        self.interpolation_enabled,
                        self.playback.chat_height(window.size().1).is_some(),
                    )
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
                self.unlock_pointer();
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
            Action::WormLabels => self.playback.cycle_worm_info(),
            Action::Extra => self.playback.toggle_extra_info(),
            Action::Chat => self
                .playback
                .set_chat_visible(self.playback.chat_height(window.size().1).is_none()),
            Action::Info => {
                self.unlock_pointer();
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

            Action::Browse => {
                self.unlock_pointer();
                self.release_keys();
                self.clear_audio();
                self.drag = None;
                self.mouse = (-1, -1);
                self.library.open(root);
            }
            Action::Open => {
                self.unlock_pointer();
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
                self.unlock_pointer();
                self.help = !self.help;
                self.editor = controls::Editor::new(self.playback.playing_locally());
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
        if self.help && action != Command::Help {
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
                    self.release_keys();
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
                self.playback.camera_pan_button(false);
                self.pan_key = None;
                self.playback.toggle_inventory();
            }
            Command::PinWeaponPanel => {
                self.playback.camera_pan_button(false);
                self.pan_key = None;
                self.playback.toggle_inventory_pin();
            }
            Command::CenterWorm | Command::LockWorm => {
                self.home_key = Some(chord.key());
                self.playback.camera_home(true, action == Command::LockWorm);
            }
            Command::CameraFollow | Command::CameraLock => {
                self.playback
                    .camera_follow(action == Command::CameraLock, chord.shift());
            }
            Command::ZoomIn | Command::ZoomOut => {
                let view = self.playback.viewport();
                self.playback.zoom(
                    if action == Command::ZoomIn { 1 } else { -1 },
                    ((view.width / 2) as i32, (view.height / 2) as i32),
                );
            }
            Command::Help => return self.command(Action::HelpOverlay, window, root),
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
            Command::Pan | Command::UnlockPointer => {}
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
