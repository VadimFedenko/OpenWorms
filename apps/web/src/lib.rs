// SPDX-License-Identifier: 0BSD
mod audio;
mod input;
mod preferences;
use ow_playback::PlaybackEnd;
use ow_themes::external::{Bundle, GraphicsManifest};
use ow_viewer::{OwnedViewer, Progress};
use std::{sync::Arc, time::Duration};
use wasm_bindgen::prelude::*;

// Retain the Arc identities, since an allocator can reuse addresses after a seek.
// Zero is reserved for an invalid base (a full upload).
#[derive(Default)]
struct UploadState {
    terrain: Option<Arc<()>>,
    revision: u64,
    terrain_id: u32,
    atlas: Option<Arc<()>>,
    atlas_id: u32,
}

impl UploadState {
    fn append(&mut self, canvas: &ow_themes::Canvas, data: &mut Vec<i32>) {
        let start = data.len();
        let (generation, base, revision, ranges) = canvas.terrain_updates();
        let same = self
            .terrain
            .as_ref()
            .is_some_and(|old| Arc::ptr_eq(old, generation));
        let changed = !same || revision != self.revision;
        let delta = same && changed && base == self.revision;
        let previous = if delta { self.terrain_id } else { 0 };
        if changed {
            self.terrain = Some(generation.clone());
            self.revision = revision;
            self.terrain_id = self.terrain_id.wrapping_add(1).max(1);
        }
        let atlas = canvas.atlas().0;
        if self
            .atlas
            .as_ref()
            .is_none_or(|old| !Arc::ptr_eq(old, atlas))
        {
            self.atlas = Some(atlas.clone());
            self.atlas_id = self.atlas_id.wrapping_add(1).max(1);
        }
        data.extend([
            self.terrain_id as i32,
            previous as i32,
            self.atlas_id as i32,
        ]);
        if delta {
            for range in ranges {
                data.extend([range.start as i32, range.end as i32]);
            }
        }
        data.push(start as i32);
    }
}

const LIMITS: ow_setup::ReplayLimits = ow_setup::ReplayLimits::WEB;
// The web stage follows the window up to UHD. Replay input limits are independent.
const MAX_PIXELS: usize = 3840 * 2160;

#[wasm_bindgen]
pub struct Viewer {
    art: ow_setup::LandscapeArtwork,
    graphics_files: Resources,
    pending_graphics: Option<Box<dyn ow_themes::GraphicsPack>>,
    contours: Option<ow_themes::contours::FrameContours>,
    playback: OwnedViewer,
    canvas: ow_themes::Canvas,
    uploads: UploadState,
    rgba: Vec<u32>,
    output: audio::Output,
    scan: Option<ow_viewer::timeline::TimelineScan>,
    language: Arc<ow_scene::Language>,
    logic_name: String,
    rubberworm: bool,
    length: usize,
    version: u16,
    logic: i32,
    exact: bool,
    problem: String,
}

