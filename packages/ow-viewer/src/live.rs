// SPDX-License-Identifier: 0BSD
//! A local continuation owns its world. The player, including the partially
//! consumed command batch and checksum verifier, stays at the fork position.
use super::{
    Camera, DisplayHistory, GraphicsPack, PlaybackClock, PlaybackError, Presentation,
    ReplayAdvanceResult, RoundWorld, VisualEffect,
};
use ow_controls::{ControlScope, GameKey, PlayerInput, local_context};
use ow_input::InputStream;
use ow_sim::{GameEvent, RoundEndPhase, worms::WormState};
use ow_types::{GameInputEvent as Event, WormControl as Control};

// A single local shot, bounded to 15 s at 50 Hz. During review the
// checkpoint holds the live world instead. ReplayPlayer never advances.
struct Shot {
    world: RoundWorld,
    stream: InputStream,
    frames: Vec<Vec<Event>>,
    next: Option<usize>,
    camera: Camera,
    effects: Vec<VisualEffect>,
    display_history: DisplayHistory,
    outcome: Option<ow_types::MatchOutcome>,
    announcements: usize,
    inventory: Option<bool>,
}

pub(super) struct LocalPlay {
    pub(super) review_exit: Option<ow_scene::ReviewExit>,
    shot: Option<Box<Shot>>,
    world: RoundWorld,
    stream: InputStream,
    request: Option<Event>,
    controls: PlayerInput,
    // Restore presentation caches separately. Nothing from this branch
    // belongs in the replay's seek history.
    camera: Camera,
    camera_exact: bool,
    effects: Vec<VisualEffect>,
    display_history: DisplayHistory,
    clock: PlaybackClock,
    inventory: Option<bool>,
    outcome: Option<ow_types::MatchOutcome>,
    announcements: usize,
}

pub(super) fn displayed<'a>(
    live: &'a Option<Box<LocalPlay>>,
    replay: &'a RoundWorld,
) -> &'a RoundWorld {
    live.as_ref().map_or(replay, |game| &game.world)
}

impl<
    G: GraphicsPack,
    W: std::ops::DerefMut<Target = RoundWorld>,
    R: std::ops::Deref<Target = ow_formats::Replay>,
