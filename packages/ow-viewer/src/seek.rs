// SPDX-License-Identifier: 0BSD
#[cfg(feature = "index")]
use super::OwnedVisual;
use super::{
    Camera, DisplayHistory, GraphicsPack, Presentation, RoundAnnouncement, RoundWorld,
    VisualEffect, camera::FollowProjection, chat::ChatHistory,
};
use ow_playback::PlaybackPoint;
#[cfg(feature = "index")]
use ow_playback::{PlaybackEnd, PlaybackSession, ReplayAdvanceResult};
use std::collections::VecDeque;
#[cfg(feature = "index")]
use std::{
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
    time::{Duration, Instant},
};

const SEEK_POINT_INTERVAL: usize = 60 * 50;

/// Saved playback and presentation state at a position in one recording.
/// The underlying world is independent of the currently displayed world.
pub struct ViewerSeekPoint {
    #[cfg(feature = "index")]
    batch: Option<Box<super::timeline::Timeline>>,
    #[cfg(feature = "index")]
    terminal: bool,
    player: PlaybackPoint,
    position: usize,
    outcome: Option<ow_types::MatchOutcome>,
    round_announcements: Vec<RoundAnnouncement>,
    effects: Vec<VisualEffect>,
    display_history: DisplayHistory,
    chat: ChatHistory,
    camera: Option<Camera>,
}

impl ViewerSeekPoint {
    pub fn position(&self) -> usize {
        self.position
    }
}

#[cfg(feature = "index")]
struct CameraSeekSample {
    position: usize,
    camera: Camera,
}

#[cfg(feature = "index")]
struct CameraIndex {
    primary: Option<FollowProjection>,
    current: Option<FollowProjection>,
    end: PlaybackEnd,
    interval: usize,
    job: CameraJob,
    points: Vec<CameraSeekSample>,
}

#[cfg(feature = "index")]
enum CameraJob {
    Idle,
    Waiting(Instant),
    Running(IndexUpdates<CameraSeekSample>),
}

#[cfg(feature = "index")]
impl CameraIndex {
    fn poll(
        &mut self,
        projection: Option<FollowProjection>,
        now: Instant,
        capacity: usize,
    ) -> bool {
        if self.current != projection {
            self.current = projection;
            self.points.clear();
            // Dropping the receiver also cancels a scan between samples.
            self.job = if projection.is_some() && projection != self.primary {
                CameraJob::Waiting(now + Duration::from_millis(180))
            } else {
                CameraJob::Idle
            };
        }
        match &self.job {
            CameraJob::Waiting(at) if now >= *at => true,
            CameraJob::Running(updates) => {
                for _ in 0..4 {
                    match updates.try_recv() {
                        Ok(point) => {
                            insert_index(&mut self.points, point, capacity, |p| p.position)
                        }
                        Err(mpsc::TryRecvError::Disconnected) => {
                            self.job = CameraJob::Idle;
                            break;
                        }
                        Err(mpsc::TryRecvError::Empty) => break,
                    }
                }
                false
            }
            _ => false,
        }
    }
}

pub(super) struct History {
    recent: VecDeque<ViewerSeekPoint>,
    indexed: Vec<ViewerSeekPoint>,
    recent_capacity: usize,
    index_capacity: usize,
    #[cfg(feature = "index")]
    camera_index: Option<CameraIndex>,
}

impl History {
    fn point_bytes(world: &RoundWorld) -> usize {
        let mask = &world.state().landscape.collision_mask;
        // Allow for artwork, collision/visibility masks, tasks and resources.
        usize::from(mask.width()) * usize::from(mask.height()) * 3 / 2 + 2 * 1024 * 1024
    }
    pub(super) fn new(world: &RoundWorld) -> Self {
        let bytes = Self::point_bytes(world);
        Self {
            recent: VecDeque::new(),
            indexed: Vec::new(),
            recent_capacity: (96 * 1024 * 1024 / bytes).min(16),
            index_capacity: (192 * 1024 * 1024 / bytes).saturating_sub(2).min(128),
            #[cfg(feature = "index")]
            camera_index: None,
        }
    }