#[wasm_bindgen]
pub struct PendingReplay {
    replay: ow_formats::Replay,
    map_path: Option<String>,
}
#[wasm_bindgen]
impl PendingReplay {
    #[wasm_bindgen(constructor)]
    pub fn new(bytes: &[u8]) -> Result<PendingReplay, String> {
        if bytes.len() > LIMITS.file_bytes {
            return Err(input::language().text("web.file_size").to_owned());
        }
        check_browser_budget(bytes)?;
        let replay = LIMITS.parse(bytes).map_err(|e| LIMITS.describe_error(&e))?;
        if replay.map_data.len() > 16 << 20 || replay.header.trailing.len() > 8 << 20 {
            return Err(input::language().text("web.embedded_size").to_owned());
        }

        let map_path = match ow_formats::maps::map_selector(&replay.map_data) {
            Ok(ow_formats::maps::MapSelector::Named { name, .. }) => {
                Some(ow_setup::named_map_path(name).map_err(|error| error.to_string())?)
            }
            _ => None,
        };
        Ok(Self { replay, map_path })
    }
    pub fn map_path(&self) -> Option<String> {
        self.map_path.clone()
    }
    /// Returns None only when setup requests the stock terrain index table.
    pub fn open(
        self,
        image: Option<Vec<u8>>,
        stock_indices: Option<Vec<u8>>,
    ) -> Result<Option<Viewer>, String> {
        let replay = self.replay;
        let version = replay.replay_container_version;
        let length = ow_playback::estimated_positions(&replay).max(1);
        let (mut game, art) = match ow_setup::prepare_replay_with_indices(
            replay,
            Default::default(),
            |_| Ok(image),
            stock_indices.as_deref(),
        ) {
            Ok(loaded) => loaded,
            Err(ow_setup::RoundSetupError::StockIndicesRequired) => return Ok(None),
            Err(ow_setup::RoundSetupError::NamedLandscapeRequired(name)) => {
                return Err(input::language().message("web.named_map", &[("name", &name)]));
            }
            Err(error) => return Err(error.to_string()),
        };
        let logic = game
            .world
            .state()
            .round_initialization
            .rules
            .version
            .logic
            .0;
        if ow_viewer::needs_original_foreground(&game.world, &art) {
            game.world.enable_terrain_paint_tracking();
        }
        let header = &game.replay.header;
        let version_name = header
            .logic_version_name()
            .map(str::to_owned)
            .unwrap_or_else(|| logic.to_string());
        let rubberworm = game.rubberworm_detected();
        let mut playback = OwnedViewer::open_unrendered(game, PlaybackEnd::StopAtStreamEnd);
        playback.set_history_budget(24 << 20);
        let mut viewer = Viewer {
            art,
            graphics_files: Resources::default(),
            pending_graphics: None,
            contours: None,
            canvas: Default::default(),
            uploads: Default::default(),
            scan: playback.timeline_scan(),
            language: input::language(),
            logic_name: version_name,
            rubberworm,
            playback,
            rgba: Vec::new(),
            output: audio::Output::default(),
            length,
            logic,
            version,
            exact: false,
            problem: String::new(),
        };
        viewer.refresh_presentation();
        Ok(Some(viewer))
    }
}

#[wasm_bindgen]
pub fn header_info(bytes: &[u8], version: u16, offset: usize) -> Result<String, String> {
    let header = ow_formats::decode_file_header(bytes, version).map_err(|mut e| {
        e.offset = e.offset.saturating_add(offset);
        e.to_string()
    })?;
    Ok(input::language().message(
        "web.library_header",
        &[
            ("version", &version.to_string()),
            ("logic", &header.emulated_game_engine_version.to_string()),
            ("count", &header.teams.iter().flatten().count().to_string()),
        ],
    ))
}

#[derive(Default)]
struct Resources {
    data: std::collections::BTreeMap<String, Option<Vec<u8>>>,
    size: usize,
}

#[wasm_bindgen]
impl Viewer {
    pub fn graphics_name(&self) -> Option<String> {
        self.playback.graphics_name().map(str::to_owned)
    }
    pub fn clear_graphics_resources(&mut self) {
        self.graphics_files = Resources::default();
    }

    pub fn supply_graphics_resource(
        &mut self,
        path: String,
        bytes: Option<Vec<u8>>,
    ) -> Result<(), String> {
        let files = &mut self.graphics_files;
        if files.data.contains_key(&path) {
            return Ok(());
        }
        let size = files.size + bytes.as_ref().map_or(0, Vec::len);
        if size > 96 << 20 || files.data.len() >= 256 {
            return Err(input::language().text("web.artwork_size").to_owned());
        }
        files.size = size;
        files.data.insert(path, bytes);
        Ok(())
    }

    /// Prepare a replacement and leave the active graphics untouched until it is drawable.
    /// An indexed pack can ask the browser for original artwork before that step.
    pub fn load_graphics(&mut self, candidate: &GraphicsSource) -> Result<Vec<String>, String> {
        match self.prepare_graphics(candidate)? {
            PreparedGraphics::Ready(pack) => {
                self.playback.replace_graphics(pack);
                Ok(Vec::new())
            }
            PreparedGraphics::Needs(paths) => Ok(paths),
        }
    }

