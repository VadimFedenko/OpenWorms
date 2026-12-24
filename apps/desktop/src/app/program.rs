// SPDX-License-Identifier: 0BSD
//! One in-flight frame and one replaceable pending frame per restricted runner.
use super::*;
use ow_themes::external::GraphicsRecipe;
use ow_themes::{
    Viewport,
    contours::{self as shapes, FrameContours},
};
use std::io::Read;
use std::os::windows::{ffi::OsStrExt, process::CommandExt};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{Receiver, SyncSender};

struct Failure {
    key: &'static str,
    detail: String,
}

impl Failure {
    fn new(key: &'static str) -> Self {
        Self {
            key,
            detail: String::new(),
        }
    }

    fn detail(key: &'static str, detail: impl ToString) -> Self {
        Self {
            key,
            detail: detail.to_string(),
        }
    }

    fn localized(&self, language: &Language) -> String {
        language.message(self.key, &[("error", &self.detail)])
    }
}

type Reply<T> = std::result::Result<T, Failure>;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    epoch: u64,
    tick: usize,
    view: Viewport,
}

struct Job {
    key: Key,
    poses: Vec<i32>,
}

struct ChildGuard(Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        use windows_sys::Win32::{
            Foundation::CloseHandle,
            System::Threading::{OpenEventW, SetEvent},
        };
        let name: Vec<_> =
            std::ffi::OsStr::new(&format!("Local\\OpenWorms.Graphics.Cancel.{}", self.0.id()))
                .encode_wide()
                .chain([0])
                .collect();
        let limit = Instant::now() + Duration::from_secs(5);
        let mut signalled = false;
        while Instant::now() < limit {
            if self.0.try_wait().ok().flatten().is_some() {
                return;
            }
            if !signalled {
                // SAFETY: the name is NUL-terminated; this process only signals its own launcher.
                unsafe {
                    let event = OpenEventW(0x0002, 0, name.as_ptr());
                    if !event.is_null() {
                        signalled = SetEvent(event) != 0;
                        CloseHandle(event);
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }
}

fn ipc(
    mut out: ChildStdin,
    mut input: ChildStdout,
    module: &[u8],
    jobs: Receiver<Job>,
    result: &SyncSender<Reply<Vec<i32>>>,
) -> Reply<()> {
    let io = |error| Failure::detail("notice.program_helper_io", error);
    out.write_all(&(module.len() as u32).to_le_bytes())
        .map_err(io)?;
    out.write_all(module).map_err(io)?;
    let mut tag = [0];
    input.read_exact(&mut tag).map_err(io)?;
    if tag != *b"R" {
        return Err(Failure::new("notice.program_helper_admission"));
    }
    if result.send(Ok(vec![])).is_err() {
        return Ok(());
    }
    for job in jobs {
        let n = job.poses.len() / 3;
        let mut bytes = Vec::with_capacity(1 + 12 * n);
        bytes.push(n as u8);
        for value in job.poses {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        out.write_all(&bytes).map_err(io)?;
        let mut commands = vec![0; 104 * n];
        input.read_exact(&mut commands).map_err(io)?;
        let words = commands
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(i32::from_le_bytes)
            .collect();
        if result.send(Ok(words)).is_err() {
            break;
        }
    }
    Ok(())
}

enum Response {
    Consent(String),
    Data(GraphicsRecipe),
    Ready(GraphicsRecipe),
    Frame(Key, Vec<i32>),
    Failed(Failure),
}

struct Runner {
    path: PathBuf,
    tx: SyncSender<Job>,
    rx: Receiver<Response>,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    ready: bool,
    in_flight: Option<Key>,
    pending: Option<Job>,
    loaded: Option<GraphicsRecipe>,
    approve: Option<SyncSender<()>>,
    approved_next: bool,
    missed: Option<Instant>,
}

impl Drop for Runner {
    fn drop(&mut self) {
        self.cancel
            .store(true, std::sync::atomic::Ordering::Release);
    }
}

fn supervise(
    path: &Path,
    ui_jobs: Receiver<Job>,
    ui_results: &SyncSender<Response>,
    stop: &std::sync::atomic::AtomicBool,
    permission: Receiver<()>,
) -> Reply<()> {
    use std::sync::atomic::Ordering::Acquire;
    let (recipe, module) = openworms_desktop::style::pick(path)
        .map_err(|error| Failure::detail("notice.program_pack_invalid", error))?;
    if stop.load(Acquire) {
        return Ok(());
    }
    let Some(module) = module else {
        let _ = ui_results.try_send(Response::Data(recipe));
        return Ok(());
    };
    if ui_results
        .try_send(Response::Consent(recipe.name.clone()))
        .is_err()
        || permission.recv().is_err()
        || stop.load(Acquire)
    {
        return Ok(());
    }
    let launcher = env::current_exe()
        .map_err(|e| Failure::detail("notice.program_helper_failed", e))?
        .with_file_name("graphics-runtime")
        .join("ow-graphics-launch.exe");
    let child = Command::new(launcher)
        .arg(std::process::id().to_string())
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| Failure::detail("notice.program_helper_failed", e))?;
    let mut process = ChildGuard(child);
    let out = process
        .0
        .stdin
        .take()
        .ok_or_else(|| Failure::new("notice.program_helper_pipe"))?;
    let input = process
        .0
        .stdout
        .take()
        .ok_or_else(|| Failure::new("notice.program_helper_pipe"))?;
    let (to_ipc, work) = mpsc::sync_channel(1);
    let (from_ipc, replies) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        if let Err(e) = ipc(out, input, &module, work, &from_ipc) {
            let _ = from_ipc.send(Err(e));
        }
    });
    let poll = |budget: Duration| -> Reply<Option<Vec<i32>>> {
        let end = Instant::now() + budget;
        loop {
            if stop.load(Acquire) {
                return Ok(None);
            }
            match replies.recv_timeout(Duration::from_millis(8)) {
                Ok(reply) => return reply.map(Some),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(Failure::new("notice.program_helper_stopped"));
                }
                Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() >= end => {
                    return Err(Failure::new("notice.program_helper_timeout"));
                }
                _ => {}
            }
        }
    };
    if poll(Duration::from_secs(4))?.is_none() {
        return Ok(());
    }
    if ui_results.try_send(Response::Ready(recipe)).is_err() {
        return Ok(());
    }
    while !stop.load(Acquire) {
        let job = match ui_jobs.recv_timeout(Duration::from_millis(8)) {
            Ok(j) => j,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            _ => break,
        };
        let key = job.key;
        let words = if job.poses.is_empty() {
            vec![]
        } else {
            to_ipc
                .try_send(job)
                .map_err(|_| Failure::new("notice.program_helper_busy"))?;
            let Some(words) = poll(Duration::from_secs(1))? else {
                return Ok(());
            };
            words
        };
        if ui_results.try_send(Response::Frame(key, words)).is_err() {
            break;
        }
    }
    Ok(())
}

