// SPDX-License-Identifier: 0BSD
//! Intent only. Playback handles and resource selection belong to the client.
use crate::tasks::TaskId;
use ow_types::Fix16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AudioClip {
    Effect(i32),
    Speech { team: i32, category: i32 },
    NextTrack,
    LoopTrack(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundOrigin {
    Screen,
    Point(Fix16, Fix16),
    /// The coordinates remain usable if the task disappears during delivery.
    Object(TaskId, Fix16, Fix16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioAction {
    Queue,
    Start,
    Hold,
    Level,
    Stop,
    Release,
}

/// Logical sound channel on one game object, not a playback-device handle.
pub type ObjectSoundSlot = (TaskId, u8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioCue {
    pub clip: AudioClip,
    pub source: SoundOrigin,
    pub slot: Option<ObjectSoundSlot>,
    pub action: AudioAction,
    pub priority: i32,
    pub volume: Fix16,
    pub pitch: Fix16,
    pub looping: bool,
    pub unless_frame_held: bool,
    pub unless_held_in_frame: Option<ObjectSoundSlot>,
    /// Only play this cue when the listener enables the boing effect.
    pub boing: bool,
    pub retry_when_audio_idle: bool,
    pub continue_waiting: bool,
    pub maximum_volume: bool,
}

impl Default for AudioCue {
    fn default() -> Self {
        Self {
            clip: AudioClip::Effect(0),
            source: SoundOrigin::Screen,
            slot: None,
            action: AudioAction::Queue,
            priority: 3,
            volume: Fix16::ONE,
            pitch: Fix16::ONE,
            looping: false,
            unless_frame_held: false,
            unless_held_in_frame: None,
            boing: false,
            retry_when_audio_idle: false,
            continue_waiting: false,
            maximum_volume: false,
        }
    }
}

impl AudioCue {
    pub fn effect(id: i32, priority: i32, source: SoundOrigin) -> Self {
        Self {
            clip: AudioClip::Effect(id),
            priority,
            source,
            ..Self::default()
        }
    }
}
