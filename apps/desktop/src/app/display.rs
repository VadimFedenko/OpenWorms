// SPDX-License-Identifier: 0BSD
use super::*;
use ow_sim::RoundAnnouncement;
use ow_types::{ReplayEndState, TeamNumber};

impl Session {
    pub(super) fn end_caption(&self) -> String {
        let team_name = |id: TeamNumber| {
            self.playback
                .world()
                .state()
                .team(id.0)
                .map(|team| ow_scene::decode_label_bytes(ow_types::bytes_before_nul(&team.name)))
                .filter(|name| !name.is_empty())
        };
        match self.playback.round_announcements() {
            [RoundAnnouncement::Draw, ..] => self.language.text("end.draw").into(),
            [RoundAnnouncement::TeamWon(id)] => match team_name(*id) {
                Some(name) => self.language.message("end.winner", &[("name", &name)]),
                None => self
                    .language
                    .message("end.team_winner", &[("team", &id.0.to_string())]),
            },
            announcements @ [RoundAnnouncement::TeamWon(_), ..] => {
                let names = announcements
                    .iter()
                    .filter_map(|announcement| match *announcement {
                        RoundAnnouncement::TeamWon(id) => Some(match team_name(id) {
                            Some(name) => name.into_owned(),
                            None => self
                                .language
                                .message("hud.unnamed_team", &[("team", &id.0.to_string())]),
                        }),
                        RoundAnnouncement::Draw => None,
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                self.language.message("end.winners", &[("names", &names)])
            }
            [] => {
                let finished = self
                    .playback
                    .world()
                    .round_conclusion_query()
                    .round_finished_seen;
                let key = match self.playback.outcome().map(|outcome| outcome.state) {
                    // A terminal draw command is explicit even without a HUD announcement.
                    Some(ReplayEndState::Draw) => "end.draw",
                    Some(ReplayEndState::RoundFinished) if finished => "end.round",
                    Some(ReplayEndState::GameOver) if finished => "end.match",
                    _ => "end.replay",
                };
                self.language.text(key).into()
            }
        }
    }

    pub(super) fn update(&mut self, window: &Window) {
        let now = Instant::now();
        self.playback
            .set_ui_time(now.duration_since(self.ui_origin).as_millis() as u64);
        self.playback.poll_camera_index(now, spawn_index);
        if let Some(rx) = &self.replay_index {
            // Poll even when the viewer is paused or scrubbing.
            for _ in 0..4 {
                match rx.try_recv() {
                    Ok(ReplayIndexUpdate::SeekPoint(point)) => {
                        self.timeline_steps = self.timeline_steps.max(point.position());
                        self.playback.add_index_seek_point(*point);
                        self.screen_redraw_pending = true;
                    }
                    Ok(ReplayIndexUpdate::Finished(length)) => {
                        self.timeline_steps = length;
                        self.timeline_exact = true;
                        self.replay_index = None;
                        self.screen_redraw_pending = true;
                        break;
                    }
                    Ok(ReplayIndexUpdate::Failed(error)) => {
                        eprintln!("Replay index stopped: {error}");
                        self.replay_index = None;
                        break;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.replay_index = None;
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                }
            }
        }
        if self.saved_until.is_some_and(|until| now >= until) {
            self.saved_until = None;
            self.screen_redraw_pending = true;
        }
        let delta = now.duration_since(self.last);
        self.last = now;
        self.screen_redraw_pending |= self.playback.ease_camera(delta);
        if self.free_camera && window.foreground() {
            let (w, h) = window.size();
            if let Some((x, y)) = self.free_map_pointer(w, h - TOOLBAR_HEIGHT_PX) {
                self.playback.game_pointer(x, y, false);
            }
        }
        if self.help
            || (self.menu.open && self.playback.playing_locally())
            || self.playback.failed().is_some()
            || (self.playback.ended() && self.playback.target().is_none())
            || matches!(self.drag, Some(CameraDrag::Scrub))
        {
            return;
        }
        let seeking = self.playback.target().is_some();
        let audio_rate = sound::AudiblePlaybackRate::for_clock(self.playback.clock());
        if let Some(audio) = self.playback.audio_mut() {
            audio.silent = seeking || !window.foreground() || audio_rate.is_none();
        }
        let status = self
            .playback
            .update(delta, 1000, self.interpolation_enabled, |playback| {
                if !seeking
                    && let Some(rate) = audio_rate
                    && let Some(sound) = &mut self.sound
                    && let Some(audio) = playback.audio_mut()
                    && let Err(error) = sound.tick(audio, rate)
                {
                    self.viewer_notice = self
                        .language
                        .message("notice.sound_unavailable", &[("error", &error)]);
                    self.sound = None;
                    playback.replace_audio(None);
                }
                now.elapsed().as_millis() < 18
            });
        self.timeline_steps = self.timeline_steps.max(self.playback.position());
        self.screen_redraw_pending |= status != Progress::Idle;
        match status {
            Progress::Ended => {
                if !self.playback.playing_locally() {
                    self.timeline_steps = self.playback.position();
                    self.timeline_exact = true;
                }
                self.viewer_notice = self.end_caption();
            }
            Progress::Failed(error) => {
                self.clear_audio();
                self.viewer_notice = self.language.text("notice.playback_stopped").into();
                platform::alert(
                    window.handle,
                    &self
                        .language
                        .message("notice.playback_failed", &[("error", &error.to_string())]),
                    &self.language,
                );
            }
            Progress::Reached(_) => self.last = Instant::now(),
            _ => {}
        }
    }

    pub(super) fn draw(&mut self, window: &mut Window, w: i32, top: i32) {
        let at = self.playback.position();
        let preview_replay_frame = if matches!(self.drag, Some(CameraDrag::Scrub)) {
            Some(
                self.version_badge
                    .scrub(self.mouse.0, w, self.timeline_steps),
            )
        } else {
            self.playback.target()
        };
        let stats = self.playback.stats();

        let sync_notice = stats.first_warning.map(|warning| {
            self.language.message(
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
            )
        });
        let graphics_name = self.playback.graphics_name().map(str::to_owned);
        self.prepare_menu(w, top);
        let (x, y) = self.mouse;
        self.playback.set_inventory_pointer(
            (self.popup.is_none()
                && !self.menu.open
                && !self.help
                && (0..w).contains(&x)
                && (0..top).contains(&y))
            .then_some((x, y)),
        );
        let local = self.playback.playing_locally();
        let local_status = local.then(|| {
            let state = self.playback.world().state();
            if let Some(team) = state.team(state.turn.active_team_number) {
                let name = ow_scene::decode_label_bytes(ow_types::bytes_before_nul(&team.name));
                let weapon = self
                    .language
                    .display_weapon_label(team.selected_weapon_id)
                    .unwrap_or("—");
                self.language
                    .message("toolbar.local", &[("team", &name), ("weapon", weapon)])
            } else {
                self.language.text("toolbar.between").to_owned()
            }
        });
        let program_notice = self.programs.banner.as_str();

        let controls = ReplayControlOverlay {
            local_status: local_status.as_deref(),
            can_take_over: self.playback.can_take_over(),
            width: w,
            top,
            step: at,
            timeline_steps: self.timeline_steps,
            timeline_exact: self.timeline_exact,
            target: preview_replay_frame,
            playback_paused: self.playback.clock().playback_paused(),
            ended: self.playback.ended(),
            speed: self.playback.clock().rate(),
            free_camera: self.free_camera,
            graphics_name: graphics_name
                .as_deref()
                .unwrap_or_else(|| self.language.text("toolbar.graphics")),
            version: &self.version_badge,
            interpolation_enabled: self.interpolation_enabled,
            track: controls::Track::new(
                self.playback.timeline(),
                w,
                self.timeline_steps,
                &self.language,
            ),
            volume: self.menu.replay_volume,
            popup: self.popup.as_ref(),
            help: self.help,
            help_scroll: self.help_scroll,
            bindings: &self.bindings,
            language: &self.language,
            sync_notice: sync_notice.as_deref(),
            sync_warnings: stats.warning_count,
            viewer_notice: if self.playback.target().is_some() {
                self.language.text("notice.seeking")
            } else if !program_notice.is_empty() {
                program_notice
            } else if self.saved_until.is_some() && self.playback.failed().is_none() {
                self.language.text("notice.map_saved")
            } else {
                if self.viewer_notice.is_empty() && graphics_name.is_none() {
                    self.language.text("notice.no_graphics")
                } else {
                    &self.viewer_notice
                }
            },
            mouse: self.mouse,
        };
        let overlay = controls.help
            || !controls.viewer_notice.is_empty()
            || self.popup.is_some()
            || (top..top + TOOLBAR_HEIGHT_PX).contains(&controls.mouse.1);
        let fraction = if self.interpolation_enabled
            && !self.playback.clock().playback_paused()
            && preview_replay_frame.is_none()
        {
            self.playback.clock().fraction()
        } else {
            65536
        };
        if let Some((pixels, source)) = self.program_pixels() {
            window.present(pixels, source, top, overlay, |dc| controls.draw(dc));
            self.screen_redraw_pending = false;
            return;
        }
        if graphics_name.is_none() {
            window.present(&[0], (1, 1), top, true, |dc| controls.draw(dc));
        } else if !window.present_gpu(
            top,
            overlay,
            |canvas| {
                self.playback.record(
                    w as usize,
                    top as usize,
                    fraction,
                    Some(self.ui_origin.elapsed().as_millis() as u64),
                    canvas,
                )
            },
            |dc| controls.draw(dc),
        ) {
            let (pixels, source) = self
                .playback
                .draw_window(w as usize, top as usize, fraction);
            window.present(pixels, source, top, overlay, |dc| controls.draw(dc));
        }
        self.screen_redraw_pending = false;
    }
}
