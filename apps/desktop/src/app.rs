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
use ow_viewer::{OwnedViewer, Progress, ReplayIndexUpdate, needs_original_foreground};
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
enum PlayerDrag {
    Chat(i32),
    Scrub,
    Volume,
    Extrapolation,
}

struct Session {
    library: crate::library::Library,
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
    drag: Option<PlayerDrag>,
    pan_key: Option<u16>,
    home_key: Option<u16>,
    mouse: (i32, i32),
    volume: volume::PlayerVolume,
    popup: Option<controls::Popup>,
    help: bool,
    editor: controls::Editor,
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

    fn unlock_pointer(&mut self) {
        platform::release_pointer();
        self.playback.set_pointer_locked(false);
        self.release_keys();
        self.screen_redraw_pending = true;
    }

    fn lock_pointer(
        &mut self,
        window: &Window,
        pointer: &platform::PointerCapture,
        w: i32,
        top: i32,
    ) {
        if self.playback.failed().is_some() || self.playback.graphics_name().is_none() {
            return;
        }
        pointer.sync(window, [0, 0, w, top]);
        if pointer.relative() {
            self.release_keys();
            self.playback.set_pointer_locked(true);
            self.mouse = (-1, -1);
            self.screen_redraw_pending = true;
        }
    }

    fn play(&mut self, window: &mut Window, root: &Path) -> Option<PathBuf> {
        let interval = Duration::from_nanos(if self.fps == 0 {
            0
        } else {
            1_000_000_000 / u64::from(self.fps)
        });
        let mut next = Instant::now();
        let pointer = platform::PointerCapture;
        let mut unlock_character = false;
        loop {
            if let std::ops::ControlFlow::Break(path) =
                self.process_events(window, root, &pointer, &mut unlock_character)
            {
                return path;
            }
            let Some((w, top)) = self.prepare_frame(window, &mut next) else {
                continue;
            };
            self.update_frame(window, w, top, &mut next, interval);
            self.sync_pointer(window, &pointer, w, top);
            self.wait_for_frame(window, next);
        }
    }

    fn prepare_frame(&mut self, window: &mut Window, next: &mut Instant) -> Option<(i32, i32)> {
        let (w, h) = window.size();
        if self.help
            || matches!(self.drag, Some(PlayerDrag::Scrub))
            || w <= 0
            || h <= TOOLBAR_HEIGHT_PX
        {
            self.clear_audio();
        }
        if w <= 0 || h <= TOOLBAR_HEIGHT_PX {
            self.unlock_pointer();
            window.wait_for_input_or_timeout(100);
            self.last = Instant::now();
            return None;
        }
        self.playback
            .adapt_view(w as usize, (h - TOOLBAR_HEIGHT_PX) as usize);
        let top = h - TOOLBAR_HEIGHT_PX;
        if self.library.active() {
            self.last = Instant::now();
            if self.library.prepare(w, h) {
                if self.library.full() {
                    self.library.present(window, w, h);
                } else {
                    self.draw(window, w, top);
                }
            }
            self.screen_redraw_pending = true;
            *next = Instant::now();
            window.wait_frame(self.library.wait());
            return None;
        }

        Some((w, top))
    }

    fn update_frame(
        &mut self,
        window: &mut Window,
        w: i32,
        top: i32,
        next: &mut Instant,
        interval: Duration,
    ) {
        if self.playback.position() == 0
            && !self.playback.playing_locally()
            && self.screen_redraw_pending
        {
            self.draw(window, w, top);
        }
        let now = Instant::now();
        let ready = now >= *next;
        let scrubbing = matches!(self.drag, Some(PlayerDrag::Scrub));
        if ready || self.playback.target().is_some() || self.screen_redraw_pending {
            self.update(window);
            self.advance_program(window, w, top);
            self.screen_redraw_pending |= self.playback.hud_feedback().repaint;
            // Some HUDs animate from the viewer clock even while paused.
            let visible = !self.help
                && !scrubbing
                && !self.playback.ended()
                && self.playback.failed().is_none();
            let animated_hud = self.playback.viewport().hud && self.playback.hud_feedback().repaint;
            let interpolate = self.interpolation_enabled
                && !self.playback.clock().playback_paused()
                && self.playback.can_interpolate();
            if self.screen_redraw_pending || (ready && visible && (animated_hud || interpolate)) {
                self.draw(window, w, top);
            }
            if ready {
                *next += interval;
                if *next <= now {
                    *next = now + interval;
                }
            }
        }
    }

    fn sync_pointer(
        &mut self,
        window: &Window,
        pointer: &platform::PointerCapture,
        w: i32,
        top: i32,
    ) {
        if !self.playback.pointer_locked() {
            return;
        }
        let active = !self.help && self.popup.is_none() && self.playback.failed().is_none();
        if active && pointer.relative() {
            pointer.sync(window, [0, 0, w, top]);
        }
        // Capture can be lost during sync.
        if !active || !pointer.relative() {
            self.unlock_pointer();
        }
    }

    fn wait_for_frame(&self, window: &Window, next: Instant) {
        let scrubbing = matches!(self.drag, Some(PlayerDrag::Scrub));
        if self.playback.target().is_none() || self.help || scrubbing {
            // Wake immediately on input. While paused, poll the index and
            // refresh any live HUD at most ten times per second.
            if !self.playback.pointer_locked()
                && !self.playback.hud_feedback().repaint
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

mod events;
mod startup;
pub use startup::run;
mod input;
mod volume;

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
