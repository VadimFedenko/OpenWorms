// SPDX-License-Identifier: 0BSD
//! Modal replay library. The session stops advancing while the sheet is visible.
mod art;
mod cache;
mod detector;
mod grid;
mod index;
mod maps;
mod record;
use crate::{
    controls::{rect, rounded},
    platform::{Event, Window},
};
use art::text;
use cache::{Cache, Key, Pack};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use windows_sys::Win32::{Graphics::Gdi::*, UI::Input::KeyboardAndMouse::*};
const WHITE: u32 = 0xf5f6fa;
const BG: u32 = 0x101115;
use crate::controls::{ACCENT, button_surface};
const DIM: u32 = 0xa1a5b1;
const SORTS: [&str; 7] = [
    "Newest first",
    "Oldest first",
    "Longest first",
    "Shortest first",
    "Scheme A–Z",
    "Player A–Z",
    "Most fire inputs",
];
const TOP: i32 = 122;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    Dismiss,
    Back,
    Search,
    Clear,
    Sort,
    Order(usize),
    Random,
    All,
    Saved,
    Family(usize),
    Arrow(i32),
    Tile(usize),
    Save(usize),
    Scroll,
}
#[derive(Default)]
struct Ui {
    query: String,
    focus: bool,
    sort: usize,
    menu: bool,
    tab: Option<usize>,
    saved: bool,
    rail: usize,
    mouse: (i32, i32),
    hits: std::cell::RefCell<Vec<(Hit, [i32; 4])>>,
    scroll: f32,
    target: f32,
    max: f32,
    drag: bool,
    context: Option<usize>,
    zoom: u8,
    hot: Option<usize>,
    hover_since: Option<Instant>,
    width: i32,
}
struct LibraryData {
    pack: Arc<Pack>,
    cache: Cache,
    shown: Vec<usize>,
    random: Vec<usize>,
    families: Vec<(String, usize)>,
    stars: HashSet<String>,
    bookmarks: PathBuf,
    games: PathBuf,
    total: usize,
}
fn random_candidates(rows: &[Arc<cache::Row>], shown: &[usize]) -> Vec<usize> {
    shown
        .iter()
        .copied()
        .filter(|&i| rows[i].playable())
        .collect()
}
impl LibraryData {
    fn new(
        user: &Path,
        games: &Path,
        path: &Path,
        mut rows: Vec<Arc<cache::Row>>,
        total: usize,
    ) -> std::io::Result<Self> {
        rows.sort_unstable_by(|a, b| b.date.cmp(&a.date).then(b.file.cmp(&a.file)));
        let games = games.to_owned();
        let bookmarks = user.join("saved-replays.json");
        let stars = fs::read(&bookmarks)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let pack = Arc::new(Pack { rows });
        let cache = Cache::new(path, &pack)?;
        let mut counts = HashMap::new();
        for row in &pack.rows {
            *counts.entry(row.family.clone()).or_insert(0usize) += 1
        }
        let mut families: Vec<_> = counts.into_iter().collect();
        families.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let shown: Vec<_> = (0..pack.rows.len()).collect();
        let random = random_candidates(&pack.rows, &shown);
        Ok(Self {
            pack,
            cache,
            shown,
            random,
            families,
            stars,
            bookmarks,
            games,
            total,
        })
    }
    fn filter(&mut self, ui: &Ui) {
        let rows = &self.pack.rows;
        let query = ui.query.to_lowercase();
        let terms: Vec<_> = query.split_whitespace().collect();
        self.shown = (0..rows.len())
            .filter(|&i| {
                let r = &rows[i];
                (!ui.saved || self.stars.contains(&r.file))
                    && ui.tab.is_none_or(|t| self.families[t].0 == r.family)
                    && terms.iter().all(|t| r.search.contains(t))
            })
            .collect();
        self.random = random_candidates(rows, &self.shown);
        if ui.sort != 0 {
            self.shown.sort_by(|&a, &b| {
                let (a, b) = (&rows[a], &rows[b]);
                match ui.sort {
                    1 => a
                        .date
                        .is_empty()
                        .cmp(&b.date.is_empty())
                        .then(a.date.cmp(&b.date)),
                    2 => b.frames.cmp(&a.frames),
                    3 => (a.frames < 0, a.frames).cmp(&(b.frames < 0, b.frames)),
                    4 => a.family.cmp(&b.family),
                    5 => a.player.cmp(&b.player),
                    _ => b.fires.cmp(&a.fires),
                }
            })
        }
    }
}
#[derive(Default)]
pub(crate) struct Library {
    data: Option<LibraryData>,
    loading: Option<index::Mailbox>,
    pub selected: bool,
    candidate: Option<usize>,
    random_pick: bool,
    error: String,
    notice: Option<(&'static str, Instant)>,
    ui: Ui,
    opened: Option<Instant>,
    closing: Option<Instant>,
    offset: i32,
    last: Option<Instant>,
    dirty: bool,
    busy: bool,
}
impl Library {
    pub fn open(&mut self, user: &Path) {
        self.opened = Some(Instant::now());
        self.closing = None;
        self.last = None;
        self.ui.mouse = (-1, -1);
        self.ui.focus = false;
        self.ui.drag = false;
        self.ui.menu = false;
        self.ui.hits.get_mut().clear();
        self.dirty = true;
        self.notice = None;
        self.error.clear();
        if self.loading.is_none() {
            self.start(user, &user.join("Games"), None);
        }
    }
    pub fn start(&mut self, user: &Path, games: &Path, root: Option<&Path>) {
        self.loading = Some(index::start(
            user.to_owned(),
            games.to_owned(),
            root.unwrap_or(user).to_owned(),
        ));
    }
    pub fn active(&self) -> bool {
        self.opened.is_some()
    }
    pub fn full(&self) -> bool {
        self.offset == 0
    }
    pub fn wait(&self) -> Duration {
        if !self.active() {
            return Duration::ZERO;
        }
        if self.busy || self.data.is_none() && self.error.is_empty() {
            Duration::from_millis(8)
                .saturating_sub(self.last.map_or(Duration::ZERO, |t| t.elapsed()))
        } else {
            Duration::from_millis(250)
        }
    }
    fn recording_path(&mut self, i: usize) -> Option<PathBuf> {
        let data = self.data.as_mut()?;
        let relative = Path::new(&data.pack.rows[i].file);
        if !relative
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("wagame"))
            || relative
                .components()
                .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            return None;
        }
        let path = data.games.join(relative);
        if !path.is_file() {
            self.error = "Recording not found in User/Games".into();
            return None;
        }
        Some(path)
    }
    fn select(&mut self, i: usize) -> Option<PathBuf> {
        if !self.data.as_ref()?.pack.rows[i].playable() {
            self.reject_selection("This replay is not supported by the engine yet.");
            return None;
        }
        let path = self.recording_path(i)?;
        self.candidate = Some(i);
        self.selected = true;
        Some(path)
    }
    fn random_replay(&mut self) -> Option<PathBuf> {
        loop {
            let pool = &self.data.as_ref()?.random;
            if pool.is_empty() {
                return None;
            }
            let seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let index = (seed % pool.len() as u128) as usize;
            let id = pool[index];
            if let Some(path) = self.select(id) {
                self.random_pick = true;
                return Some(path);
            }
            self.data.as_mut()?.random.swap_remove(index);
        }
    }
    pub fn failed_load(&mut self, message: &'static str) -> Option<PathBuf> {
        let retry = self.random_pick;
        if let Some(i) = self.candidate.take()
            && let Some(d) = self.data.as_mut()
        {
            d.pack.rows[i]
                .failed
                .store(true, std::sync::atomic::Ordering::Relaxed);
            d.random.retain(|&id| id != i);
        }
        self.reject_selection(message);
        if retry { self.random_replay() } else { None }
    }
    pub fn accept_selection(&mut self) {
        self.candidate = None;
        self.random_pick = false;
        self.opened = None;
        if let Some(data) = self.data.as_mut() {
            data.cache.schedule(&[]);
        }
    }
    pub fn reject_selection(&mut self, message: &'static str) {
        self.selected = false;
        self.random_pick = false;
        self.notice = Some((message, Instant::now() + Duration::from_secs(4)));
        self.dirty = true;
    }
    fn refresh(&mut self) {
        if let Some(data) = self.data.as_mut() {
            data.filter(&self.ui)
        }
        self.ui.scroll = 0.;
        self.ui.target = 0.;
        self.ui.hot = None;
        self.ui.hits.get_mut().clear();
    }
    fn hit(&self) -> Option<Hit> {
        let (x, y) = self.ui.mouse;
        self.ui
            .hits
            .borrow()
            .iter()
            .rev()
            .find(|(_, [a, b, w, h])| x >= *a && x < a + w && y >= *b && y < b + h)
            .map(|p| p.0)
    }
    fn click(&mut self, hit: Hit) -> Option<PathBuf> {
        self.notice = None;
        self.error.clear();
        self.ui.focus = hit == Hit::Search;
        if self.ui.menu && !matches!(hit, Hit::Order(_) | Hit::Sort) {
            self.ui.menu = false;
            return None;
        }
        match hit {
            Hit::Dismiss => {}
            Hit::Back => self.closing = Some(Instant::now()),
            Hit::Search => {}
            Hit::Clear => {
                self.ui.query.clear();
                self.refresh()
            }
            Hit::Sort => self.ui.menu = !self.ui.menu,
            Hit::Order(n) => {
                self.ui.menu = false;
                self.ui.sort = n;
                self.refresh()
            }
            Hit::Random => return self.random_replay(),
            Hit::Tile(i) => return self.select(i),
            Hit::Save(i) => {
                let d = self.data.as_mut()?;
                let key = &d.pack.rows[i].file;
                if !d.stars.remove(key) {
                    d.stars.insert(key.clone());
                }
                if fs::write(&d.bookmarks, serde_json::to_vec(&d.stars).ok()?).is_err() {
                    self.error = "Could not save bookmarks".into()
                }
                if self.ui.saved {
                    self.refresh()
                }
            }
            Hit::Saved | Hit::All | Hit::Family(_) => {
                self.ui.saved = hit == Hit::Saved;
                self.ui.tab = if let Hit::Family(i) = hit {
                    Some(i)
                } else {
                    None
                };
                if hit == Hit::All {
                    self.ui.rail = 0
                }
                self.refresh()
            }
            Hit::Arrow(dir) => {
                let n = self.data.as_ref()?.families.len();
                let step = self
                    .ui
                    .hits
                    .borrow()
                    .iter()
                    .filter(|(k, _)| matches!(k, Hit::Family(_)))
                    .count()
                    .max(1);
                if dir < 0 || self.ui.rail + step < n {
                    self.ui.rail = self
                        .ui
                        .rail
                        .saturating_add_signed(dir as isize * step as isize)
                }
            }
            Hit::Scroll => {
                self.ui.drag = true;
                self.drag()
            }
        }
        None
    }
    fn drag(&mut self) {
        if let Some((_, [_, y, _, h])) = self.ui.hits.borrow().iter().find(|p| p.0 == Hit::Scroll) {
            let thumb = grid::thumb(*h, self.ui.max);
            self.ui.target = ((self.ui.mouse.1 - y - thumb / 2) as f32 / (h - thumb).max(1) as f32)
                .clamp(0., 1.)
                * self.ui.max;
            self.ui.scroll = self.ui.target;
        }
    }
    fn context_target(&self) -> Option<usize> {
        if self.offset != 0 || self.ui.menu {
            return None;
        }
        match self.hit()? {
            Hit::Tile(i) | Hit::Save(i) => Some(i),
            _ => None,
        }
    }
    pub fn input(
        &mut self,
        event: Event,
        hwnd: windows_sys::Win32::Foundation::HWND,
    ) -> Option<PathBuf> {
        if self.closing.is_some() {
            return None;
        }
        self.dirty = true;
        match event {
            Event::LostFocus | Event::MouseLeave => {
                self.ui.drag = false;
                self.ui.context = None;
                self.ui.mouse = (-1, -1)
            }
            Event::MouseMove(x, y) => {
                self.ui.mouse = (x, y);
                if self.ui.drag {
                    self.drag()
                }
            }
            Event::Down(c, x, y) if c.key() == VK_RBUTTON => {
                self.ui.mouse = (x, y);
                self.ui.context = self.context_target();
                self.ui.target = self.ui.scroll;
            }
            Event::Up(c, x) if c.key() == VK_RBUTTON => {
                self.ui.mouse.0 = x;
                if let Some(id) = self.ui.context.take()
                    && self.context_target() == Some(id)
                    && let Some(path) = self.recording_path(id)
                    && crate::platform::file_menu(hwnd, x, self.ui.mouse.1, &path).is_err()
                {
                    self.notice = Some((
                        "Could not show the recording in Explorer.",
                        Instant::now() + Duration::from_secs(4),
                    ));
                }
            }
            Event::Down(c, x, y) if c.primary_button() => {
                self.ui.mouse = (x, y);
                if self.offset == 0
                    && let Some(hit) = self.hit()
                {
                    return self.click(hit);
                }
                self.ui.focus = false;
                self.ui.menu = false;
            }
            Event::Up(..) => self.ui.drag = false,
            Event::MouseWheel { delta, .. } => {
                self.ui.menu = false;
                self.ui.target -= delta as f32 * 1.35
            }
            Event::Key(c, _) => match c.key() {
                VK_ESCAPE if self.ui.menu => self.ui.menu = false,
                VK_ESCAPE => self.closing = Some(Instant::now()),
                VK_HOME => self.ui.target = 0.,
                VK_END => self.ui.target = self.ui.max,
                VK_NEXT => self.ui.target += 620.,
                VK_PRIOR => self.ui.target -= 620.,
                VK_DOWN => self.ui.target += 130.,
                VK_UP => self.ui.target -= 130.,
                VK_RETURN if self.ui.focus => {
                    let i = *self.data.as_ref()?.shown.first()?;
                    return self.select(i);
                }
                _ => {}
            },
            Event::Character('/') if !self.ui.focus => self.ui.focus = true,
            Event::Character(ch) if self.ui.focus => {
                match ch {
                    '\x08' => {
                        self.ui.query.pop();
                    }

                    c if !c.is_control() && self.ui.query.len() < 256 => self.ui.query.push(c),
                    _ => return None,
                }
                self.refresh()
            }
            _ => {}
        }
        None
    }
    pub fn prepare(&mut self, w: i32, h: i32) -> bool {
        if let Some(update) = self
            .loading
            .as_ref()
            .and_then(|m| m.try_lock().ok()?.take())
        {
            match update {
                Ok(mut data) => {
                    if let Some(prev) = self.data.as_mut() {
                        data.cache.reuse(&mut prev.cache, &prev.pack, &data.pack);
                        data.stars = std::mem::take(&mut prev.stars);
                        self.ui.tab = self.ui.tab.and_then(|i| {
                            data.families.iter().position(|f| f.0 == prev.families[i].0)
                        });
                        self.ui.rail = self.ui.rail.min(data.families.len().saturating_sub(1));
                    }
                    if self.ui.saved
                        || self.ui.tab.is_some()
                        || self.ui.sort != 0
                        || !self.ui.query.is_empty()
                    {
                        data.filter(&self.ui)
                    }
                    self.ui.hits.get_mut().clear();
                    self.ui.context = None;
                    self.data = Some(data);
                    self.error.clear()
                }
                Err(e) => self.error = e,
            }
            self.dirty = true
        }
        let now = Instant::now();
        if self.notice.is_some_and(|(_, until)| now >= until) {
            self.notice = None;
            self.dirty = true;
        }
        let dt = self
            .last
            .replace(now)
            .map_or(0., |t| now.duration_since(t).as_secs_f32());
        let ease = |start: Instant| {
            (1. - now.duration_since(start).as_secs_f32() / 0.24)
                .clamp(0., 1.)
                .powi(3)
        };
        let shift = if let Some(close) = self.closing {
            let value = 1. - ease(close);
            if value >= 1. {
                self.opened = None;
                self.closing = None;
                if let Some(d) = &mut self.data {
                    d.cache.schedule(&[]);
                }
                return true;
            }
            value
        } else {
            ease(self.opened.unwrap())
        };
        let offset = (h as f32 * shift).round() as i32;
        self.dirty |= offset != self.offset;
        self.offset = offset;
        self.busy = offset != 0 || self.closing.is_some();
        if let Some(data) = &mut self.data {
            let layout = grid::Layout::new(w, h, data.shown.len());
            let ui = &mut self.ui;
            if ui.width != layout.width {
                ui.width = layout.width;
                self.dirty = true
            }
            ui.max = layout.max;
            ui.target = ui.target.clamp(0., ui.max);
            let old = ui.scroll;
            let dt = dt.min(0.032);
            ui.scroll += (ui.target - ui.scroll) * (1. - (-17. * dt).exp());
            if (ui.target - ui.scroll).abs() < 0.45 {
                ui.scroll = ui.target
            }
            self.dirty |= ui.scroll != old;
            self.busy |= ui.scroll != ui.target;
            let (changed, pending) = layout.update(data, ui);
            self.dirty |= changed;
            self.busy |= pending;
        }
        std::mem::take(&mut self.dirty)
    }
    pub fn present(&self, window: &mut Window, w: i32, h: i32) {
        let paint = |dc| self.paint(dc, w, h);
        if !window.present_gpu(
            h,
            true,
            |canvas| {
                canvas.clear();
                Some(ow_themes::Viewport {
                    width: w as _,
                    height: h as _,
                    center: (0, 0),
                    zoom_256: 256,
                    hud: false,
                    hud_percent: 0,
                })
            },
            paint,
        ) {
            window.present(&[BG], (1, 1), h, true, paint)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejected_selection_preserves_library() {
        let mut library = Library {
            opened: Some(Instant::now()),
            selected: true,
            ..Default::default()
        };
        library.ui.query = "mission".into();
        library.ui.scroll = 470.;
        library.reject_selection("Unsupported");
        assert!(library.active() && !library.selected && library.notice.is_some());
        assert_eq!(library.ui.query, "mission");
        assert_eq!(library.ui.scroll, 470.);
        library.click(Hit::Back);
        assert!(library.closing.is_some());
    }
    #[test]
    fn random_respects_filter_and_ignores_unsupported_or_rejected_rows() {
        let rows = [true, false, true, true].map(|supported| {
            Arc::new(cache::Row {
                supported,
                ..Default::default()
            })
        });
        rows[2]
            .failed
            .store(true, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(random_candidates(&rows, &[1, 2, 3]), vec![3]);
        assert!(random_candidates(&rows, &[1, 2]).is_empty());
    }
    #[test]
    fn layout_boundaries() {
        for width in [304, 390, 780, 1280, 1440, 1920, 2560, 3840] {
            let l = grid::Layout::new(width, 820, 11007);
            assert!(l.tiles(0., 11007, 0).count() < 50);
            assert_eq!(l.tiles(l.max, 11007, 0).last().unwrap().0, 11006);
            assert_eq!(l.tiles(0., 0, 2).count(), 0);
        }
    }
    #[test]
    #[ignore = "Requires a local User directory in OW_LIBRARY_TEST and an interactive desktop"]
    fn scroll_library() {
        let user = PathBuf::from(std::env::var_os("OW_LIBRARY_TEST").unwrap());
        let lang = ow_scene::Language::english();
        let mut window = Window::new(&lang, 1280, 820).unwrap();
        window.show(None, &lang);
        let (w, h) = window.size();
        let mut library = Library::default();
        let start = Instant::now();
        let base = user.parent().unwrap().parent().unwrap();
        library.start(&user, &base.join("User/Games"), Some(base));
        library.open(&user);
        loop {
            window.events();
            library.prepare(w, h);
            assert!(library.error.is_empty(), "{}", library.error);
            if let Some(data) = &library.data
                && data.total == data.pack.rows.len()
            {
                let layout = grid::Layout::new(w, h, data.shown.len());
                if layout.tiles(0., data.shown.len(), 0).all(|(i, _, _)| {
                    data.cache
                        .get(Key(data.shown[i], layout.width, 0))
                        .is_some()
                }) {
                    break;
                }
            }
            assert!(start.elapsed() < Duration::from_secs(420));
            std::thread::sleep(Duration::from_millis(2));
        }
        let loaded = start.elapsed();
        library.opened = Some(start - Duration::from_secs(1));
        library.prepare(w, h);
        library.present(&mut window, w, h);
        let mut frames = vec![];
        let mut misses = 0;
        for i in 1..=240 {
            window.events();
            let before = Instant::now();
            library.ui.target = (i * 30) as f32;
            library.prepare(w, h);
            library.present(&mut window, w, h);
            frames.push(before.elapsed());
            let data = library.data.as_ref().unwrap();
            let l = grid::Layout::new(w, h, data.shown.len());
            misses += l
                .tiles(library.ui.scroll, data.shown.len(), 0)
                .filter(|(k, _, _)| data.cache.get(Key(data.shown[*k], l.width, 0)).is_none())
                .count();
            window.wait_frame(Duration::from_micros(16667).saturating_sub(before.elapsed()));
        }
        frames.sort();
        println!(
            "{w}x{h} first visible covers {loaded:?}, submit median {:?} p95 {:?}, missing tiles {misses}",
            frames[120], frames[227]
        );
        let d = library.data.as_ref().unwrap();
        let size = d.pack.rows.len();
        assert_eq!(
            d.families.iter().map(|x| x.1).sum::<usize>(),
            d.pack.rows.len()
        );
        let count = d.families[0].1;
        library.click(Hit::Family(0));
        assert_eq!(library.data.as_ref().unwrap().shown.len(), count);
        library.click(Hit::All);
        assert_eq!(library.data.as_ref().unwrap().shown.len(), size);
        library.click(Hit::Order(0));
        let data = library.data.as_ref().unwrap();
        assert!(
            data.shown
                .windows(2)
                .all(|pair| data.pack.rows[pair[0]].date >= data.pack.rows[pair[1]].date)
        );
    }
}
