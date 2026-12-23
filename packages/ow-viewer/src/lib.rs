// SPDX-License-Identifier: 0BSD
//! Presentation of a recording with checksum diagnostics and an independent window UI clock.
mod camera;
pub mod chat;
pub use chat::sync_warning_key;

mod live;
pub use ow_controls::GameKey;
mod render;
mod replay_clock;
mod seek;
pub mod timeline;
mod transport;
use camera::Camera;
use ow_controls::CameraControls;
pub use ow_controls::CameraInput;
use ow_playback::{
    CheckStats, ChecksumVerifier, PlaybackEnd, PlaybackError, ReplayAdvanceResult, ReplayPlayer,
};
use ow_scene::{DisplayHistory, Language, MotionSample, Scene, VisualEffect, WormInfo};
use ow_setup::LoadedReplay;
use ow_sim::{GameEvent, RoundAnnouncement, RoundWorld};
use ow_themes::{GraphicsPack, Viewport};
pub use replay_clock::{PlaybackClock, SpeedShortcut};
pub use seek::ViewerSeekPoint;
#[cfg(feature = "index")]
pub use seek::{IndexSpawner, IndexUpdates, ReplayIndexUpdate};
use std::sync::Arc;
pub use transport::{Progress, SeekRequest};

fn legacy_style(art: &ow_setup::LandscapeArtwork) -> ow_themes::LandscapeStyle {
    ow_themes::LandscapeStyle {
        foreground_palette_offset: art.foreground_palette_offset,
        palette: art.palette.clone(),
        terrain_theme_directory: art.terrain_theme_directory.clone(),
        water_graphics_directory: art.water_graphics_directory.clone(),
        themed: art.themed,
        embedded: art.embedded.clone(),
        ..Default::default()
    }
}

pub fn needs_original_foreground(world: &RoundWorld, art: &ow_setup::LandscapeArtwork) -> bool {
    let round = &world.state().round_initialization;
    // Named maps already use the indexed picture and surface from setup.
    art.embedded.is_none()
        && round.map.kind != -2
        && round.rules.version.logic.0 >= ow_sim::landgen::FIRST_MASK_ONLY_TERRAIN_LOGIC
}

pub type VisualReplay<'a, G> = Presentation<G, &'a mut RoundWorld, &'a ow_formats::Replay>;
pub type OwnedVisual<G> = Presentation<G, Box<RoundWorld>, Arc<ow_formats::Replay>>;
pub type OwnedViewer = OwnedVisual<Box<dyn GraphicsPack>>;

pub struct Presentation<G, W, R> {
    player: ow_playback::Player<W, R>,
    live: Option<Box<live::LocalPlay>>,
    transport: transport::Transport,
    seek_history: seek::History,
    timeline: timeline::Timeline,
    camera_history_exact: bool,
    initial: ow_playback::PlaybackPoint,
    camera: Camera,
    camera_controls: CameraControls,
    previous: Option<(MotionSample, Viewport)>,
    ui_ms: u64,
    graphics: Option<G>,
    language: Option<Arc<Language>>,
    hud_percent: u16,
    hud_bindings: Option<ow_scene::HudBindings>,
    #[cfg(feature = "sound")]
    audio: Option<ow_audio::MatchAudio>,
    events: Vec<GameEvent>,
    effects: Vec<VisualEffect>,
    display_history: DisplayHistory,
    chat: chat::ChatHistory,
    chat_ui: chat::ChatUi,
    chat_overlay_visible: bool,
    chat_locked: bool,
    chat_rows: [i32; 2],
    worm_info: WormInfo,
    worm_info_opaque: bool,
    team_status_autohide: bool,
    display: ow_scene::DisplayOptions,
    stock_alliance: Option<u8>,
    stock_tabs: Vec<(u8, u8)>,
    extra_info: bool,
    inventory: Option<bool>,
    inventory_pinned: bool,
    inventory_pointer: Option<(i32, i32)>,
    pixels: Vec<u32>,
    image_size: (usize, usize),
    position: usize,
    ended: bool,
    replay_fade_start: Option<u64>,
    outcome: Option<ow_types::MatchOutcome>,
    round_announcements: Vec<RoundAnnouncement>,
    failed: Option<PlaybackError>,
}

