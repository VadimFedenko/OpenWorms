// SPDX-License-Identifier: 0BSD
use super::{
    bindings::{Bindings, Chord, Command},
    controls::{self, Action, ReplayControlOverlay, ReplayVersionBadge, TOOLBAR_HEIGHT_PX},
    platform::{self, Event, Window},
    sound::{self, PlaybackSound},
};
use openworms_desktop::config::{
    AppSettings, Assets, Capture, Display, GameFolder, MAX_FPS, WormLabels,
};
use openworms_desktop::overlay::{DataOverlay, has_graphics_at};
use ow_playback::PlaybackEnd;
use ow_scene::{Language, WormInfo};
use ow_setup::{LandscapeArtwork, LoadedReplay};
use ow_themes::{GraphicsPack, IndexedScene, external::GraphicsKind};
use ow_viewer::{
    OwnedViewer, Progress, ReplayIndexUpdate, SpeedShortcut, needs_original_foreground,
};
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const END: PlaybackEnd = PlaybackEnd::StopAtStreamEnd;
struct ViewerPresentation {
    packs: Arc<Vec<openworms_desktop::style::Entry>>,
    overlay: DataOverlay,
    art: LandscapeArtwork,
    background: Option<bool>,
}

type Pack = Box<dyn GraphicsPack>;
type PackLoad = (Pack, bool);

impl ViewerPresentation {
    fn load(
        &self,
        choice: &openworms_desktop::style::Entry,
        language: &Language,
        playback: &OwnedViewer,
    ) -> Result<PackLoad> {
        let recipe = openworms_desktop::style::load(&choice.path)?;
        if recipe.id != choice.id {
            return Err(language
                .message(
                    "notice.graphics_pack_id_changed",
                    &[("old", &choice.id), ("new", &recipe.id)],
                )
                .into());
        }
        self.prepare(recipe, language, playback)
    }

    fn prepare(
        &self,
        recipe: ow_themes::external::GraphicsRecipe,
        language: &Language,
        playback: &OwnedViewer,
    ) -> Result<PackLoad> {
        let indexed = match recipe.kind {
            GraphicsKind::Mask(recipe) => {
                let mut pack = (*recipe).prepare();
                let background = self.background.unwrap_or_else(|| pack.background());
                pack.set_background(background);
                return Ok((Box::new(pack), background));
            }
            GraphicsKind::Indexed(recipe) => *recipe,
        };
        let root = self.overlay.base().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                language.text("notice.legacy_source_missing"),
            )
        })?;
        if !has_graphics_at(root) {
            return Err(language
                .message(
                    "notice.legacy_source_invalid",
                    &[("path", &root.to_string_lossy())],
                )
                .into());
        }
        let (style, notice) = playback.resolve_original_art(&self.overlay, &self.art);
        if let Some(notice) = notice {
            return Err(language
                .message("notice.legacy_terrain_unavailable", &[("error", &notice)])
                .into());
        }
        let pack = IndexedScene::from_recipe(&self.overlay, &style, indexed)?;
        let background = self.background.unwrap_or(false);
        Ok((Box::new(pack.with_background(background)), background))
    }
}