impl Runner {
    fn new(path: PathBuf) -> Self {
        let (tx, jobs) = mpsc::sync_channel(1);
        let (results, rx) = mpsc::sync_channel(2);
        let (approve, permission) = mpsc::sync_channel(1);
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop = cancel.clone();
        let source = path.clone();
        std::thread::spawn(move || {
            if let Err(e) = supervise(&source, jobs, &results, &stop, permission) {
                let _ = results.try_send(Response::Failed(e));
            }
        });
        Self {
            path,
            tx,
            rx,
            cancel,
            ready: false,
            in_flight: None,
            pending: None,
            loaded: None,
            approve: Some(approve),
            approved_next: false,
            missed: None,
        }
    }
    fn enqueue(&mut self, job: Job) {
        if !self.ready {
            return;
        }
        if self.in_flight == Some(job.key) {
            self.pending = None;
            return;
        }
        self.pending = Some(job);
        self.kick();
    }
    fn kick(&mut self) {
        if self.in_flight.is_some() {
            return;
        }
        if let Some(job) = self.pending.take() {
            let key = job.key;
            if self.tx.try_send(job).is_ok() {
                self.in_flight = Some(key);
            }
        }
    }
    fn next(&mut self, current: Option<Key>) -> Option<Response> {
        loop {
            match self.rx.try_recv() {
                Ok(Response::Ready(pack)) => {
                    self.ready = true;
                    self.loaded = Some(pack);
                }
                Ok(Response::Frame(key, words)) => {
                    let matched = self.in_flight.take() == Some(key) && current == Some(key);
                    if matched {
                        self.missed = None;
                        return Some(Response::Frame(key, words));
                    }
                    if current.is_some_and(|c| c.epoch == key.epoch && c.view == key.view) {
                        let start = *self.missed.get_or_insert_with(Instant::now);
                        if start.elapsed() > Duration::from_secs(2) {
                            return Some(Response::Failed(Failure::new(
                                "notice.program_helper_deadline",
                            )));
                        }
                    } else {
                        self.missed = None;
                    }
                }
                Ok(value) => return Some(value),
                Err(mpsc::TryRecvError::Disconnected) => {
                    return Some(Response::Failed(Failure::new(
                        "notice.program_loader_stopped",
                    )));
                }
                Err(mpsc::TryRecvError::Empty) => return None,
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Programs {
    epoch: u64,
    candidate: Option<Runner>,
    active: Option<Runner>,
    frame: Option<Key>,
    stopped: bool,
    pixels: Vec<u32>,
    source: (usize, usize),
    pub(super) banner: String,
    imported: Option<PathBuf>,
}

impl Programs {
    pub(super) fn start(&mut self, path: PathBuf, language: &Language) {
        self.banner = language.message(
            "notice.program_preview",
            &[(
                "name",
                &path.file_name().unwrap_or_default().to_string_lossy(),
            )],
        );
        self.candidate = Some(Runner::new(path));
    }
    pub(super) fn overrides(&self) -> bool {
        self.has_work() || self.stopped || self.imported.is_some()
    }
    pub(super) fn cancel_preview(&mut self) {
        if self.candidate.take().is_some() {
            self.banner.clear();
        }
    }
    pub(super) fn reload(&mut self, language: &Language) -> bool {
        if let Some(path) = self
            .candidate
            .as_ref()
            .or(self.active.as_ref())
            .map(|r| r.path.clone())
            .or_else(|| self.imported.clone())
        {
            self.start(path, language);
            true
        } else {
            false
        }
    }
    pub(super) fn has_work(&self) -> bool {
        self.active.is_some() || self.candidate.is_some()
    }
    pub(super) fn invalidate(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.frame = None;
    }
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }
}

impl Session {
    #[allow(clippy::too_many_lines)]
    pub(super) fn advance_program(&mut self, window: &Window, w: i32, top: i32) {
        if !self.programs.has_work() {
            return;
        }
        if let Some(r) = &mut self.programs.candidate
            && std::mem::take(&mut r.approved_next)
            && let Some(permission) = r.approve.take()
        {
            // Events have been handled since the consent dialog returned.
            let _ = permission.try_send(());
        }
        self.playback.prepare_prediction();
        let key = (self.playback.target().is_none()
            && !matches!(self.drag, Some(PlayerDrag::Scrub)))
        .then(|| Key {
            epoch: self.programs.epoch,
            tick: if self.playback.playing_locally() {
                self.playback.world().frame().0 as usize
            } else {
                self.playback.position()
            },
            view: self.playback.viewport(),
        });
        let mut ready = None;
        if let Some(r) = &mut self.programs.active {
            match r.next(key) {
                Some(Response::Frame(k, words)) => {
                    let scene = self.playback.visible_scene();
                    match FrameContours::prepare(&scene, k.view, &words) {
                        Ok(frame) => ready = Some((k, frame)),
                        Err(e) => {
                            self.programs.active = None;
                            self.programs.stopped = true;
                            self.programs.pixels.clear();
                            self.programs.banner = self
                                .language
                                .message("notice.program_stopped", &[("error", e)]);
                            self.screen_redraw_pending = true;
                        }
                    }
                }
                Some(Response::Failed(e)) => {
                    self.programs.active = None;
                    self.programs.stopped = true;
                    self.programs.frame = None;
                    self.programs.pixels.clear();
                    self.programs.banner = self.language.message(
                        "notice.program_stopped",
                        &[("error", &e.localized(&self.language))],
                    );

                    self.screen_redraw_pending = true;
                }
                _ => {}
            }
        }
        let preview = self.programs.candidate.as_mut().and_then(|r| r.next(key));
        if let Some(reply) = preview {
            let prepare = match reply {
                Response::Failed(e) => Err(e.localized(&self.language).into()),
                Response::Data(recipe) => Ok(Some((recipe, None))),
                Response::Consent(name) => {
                    let approved =
                        platform::confirm_graphics_program(window.handle, &name, &self.language);
                    self.last = Instant::now();
                    if approved {
                        if let Some(r) = &mut self.programs.candidate {
                            r.approved_next = true;
                        }
                    } else {
                        self.programs.cancel_preview();
                    }
                    self.screen_redraw_pending = true;
                    return;
                }
                Response::Ready(_) => unreachable!("admitted program is retained by its runner"),
                Response::Frame(k, words) => {
                    let scene = self.playback.visible_scene();
                    FrameContours::prepare(&scene, k.view, &words)
                        .map_err(Into::into)
                        .map(|frame| {
                            self.programs
                                .candidate
                                .as_mut()
                                .and_then(|r| r.loaded.take())
                                .map(|p| (p, Some((k, frame))))
                        })
                }
            };
            let outcome: Result<_> = prepare.and_then(|selected| {
                selected
                    .map(|(recipe, frame)| {
                        let mut pack =
                            self.presentation
                                .prepare(recipe, &self.language, &self.playback)?;
                        self.playback.preview_graphics(&mut *pack.0)?;
                        Ok((pack, frame))
                    })
                    .transpose()
            });
            match outcome {
                Err(e) => {
                    self.programs.candidate = None;
                    self.programs.banner = self
                        .language
                        .message("notice.program_refused", &[("error", &e.to_string())]);

                    self.screen_redraw_pending = true;
                }
                Ok(Some(((pack, background), geometry))) => {
                    self.playback.replace_graphics(pack);
                    self.background_visible = background;
                    let level = if background {
                        self.playback.detail().max(1)
                    } else {
                        0
                    };
                    self.playback.set_detail(level);
                    self.active_graphics_pack_index = None;
                    self.programs.pixels.clear();
                    self.programs.stopped = false;
                    self.programs.banner.clear();
                    if geometry.is_some() {
                        self.programs.active = self.programs.candidate.take();
                        self.programs.imported = None;
                    } else {
                        let file = self.programs.candidate.as_ref().map(|r| r.path.clone());
                        self.programs.clear();
                        if let Some(path) = &file {
                            self.remember_graphics(path.to_string_lossy().into_owned(), window);
                        }
                        self.programs.imported = file;
                    }
                    ready = geometry;
                    self.screen_redraw_pending = true;
                }
                _ => {}
            }
        }
        if let Some((key, frame)) = ready {
            let (pixels, source) =
                frame.render(|| self.playback.draw_window(w as usize, top as usize, 65536));
            self.programs.pixels.clear();
            self.programs.pixels.extend_from_slice(pixels);
            self.programs.source = source;
            self.programs.frame = Some(key);
            self.screen_redraw_pending = true;
        }
        if let Some(key) = key {
            let enqueue = |r: &mut Runner| {
                let scene = self.playback.visible_scene();
                let poses = shapes::poses(&scene, key.view);
                if r.loaded.is_some() && poses.is_empty() {
                    return;
                }
                r.enqueue(Job { key, poses });
            };
            if let Some(r) = &mut self.programs.candidate
                && r.ready
            {
                enqueue(r);
            }
            if self.programs.frame != Some(key)
                && let Some(r) = &mut self.programs.active
            {
                enqueue(r);
            }
        }
    }

    pub(super) fn program_pixels(&self) -> Option<(&[u32], (usize, usize))> {
        if self.programs.active.is_none() && !self.programs.stopped {
            return None;
        }
        Some(if self.programs.pixels.is_empty() {
            (&[0], (1, 1))
        } else {
            (&self.programs.pixels, self.programs.source)
        })
    }
}