    fn prepare_graphics(&self, candidate: &GraphicsSource) -> Result<PreparedGraphics, String> {
        use ow_themes::external::GraphicsKind;
        match &candidate.0.kind {
            GraphicsKind::Mask(recipe) => {
                let mut pack = (**recipe).clone().prepare();
                self.playback.preview_graphics(&mut pack)?;
                Ok(PreparedGraphics::Ready(Box::new(pack)))
            }
            GraphicsKind::Indexed(recipe) => {
                let missing = std::cell::RefCell::new(std::collections::BTreeSet::new());
                let source = |path: &str| {
                    if let Some(data) = self.graphics_files.data.get(path) {
                        return data
                            .clone()
                            .ok_or_else(|| std::io::ErrorKind::NotFound.into());
                    }
                    missing.borrow_mut().insert(path.to_owned());
                    Err(std::io::ErrorKind::NotFound.into())
                };
                let (style, notice) = self.playback.resolve_original_art(&source, &self.art);
                let pack =
                    ow_themes::IndexedScene::from_recipe(&source, &style, (**recipe).clone());
                let missing = missing.into_inner();
                if !missing.is_empty() {
                    return Ok(PreparedGraphics::Needs(missing.into_iter().collect()));
                }
                let mut pack = pack.map_err(|error| error.to_string())?;
                if let Some(notice) = notice {
                    return Err(notice);
                }
                self.playback.preview_graphics(&mut pack)?;
                Ok(PreparedGraphics::Ready(Box::new(pack)))
            }
        }
    }

    pub fn stage_graphics(&mut self, candidate: &GraphicsSource) -> Result<Vec<String>, String> {
        self.pending_graphics = None;
        match self.prepare_graphics(candidate)? {
            PreparedGraphics::Ready(pack) => {
                self.pending_graphics = Some(pack);
                Ok(Vec::new())
            }
            PreparedGraphics::Needs(paths) => Ok(paths),
        }
    }
    pub fn discard_graphics(&mut self) {
        self.pending_graphics = None;
    }
    pub fn commit_graphics(&mut self) {
        if let Some(pack) = self.pending_graphics.take() {
            self.playback.replace_graphics(pack);
        }
    }

    pub fn set_hud_percent(&mut self, percent: u16) {
        self.playback.set_hud_percent(percent.clamp(25, 250));
    }

    pub fn extrapolation_ms(&self) -> u16 {
        self.playback.extrapolation_ms()
    }

    pub fn set_extrapolation_ms(&mut self, ms: u16) {
        self.playback.set_extrapolation_ms(ms);
        self.contours = None;
    }

    pub fn detail(&self) -> u8 {
        self.playback.detail()
    }

    pub fn set_detail(&mut self, level: u8) {
        self.playback.set_detail(level);
    }

    pub fn toggle_chat(&mut self) {
        self.playback.toggle_chat();
    }

    pub fn view_preferences(&self) -> Vec<i32> {
        preferences::encode(self.playback.view_preferences())
    }

    pub fn restore_view_preferences(&mut self, values: &[i32]) {
        if let Some(prefs) = preferences::decode(values) {
            self.playback.restore_view_preferences(prefs);
        }
    }

    pub fn hud_visible(&self) -> bool {
        self.playback.viewport().hud
    }

    pub fn resize_viewport(&mut self, width: usize, height: usize) {
        if width != 0
            && height != 0
            && width <= 4096
            && height <= 4096
            && width * height <= MAX_PIXELS
        {
            self.playback.adapt_view(width, height);
        }
    }

    pub fn graphics_projection(&self) -> Vec<i32> {
        let v = self.playback.viewport();
        vec![
            v.center.0,
            v.center.1,
            v.zoom_256,
            i32::from(v.hud),
            self.playback.world().frame().0 as i32,
        ]
    }