fn write_capture(directory: &Path, prefix: &str, bytes: &[u8]) -> io::Result<()> {
    fs::create_dir_all(directory)?;
    for number in 1.. {
        let path = directory.join(format!("{prefix}{number:04}.png"));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
        {
            Ok(mut output) => return output.write_all(bytes),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    unreachable!()
}

#[derive(Clone, Copy)]
enum CameraDrag {
    Chat(i32),
    Pan(i32, i32, u16),
    Scrub,
    Volume,
}

impl CameraDrag {
    fn panning(self) -> bool {
        matches!(self, Self::Pan(..))
    }
}

#[derive(Default)]
struct CameraKeys {
    home_key: Option<u16>,
    latched: bool,
    scroll: bool,
    drag_only: bool,
    keep_scroll: bool,
    local_turn: Option<i32>,
}

impl CameraKeys {
    fn toggle_scroll(&mut self, drag_only: bool, keep: bool) {
        self.scroll = !self.scroll;
        self.drag_only = self.scroll && drag_only;
        self.keep_scroll = self.scroll && keep;
    }

    fn observe_turn(&mut self, turn: Option<i32>) {
        if let (Some(old), Some(new)) = (self.local_turn, turn)
            && old != new
            && !self.keep_scroll
        {
            self.scroll = false;
            self.drag_only = false;
        }
        self.local_turn = turn;
    }

    fn press_home(&mut self, key: u16, latch: bool) {
        self.home_key = Some(key);
        self.latched = latch;
    }
    fn release(&mut self, key: u16) {
        if self.home_key == Some(key) {
            self.home_key = None;
        }
    }
    fn input(&self, dragging: bool) -> ow_viewer::CameraInput {
        ow_viewer::CameraInput {
            dragging,
            home: self.latched || self.home_key.is_some(),
            scroll_lock: self.scroll,
            drag_only: self.drag_only,
        }
    }
}

fn panel_rect([l, t, r, b]: [i32; 4], logical: (usize, usize), size: (i32, i32)) -> [i32; 4] {
    // Inverse of floor(physical * logical / client) used by HUD hit testing.
    let edge = |value: i32, src: usize, dst: i32| {
        let src = src.max(1) as i64;
        ((i64::from(value).clamp(0, src) * i64::from(dst) + src - 1) / src) as i32
    };
    [
        edge(l, logical.0, size.0),
        edge(t, logical.1, size.1),
        edge(r, logical.0, size.0),
        edge(b, logical.1, size.1),
    ]
}

struct Session {
    assets: Assets,
    replay_folder: Option<PathBuf>,
    chosen_graphics: Option<String>,
    playback: OwnedViewer,
    programs: program::Programs,
    bindings: Arc<Bindings>,
    language: Arc<Language>,
    version_badge: ReplayVersionBadge,
    sound: Option<PlaybackSound>,
    presentation: ViewerPresentation,
    active_graphics_pack_index: Option<usize>,
    background_visible: bool,
    graphics_cursor: Option<usize>,
    fps: u32,
    interpolation_enabled: bool,
    seek_step: usize,
    capture: Capture,
    timeline_steps: usize,
    timeline_exact: bool,
    replay_index: Option<ow_viewer::IndexUpdates<ReplayIndexUpdate>>,
    saved_until: Option<Instant>,
    held_keys: Vec<(u16, ow_viewer::GameKey)>,
    drag: Option<CameraDrag>,
    camera_keys: CameraKeys,
    free_camera: bool,
    motion: (i32, i32),
    aim_remainder: (i32, i32),
    mouse: (i32, i32),
    menu: menu::GameMenu,
    popup: Option<controls::Popup>,
    help: bool,
    help_scroll: usize,
    screen_redraw_pending: bool,
    viewer_notice: String,
    ui_origin: Instant,
    last: Instant,
}

fn report_save(result: io::Result<()>, window: &Window, language: &Language) {
    if let Err(error) = result {
        platform::alert(
            window.handle,
            &language.message(
                "notice.preference_not_saved",
                &[("error", &error.to_string())],
            ),
            language,
        );
    }
}

impl Session {
    fn remember_graphics(&mut self, choice: String, window: &Window) {
        report_save(self.assets.save_graphics(&choice), window, &self.language);
        self.chosen_graphics = Some(choice);
    }

    fn start_graphics(&mut self, preferred: &str) {
        if preferred.is_empty() {
            if !self.presentation.packs.is_empty() {
                self.viewer_notice = self.language.text("notice.choose_graphics").into();
            }
            return;
        }
        let index = self
            .presentation
            .packs
            .iter()
            .position(|p| p.id == preferred);
        let index = if index.is_none() && Path::new(preferred).components().count() > 1 {
            // Startup only reads declarative manifests. A saved path never grants execution.
            let path = self.assets.root().join(preferred);
            match openworms_desktop::style::entry(&path) {
                Ok(entry) => {
                    let packs = Arc::make_mut(&mut self.presentation.packs);
                    if let Some(i) = packs.iter().position(|p| p.id == entry.id) {
                        packs[i] = entry;
                        Some(i)
                    } else {
                        packs.push(entry);
                        Some(packs.len() - 1)
                    }
                }
                Err(error) => {
                    self.viewer_notice = self.language.message(
                        "notice.graphics_load_failed",
                        &[
                            ("path", &path.to_string_lossy()),
                            ("error", &error.to_string()),
                        ],
                    );
                    return;
                }
            }
        } else {
            index
        };
        let reason = match index {
            Some(index) => match self.select_graphics(index, false) {
                None => return,
                Some(reason) => reason,
            },
            None if self.presentation.packs.is_empty() => return,
            None => self
                .language
                .message("cli.unknown_graphics", &[("id", preferred)]),
        };
        if (preferred == "legacy" || index.is_none())
            && let Some(alternate) = self
                .presentation
                .packs
                .iter()
                .position(|p| p.id == "minimal")
        {
            if let Some(also_failed) = self.select_graphics(alternate, false) {
                self.viewer_notice = format!("{reason}\n{also_failed}");
            } else {
                let packs = &self.presentation.packs;
                self.viewer_notice = self.language.message(
                    "notice.graphics_unavailable",
                    &[
                        ("requested", index.map_or(preferred, |i| &packs[i].name)),
                        ("active", &packs[alternate].name),
                    ],
                );
            }
        } else {
            self.viewer_notice = reason;
        }
    }

    fn select_graphics(&mut self, index: usize, reload: bool) -> Option<String> {
        self.graphics_cursor = Some(index);
        let already_selected = Some(index) == self.active_graphics_pack_index;
        let already_selected = already_selected && !self.programs.overrides();
        if !reload && already_selected {
            return None;
        }
        let Some(entry) = self.presentation.packs.get(index) else {
            return Some(self.language.text("notice.no_graphics").into());
        };
        let loaded = self
            .presentation
            .load(entry, &self.language, &self.playback)
            .and_then(|(mut pack, background)| {
                self.playback.preview_graphics(&mut *pack)?;
                Ok((pack, background))
            });
        match loaded {
            Ok((pack, background)) => {
                self.programs.clear();
                self.playback.replace_graphics(pack);
                self.active_graphics_pack_index = Some(index);
                self.background_visible = background;
                let level = if background {
                    self.playback.detail().max(1)
                } else {
                    0
                };
                self.playback.set_detail(level);
                self.viewer_notice.clear();
                self.screen_redraw_pending = true;
                None
            }
            Err(error) => Some(self.language.message(
                "notice.graphics_load_failed",
                &[
                    ("path", &entry.path.to_string_lossy()),
                    ("error", &error.to_string()),
                ],
            )),
        }
    }

    fn request_graphics(&mut self, index: usize, window: &Window, reload: bool) {
        self.programs.cancel_preview();
        if let Some(message) = self.select_graphics(index, reload) {
            platform::alert(window.handle, &message, &self.language);
        } else if !reload {
            self.remember_graphics(self.presentation.packs[index].id.clone(), window);
        }
        self.last = Instant::now();
    }

    fn switch_graphics(&mut self, window: &Window) {
        let total = self.presentation.packs.len();
        if total == 0 {
            if self.programs.overrides() {
                self.programs.clear();
                self.playback.clear_graphics();
                self.screen_redraw_pending = true;
            }
            return;
        }
        let next = self.graphics_cursor.map_or(0, |i| (i + 1) % total);
        self.request_graphics(next, window, false);
    }

    fn toggle_background(&mut self) {
        let detail = if !self.background_visible {
            5
        } else {
            self.playback.detail().saturating_sub(1)
        };
        self.background_visible = detail != 0;
        self.presentation.background = Some(self.background_visible);
        self.playback.set_detail(detail);
    }

    fn pointer_area(&self, w: i32, h: i32) -> (platform::PointerArea, [i32; 4]) {
        use platform::PointerArea::*;
        if self.free_camera {
            return (Free, [0; 4]);
        }
        let top = h - TOOLBAR_HEIGHT_PX;
        let client = (Client, [0, 0, w, h]);
        if top <= 0 || w <= 0 {
            return (Client, [0; 4]);
        }
        let panel = |area, bounds| {
            let rect = panel_rect(bounds, self.playback.hud_size(), (w, top));
            if rect[0] < rect[2] && rect[1] < rect[3] {
                (area, rect)
            } else {
                client
            }
        };
        if self.menu.open {
            return (Free, [0; 4]);
        }
        if self.help || self.popup.is_some() || matches!(self.drag, Some(CameraDrag::Volume)) {
            return client;
        }
        if self.playback.weapon_panel_active() {
            return self
                .playback
                .hud_feedback()
                .inventory_bounds
                .map_or(client, |b| panel(Inventory, b));
        }
        if self.playback.ended()
            || self.playback.failed().is_some()
            || self.playback.clock().playback_paused()
            || platform::alt_held()
            || self.playback.chat_height(top).is_some()
            || matches!(self.drag, Some(CameraDrag::Scrub | CameraDrag::Chat(_)))
        {
            return client;
        }
        (Map, [0, 0, w, top])
    }

    fn map_point_visible(&self, w: i32, top: i32, (x, y): (i32, i32)) -> bool {
        let chat = self.playback.visible_chat_height(top);
        let map_top = if chat > 0 { chat + 5 } else { 0 };
        (0..w).contains(&x)
            && (map_top..top).contains(&y)
            && !self.playback.weapon_panel_contains(x, y)
    }

    fn free_map_pointer(&self, w: i32, top: i32) -> Option<(i32, i32)> {
        (self.free_camera
            && !self.menu.open
            && !self.help
            && self.popup.is_none()
            && self.drag.is_none()
            && !self.playback.weapon_panel_active()
            && self
                .playback
                .hud_feedback()
                .menu_progress
                .is_none_or(|progress| progress == 0)
            && self.map_point_visible(w, top, self.mouse))
        .then_some(self.mouse)
    }

    fn toggle_free_camera(&mut self, window: &Window) {
        self.free_camera = !self.free_camera;
        self.drag = None;
        self.popup = None;
        self.motion = (0, 0);
        self.aim_remainder = (0, 0);
        if self.free_camera {
            platform::release_pointer();
            self.mouse = window.client_pointer().unwrap_or((-1, -1));
        }
        self.screen_redraw_pending = true;
        report_save(
            self.assets.save_free_camera(self.free_camera),
            window,
            &self.language,
        );
    }

    fn flush_motion(&mut self) {
        let (dx, dy) = std::mem::take(&mut self.motion);
        let input = self
            .camera_keys
            .input(self.drag.is_some_and(CameraDrag::panning));
        if !self.free_camera
            && (dx, dy) != (0, 0)
            && !self.menu.open
            && !self.help
            && !self.playback.weapon_panel_active()
        {
            let zoom = self.playback.viewport().zoom_256;
            let x = dx.saturating_mul(256).saturating_add(self.aim_remainder.0);
            let y = dy.saturating_mul(256).saturating_add(self.aim_remainder.1);
            if !input.dragging && self.playback.game_motion(x / zoom, y / zoom, false) {
                self.aim_remainder = (x % zoom, y % zoom);
            } else {
                self.aim_remainder = (0, 0);
                self.playback.camera_input(input, dx, dy);
                return;
            }
        }
        self.playback.camera_input(input, 0, 0);
    }

    fn play(&mut self, window: &mut Window, root: &Path, assets: &Assets) -> Option<PathBuf> {
        let interval = Duration::from_nanos(if self.fps == 0 {
            0
        } else {
            1_000_000_000 / u64::from(self.fps)
        });
        let mut next = Instant::now();
        let pointer = platform::PointerCapture;
        let mut sample = next;
        loop {
            let (w, h) = window.size();
            let top = h - TOOLBAR_HEIGHT_PX;
            for event in window.events() {
                if let Event::Motion(dx, dy, buttons) = event {
                    if !self.free_camera
                        && pointer.relative()
                        && !self.menu.open
                        && !self.help
                        && !self.playback.weapon_panel_active()
                    {
                        let factor = crate::bindings::cursor_multiplier(&self.bindings, buttons);
                        self.motion.0 = self.motion.0.saturating_add(dx * factor);
                        self.motion.1 = self.motion.1.saturating_add(dy * factor);
                    }
                    continue;
                }
                if matches!(event, Event::Down(..) | Event::Up(..)) {
                    self.flush_motion();
                }
                self.screen_redraw_pending = true;
                if self.programs.has_work()
                    && (matches!(
                        event,
                        Event::Key(_, _)
                            | Event::MouseWheel { .. }
                            | Event::Down(..)
                            | Event::Up(..)
                    ) || (matches!(event, Event::MouseMove(..)) && self.drag.is_some()))
                {
                    self.programs.invalidate();
                }
                match event {
                    Event::CloseViewer => return None,
                    Event::MouseLeave => self.mouse = (-1, -1),
                    Event::Motion(..) => unreachable!(),
                    Event::LostFocus => {
                        self.popup = None;
                        self.menu.save_volume(assets, window, &self.language);
                        self.camera_keys.home_key = None;
                        self.motion = (0, 0);
                        self.aim_remainder = (0, 0);
                        self.mouse = (-1, -1);
                        self.drag = None;
                        if self.playback.playing_locally() {
                            self.held_keys.clear();
                            if !self.playback.clock().playback_paused() {
                                self.toggle();
                            }
                        }
                    }
                    Event::KeyUp(key) => self.release_key(key),
                    Event::Key(chord, false)
                        if self
                            .bindings
                            .resolve(chord, self.playback.playing_locally())
                            .is_some_and(|(action, _)| action == Command::FreeCamera) =>
                    {
                        self.toggle_free_camera(window);
                    }
                    Event::Character(_) if self.menu.open || self.popup.is_some() => {}
                    Event::Key(_, _) if self.popup.is_some() => {
                        self.popup = None;
                    }
                    Event::MouseWheel { delta, .. } if self.popup.is_some() => {
                        if let Some(menu) = &mut self.popup {
                            menu.scroll(delta > 0, top);
                        }
                    }
                    Event::Character(ch) => {
                        let local = self.playback.playing_locally();
                        if !self.help
                            && let Some(chat) = self.playback.chat_ui()
                        {
                            // WM_CHAR follows WM_KEYDOWN. Enter belongs to the worm
                            // until the player starts editing a command with '/'.
                            if local && ch == '\r' && !chat.editing() {
                                continue;
                            }
                            chat.input(ch);
                            if chat.editing() {
                                self.release_keys();
                            }
                        }
                    }
                    Event::Key(_, _)
                        if !self.help && self.playback.chat_ui().is_some_and(|c| c.editing()) => {}

                    Event::Key(chord, false)
                        if !self.help
                            && self
                                .bindings
                                .replay(chord)
                                .is_some_and(|(action, _)| action == Command::Exit) =>
                    {
                        self.toggle_menu();
                    }
                    Event::Open(path)
                        if path.is_dir()
                            || path.extension().is_some_and(|e| {
                                e.eq_ignore_ascii_case("zip") || e.eq_ignore_ascii_case("toml")
                            }) =>
                    {
                        self.programs.start(path, &self.language);
                    }
                    Event::Open(path) => return Some(path),
                    Event::MouseWheel {
                        client_position: (_, y),
                        ..
                    } if y >= top => {}
                    _ if self.menu.open
                        && self
                            .menu
                            .owns_event(&event, top, self.popup.is_some(), self.drag) =>
                    {
                        let quit = self.menu_event(&event, window, w, top);
                        if matches!(event,Event::Up(chord,_,_) if chord.primary_button()) {
                            self.menu.save_volume(assets, window, &self.language);
                        }
                        if quit {
                            return None;
                        }
                    }
                    Event::Key(chord, repeated) => {
                        if let Some(path) = self.input(chord, repeated, window, root) {
                            return Some(path);
                        }
                    }
                    Event::MouseWheel {
                        chord,
                        delta,
                        client_position,
                    } => {
                        if self.help {
                            let max = controls::help_max_scroll(
                                &self.bindings,
                                w,
                                top,
                                self.playback.playing_locally(),
                            );
                            let step = controls::help_visible_rows(w, top).min(3);
                            self.help_scroll = if delta > 0 {
                                self.help_scroll.saturating_sub(step)
                            } else {
                                (self.help_scroll + step).min(max)
                            };
                        } else {
                            match self
                                .bindings
                                .resolve(chord, self.playback.playing_locally())
                                .map(|(action, _)| action)
                            {
                                Some(Command::ZoomIn) => self.playback.zoom(1, client_position),
                                Some(Command::ZoomOut) => self.playback.zoom(-1, client_position),
                                _ => {
                                    if let Some(path) = self.input(chord, false, window, root) {
                                        return Some(path);
                                    }
                                }
                            }
                        }
                    }
                    Event::Down(chord, x, y) => {
                        self.mouse = (x, y);
                        if let Some(popup) = self.popup.take() {
                            if chord.primary_button()
                                && let Some(action) = popup.hit(w, top, x, y).or_else(|| {
                                    controls::toolbar_action_at(
                                        [x, y],
                                        w,
                                        top,
                                        self.playback.playing_locally(),
                                    )
                                    .filter(|&a| {
                                        matches!(
                                            a,
                                            Action::GraphicsPackChoice
                                                | Action::GraphicsMenu
                                                | Action::FreeCamera
                                                | Action::CameraMenu
                                        ) && !popup.opens_with(a)
                                    })
                                })
                                && let Some(path) = self.command(action, window, root)
                            {
                                return Some(path);
                            }
                            continue;
                        }
                        if y < top {
                            if !pointer.relative()
                                && !self.help
                                && (!self.playback.weapon_panel_active() || self.free_camera)
                                && !self.playback.weapon_panel_contains(x, y)
                                && chord.primary_button()
                                && let Some(edge) = self.playback.chat_height(top)
                                && y <= edge + 4
                            {
                                if y >= edge - 5 {
                                    self.drag = Some(CameraDrag::Chat(y - edge));
                                }
                            } else if self.free_camera
                                && !self.help
                                && !self.playback.weapon_panel_contains(x, y)
                                && self.bindings.free_pan(chord)
                            {
                                if self.drag.is_none() && self.map_point_visible(w, top, (x, y)) {
                                    let active_panel = self.playback.weapon_panel_active();
                                    if active_panel {
                                        self.playback.set_inventory_visible(Some(false));
                                    }
                                    self.drag = Some(CameraDrag::Pan(x, y, chord.key()));
                                }
                            } else if self.free_camera
                                && !self.help
                                && chord.primary_button()
                                && !self.playback.weapon_panel_contains(x, y)
                            {
                                if self.playback.weapon_panel_active() {
                                    self.playback.set_inventory_visible(Some(false));
                                } else if self.free_map_pointer(w, top).is_some() {
                                    self.playback.game_pointer(x, y, true);
                                }
                            } else if !self.help
                                && chord.primary_button()
                                && if pointer.relative() {
                                    self.playback.game_motion(0, 0, true)
                                } else {
                                    self.playback.game_pointer(x, y, true)
                                }
                            {
                                // The game consumed this click before camera dragging.
                            } else if !self.help
                                && !self.free_camera
                                && !self.playback.weapon_panel_active()
                                && !self.playback.weapon_panel_contains(x, y)
                                && self.bindings.pan(chord)
                            {
                                self.drag = Some(CameraDrag::Pan(x, y, chord.key()));
                            } else if let Some(path) = self.input(chord, false, window, root) {
                                return Some(path);
                            }
                        } else if !chord.primary_button() {
                            if chord.key()
                                == windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_RBUTTON
                                && !self
                                    .bindings
                                    .resolve(chord, self.playback.playing_locally())
                                    .is_some_and(|(action, _)| action == Command::PinWeaponPanel)
                                && controls::toolbar_action_at(
                                    [x, y],
                                    w,
                                    top,
                                    self.playback.playing_locally(),
                                )
                                .is_some_and(|action| {
                                    matches!(
                                        action,
                                        Action::GraphicsPackChoice | Action::GraphicsMenu
                                    )
                                })
                            {
                                let consumed = self.programs.reload(&self.language);

                                if !consumed && let Some(index) = self.active_graphics_pack_index {
                                    self.request_graphics(index, window, true);
                                }
                            }
                        } else if !self.playback.playing_locally()
                            && self.version_badge.timeline_hit(x, y, w, top)
                        {
                            self.drag = Some(CameraDrag::Scrub);
                        } else if !self.playback.playing_locally()
                            && (top + 26..top + 46).contains(&y)
                        {
                            if let Some(at) = controls::Track::new(
                                self.playback.timeline(),
                                w,
                                self.timeline_steps,
                                &self.language,
                            )
                            .event_at(x)
                            {
                                self.seek_replay_frame(at);
                            }
                        } else if let Some(action) = controls::toolbar_action_at(
                            [x, y],
                            w,
                            top,
                            self.playback.playing_locally(),
                        ) && let Some(path) = self.command(action, window, root)
                        {
                            return Some(path);
                        }
                    }
                    Event::Up(chord, x, y) => {
                        self.release_key(chord.key());
                        if chord.primary_button() && matches!(self.drag, Some(CameraDrag::Volume)) {
                            self.set_replay_volume(controls::volume_at(w, x));
                            self.drag = None;
                        }
                        if chord.primary_button() {
                            self.menu.save_volume(assets, window, &self.language);
                        }
                        if let Some(CameraDrag::Pan(a, b, key)) = self.drag
                            && key == chord.key()
                        {
                            if self.free_camera && (x, y) != (a, b) {
                                self.playback.camera_grab_pan(
                                    self.camera_keys.input(true),
                                    x - a,
                                    y - b,
                                );
                            }
                            self.drag = None;
                        } else if chord.primary_button()
                            && matches!(self.drag, Some(CameraDrag::Chat(_)))
                        {
                            self.drag = None;
                        } else if chord.primary_button()
                            && matches!(self.drag, Some(CameraDrag::Scrub))
                        {
                            self.drag = None;
                            self.seek_replay_frame(if x >= self.version_badge.timeline_right(w) {
                                usize::MAX
                            } else {
                                self.version_badge.scrub(x, w, self.timeline_steps)
                            });
                        }
                    }
                    Event::MouseMove(x, y, buttons) => {
                        if pointer.relative() {
                            continue;
                        }
                        self.mouse = (x, y);
                        if self.popup.is_some() {
                            continue;
                        }
                        if matches!(self.drag, Some(CameraDrag::Volume)) {
                            self.set_replay_volume(controls::volume_at(w, x));
                        } else if let Some(CameraDrag::Chat(offset)) = self.drag {
                            self.playback.drag_chat(y - offset, top);
                        } else if let Some(CameraDrag::Pan(a, b, key)) = self.drag {
                            let input = self.camera_keys.input(true);
                            if self.free_camera {
                                self.playback.camera_grab_pan(input, x - a, y - b);
                            } else {
                                let multiplier =
                                    crate::bindings::cursor_multiplier(&self.bindings, buttons);
                                self.playback.camera_input(
                                    input,
                                    (x - a) * multiplier,
                                    (y - b) * multiplier,
                                );
                            }
                            self.drag = Some(CameraDrag::Pan(x, y, key));
                        } else if !self.free_camera
                            && !self.help
                            && y < top
                            && self.playback.chat_height(top).is_none_or(|edge| y > edge)
                        {
                            self.playback.game_pointer(x, y, false);
                        }
                    }
                    Event::Paint => {}
                }
            }
            let (w, h) = window.size();
            if self.help
                || matches!(self.drag, Some(CameraDrag::Scrub))
                || w <= 0
                || h <= TOOLBAR_HEIGHT_PX
            {
                self.clear_audio();
            }
            if w <= 0 || h <= TOOLBAR_HEIGHT_PX {
                pointer.sync(window, platform::PointerArea::Client, [0; 4]);
                window.wait_for_input_or_timeout(100);
                self.last = Instant::now();
                continue;
            }
            self.playback
                .adapt_view(w as usize, (h - TOOLBAR_HEIGHT_PX) as usize);
            let top = h - TOOLBAR_HEIGHT_PX;
            if self.free_camera && self.drag.is_none() {
                let mouse = window.client_pointer().unwrap_or((-1, -1));
                if self.mouse != mouse {
                    self.mouse = mouse;
                    self.screen_redraw_pending = true;
                }
            }
            if self.playback.position() == 0
                && !self.playback.playing_locally()
                && self.screen_redraw_pending
            {
                self.draw(window, w, h - TOOLBAR_HEIGHT_PX);
            }
            let now = Instant::now();
            let ready = now >= next;
            let turn = (self.playback.playing_locally() && !self.playback.reviewing_shot())
                .then(|| self.playback.world().state().turn.current_turn_index);
            self.camera_keys.observe_turn(turn);
            let input = self
                .camera_keys
                .input(self.drag.is_some_and(CameraDrag::panning));
            if self.free_camera {
                self.playback.camera_input(input, 0, 0);
            } else if now >= sample || matches!(self.drag, Some(CameraDrag::Pan(..))) {
                self.flush_motion();
                if now >= sample {
                    let period = Duration::from_millis(20);
                    sample += period;
                    if sample <= now {
                        sample = now + period;
                    }
                }
            } else {
                self.playback
                    .camera_input(self.camera_keys.input(false), 0, 0);
            }
            let scrubbing = matches!(self.drag, Some(CameraDrag::Scrub));
            if ready || self.playback.target().is_some() || self.screen_redraw_pending {
                self.update(window);
                self.advance_program(window, w, top);
                self.screen_redraw_pending |= self.playback.hud_feedback().repaint;
                // Some HUDs animate from the viewer clock even while paused.
                let visible = !self.help
                    && !scrubbing
                    && !self.playback.ended()
                    && self.playback.failed().is_none();
                let animated_hud =
                    self.playback.viewport().hud && self.playback.hud_feedback().repaint;
                let interpolate = self.interpolation_enabled
                    && !self.playback.clock().playback_paused()
                    && self.playback.can_interpolate();
                if self.screen_redraw_pending || (ready && visible && (animated_hud || interpolate))
                {
                    self.draw(window, w, h - TOOLBAR_HEIGHT_PX);
                }
                if ready {
                    next += interval;
                    if next <= now {
                        next = now + interval;
                    }
                }
            }
            let (area, rect) = self.pointer_area(w, h);
            pointer.sync(window, area, rect);
            if !pointer.relative() {
                self.motion = (0, 0);
            }
            if self.playback.target().is_none() || self.help || scrubbing {
                // Wake immediately on input. While paused, poll the index and
                // refresh any live HUD at most ten times per second.
                if !self.playback.hud_feedback().repaint
                    && (self.help
                        || scrubbing
                        || self.playback.clock().playback_paused()
                        || self.playback.ended()
                        || self.playback.failed().is_some())
                {
                    let timeout = if self.programs.has_work() { 8 } else { 100 };

                    window.wait_for_input_or_timeout(timeout);
                } else {
                    window.wait_frame(next.saturating_duration_since(Instant::now()));
                }
            }
        }
    }
}

mod startup;
pub use startup::run;
mod input;
mod menu;

mod capture;

mod transport;

mod display;

fn spawn_index(job: Box<dyn FnOnce() + Send>) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("replay-index".into())
        .spawn(job)
        .map(|_| ())
}

mod program;

#[cfg(test)]
mod camera_tests {
    use super::*;
    #[test]
    fn home_is_temporary_and_ctrl_home_survives_key_up() {
        let mut keys = CameraKeys::default();
        keys.press_home(36, false);
        assert!(keys.input(false).home);
        keys.release(36);
        assert!(!keys.input(false).home);
        keys.press_home(36, true);
        keys.release(17);
        keys.release(36);
        assert!(keys.input(false).home);
        keys.press_home(36, false);
        keys.release(36);
        assert!(!keys.input(false).home);
    }
    #[test]
    fn only_shift_scroll_lock_survives_local_turn_changes() {
        for keep in [false, true] {
            let mut keys = CameraKeys::default();
            keys.observe_turn(Some(1));
            keys.toggle_scroll(true, keep);
            keys.observe_turn(Some(1));
            assert!(keys.input(false).drag_only);
            keys.observe_turn(Some(2));
            assert_eq!(keys.input(false).scroll_lock, keep);
            assert_eq!(keys.input(false).drag_only, keep);
            keys.toggle_scroll(false, false);
            assert_eq!(keys.input(false).scroll_lock, !keep);
        }
    }

    #[test]
    fn panel_clip_exactly_inverts_hud_hit_testing() {
        let (w, h) = (1023, 643);
        let [l, t, r, b] = panel_rect([-4, 7, 277, 900], (640, 360), (w, h));
        assert_eq!((l, b), (0, h));
        for x in 0..w {
            assert_eq!(x < r, x * 640 / w < 277);
        }
        for y in 0..h {
            assert_eq!(y >= t, y * 360 / h >= 7);
        }
    }
}
