//! Synchronous task delivery. Nothing in the event stream schedules game work.
//!
//! Recorded message codes follow the W:A [replay event table](https://worms2d.info/index.php?oldid=26603#Events).
//! Internal notifications use descriptive names for the observed simulation behaviour.
use crate::{
    AudioCue, GameMessageCode, RoundSimulationState,
    tasks::{TaskData, TaskId, TaskTree},
};
use alloc::vec::Vec;
use ow_types::{Fix16, FrameChecksumRecord, GameInputEvent, MatchOutcome, TeamNumber};

/// Most synchronous notifications fit in eight signed words.
/// Large replay records keep their exact length and use boxed storage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MessageWords(Storage);

#[derive(Clone, Debug, PartialEq, Eq)]
enum Storage {
    Inline { len: usize, data: [i32; 8] },
    Boxed(alloc::boxed::Box<[i32]>),
}

impl From<&[i32]> for MessageWords {
    fn from(words: &[i32]) -> Self {
        let mut data = [0; 8];
        if words.len() > data.len() {
            return Self(Storage::Boxed(words.into()));
        }
        data[..words.len()].copy_from_slice(words);
        Self(Storage::Inline {
            len: words.len(),
            data,
        })
    }
}
impl MessageWords {
    pub fn as_slice(&self) -> &[i32] {
        match &self.0 {
            Storage::Inline { len, data } => &data[..*len],
            Storage::Boxed(data) => data,
        }
    }
}
impl core::ops::Deref for MessageWords {
    type Target = [i32];
    fn deref(&self) -> &[i32] {
        self.as_slice()
    }
}
impl core::ops::DerefMut for MessageWords {
    fn deref_mut(&mut self) -> &mut [i32] {
        match &mut self.0 {
            Storage::Inline { len, data } => &mut data[..*len],
            Storage::Boxed(data) => data,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Message {
    pub kind: GameMessageCode,
    pub sender: TaskId,
    pub words: MessageWords,
    pub size: usize,
}
impl Message {
    pub fn new(sender: TaskId, kind: GameMessageCode, words: &[i32]) -> Self {
        Self {
            sender,
            kind,
            words: MessageWords::from(words),
            size: words.len() * 4,
        }
    }
    pub fn word(&self, index: usize) -> i32 {
        self.words
            .as_slice()
            .get(index)
            .copied()
            .unwrap_or_default()
    }
}

/// The round manager's on-screen result, independent of scoring the match.
/// Allied teams can be announced separately, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoundAnnouncement {
    TeamWon(TeamNumber),
    Draw,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GameEvent {
    Audio(AudioCue),
    Effect {
        source: TaskId,
        event: crate::objects::EffectEvent,
    },
    TerrainChipEjected {
        source: TaskId,
        x: Fix16,
        y: Fix16,
        direction: i32,
        velocity_x_random_draw: u32,
        velocity_y_random_draw: u32,
        pixel_pos_x: i32,
        pixel_pos_y: i32,
    },
    EffectParticlesEmitted {
        source: TaskId,
        x: Fix16,
        y: Fix16,
        dx: Fix16,
        dy: Fix16,
        hit: i32,
        spread: i32,
        jitter: bool,
        blood_enabled: bool,
        gravity: Fix16,
        match_logic_rng: u32,
        frame: ow_types::GameFrame,
    },
    BlastVisualEffects {
        source: TaskId,
        blast: crate::physics::BlastParameters,
        cause: GameMessageCode,
        effects_rng: u32,
        blast_crater_radius: i32,
    },
    EmbersScattered {
        source: TaskId,
        x: Fix16,
        y: Fix16,
        count: i32,
        scale: i32,
        effects_rng: u32,
    },
    SmokeParticleEmitted {
        source: TaskId,
        blast: crate::physics::BlastParameters,
        effects_rng: u32,
        explosion_caption_variant: Option<u32>,
    },
    Speech {
        team: i32,
        category: i32,
    },
    Notification {
        sender: TaskId,
        kind: GameMessageCode,
        words: Vec<i32>,
    },
    Sound {
        source: TaskId,
        id: i32,
        x: i32,
        y: i32,
    },
    FocusReset(i32),
    CameraFocusHold(i32),
    RoundAnnouncement(RoundAnnouncement),
    RoundConclusionStarted,
    Spawned(TaskId),
    /// Tombstones are reclaimed at the end of the step. An event consumer
    /// can use the last kinematics without accessing a released task.
    Removed {
        source: TaskId,
        tag: u8,
        position: Option<[Fix16; 2]>,
        speed: Option<[Fix16; 2]>,
    },
}
pub trait EventSink {
    fn emit(&mut self, event: GameEvent);
}
#[derive(Default)]
pub struct NoopSink;
impl EventSink for NoopSink {
    fn emit(&mut self, _: GameEvent) {}
}
impl EventSink for () {
    fn emit(&mut self, _: GameEvent) {}
}
impl EventSink for Vec<GameEvent> {
    fn emit(&mut self, event: GameEvent) {
        self.push(event)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ConnectedMachines {
    pub present: [bool; 13],
    pub playing: [bool; 13],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameContext {
    pub local_ticks: i32,
    pub held_engine_frame: bool,
    pub cursor: Option<[Fix16; 2]>,
    pub peers: ConnectedMachines,
    pub ends_at_message_index: Option<usize>,
    pub prepare: InputPreparation,
}
impl Default for FrameContext {
    fn default() -> Self {
        Self {
            local_ticks: 1,
            held_engine_frame: false,
            cursor: None,
            peers: Default::default(),
            ends_at_message_index: None,
            prepare: Default::default(),
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputPreparation {
    pub poll_local_controls: bool,
    pub local_frame_run_count_override: Option<i32>,
    pub consume_queued_frames: i32,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct StepInput<'a> {
    pub actions: &'a [GameInputEvent],
    pub context: FrameContext,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepProgress {
    BoundaryOnly,
    FrameFinished { delivered_frame: bool },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StepResult {
    pub consumed: usize,
    pub progress: StepProgress,
    pub sync_due: Option<FrameChecksumRecord>,
    pub outcome: Option<MatchOutcome>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepError {
    PreStep(&'static str),
    Fatal(&'static str),
    Faulted,
}

pub(crate) struct GameCtx<'a> {
    pub state: &'a mut RoundSimulationState,
    pub tasks: &'a mut TaskTree,
    pub(crate) events: &'a mut dyn EventSink,
}
impl GameCtx<'_> {
    pub fn logic(&self) -> i32 {
        self.state.round_initialization.rules.version.logic.0
    }
    pub fn emit(&mut self, event: GameEvent) {
        self.events.emit(event)
    }
    pub fn reset_camera_target(&mut self, level: i32) {
        self.state.transient.camera_view_target.level = level;
        self.state.transient.camera_view_target.clear_bounds();
        self.emit(GameEvent::FocusReset(level))
    }
    pub fn game_random(&mut self) -> u32 {
        self.state.random.rng_streams.game.next(self.state.frame.0)
    }
    pub fn effects_random(&mut self) -> u32 {
        self.state.random.rng_streams.effects.next()
    }
    pub fn spawn(&mut self, parent: TaskId, data: TaskData) -> TaskId {
        let id = self.tasks.add(parent, data);
        self.emit(GameEvent::Spawned(id));
        id
    }
    pub fn despawn_subtree(&mut self, id: TaskId) {
        let Some(task) = self.tasks.get(id) else {
            return;
        };
        let task_removed = GameEvent::Removed {
            source: id,
            tag: task.native_class_code(),
            position: task.physics_body().map(|e| [e.x, e.y]),
            speed: task.physics_body().map(|e| [e.velocity_x, e.velocity_y]),
        };
        let mut at = 0;
        while let Some(slot) = self.tasks.child_slot(id, at) {
            at += 1;
            if let Some(child) = slot {
                self.despawn_subtree(child)
            }
        }
        self.tasks.retire_after_children(id);
        self.emit(task_removed)
    }
    pub fn send_to_registered_object(
        &mut self,
        kind: u8,
        key: u8,
        msg: &mut Message,
    ) -> Result<bool, StepError> {
        let Some(id) = self.tasks.registered(kind, key) else {
            return Ok(false);
        };
        if matches!(
            msg.kind,
            GameMessageCode::TURN_TIMEOUT | GameMessageCode::VICTORY_CELEBRATION
        ) {
            crate::round_manager::notify(self, msg)
        }
        self.send(id, msg)?;
        Ok(true)
    }
    pub fn round_manager(&mut self, msg: &mut Message) -> Result<(), StepError> {
        self.send(
            self.tasks
                .root()
                .ok_or(StepError::Fatal("missing manager"))?,
            msg,
        )
    }
    pub fn deliver_task_message(&mut self, id: TaskId, msg: &mut Message) -> Result<(), StepError> {
        if self.tasks.root() == Some(id)
            && matches!(
                msg.kind,
                GameMessageCode::END_CURRENT_TURN
                    | GameMessageCode::REDUCE_WORM_ENERGY
                    | GameMessageCode::SUDDEN_DEATH
            )
        {
            crate::round_manager::notify(self, msg)
        }
        let mut at = 0;
        while let Some(slot) = self.tasks.child_slot(id, at) {
            at += 1;
            if let Some(child) = slot {
                self.send(child, msg)?;
            }
        }
        Ok(())
    }
    pub fn send(&mut self, id: TaskId, msg: &mut Message) -> Result<(), StepError> {
        let handler: fn(&mut GameCtx<'_>, TaskId, &mut Message) -> Result<(), StepError> =
            match self.tasks.get(id) {
                None => return Ok(()),
                Some(TaskData::RoundManagerState) => crate::round_manager::handle_message,
                Some(TaskData::Team(_)) => crate::team::handle_message,
                Some(TaskData::Worm(_)) => crate::worms::handle_message,
                Some(TaskData::Object(_)) => crate::objects::handle_message,
            };
        handler(self, id, msg)
    }
}