    #[cfg(feature = "index")]
    fn interval(&self, estimated_replay_positions: usize) -> usize {
        estimated_replay_positions
            .div_ceil(self.index_capacity.saturating_sub(2).max(1))
            .max(SEEK_POINT_INTERVAL)
            .div_ceil(SEEK_POINT_INTERVAL)
            .saturating_mul(SEEK_POINT_INTERVAL)
    }

    fn camera_at(&self, position: usize, projection: Option<FollowProjection>) -> Option<&Camera> {
        let projection = Some(projection?);
        // Prefer a camera from the foreground, but not at the expense of
        // dropping an equally placed index sample when recent history has no camera.
        let primary = self
            .indexed
            .binary_search_by_key(&position, |p| p.position)
            .ok()
            .map(|i| &self.indexed[i]);
        if let Some(camera) = self
            .recent
            .iter()
            .filter(|p| p.position == position)
            .chain(primary)
            .filter_map(|p| p.camera.as_ref())
            .find(|camera| camera.follow_projection() == projection)
        {
            return Some(camera);
        }
        #[cfg(not(feature = "index"))]
        {
            None
        }
        #[cfg(feature = "index")]
        {
            let index = self.camera_index.as_ref()?;
            if index.current != projection {
                return None;
            }
            let i = index
                .points
                .binary_search_by_key(&position, |p| p.position)
                .ok()?;
            Some(&index.points[i].camera)
        }
    }
}

fn insert_index<T>(points: &mut Vec<T>, point: T, capacity: usize, position: impl Fn(&T) -> usize) {
    // Keep the whole recording covered even when it outlasts the initial estimate.
    let at = position(&point);
    if capacity == 0 || points.last().is_some_and(|p| position(p) >= at) {
        return;
    }
    if points.len() == capacity {
        let remove = (0..points.len())
            .min_by_key(|&i| {
                let previous = i.checked_sub(1).map_or(0, |j| position(&points[j]));
                let next = points.get(i + 1).map_or(at, &position);
                next - previous
            })
            .unwrap();
        points.remove(remove);
    }
    points.push(point);
}

impl<
    G: GraphicsPack,
    W: std::ops::DerefMut<Target = RoundWorld>,
    R: std::ops::Deref<Target = ow_formats::Replay>,
> Presentation<G, W, R>
{
    fn capture_seek_point(&self) -> ViewerSeekPoint {
        ViewerSeekPoint {
            #[cfg(feature = "index")]
            batch: None,
            #[cfg(feature = "index")]
            terminal: self.ended,
            player: self
                .player
                .checkpoint()
                .expect("only accepted steps enter history"),
            position: self.position,
            outcome: self.outcome,
            round_announcements: self.round_announcements.clone(),
            effects: self.effects.clone(),
            display_history: self.display_history.clone(),
            chat: self.chat.clone(),
            camera: (self.camera_history_exact && self.camera.follow_projection().is_some())
                .then(|| self.camera.clone()),
        }
    }

    pub(super) fn opening_camera(&self) -> Camera {
        let mut camera = Camera::new(self.initial.world());
        if let Some(projection) = self.camera.follow_projection() {
            camera.set_follow_projection(projection);
        }
        camera
    }
}
#[cfg(feature = "index")]
impl<G: GraphicsPack> OwnedVisual<G> {
    /// Build seek points with the viewer's opening camera projection.
    pub fn start_replay_index(
        &mut self,
        end: PlaybackEnd,
        estimated_steps: usize,
        spawn: IndexSpawner,
    ) -> Option<IndexUpdates<ReplayIndexUpdate>> {
        if self.seek_history.index_capacity == 0 {
            return None;
        }
        let interval = self.seek_history.interval(estimated_steps);
        let camera = if self.position == 0 && self.camera.follow_projection().is_some() {
            self.camera.clone()
        } else {
            self.opening_camera()
        };
        self.seek_history.camera_index = Some(CameraIndex {
            primary: camera.follow_projection(),
            current: self.camera.follow_projection(),
            end,
            interval,
            job: CameraJob::Idle,
            points: Vec::new(),
        });
        spawn_index(
            spawn,
            self.player.scan(&self.initial, end)?,
            interval,
            camera,
            capture_replay_point,
            Some(ReplayIndexUpdate::Finished),
            Some(ReplayIndexUpdate::Failed),
        )
    }