> Presentation<G, W, R>
{
    pub fn playing_locally(&self) -> bool {
        self.live.is_some()
    }

    pub fn can_take_over(&self) -> bool {
        self.live.is_none()
            && self.target().is_none()
            && self.failed.is_none()
            && self.world().round_conclusion().phase() == RoundEndPhase::Playing
            && !self.world().round_conclusion_query().round_finished_seen
            && self.round_announcements.is_empty()
    }

    /// EOF alone is not a round result. An incomplete recording is playable.
    pub fn take_over(&mut self) -> bool {
        if !self.can_take_over() {
            return false;
        }
        self.stock_alliance = None;
        self.live = Some(Box::new(LocalPlay {
            review_exit: None,
            world: self.player.world().fork_local(),
            shot: None,
            stream: InputStream::default(),
            request: None,
            controls: PlayerInput::new(ControlScope::AllTeams),
            camera: self.camera.clone(),
            camera_exact: self.camera_history_exact,
            effects: self.effects.clone(),
            display_history: self.display_history.clone(),
            clock: std::mem::take(self.clock_mut()),
            inventory: self.inventory.replace(false),
            outcome: self.outcome,
            announcements: self.round_announcements.len(),
        }));
        self.ended = false;
        self.clear_motion();
        #[cfg(feature = "sound")]
        if let Some(audio) = self.audio_mut() {
            audio.reset();
        }
        true
    }

    /// Resume viewing paused at the exact recorded boundary.
    pub fn return_to_replay(&mut self) {
        let Some(game) = self.live.take() else { return };
        self.stock_alliance = None;
        self.ended = self.player.ended();
        self.replay_fade_start = self.ended.then_some(self.ui_ms);
        self.failed = None;
        self.outcome = game.outcome;
        self.round_announcements.truncate(game.announcements);
        self.effects = game.effects;
        self.display_history = game.display_history;
        self.inventory = if self.inventory_pinned {
            Some(false)
        } else {
            game.inventory
        };
        let view = self.viewport();
        self.camera = game.camera;
        self.camera.view.hud = view.hud;
        self.camera_history_exact = game.camera_exact;
        self.adapt_view(view.width, view.height);
        self.transport.clock = game.clock;
        self.clock_mut().reset_elapsed();
        self.clock_mut().pause(true);
        self.events.clear();
        self.clear_motion();
        if let Some(graphics) = &mut self.graphics {
            graphics.reset();
        }
        #[cfg(feature = "sound")]
        if let Some(audio) = self.audio_mut() {
            audio.reset();
        }
    }

    pub fn display_mode(&self) -> ow_scene::DisplayMode {
        use ow_scene::DisplayMode;
        let Some(game) = &self.live else {
            return DisplayMode::Replay;
        };
        if let Some(shot) = &game.shot
            && let Some(n) = shot.next
        {
            return DisplayMode::Review {
                remaining: shot.frames.len().saturating_sub(n) as u32,
                elapsed: n as u32,
            };
        }
        DisplayMode::Play
    }
    pub fn reviewing_shot(&self) -> bool {
        self.live
            .as_ref()
            .and_then(|game| game.shot.as_ref()?.next)
            .is_some()
    }

    pub fn toggle_shot_replay(&mut self) -> bool {
        let view = self.viewport();
        let Some(game) = self.live.as_mut() else {
            return false;
        };
        let Some(mut shot) = game.shot.take() else {
            return false;
        };
        let starting = shot.next.is_none();
        if starting
            && (self.ended
                || self.failed.is_some()
                || shot.frames.is_empty()
                || game
                    .controls
                    .target(game.world.state())
                    .and_then(|target| game.world.state().worm(target.team.0, target.worm.0))
                    .is_some_and(|w| w.state() == WormState::Charging))
        {
            game.shot = Some(shot);
            return false;
        }
        use std::mem::swap;
        swap(&mut game.world, &mut shot.world);
        swap(&mut game.stream, &mut shot.stream);
        swap(&mut self.camera, &mut shot.camera);
        swap(&mut self.effects, &mut shot.effects);
        swap(&mut self.display_history, &mut shot.display_history);
        swap(&mut self.outcome, &mut shot.outcome);
        swap(&mut self.inventory, &mut shot.inventory);
        if self.inventory_pinned {
            self.inventory = Some(false);
        }
        game.controls.reset();
        if starting {
            shot.announcements = self.round_announcements.len();
            game.review_exit = None;
            shot.next = Some(0);
            game.shot = Some(shot);
        } else {
            let remaining = shot
                .frames
                .len()
                .saturating_sub(shot.next.unwrap_or_default());
            game.review_exit = Some(ow_scene::ReviewExit {
                age: 0,
                remaining: remaining as u32,
                elapsed: shot.next.unwrap_or_default() as u32,
            });
            self.round_announcements.truncate(shot.announcements);
        }
        self.camera.view.hud = view.hud;
        self.adapt_view(view.width, view.height);
        self.clear_motion();
        self.events.clear();
        self.clock_mut().reset_elapsed();
        if let Some(graphics) = &mut self.graphics {
            graphics.reset();
        }
        #[cfg(feature = "sound")]
        if let Some(audio) = self.audio_mut() {
            audio.reset();
        }
        true
    }

    pub(super) fn finish_shot_replay(&mut self) {
        if let Some(shot) = self.live.as_ref().and_then(|game| game.shot.as_ref())
            && shot.next == Some(shot.frames.len())
        {
            self.toggle_shot_replay();
        }
    }

    fn controller(&mut self) -> Option<&mut LocalPlay> {
        if self.reviewing_shot()
            || self.ended
            || self.failed.is_some()
            || self.clock().playback_paused()
        {
            return None;
        }
        self.live.as_deref_mut()
    }

    /// Queue a round-end request on the local fork only. A shot review is read-only.
    pub fn request_round_end(&mut self, draw: bool) -> bool {
        if self.reviewing_shot() || self.ended || self.failed.is_some() {
            return false;
        }
        let Some(game) = self.live.as_mut() else {
            return false;
        };
        game.request = Some(if draw {
            Event::Draw
        } else {
            Event::SuddenDeath
        });
        true
    }
    pub fn game_key(&mut self, key: GameKey, pressed: bool) {
        if pressed && key == GameKey::Fire && self.reviewing_shot() {
            self.toggle_shot_replay();
            return;
        }
        if self.live.is_none() || self.reviewing_shot() {
            return;
        }
        if pressed
            && (matches!(key, GameKey::WeaponGroup(_))
                || (self.weapon_panel_active()
                    && matches!(
                        key,
                        GameKey::Left
                            | GameKey::Right
                            | GameKey::Up
                            | GameKey::Down
                            | GameKey::Fire
                            | GameKey::Jump
                            | GameKey::VerticalJump
                            | GameKey::NextWorm
                    )))
        {
            self.set_inventory_visible(Some(false));
        }
        if let Some(game) = self.controller() {
            game.controls.key(game.world.state(), key, pressed);
        }
    }

    pub fn release_game_keys(&mut self) {
        if self.reviewing_shot() {
            return;
        }
        if let Some(game) = self.live.as_deref_mut() {
            game.controls.release(game.world.state());
        }
    }

    pub fn weapon_panel_open(&self) -> bool {
        self.inventory_visible() && self.viewport().hud
    }

    /// The temporary weapon selection mode (used by the classic cursor capture).
    pub fn weapon_panel_active(&self) -> bool {
        self.inventory_requested() && self.viewport().hud && !self.reviewing_shot()
    }

    pub fn weapon_panel_contains(&self, x: i32, y: i32) -> bool {
        let view = self.viewport();
        if !(0..view.width as i32).contains(&x) || !(0..view.height as i32).contains(&y) {
            return false;
        }
        let (x, y) = self.hud_point((x, y));
        self.hud_feedback()
            .inventory_bounds
            .is_some_and(|[left, top, right, bottom]| {
                (left..right).contains(&x) && (top..bottom).contains(&y)
            })
    }

    fn inventory_cursor_bounds(&self) -> Option<[i32; 4]> {
        let [l, t, r, b] = self.hud_feedback().inventory_bounds?;
        let (w, h) = self.hud_size();
        let view = self.viewport();
        let edge = |x: i32, src: usize, dst: usize| {
            let src = src.max(1) as i64;
            ((i64::from(x).clamp(0, src) * dst as i64 + src - 1) / src) as i32
        };
        let bounds = [
            edge(l, w, view.width),
            edge(t, h, view.height),
            edge(r, w, view.width),
            edge(b, h, view.height),
        ];
        (bounds[0] < bounds[2] && bounds[1] < bounds[3]).then_some(bounds)
    }

    pub(super) fn limit_inventory_cursor(&self, (x, y): (i32, i32)) -> (i32, i32) {
        self.inventory_cursor_bounds()
            .map_or((x, y), |[l, t, r, b]| {
                (x.clamp(l, r - 1), y.clamp(t, b - 1))
            })
    }

    /// Relative mouse capture also drives the on-screen inventory cursor.
    pub fn locked_inventory_cursor(&self) -> Option<(i32, i32)> {
        if !self.pointer_locked() || !self.weapon_panel_active() {
            return None;
        }
        let [l, t, r, b] = self.inventory_cursor_bounds()?;
        Some(
            self.limit_inventory_cursor(
                self.inventory_pointer.unwrap_or(((l + r) / 2, (t + b) / 2)),
            ),
        )
    }

    pub fn relative_click(&mut self) -> bool {
        self.flush_camera_motion();
        if self.weapon_panel_active() {
            if let Some((x, y)) = self.locked_inventory_cursor() {
                self.game_pointer(x, y, true);
            }
            return true;
        }
        self.game_motion(0, 0, true)
    }

    /// Queue the same local cursor input as a mouse move. Replay state is read-only.
    pub fn home_cursor(&mut self) {
        if !self.weapon_panel_active()
            && let Some(game) = self.controller()
            && let Some((x, y)) = ow_scene::home_position(&game.world, true)
        {
            game.controls.pointer(&game.world, x, y - 32, false);
        }
    }

    pub fn game_motion(&mut self, dx: i32, dy: i32, click: bool) -> bool {
        if self.weapon_panel_active() {
            return true;
        }
        let Some(game) = self.controller() else {
            return false;
        };
        game.controls.move_pointer(&game.world, dx, dy, click)
    }

    /// Client coordinates in the same physical pixels used for camera panning.
    pub fn game_pointer(&mut self, x: i32, y: i32, click: bool) -> bool {
        let view = self.viewport();
        if self.weapon_panel_active() || self.weapon_panel_contains(x, y) {
            if click && self.weapon_panel_open() {
                let (x, y) = self.hud_point((x, y));
                let (w, h) = self.hud_size();
                if let Some(&(alliance, _)) = ow_scene::inventory_tab(
                    w as i32,
                    h as i32,
                    x.saturating_sub(self.hud_feedback().inventory_dx),
                    y,
                )
                .and_then(|i| self.stock_tabs.get(i))
                {
                    self.stock_alliance = Some(alliance);
                    return true;
                }
                if !self.playing_locally() {
                    return true;
                }
                let state = self.world().state();
                if self.stock_alliance.is_some_and(|tab| {
                    state
                        .team(state.turn.active_team_number)
                        .is_none_or(|t| t.alliance_index != usize::from(tab))
                }) {
                    return true;
                }
                let id = self.graphics.as_ref().and_then(|pack| pack.weapon_at(x, y));
                if let Some(id) = id
                    && let Some(game) = self.controller()
                    && game
                        .controls
                        .select_weapon(game.world.state(), ow_types::WeaponCode(id))
                {
                    self.set_inventory_visible(Some(false));
                }
            }
            return true;
        }
        let (x, y) = view.world(x, y);
        let Some(game) = self.controller() else {
            return false;
        };
        game.controls.pointer(&game.world, x, y, click)
    }
}