/// A replaceable renderer for hosts that select a graphics pack at runtime.
/// Both built-in packs and downstream implementations use the same draw path.
pub type SwitchableReplay<'a> = VisualReplay<'a, Box<dyn GraphicsPack>>;

impl<'a> SwitchableReplay<'a> {
    pub fn with_pack(
        loaded: &'a mut LoadedReplay,
        end: PlaybackEnd,
        pack: impl GraphicsPack + 'static,
    ) -> Self {
        Self::new(loaded, end, Box::new(pack))
    }
}
impl<W: std::ops::DerefMut<Target = RoundWorld>, R: std::ops::Deref<Target = ow_formats::Replay>>
    Presentation<Box<dyn GraphicsPack>, W, R>
{
    /// Keep the returned pack for reuse without reloading its resources.
    pub fn install(&mut self, pack: impl GraphicsPack + 'static) -> Option<Box<dyn GraphicsPack>> {
        self.replace_graphics(Box::new(pack))
    }
}

impl<'a, G: GraphicsPack> VisualReplay<'a, G> {
    pub fn new(loaded: &'a mut LoadedReplay, end: PlaybackEnd, graphics: G) -> Self {
        Self::from_player(ReplayPlayer::new(loaded, end), Some(graphics))
    }
}
impl<G: GraphicsPack> OwnedVisual<G> {
    pub fn open_unrendered(loaded: LoadedReplay, end: PlaybackEnd) -> Self {
        Self::from_player(ow_playback::PlaybackSession::new(loaded, end), None)
    }
    pub fn open(loaded: LoadedReplay, end: PlaybackEnd, graphics: G) -> Self {
        Self::from_player(
            ow_playback::PlaybackSession::new(loaded, end),
            Some(graphics),
        )
    }
}
impl<
    G: GraphicsPack,
    W: std::ops::DerefMut<Target = RoundWorld>,
    R: std::ops::Deref<Target = ow_formats::Replay>,