    pub fn graphics_poses(&mut self, width: usize, height: usize) -> Vec<i32> {
        self.playback.prepare_prediction();
        let scene = self.playback.visible_scene();
        let view = ow_themes::Viewport {
            width,
            height,
            ..self.playback.viewport()
        };
        ow_themes::contours::poses(&scene, view)
    }

    pub fn prepare_contours(
        &mut self,
        width: usize,
        height: usize,
        words: &[i32],
    ) -> Result<(), String> {
        self.contours = None;
        self.playback.prepare_prediction();
        let scene = self.playback.visible_scene();
        let view = ow_themes::Viewport {
            width,
            height,
            ..self.playback.viewport()
        };
        self.contours = Some(ow_themes::contours::FrameContours::prepare(
            &scene, view, words,
        )?);
        Ok(())
    }

    pub fn tick(&mut self, now_ms: f64, delta_ms: f64, budget: usize) {
        self.output.pcm.clear();
        let speed = self.playback.clock().rate();
        let seeking = self.seeking();
        let output = &mut self.output;
        self.playback.set_ui_time(now_ms as u64);
        match self.playback.update(
            Duration::from_micros((delta_ms * 1000.) as u64),
            budget.min(1000),
            true,
            |player| {
                if !seeking && let Some(audio) = player.audio_mut() {
                    output.render_step(audio, speed);
                }
                true
            },
        ) {
            Progress::Failed(err) => self.problem = err.to_string(),
            Progress::Ended if !self.local() => {
                self.exact = true;
                self.length = self.position();
            }
            _ => self.length = self.length.max(self.position()),
        }
    }
    pub fn draw(&mut self, width: usize, height: usize) -> Result<*const u8, String> {
        let count = width
            .checked_mul(height)
            .filter(|n| *n > 0 && *n <= MAX_PIXELS && width <= 4096 && height <= 4096)
            .ok_or_else(|| input::language().text("web.canvas_size").to_owned())?;
        let phase = if self.paused() || self.seeking() {
            65536
        } else {
            self.playback.clock().fraction().min(65535).min(65535)
        };

        let (pixels, size) = match self.contours.take() {
            Some(frame) => frame.render(|| self.playback.draw_window(width, height, phase)),
            None => self.playback.draw_window(width, height, phase),
        };
        if size != (width, height) || pixels.len() != count {
            return Err(input::language().text("web.no_frame").to_owned());
        }
        self.rgba.resize(count, 0);
        for (dst, pixel) in self.rgba.iter_mut().zip(pixels) {
            let [_, r, g, b] = pixel.to_be_bytes();
            *dst = u32::from_ne_bytes([r, g, b, 255]);
        }
        Ok(self.rgba.as_ptr().cast())
    }
    pub fn seek(&mut self, position: usize) {
        self.problem.clear();
        self.playback.request_seek(position);
    }
    pub fn seek_end(&mut self) {
        self.problem.clear();
        self.playback.request_end();
    }
    pub fn set_window_active(&mut self, active: bool) {
        self.playback.clock_mut().set_window_active(active);
    }
    pub fn pause(&mut self, value: bool) {
        self.playback.clock_mut().pause(value);
    }
    pub fn toggle(&mut self) {
        self.dispatch(ow_bindings::Command::PlayPause, 0, 0, false);
    }
    pub fn step(&mut self) {
        self.pause(true);
        self.seek(self.position().saturating_add(1));
    }
    pub fn cycle_worm_info(&mut self) {
        self.playback.cycle_worm_info();
    }