    /// Replace the small camera index after zoom or layout changes settle.
    /// The world checkpoints remain usable; no second set of worlds is stored.
    pub fn poll_camera_index(&mut self, now: Instant, spawn: IndexSpawner) {
        let projection = self.camera.follow_projection();
        let capacity = self.seek_history.index_capacity;
        let Some(index) = &mut self.seek_history.camera_index else {
            return;
        };
        if !index.poll(projection, now, capacity) {
            return;
        }
        let (end, interval) = (index.end, index.interval);
        let Some(source) = self.player.scan(&self.initial, end) else {
            return;
        };
        let updates = spawn_index(
            spawn,
            source,
            interval,
            self.opening_camera(),
            |replay| CameraSeekSample {
                position: replay.position(),
                camera: replay.camera.clone(),
            },
            None,
            None,
        );
        if let Some(index) = &mut self.seek_history.camera_index {
            index.job = updates.map_or(CameraJob::Idle, CameraJob::Running);
        }
    }
}
impl<
    G: GraphicsPack,
    W: std::ops::DerefMut<Target = RoundWorld>,
    R: std::ops::Deref<Target = ow_formats::Replay>,
> Presentation<G, W, R>
{
    /// Bound foreground checkpoints by the estimated cost of a world.
    /// A zero budget still permits rewinding from the initial state.
    pub fn set_history_budget(&mut self, bytes: usize) {
        let cost = History::point_bytes(self.world());
        let history = &mut self.seek_history;
        history.recent_capacity = (bytes / cost).min(128);
        while history.recent.len() > history.recent_capacity {
            history.recent.pop_front();
        }
    }

    pub(super) fn remember_position(&mut self) {
        let history = &self.seek_history;
        if history.recent_capacity == 0
            || !self.position.is_multiple_of(SEEK_POINT_INTERVAL)
            || history.recent.iter().any(|e| e.position == self.position)
        {
            return;
        }
        let point = self.capture_seek_point();
        let history = &mut self.seek_history;
        if history.recent.len() == history.recent_capacity {
            history.recent.pop_front();
        }
        history.recent.push_back(point);
    }

    /// Accept points produced by the detached scan of this same recording.
    pub fn add_index_seek_point(&mut self, point: ViewerSeekPoint) {
        if !self.player.accepts(&point.player) {
            return;
        }
        #[cfg(feature = "index")]
        let point = {
            let mut point = point;
            if let Some(batch) = point.batch.take() {
                self.timeline.merge(*batch);
            }
            // EOF can complete the index, but is not a replay step. Reaching
            // this position must not end playback until the next advance.
            if point.terminal {
                return;
            }
            point
        };
        let history = &mut self.seek_history;
        insert_index(&mut history.indexed, point, history.index_capacity, |p| {
            p.position
        });
    }

    /// Both interactive and blocking seeks resume at the nearest available step.
    pub fn prepare_seek(&mut self, step: usize) {
        self.prepare_target(super::SeekTarget::Position(step));
    }

    pub(super) fn prepare_target(&mut self, target: super::SeekTarget) {
        use super::SeekTarget;
        let limit = match target {
            SeekTarget::NextTurn(_) => return, // Must observe each turn boundary.
            SeekTarget::Position(step) => Some(step),
            SeekTarget::End => None,
        };
        self.return_to_replay();
        let reset = self.failed.is_some()
            || limit.is_some_and(|step| step < self.position || (step == 0 && self.ended));
        let point = self
            .seek_history
            .indexed
            .iter()
            .chain(&self.seek_history.recent)
            .filter(|p| {
                limit.is_none_or(|step| p.position <= step) && (reset || p.position > self.position)
            })
            .max_by_key(|p| p.position);
        let Some(point) = point else {
            if reset {
                self.restart();
            }
            return;
        };
        #[cfg(feature = "sound")]
        if let Some(audio) = &mut self.audio {
            audio.reset();
        }
        self.player
            .restore(&point.player)
            .expect("history belongs to this session");
        self.position = point.position;
        self.outcome = point.outcome;
        self.round_announcements
            .clone_from(&point.round_announcements);
        self.ended = self.player.ended();
        self.replay_fade_start = self.ended.then_some(self.ui_ms);
        self.failed = None;
        self.previous = None;
        self.events.clear();
        self.effects.clone_from(&point.effects);
        self.display_history.clone_from(&point.display_history);
        self.chat.clone_from(&point.chat);
        self.chat.ui_ms = self.ui_ms;
        self.chat.align_notification(self.position);
        if let Some(graphics) = &mut self.graphics {
            graphics.reset();
        }
        let camera = self
            .seek_history
            .camera_at(point.position, self.camera.follow_projection());
        self.camera_history_exact = self.camera.restore_seek(self.player.world(), camera);
    }
}