> Presentation<G, W, R>
{
    fn from_player(mut player: ow_playback::Player<W, R>, mut graphics: Option<G>) -> Self {
        player.enable_checksum_warnings();
        let initial = player.checkpoint().expect("new playback");
        let camera = Camera::new(initial.world());
        if let Some(graphics) = &mut graphics {
            graphics.reset();
        }
        Self {
            player,
            live: None,
            transport: Default::default(),
            timeline: timeline::Timeline::new(initial.world()),
            seek_history: seek::History::new(initial.world()),
            camera_history_exact: true,
            display_history: DisplayHistory::new(
                initial.world().state().round_initialization.game_logic_seed,
                initial.world().frame().0,
            ),
            chat_ui: chat::ChatUi::new(&initial.world().state().round_initialization.teams),
            initial,
            camera,
            camera_controls: CameraControls::default(),
            previous: None,
            ui_ms: 0,
            graphics,
            language: None,
            hud_percent: 0,
            hud_bindings: None,
            #[cfg(feature = "sound")]
            audio: None,
            events: Vec::new(),
            effects: Vec::new(),
            chat: chat::ChatHistory::default(),
            chat_overlay_visible: false,
            chat_locked: false,
            chat_rows: [0; 2],
            worm_info: WormInfo::Full,
            worm_info_opaque: true,
            team_status_autohide: false,
            display: Default::default(),
            stock_alliance: None,
            stock_tabs: Vec::new(),
            extra_info: true,
            inventory: None,
            inventory_pinned: false,
            inventory_pointer: None,
            pixels: Vec::new(),
            image_size: (0, 0),
            position: 0,
            ended: false,
            replay_fade_start: None,
            outcome: None,
            round_announcements: Vec::new(),
            failed: None,
        }
    }

    pub fn resolve_original_art(
        &self,
        source: &dyn ow_themes::PackSource,
        art: &ow_setup::LandscapeArtwork,
    ) -> (ow_themes::LandscapeStyle, Option<String>) {
        let mut style = legacy_style(art);
        let mut missing_foreground = None;
        if needs_original_foreground(self.initial.world(), art) {
            match ow_setup::indexed_stock_artwork(
                self.player.recording(),
                self.initial.world(),
                |directory| source.read(&format!("{directory}/Level.dir")),
            ) {
                Ok(foreground) => {
                    style.palette = foreground.palette;
                    style.level = foreground.level;
                    style.foreground = Some(ow_themes::PaintedForeground {
                        initial: foreground.initial,
                        material: foreground.material,
                    });
                }
                Err(error) => missing_foreground = Some(error.to_string()),
            }
        }
        (style, missing_foreground)
    }

    pub fn set_hud_bindings(&mut self, bindings: ow_scene::HudBindings) {
        self.hud_bindings = Some(bindings);
    }

    pub fn set_language(&mut self, language: Arc<Language>) {
        self.language = Some(language);
    }

    pub fn graphics_name(&self) -> Option<&str> {
        self.graphics.as_ref().map(GraphicsPack::name)
    }
    pub fn clear_graphics(&mut self) {
        self.graphics = None;
        self.previous = None;
        self.pixels.clear();
        self.image_size = (0, 0);
    }
    pub fn set_viewing_alliance(&mut self, alliance: Option<u8>) {
        self.display.alliance = alliance;
        self.stock_alliance = None;
        self.stock_tabs.clear();
    }
    pub fn set_round_clock(&mut self, enabled: bool) {
        self.display.round_clock = enabled;
    }
    pub fn detail(&self) -> u8 {
        self.display.detail
    }
    pub fn set_detail(&mut self, level: u8) {
        self.display.detail = level.min(5);
        self.set_background(level > 0);
    }
    pub fn set_background(&mut self, enabled: bool) {
        if let Some(graphics) = &mut self.graphics {
            graphics.set_background(enabled);
        }
    }

    /// Attach, replace or detach a listener without rebuilding the match.
    #[cfg(feature = "sound")]
    pub fn replace_audio(
        &mut self,
        audio: Option<ow_audio::MatchAudio>,
    ) -> Option<ow_audio::MatchAudio> {
        std::mem::replace(&mut self.audio, audio)
    }

    #[cfg(feature = "sound")]
    pub fn audio_mut(&mut self) -> Option<&mut ow_audio::MatchAudio> {
        self.audio.as_mut()
    }

    pub fn recording(&self) -> &ow_formats::Replay {
        self.player.recording()
    }

    pub fn world(&self) -> &RoundWorld {
        live::displayed(&self.live, self.player.world())
    }
    pub fn checks(&self) -> &ChecksumVerifier {
        self.player.checks()
    }
    pub fn stats(&self) -> CheckStats {
        self.player.stats()
    }
    pub fn timeline(&self) -> &timeline::Timeline {
        &self.timeline
    }

    pub fn position(&self) -> usize {
        self.position
    }
    pub fn ended(&self) -> bool {
        self.ended
    }
    pub fn outcome(&self) -> Option<ow_types::MatchOutcome> {
        self.outcome
    }
    /// Result announcements accepted so far, in the round manager's order.
    pub fn round_announcements(&self) -> &[RoundAnnouncement] {
        &self.round_announcements
    }
    pub fn clear_motion(&mut self) {
        self.previous = None;
    }

    /// Windowed clients opt into adaptive scale. Exact frame exports retain
    /// the native pixel grid unless explicitly resized through this method.
    pub fn adapt_view(&mut self, width: usize, height: usize) {
        if width == 0 || height == 0 {
            return;
        }
        let old = self.camera.view;
        if (width, height) != (old.width, old.height) {
            self.clear_motion();
            let projection = self.camera.follow_projection();
            self.camera.adapt(width, height);
            self.camera_history_exact &=
                self.position == 0 || projection == self.camera.follow_projection();
        }
    }

    pub fn set_hud_percent(&mut self, percent: u16) {
        self.hud_percent = percent;
    }

    pub fn viewport(&self) -> Viewport {
        Viewport {
            hud_percent: self.hud_percent,
            ..self.camera.view
        }
    }
    pub fn center_worm(&mut self) {
        self.camera
            .center_worm(live::displayed(&self.live, self.player.world()));
        self.camera_history_exact = false;
    }

    pub fn camera_input(&mut self, input: CameraInput, dx: i32, dy: i32) {
        let resume = input.home && !input.dragging && (!self.camera.home || self.camera.manual);
        self.camera.manual = input.manual();
        self.camera.home = input.home;
        if resume {
            self.camera
                .center_locked(live::displayed(&self.live, self.player.world()));
        }
        if self.camera.pan(input, dx, dy) || self.camera.manual || input.home {
            self.camera_history_exact = false;
        }
    }

    pub fn pointer_locked(&self) -> bool {
        self.camera_controls.captured()
    }

    pub fn set_pointer_locked(&mut self, locked: bool) {
        if self.pointer_locked() != locked {
            self.camera_controls.set_captured(locked);
            self.inventory_pointer = None;
            self.release_game_keys();
            self.camera_input(self.camera_controls.input(), 0, 0);
        }
    }

    pub fn release_camera_input(&mut self) {
        self.camera_controls.release();
        self.camera_input(self.camera_controls.input(), 0, 0);
    }

    pub fn camera_motion(&mut self, dx: i32, dy: i32, factor: i32) {
        self.camera_controls.motion(dx, dy, factor);
    }

    /// Flush before button transitions so movement and clicks retain their order.
    pub fn flush_camera_motion(&mut self) {
        let input = self.camera_controls.input();
        let (dx, dy) = self.camera_controls.take_motion();
        if self.pointer_locked() && (dx, dy) != (0, 0) {
            if let Some((x, y)) = self.locked_inventory_cursor() {
                self.inventory_pointer =
                    Some(self.limit_inventory_cursor((x.saturating_add(dx), y.saturating_add(dy))));
            } else if !self.weapon_panel_active() {
                let zoom = self.viewport().zoom_256;
                let (x, y) = self.camera_controls.aim_delta(dx, dy, zoom);
                if !input.dragging && self.game_motion(x, y, false) {
                    self.camera_input(input, 0, 0);
                    return;
                }
                self.camera_controls.reset_aim();
                self.camera_input(input, dx, dy);
                return;
            }
        }
        self.camera_input(input, 0, 0);
    }

    pub fn camera_pan_button(&mut self, pressed: bool) {
        self.flush_camera_motion();
        self.camera_controls.pan_button(pressed);
        self.camera_input(self.camera_controls.input(), 0, 0);
    }

    pub fn camera_home(&mut self, pressed: bool, latch: bool) {
        self.camera_controls.home(pressed, latch);
        let input = self.camera_controls.input();
        if pressed && !input.dragging {
            self.center_worm();
            self.home_cursor();
        }
        self.camera_input(input, 0, 0);
    }

    pub fn camera_follow(&mut self, drag_only: bool, keep: bool) {
        self.camera_controls.toggle_scroll(drag_only, keep);
        self.camera_input(self.camera_controls.input(), 0, 0);
    }

    pub fn ease_camera(&mut self, elapsed: std::time::Duration) -> bool {
        let turn = (self.playing_locally() && !self.reviewing_shot())
            .then(|| self.world().state().turn.current_turn_index);
        let before = self.inventory_pointer;
        let changed = self.camera_controls.observe_turn(turn);
        if self.camera_controls.advance(elapsed) && self.pointer_locked() {
            self.flush_camera_motion();
        } else if changed {
            self.camera_input(self.camera_controls.input(), 0, 0);
        }
        self.camera.slew(elapsed, self.clock().playback_paused())
            || before != self.inventory_pointer
    }

    pub fn zoom(&mut self, zoom_direction: i32, screen_anchor: (i32, i32)) {
        self.previous = None;
        self.camera_controls.reset_aim();
        self.camera.zoom(zoom_direction, screen_anchor);
        self.camera_history_exact = self.position == 0;
    }
    /// Stable host storage format. Excludes transient camera and match state.
    pub fn view_preferences(&self) -> [i32; 13] {
        let (n, d) = self.clock().rate();
        [
            self.camera.view.hud as i32,
            match self.worm_info {
                WormInfo::Full => 0,
                WormInfo::HealthAndName => 1,
                WormInfo::Health => 2,
                WormInfo::Hidden => 3,
            },
            self.worm_info_opaque as i32,
            self.team_status_autohide as i32,
            self.extra_info as i32,
            self.inventory.map_or(-1, i32::from),
            self.inventory_pinned as i32,
            self.chat_overlay_visible as i32,
            self.chat_locked as i32,
            self.chat_rows[0],
            self.chat_rows[1],
            n as i32,
            d as i32,
        ]
    }

    pub fn restore_view_preferences(&mut self, values: &[i32]) {
        let Ok(v) = <[i32; 13]>::try_from(values) else {
            return;
        };
        let mode = match v[1] {
            0 => WormInfo::Full,
            1 => WormInfo::HealthAndName,
            2 => WormInfo::Health,
            3 => WormInfo::Hidden,
            _ => return,
        };
        self.camera.view.hud = v[0] == 1;
        self.worm_info = mode;
        self.worm_info_opaque = v[2] == 1;
        self.team_status_autohide = v[3] == 1;
        self.extra_info = v[4] == 1;
        self.set_inventory_visible(match v[5] {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        });
        self.inventory_pinned = v[6] == 1;
        self.set_chat_visible(v[7] == 1);
        self.lock_chat(v[8] == 1);
        self.chat_rows = [v[9].clamp(-6, 24), v[10].clamp(-6, 24)];
        self.clock_mut().restore_rate((v[11] as u32, v[12] as u32));
    }

    pub fn toggle_hud(&mut self) {
        self.camera.view.hud ^= true;
    }
    pub fn toggle_chat(&mut self) {
        self.set_chat_visible(!self.chat_overlay_visible);
    }

    pub fn set_chat_visible(&mut self, visible: bool) {
        self.chat_overlay_visible = visible;
        if !visible {
            self.chat_locked = false;
            self.chat_ui.cancel();
        }
    }

    pub fn lock_chat(&mut self, locked: bool) {
        self.chat_locked = locked;
        if locked {
            self.chat_overlay_visible = true;
        }
    }

    pub fn hud_feedback(&self) -> ow_themes::HudFeedback {
        if self.ended && self.live.is_none() {
            return ow_themes::HudFeedback {
                repaint: self.graphics.is_some() && self.replay_fade_start.is_some(),
                ..Default::default()
            };
        }
        if self.failed.is_some() || !self.camera.view.hud {
            return Default::default();
        }
        self.graphics
            .as_ref()
            .map_or_else(Default::default, GraphicsPack::hud_feedback)
    }

    pub fn hud_size(&self) -> (usize, usize) {
        let mut view = self.viewport();
        if let Some(scale) = window_scale(view) {
            view.width /= scale;
            view.height /= scale;
            view.zoom_256 = 256;
        }
        self.graphics
            .as_ref()
            .map_or((view.width, view.height), |graphics| {
                graphics.hud_size(view)
            })
    }

    /// Physical client coordinates. Reproject at draw time after resize or zoom.
    pub fn set_inventory_pointer(&mut self, pointer: Option<(i32, i32)>) {
        self.inventory_pointer = pointer;
    }

    fn hud_point(&self, (x, y): (i32, i32)) -> (i32, i32) {
        let view = self.viewport();
        let (w, h) = self.hud_size();
        let scale =
            |p: i32, dst: usize, src: usize| (i64::from(p) * dst as i64 / src.max(1) as i64) as i32;
        (scale(x, w, view.width), scale(y, h, view.height))
    }

    fn chat_units(&self) -> i32 {
        self.hud_size().1.clamp(1, i32::MAX as usize) as i32
    }

    pub fn resize_chat(&mut self, row_delta: i32) {
        if self.chat_overlay_visible {
            let max = ((self.chat_units() - 150) / 16).clamp(0, 24);
            let rows = &mut self.chat_rows[usize::from(self.chat_locked)];
            *rows = (*rows).min(max).saturating_add(row_delta).clamp(-6, max);
        }
    }

    pub fn chat_height(&self, height: i32) -> Option<i32> {
        (self.chat_overlay_visible && self.camera.view.hud)
            .then(|| self.visible_chat_height(height))
    }

    /// Chat currently covering the game view, including its closing animation.
    pub fn visible_chat_height(&self, height: i32) -> i32 {
        let progress = self
            .hud_feedback()
            .chat_progress
            .unwrap_or(if self.chat_overlay_visible {
                u16::MAX
            } else {
                0
            });
        if !self.camera.view.hud || progress == 0 {
            return 0;
        }
        let units = self.chat_units();
        let edge = ow_themes::chat_height(units, self.chat_rows[usize::from(self.chat_locked)]);
        let visible = edge - (edge * i32::from(u16::MAX - progress) / 65535);
        (i64::from(visible) * i64::from(height) / i64::from(units)) as i32
    }

    pub fn drag_chat(&mut self, y: i32, height: i32) {
        if height > 0
            && self
                .hud_feedback()
                .chat_progress
                .is_none_or(|p| p == u16::MAX)
            && let Some(current) = self.chat_height(height)
        {
            let dy = i64::from(y.clamp(0, height) - current) * i64::from(self.chat_units());
            let step = i64::from(height) * 16;
            self.resize_chat(((dy + dy.signum() * step / 2) / step) as i32);
        }
    }

    pub fn set_connection(&mut self, slot: usize, status: Option<ow_scene::ConnectionStatus>) {
        self.chat_ui.set_connection(slot, status);
    }
    pub fn chat_ui(&mut self) -> Option<&mut chat::ChatUi> {
        (self.chat_overlay_visible && self.camera.view.hud).then_some(&mut self.chat_ui)
    }

    pub fn cycle_worm_info(&mut self) {
        self.worm_info = match self.worm_info {
            WormInfo::Full => WormInfo::HealthAndName,
            WormInfo::HealthAndName => WormInfo::Health,
            WormInfo::Health => WormInfo::Hidden,
            WormInfo::Hidden => WormInfo::Full,
        };
    }

    pub fn toggle_worm_info_opacity(&mut self) {
        self.worm_info_opaque = !self.worm_info_opaque;
    }

    pub fn toggle_team_status_autohide(&mut self) {
        self.team_status_autohide = !self.team_status_autohide;
    }

    pub fn toggle_extra_info(&mut self) {
        if !self.playing_locally() {
            self.extra_info = !self.extra_info;
        }
    }

    pub fn set_worm_info(&mut self, mode: WormInfo) {
        self.worm_info = mode;
    }

    pub fn set_inventory_visible(&mut self, visible: Option<bool>) {
        if self.inventory != visible {
            self.inventory_pointer = None;
        }
        if visible != Some(true) {
            self.stock_alliance = None;
        }
        self.inventory = visible;
    }

    pub fn toggle_inventory(&mut self) {
        self.set_inventory_visible(Some(!self.inventory_requested()));
    }

    /// Keep drawing the panel without keeping its input mode active.
    pub fn toggle_inventory_pin(&mut self) {
        self.inventory_pinned = !self.inventory_pinned;
        self.set_inventory_visible(Some(false));
    }

    fn inventory_visible(&self) -> bool {
        self.inventory_pinned || (self.inventory_requested() && !self.reviewing_shot())
    }

    fn inventory_requested(&self) -> bool {
        self.inventory.unwrap_or_else(|| {
            self.graphics
                .as_ref()
                .is_some_and(GraphicsPack::show_inventory_by_default)
        })
    }

    /// The same visibility rules apply before exporting poses to an external pack.
    pub fn visible_scene(&self) -> Scene<'_> {
        let mut scene = Scene::from_world(self.world());
        self.display_history.prepare(&mut scene);
        scene.hud_bindings = self.hud_bindings.as_ref();
        if let Some(language) = &self.language {
            scene.set_language(language);
        }
        scene.worm_info = self.worm_info;
        scene.worm_info_opaque = self.worm_info_opaque;
        scene.team_status_autohide = self.team_status_autohide;
        scene.apply_display(self.world(), self.display_options());
        scene.hud.chat_age = self.chat.age(self.position, None);
        if self.chat_overlay_visible {
            scene.chat_overlay_visible = true;
            scene.chat_rows_adjustment = self.chat_rows[usize::from(self.chat_locked)];
            self.chat_ui.populate(&mut scene, &self.chat);
        }
        scene
    }

    fn display_options(&self) -> ow_scene::DisplayOptions {
        ow_scene::DisplayOptions {
            mode: self.display_mode(),
            review_exit: self.live.as_ref().and_then(|g| g.review_exit),
            extra: self.extra_info,
            ..self.display
        }
    }

    /// Trial draw without changing the active renderer, camera or simulation.
    pub fn preview_graphics(&self, pack: &mut dyn GraphicsPack) -> Result<(), &'static str> {
        let mut view = self.viewport();
        view.width = view.width.clamp(1, 1920);
        view.height = view.height.clamp(1, 1080);
        let scene = self.visible_scene();
        let mut canvas = ow_themes::Canvas::default();
        pack.record(&scene, view, &mut canvas);
        pack.reset();
        if canvas.commands().is_empty() {
            return Err("Empty graphics preview");
        }
        Ok(())
    }

    pub fn replace_graphics(&mut self, mut pack: G) -> Option<G> {
        self.previous = None;
        pack.reset();
        self.graphics.replace(pack)
    }

    /// Monotonic milliseconds supplied by the host. Export draws use recording time.
    pub fn set_ui_time(&mut self, millis: u64) {
        self.ui_ms = millis;
        self.chat.ui_ms = millis;
        self.chat_ui.now_ms = millis;
    }

    pub fn step(&mut self) -> Result<ReplayAdvanceResult, PlaybackError> {
        self.previous = None;
        self.advance()
    }

    /// Save presentation data for the final tick of a repaint batch only.
    /// No prediction or extra replay command is needed to draw between ticks.
    pub fn step_for_display(&mut self) -> Result<ReplayAdvanceResult, PlaybackError> {
        if self.can_interpolate() {
            let world = live::displayed(&self.live, self.player.world());
            if let Some((sample, view)) = &mut self.previous {
                sample.refresh_world(world);
                *view = self.camera.view;
            } else {
                self.previous = Some((MotionSample::capture_world(world), self.camera.view));
            }
            if let Some((sample, _)) = &mut self.previous {
                self.display_history.prepare_previous(sample);
            }
        } else {
            self.previous = None;
        }
        self.advance()
    }

    pub fn can_interpolate(&self) -> bool {
        self.graphics
            .as_ref()
            .is_some_and(GraphicsPack::interpolates)
    }

    fn advance(&mut self) -> Result<ReplayAdvanceResult, PlaybackError> {
        self.events.clear();
        let local_turn = self
            .playing_locally()
            .then(|| self.world().state().turn.current_turn_index);
        let chat_ui = &self.chat_ui;
        let result = if let Some(game) = &mut self.live {
            game.step(
                &mut self.events,
                &self.camera,
                &self.effects,
                &self.display_history,
                self.outcome,
            )
        } else {
            let result =
                self.player
                    .next_observed(&mut self.events, |accepted_commands, replay, timed| {
                        self.chat.observe_replay_message(
                            accepted_commands,
                            replay,
                            chat_ui,
                            self.position + usize::from(timed),
                        );
                    });
            let step = self.position
                + usize::from(!matches!(result, Ok(ReplayAdvanceResult::PlaybackEnded)));
            for warning in self.player.take_checksum_warnings() {
                self.chat.checksum_warning(warning, step);
            }
            result
        };
        let result = match result {
            Ok(ReplayAdvanceResult::PlaybackEnded) => {
                if !self.ended && self.live.is_none() {
                    self.replay_fade_start = Some(self.ui_ms);
                }
                self.ended = true;
                return Ok(ReplayAdvanceResult::PlaybackEnded);
            }
            Err(error) => {
                self.failed = Some(error);
                return Err(error);
            }
            Ok(other) => other,
        };
        if let ReplayAdvanceResult::FrameAdvanced(step) = result {
            self.outcome = step.outcome;
        }
        if local_turn.is_some_and(|turn| self.world().state().turn.current_turn_index != turn) {
            self.set_inventory_visible(Some(false));
        }
        self.round_announcements
            .extend(self.events.iter().filter_map(|event| match event {
                GameEvent::RoundAnnouncement(announcement) => Some(*announcement),
                _ => None,
            }));
        if self.live.is_none() {
            self.position = self.player.location().position.0;
            self.timeline.observe(self.position, self.player.world());
        }
        if result == ReplayAdvanceResult::RecordedTail {
            self.previous = None;
            self.remember_position();
            return Ok(result);
        }
        let world = live::displayed(&self.live, self.player.world());
        self.camera.tick(world, &self.events);
        #[cfg(feature = "sound")]
        if self.target().is_none()
            && let Some(audio) = &mut self.audio
        {
            let view = self.camera.view;
            let (x, y) = view.center;
            audio.step(
                world,
                &self.events,
                ow_audio::Listener {
                    center: (
                        ow_types::Fix16::from_pixels(x),
                        ow_types::Fix16::from_pixels(y),
                    ),
                    width: (view.width as i64 * 256 / i64::from(view.zoom_256.max(1)))
                        .clamp(1, 32767) as i32,
                    ..Default::default()
                },
            );
        }
        let frame = world.frame().0;
        self.effects.retain(|fx| {
            frame.wrapping_sub(fx.frame)
                < match fx.kind {
                    ow_scene::EffectKind::Ember => 142,
                    ow_scene::EffectKind::Smoke if fx.puff_count.is_some() => 126,
                    ow_scene::EffectKind::Debris if fx.chip.is_some() => 100,
                    ow_scene::EffectKind::Smoke => 67,
                    ow_scene::EffectKind::Trail => 75,
                    _ => 55,
                }
        });
        let first = self.effects.len();
        self.effects.extend(
            self.events
                .iter()
                .filter_map(|event| VisualEffect::from_event(event, frame)),
        );
        self.display_history.update(world, &self.effects[first..]);
        self.finish_shot_replay();
        if self.live.is_none() {
            self.remember_position();
        }
        Ok(result)
    }

    pub fn restart(&mut self) {
        self.return_to_replay();
        self.cancel_seek();
        self.previous = None;
        #[cfg(feature = "sound")]
        if let Some(audio) = &mut self.audio {
            audio.reset()
        }
        self.player
            .restore(&self.initial)
            .expect("opening checkpoint");
        self.events.clear();
        self.effects.clear();
        self.display_history = DisplayHistory::new(
            self.initial
                .world()
                .state()
                .round_initialization
                .game_logic_seed,
            self.initial.world().frame().0,
        );
        self.chat = chat::ChatHistory::default();
        self.chat.ui_ms = self.ui_ms;
        if let Some(graphics) = &mut self.graphics {
            graphics.reset();
        }
        self.position = 0;
        self.ended = false;
        self.outcome = None;
        self.round_announcements.clear();
        self.failed = None;
        let camera = self.opening_camera();
        self.camera_history_exact = self.camera.restore_seek(self.player.world(), Some(&camera));
    }

    /// A step beyond EOF leaves the last finished scene visible.
    pub fn seek_replay_frame(&mut self, step: usize) -> Result<(), PlaybackError> {
        self.request_seek(step);
        loop {
            match self.update(std::time::Duration::ZERO, 1000, false, |_| true) {
                Progress::Seeking(_) => continue,
                Progress::Failed(error) => return Err(error),
                _ => return Ok(()),
            }
        }
    }

    /// Align the wall-clock notification after an interactive seek.
    pub fn align_chat_notification(&mut self) {
        self.chat.align_notification(self.position);
    }
}

fn window_scale(view: Viewport) -> Option<usize> {
    if view.hud_percent != 0 {
        return None;
    }
    let scale = (view.width / 1280).min(view.height / 720).clamp(1, 3);
    (scale > 1
        && view.zoom_256 == 256 * scale as i32
        && view.width.is_multiple_of(scale)
        && view.height.is_multiple_of(scale))
    .then_some(scale)
}