    pub fn hud_repaint(&self) -> bool {
        self.playback.hud_feedback().repaint
    }
    pub fn chat_visible(&mut self, visible: bool, lock: bool) {
        if lock {
            self.playback.lock_chat(visible);
        } else {
            self.playback.set_chat_visible(visible);
        }
    }
    pub fn chat_resize(&mut self, delta: i32) {
        self.playback.resize_chat(delta);
    }
    pub fn chat_height(&self, height: i32) -> Option<i32> {
        self.playback.chat_height(height)
    }
    pub fn chat_drag(&mut self, y: i32, height: i32) {
        self.playback.drag_chat(y, height);
    }
    pub fn chat_toggle_player(&mut self, index: usize) {
        if let Some(chat) = self.playback.chat_ui() {
            chat.toggle(index);
        }
    }
    pub fn chat_editing(&mut self) -> bool {
        self.playback.chat_ui().is_some_and(|chat| chat.editing())
    }
    pub fn chat_input(&mut self, c: char) {
        if let Some(chat) = self.playback.chat_ui() {
            chat.input(c);
        }
    }
    pub fn caption(&self) -> String {
        let caption = self
            .language
            .message("web.logic_caption", &[("version", &self.logic_name)]);
        if self.rubberworm {
            self.language
                .message("web.rubberworm_caption", &[("caption", &caption)])
        } else {
            caption
        }
    }
    pub fn scan_timeline(&mut self) -> bool {
        let Some(scan) = &mut self.scan else {
            return false;
        };
        match self.playback.scan_slice(scan, 20) {
            Ok(None) => return true,
            Ok(Some(length)) => {
                self.length = length;
                self.exact = true;
            }
            Err(_) => {} // A partial scan leaves the foreground controls usable.
        }
        self.scan = None;
        false
    }
    pub fn indexed(&self) -> usize {
        self.playback.timeline().through()
    }
    pub fn turn_count(&self) -> usize {
        self.playback.timeline().turns.len()
    }
    pub fn loss_count(&self) -> usize {
        self.playback.timeline().markers.len()
    }
    pub fn marker_positions(&self, width: i32) -> Vec<i32> {
        let data = self.playback.timeline();
        data.marker_centers(width, self.length)
            .into_iter()
            .zip(&data.markers)
            .flat_map(|(x, m)| [x, i32::from(m.kind == ow_viewer::timeline::Loss::SelfKill)])
            .collect()
    }
    pub fn turn_rows(&self) -> Vec<String> {
        let data = self.playback.timeline();
        let language = &self.language;
        data.turns
            .iter()
            .enumerate()
            .flat_map(|(i, t)| {
                let totals = data.totals(i);
                let label = language.message(
                    "toolbar.turn",
                    &[("name", &t.player), ("number", &(i + 1).to_string())],
                );
                [
                    t.start.to_string(),
                    format!("#{:06x}", t.color),
                    label,
                    totals.kills.to_string(),
                    totals.self_kills.to_string(),
                ]
            })
            .collect()
    }
    pub fn local(&self) -> bool {
        self.playback.playing_locally()
    }
    pub fn can_take_over(&self) -> bool {
        self.playback.can_take_over()
    }
    pub fn take_over(&mut self) {
        self.dispatch(ow_bindings::Command::TakeOver, 0, 0, false);
    }
    pub fn release_keys(&mut self) {
        self.playback.release_game_keys();
        self.playback.release_camera_input();
    }
    pub fn point(&mut self, x: i32, y: i32, click: bool) -> bool {
        self.playback.game_pointer(x, y, click)
    }

    pub fn camera_can_pan(&self, x: i32, y: i32) -> bool {
        !self.playback.weapon_panel_contains(x, y)
            && y >= self
                .playback
                .visible_chat_height(self.playback.viewport().height as i32)
    }

    pub fn inventory_active(&self) -> bool {
        self.playback.weapon_panel_active()
    }

    pub fn inventory_contains(&self, x: i32, y: i32) -> bool {
        self.playback.weapon_panel_contains(x, y)
    }

    pub fn inventory_pointer(&mut self, x: i32, y: i32, visible: bool) {
        self.playback
            .set_inventory_pointer(visible.then_some((x, y)));
    }

    pub fn inventory_cursor(&self) -> Vec<i32> {
        self.playback
            .locked_inventory_cursor()
            .map_or_else(Vec::new, |(x, y)| vec![x, y])
    }

    pub fn set_pointer_locked(&mut self, locked: bool) {
        self.playback.set_pointer_locked(locked);
    }