/// Index messages own their seek points so the scanning thread never
/// borrows the active replay or its simulation.
#[cfg(feature = "index")]
pub enum ReplayIndexUpdate {
    SeekPoint(Box<ViewerSeekPoint>),
    Finished(usize),
    Failed(ow_playback::PlaybackError),
}

#[cfg(feature = "index")]
fn capture_replay_point(replay: &mut OwnedVisual<Box<dyn GraphicsPack>>) -> ReplayIndexUpdate {
    let mut point = replay.capture_seek_point();
    point.batch = Some(Box::new(replay.timeline.drain_batch()));
    ReplayIndexUpdate::SeekPoint(Box::new(point))
}

#[cfg(feature = "index")]
pub type IndexSpawner = fn(Box<dyn FnOnce() + Send>) -> std::io::Result<()>;

/// Owns the index scan. Dropping this stream also interrupts work between samples.
#[cfg(feature = "index")]
pub struct IndexUpdates<T> {
    receiver: Receiver<T>,
    _lifetime: Arc<()>,
}

#[cfg(feature = "index")]
impl<T> std::ops::Deref for IndexUpdates<T> {
    type Target = Receiver<T>;
    fn deref(&self) -> &Self::Target {
        &self.receiver
    }
}

#[cfg(feature = "index")]
impl<T> Iterator for IndexUpdates<T> {
    type Item = T;
    fn next(&mut self) -> Option<T> {
        self.receiver.recv().ok()
    }
}

#[cfg(feature = "index")]
fn spawn_index<T: Send + 'static>(
    spawn: IndexSpawner,
    source: PlaybackSession,
    interval: usize,
    camera: Camera,
    capture: fn(&mut OwnedVisual<Box<dyn GraphicsPack>>) -> T,
    finish: Option<fn(usize) -> T>,
    failure: Option<fn(ow_playback::PlaybackError) -> T>,
) -> Option<IndexUpdates<T>> {
    // Reserve room in the world budget for a queued point and one in flight.
    let (tx, rx) = mpsc::sync_channel(1);
    let lifetime = Arc::new(());
    let owner = Arc::downgrade(&lifetime);
    spawn(Box::new(move || {
        let mut replay = OwnedVisual::<Box<dyn GraphicsPack>>::from_player(source, None);
        replay.camera = camera;
        replay.seek_history.recent_capacity = 0;
        while owner.strong_count() != 0 {
            let step = match replay.step() {
                Ok(step) => step,
                Err(error) => {
                    if let Some(report) = failure {
                        let _ = tx.send(report(error));
                    }
                    break;
                }
            };
            let position = replay.position();
            let checkpoint = position == SEEK_POINT_INTERVAL || position.is_multiple_of(interval);
            if step == ReplayAdvanceResult::PlaybackEnded {
                if !checkpoint && tx.send(capture(&mut replay)).is_err() {
                    break;
                }
                if let Some(finish) = finish {
                    let _ = tx.send(finish(position));
                }
                break;
            }
            if checkpoint && tx.send(capture(&mut replay)).is_err() {
                break;
            }
        }
    }))
    .ok()?;
    Some(IndexUpdates {
        receiver: rx,
        _lifetime: lifetime,
    })
}
