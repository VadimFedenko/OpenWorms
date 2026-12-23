// SPDX-License-Identifier: 0BSD
use super::{GraphicsPack, Presentation, RoundWorld, Scene, Viewport};

impl<
    G: GraphicsPack,
    W: std::ops::DerefMut<Target = RoundWorld>,
    R: std::ops::Deref<Target = ow_formats::Replay>,
> Presentation<G, W, R>
{
    fn end_caption(&self) -> String {
        use ow_sim::RoundAnnouncement;
        use ow_types::{ReplayEndState, TeamNumber};
        let language = self
            .language
            .as_deref()
            .unwrap_or_else(|| ow_scene::Language::english());
        let team_name = |id: TeamNumber| {
            self.world()
                .state()
                .team(id.0)
                .map(|team| ow_scene::decode_label_bytes(ow_types::bytes_before_nul(&team.name)))
                .filter(|name| !name.is_empty())
        };
        match self.round_announcements() {
            [RoundAnnouncement::Draw, ..] => language.text("end.draw").into(),
            [RoundAnnouncement::TeamWon(id)] => match team_name(*id) {
                Some(name) => language.message("end.winner", &[("name", &name)]),
                None => language.message("end.team_winner", &[("team", &id.0.to_string())]),
            },
            announcements @ [RoundAnnouncement::TeamWon(_), ..] => {
                let names = announcements
                    .iter()
                    .filter_map(|announcement| match *announcement {
                        RoundAnnouncement::TeamWon(id) => Some(match team_name(id) {
                            Some(name) => name.into_owned(),
                            None => {
                                language.message("hud.unnamed_team", &[("team", &id.0.to_string())])
                            }
                        }),
                        RoundAnnouncement::Draw => None,
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                language.message("end.winners", &[("names", &names)])
            }
            [] => {
                let finished = self.world().round_conclusion_query().round_finished_seen;
                let key = match self.outcome().map(|outcome| outcome.state) {
                    // A terminal draw command is explicit even without a HUD announcement.
                    Some(ReplayEndState::Draw) => "end.draw",
                    Some(ReplayEndState::RoundFinished) if finished => "end.round",
                    Some(ReplayEndState::GameOver) if finished => "end.match",
                    _ => "end.replay",
                };
                language.text(key).into()
            }
        }
    }

    /// The last completed buffer is retained on failure, even on a resize.
    pub fn draw(&mut self, width: usize, height: usize) -> &[u32] {
        self.draw_interpolated(width, height, 65536)
    }

    /// Fraction of the interval ending at the last accepted tick, in Q16.
    /// Repeated draws never consume a command or mutate simulation data.
    pub fn draw_interpolated(
        &mut self,
        width: usize,
        height: usize,
        interpolation_phase_q16: u32,
    ) -> &[u32] {
        self.render(width, height, interpolation_phase_q16, None, None);
        &self.pixels
    }

    /// The window can expand exact integer zooms in the final blit. Keep
    /// camera, mouse and pan coordinates in physical pixels throughout. Its HUD
    /// uses elapsed real time, independently of playback rate and interpolation.
    pub fn draw_window(
        &mut self,
        width: usize,
        height: usize,
        interpolation_phase_q16: u32,
    ) -> (&[u32], (usize, usize)) {
        self.render(
            width,
            height,
            interpolation_phase_q16,
            Some(self.ui_ms),
            None,
        );
        (&self.pixels, self.image_size)
    }

    /// Record the same scene as the software path without making a CPU screenshot.
    pub fn record(
        &mut self,
        width: usize,
        height: usize,
        interpolation_phase_q16: u32,
        now: Option<u64>,
        canvas: &mut ow_themes::Canvas,
    ) -> Option<Viewport> {
        self.render(width, height, interpolation_phase_q16, now, Some(canvas))
    }

    /// Set the camera's viewport before playback starts, even without graphics.
    pub fn resize_viewport(&mut self, width: usize, height: usize) {
        let projection = self.camera.follow_projection();
        self.camera.resize(width, height);
        self.camera_history_exact &=
            self.position == 0 || projection == self.camera.follow_projection();
    }

    fn render(
        &mut self,
        width: usize,
        height: usize,
        interpolation_phase_q16: u32,
        now: Option<u64>,
        canvas: Option<&mut ow_themes::Canvas>,
    ) -> Option<Viewport> {
        let mut len = width
            .checked_mul(height)
            .filter(|n| *n > 0 && *n <= i32::MAX as usize)?;
        if self.failed.is_none() {
            self.graphics.as_ref()?;
            self.resize_viewport(width, height);
            // Keep raw frame captures unchanged. The end screen uses real time,
            // including when the transport is paused or the game HUD is hidden.
            let end = now.filter(|_| self.ended && self.live.is_none()).map(|ms| {
                const FADE_MS: u64 = 600;
                let elapsed = self
                    .replay_fade_start
                    .map_or(FADE_MS, |start| ms.saturating_sub(start));
                if elapsed >= FADE_MS {
                    self.replay_fade_start = None;
                }
                (
                    self.end_caption(),
                    (elapsed.min(FADE_MS) * 256 / FADE_MS) as u32,
                )
            });
            let world = super::live::displayed(&self.live, self.player.world());
            let mut scene = Scene::from_world(world);
            scene.hud.animation_millis = now.unwrap_or(self.position as u64 * 20);
            if let Some(language) = &self.language {
                scene.set_language(language);
            }
            scene.hud_bindings = self.hud_bindings.as_ref();
            scene.effects.clone_from(&self.effects);
            self.display_history.prepare(&mut scene);
            scene.worm_info = self.worm_info;
            scene.worm_info_opaque = self.worm_info_opaque;
            scene.team_status_autohide = self.team_status_autohide;
            scene.apply_display(world, self.display_options());
            self.stock_tabs.clear();
            scene.hud.chat_age = self.chat.age(self.position, now);
            if self.chat_overlay_visible || self.hud_feedback().chat_progress.is_some_and(|p| p > 0)
            {
                scene.chat_overlay_visible = self.chat_overlay_visible;
                scene.chat_rows_adjustment = self.chat_rows[usize::from(self.chat_locked)];
                self.chat_ui.populate(&mut scene, &self.chat);
            }
            if self.weapon_panel_open() {
                self.stock_tabs = scene.tabs();
                self.stock_alliance = self.stock_alliance.filter(|shown| {
                    self.stock_tabs
                        .iter()
                        .any(|(alliance, _)| alliance == shown)
                });
                scene.stock_alliance = self.stock_alliance;
                if self.stock_tabs.len() < 2 {
                    self.stock_tabs.clear();
                }
                scene.show_inventory(world);
                scene.inventory_pointer = self
                    .locked_inventory_cursor()
                    .or(self.inventory_pointer)
                    .map(|p| self.hud_point(p));
            }
            let mut view = self.viewport();
            if interpolation_phase_q16 < 65536
                && !self.ended
                && self.can_interpolate()
                && let Some((motion, old)) = &self.previous
                && (old.width, old.height, old.zoom_256) == (width, height, view.zoom_256)
                && motion.apply(&mut scene, interpolation_phase_q16)
                && !self.camera.steering()
            {
                let lerp = |a: i32, b: i32| {
                    (i64::from(a)
                        + (((i64::from(b) - i64::from(a)) * i64::from(interpolation_phase_q16)
                            + 32768)
                            >> 16)) as i32
                };
                view.center = (
                    lerp(old.center.0, view.center.0),
                    lerp(old.center.1, view.center.1),
                );
            }
            view.center.0 += self.camera.shake_pixels(&scene);
            view.center = self.camera.limit(view.center);
            if now.is_some()
                && let Some(scale) = super::window_scale(view)
            {
                view.width /= scale;
                view.height /= scale;
                view.zoom_256 = 256;
                len = view.width * view.height;
            }
            let graphics = self.graphics.as_mut()?;
            if let Some(canvas) = canvas {
                graphics.record(&scene, view, canvas);
                if let Some((caption, amount)) = end {
                    ow_themes::replay_end(view, Some(canvas), &mut [], &caption, amount);
                }
            } else {
                self.image_size = (view.width, view.height);
                self.pixels.resize(len, 0);
                graphics.draw(&scene, view, &mut self.pixels);
                if let Some((caption, amount)) = end {
                    ow_themes::replay_end(view, None, &mut self.pixels, &caption, amount);
                }
            }
            return Some(view);
        }
        None
    }

    pub fn mapshot(&self) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        if let Some(error) = self.failed {
            return Err(error.into());
        }
        let scene = Scene::from_world(self.world());
        Ok(self
            .graphics
            .as_ref()
            .ok_or("No graphics pack selected")?
            .mapshot(&scene)?)
    }
}