    pub fn camera_motion(&mut self, dx: i32, dy: i32, factor: i32) {
        self.playback.camera_motion(dx, dy, factor);
    }

    pub fn flush_camera_motion(&mut self) {
        self.playback.flush_camera_motion();
    }

    pub fn camera_pan_button(&mut self, pressed: bool) {
        self.playback.camera_pan_button(pressed);
    }

    pub fn relative_click(&mut self) -> bool {
        self.playback.relative_click()
    }

    pub fn ease_camera(&mut self, delta_ms: f64) -> bool {
        self.playback
            .ease_camera(Duration::from_micros((delta_ms * 1000.) as u64))
    }
    pub fn previous_turn(&mut self) {
        self.problem.clear();
        self.playback.previous_turn();
    }
    pub fn skip_turn(&mut self) {
        self.dispatch(ow_bindings::Command::NextTurn, 0, 0, false);
    }
    pub fn speed(&mut self) {
        self.playback.clock_mut().cycle_toolbar_speed();
    }
    pub fn rate(&self) -> f64 {
        let (n, d) = self.playback.clock().rate();
        f64::from(n) / f64::from(d)
    }
    pub fn position(&self) -> usize {
        self.playback.position()
    }
    pub fn length(&self) -> usize {
        self.length
    }
    pub fn exact(&self) -> bool {
        self.exact
    }
    pub fn paused(&self) -> bool {
        self.playback.clock().playback_paused()
    }
    pub fn seeking(&self) -> bool {
        self.playback.target().is_some()
    }
    pub fn ended(&self) -> bool {
        self.playback.ended()
    }
    pub fn error(&self) -> String {
        self.problem.clone()
    }
    pub fn warning(&self) -> String {
        let stats = self.playback.stats();
        stats.first_warning.map_or_else(String::new, |error| {
            self.language.message(
                "web.sync_warnings",
                &[
                    ("count", &stats.warning_count.to_string()),
                    ("error", &error.to_string()),
                ],
            )
        })
    }
    pub fn opening_status(&self) -> String {
        use ow_playback::FrameZeroChecksum::*;
        self.language
            .text(match self.playback.checks().status() {
                NotRequired => "web.check.not_required",
                ChecksumPending => "web.check.pending",
                ChecksumMatched { .. } => "web.check.matched",
                ChecksumMissing { .. } => "web.check.missing",
                ChecksumMismatch { .. } => "web.check.mismatch",
                ChecksumDispute { .. } => "web.check.peer_confirmed",
            })
            .into()
    }
    pub fn status(&self) -> String {
        self.language.message(
            "web.replay_status",
            &[
                ("version", &self.version.to_string()),
                ("logic", &self.logic.to_string()),
                ("frame", &self.playback.world().frame().0.to_string()),
                ("sync", &self.playback.stats().sync_matched.to_string()),
            ],
        )
    }
}

enum PreparedGraphics {
    Ready(Box<dyn ow_themes::GraphicsPack>),
    Needs(Vec<String>),
}

#[wasm_bindgen]
pub struct GraphicsSource(ow_themes::external::GraphicsRecipe, bool, Option<Vec<u8>>);

#[wasm_bindgen]
impl GraphicsSource {
    pub fn catalog_manifest(text: &str) -> Result<GraphicsSource, String> {
        Ok(Self(
            GraphicsManifest::parse(text)?.data_only()?,
            false,
            None,
        ))
    }

    pub fn folder_manifest(text: &str) -> Result<GraphicsSource, String> {
        let manifest = GraphicsManifest::parse(text)?;
        Ok(Self(manifest.recipe, manifest.has_program, None))
    }

    pub fn archive(bytes: &[u8]) -> Result<GraphicsSource, String> {
        let bundle = Bundle::unzip(bytes)?;
        let manifest = bundle.manifest()?;
        let module = manifest.has_program.then(|| bundle.program()).transpose()?;
        Ok(Self(manifest.recipe, manifest.has_program, module))
    }