impl LocalPlay {
    pub(super) fn step(
        &mut self,
        events: &mut Vec<GameEvent>,
        camera: &Camera,
        effects: &[VisualEffect],
        display_history: &DisplayHistory,
        outcome: Option<ow_types::MatchOutcome>,
    ) -> Result<ReplayAdvanceResult, PlaybackError> {
        if self.world.round_conclusion().ending() {
            return Ok(ReplayAdvanceResult::PlaybackEnded);
        }
        let before = self.controls.target(self.world.state());
        let mut sampled;
        let mut candidate = None;
        let actions = if let Some(shot) = &mut self.shot
            && let Some(i) = &mut shot.next
        {
            sampled = Vec::new();
            *i += 1;
            &shot.frames[*i - 1]
        } else {
            sampled = self.controls.sample_in_world(&self.world);
            sampled.extend(self.request.take());
            if sampled.iter().any(|e| {
                matches!(
                    e,
                    Event::Control {
                        control: Control::SpacebarAction,
                        pressed: true,
                        ..
                    }
                )
            }) {
                candidate = Some(Box::new(Shot {
                    world: self.world.clone(),
                    stream: self.stream.clone(),
                    frames: Vec::new(),
                    next: None,
                    camera: camera.clone(),
                    effects: effects.to_vec(),
                    display_history: display_history.clone(),
                    outcome,
                    announcements: 0,
                    inventory: Some(false),
                }));
            }
            &sampled
        };
        let result = self
            .stream
            .step(&mut self.world, actions, local_context(), events)
            .map_err(PlaybackError::Simulation)?;
        if self.shot.as_ref().is_none_or(|shot| shot.next.is_none()) {
            self.controls.observe(self.world.state(), events);
        }
        if let Some(exit) = &mut self.review_exit {
            exit.age += 1;
            if exit.age >= 34 {
                self.review_exit = None;
            }
        }
        // A refused action (e.g. Space during retreat) must not replace the shot.
        if let Some(shot) = candidate
            && let Some(target) = before
        {
            let signature = |world: &RoundWorld| {
                let state = world.state();
                let w = state.worm(target.team.0, target.worm.0)?;
                let team = state.team(target.team.0)?;
                Some((
                    w.state_code,
                    w.weapon_action_in_progress,
                    w.recorded_attack_count,
                    team.active_projectile_count,
                    team.pending_ammunition_debit,
                ))
            };
            if signature(&shot.world) != signature(&self.world)
                || events.iter().any(|e| matches!(e, GameEvent::Spawned(_)))
            {
                self.shot = Some(shot);
            }
        }
        if let Some(shot) = &mut self.shot
            && shot.next.is_none()
        {
            if shot.frames.len() < 750 {
                shot.frames.push(sampled);
            } else {
                self.shot = None;
            }
        }
        Ok(ReplayAdvanceResult::FrameAdvanced(result))
    }
}