    pub fn programmable(&self) -> bool {
        self.1
    }
    pub fn take_program(&mut self) -> Option<Vec<u8>> {
        self.2.take()
    }

    pub fn id(&self) -> String {
        self.0.id.clone()
    }

    pub fn name(&self) -> String {
        self.0.name.clone()
    }
}

#[wasm_bindgen]
pub fn canvas_shader() -> String {
    include_str!("../../../packages/ow-render/src/canvas.wgsl").to_owned()
}

#[wasm_bindgen]
impl Viewer {
    /// Append terrain ID, applicable base ID, atlas ID, dirty byte ranges
    /// (start, end), and the offset of this trailer to the normal frame.
    pub fn record_gpu(
        &mut self,
        width: usize,
        height: usize,
        now: f64,
    ) -> Result<Vec<i32>, String> {
        let mut data = self.record(width, height, now)?;
        self.uploads.append(&self.canvas, &mut data);
        Ok(data)
    }

    /// Globals followed by the world/HUD boundary, five (address, byte length)
    /// pairs and the ordered copy rectangles. Valid until the next viewer call.
    pub fn record(&mut self, width: usize, height: usize, now: f64) -> Result<Vec<i32>, String> {
        if width == 0 || height == 0 || width > 4096 || height > 4096 || width * height > MAX_PIXELS
        {
            return Err(input::language().text("web.gpu_frame_bad").to_owned());
        }
        let phase = if self.paused() || self.seeking() {
            65536
        } else {
            self.playback.clock().fraction()
        };
        let c = &mut self.canvas;
        let mut record = || {
            self.playback
                .record(width, height, phase, Some(now as u64), c)
        };
        let v = match self.contours.take() {
            Some(frame) => frame.render(record),
            None => record(),
        }
        .ok_or_else(|| input::language().text("web.no_frame").to_owned())?;

        let mut data = vec![
            v.width as i32,
            v.height as i32,
            v.center.0,
            v.center.1,
            width as i32,
            height as i32,
            height as i32,
            v.zoom_256.max(1),
            c.commands().len() as i32,
            c.pixels().len() as i32,
            0,
            0,
        ];
        data.extend(c.land_info());
        data.extend(c.legacy_globals());
        data.push(c.world_end().map_or(-1, |v| v as i32));
        fn span<T>(slice: &[T]) -> [i32; 2] {
            [
                slice.as_ptr() as usize as i32,
                std::mem::size_of_val(slice) as i32,
            ]
        }
        for region in [
            span(c.commands()),
            span(c.terrain()),
            span(c.masks()),
            span(c.pixels()),
            span(c.atlas().1),
        ] {
            data.extend(region);
        }
        for &(at, rect) in c.samples() {
            data.push(at as i32);
            data.extend(rect);
        }
        Ok(data)
    }
}

/// Reject disproportionate blocks before decoding maps, timestamp lists or commands.
fn check_browser_budget(bytes: &[u8]) -> Result<(), String> {
    let Some(prefix) = bytes.get(..8) else {
        return Ok(());
    };
    let size = u32::from_le_bytes(prefix[4..8].try_into().unwrap()) as usize;
    if size > 16 << 20 {
        return Err(input::language().text("web.map_size").to_owned());
    }
    if let Some(header) = bytes.get(8 + size..12 + size)
        && u32::from_le_bytes(header.try_into().unwrap()) as usize > LIMITS.header_bytes
    {
        return Err(input::language().text("web.header_size").to_owned());
    }
    if let Some(map) = bytes.get(8..8 + size)
        && map.get(4..12) == Some(b"\x89PNG\r\n\x1a\n")
        && let Some(dim) = map.get(20..28)
    {
        let w = u32::from_be_bytes(dim[..4].try_into().unwrap());
        let h = u32::from_be_bytes(dim[4..].try_into().unwrap());
        if w.saturating_mul(h) > 16 << 20 {
            return Err(format!(
                "Map {w}×{h} exceeds the 16 megapixel web limit. Open this replay in the desktop viewer."
            ));
        }
    }
    Ok(())
}
