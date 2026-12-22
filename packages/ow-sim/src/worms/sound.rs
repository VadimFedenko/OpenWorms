// SPDX-License-Identifier: 0BSD
use super::Worm;
use crate::{AudioAction, AudioClip, AudioCue, GameCtx, GameEvent, SoundOrigin, tasks::TaskId};
use ow_types::Fix16;

pub(super) const ENTITY_SOUND_SLOT: u8 = 0;
pub(super) const JETPACK_HORIZONTAL_LOOP_SLOT: u8 = 1;
pub(super) const JETPACK_VERTICAL_LOOP_SLOT: u8 = 2;
pub(super) const WEAPON_ACTION_SOUND_SLOT: u8 = 3;
pub(super) const WORM_VOICE_SOUND_SLOT: u8 = 4;
pub(super) const BASEBALL_BAT_HOME_RUN: u8 = 5;

pub(super) fn slot(ctx: &mut GameCtx<'_>, owner: TaskId, field: u8, action: AudioAction) {
    ctx.emit(GameEvent::Audio(AudioCue {
        slot: Some((owner, field)),
        action,
        ..AudioCue::default()
    }));
}

impl Worm {
    pub(super) fn audio_origin(&self, id: TaskId) -> SoundOrigin {
        SoundOrigin::Object(id, self.entity.x, self.entity.y)
    }

    pub(super) fn target_sound_source(&self) -> SoundOrigin {
        SoundOrigin::Point(
            Fix16::from_raw(self.body.target_pos_x),
            Fix16::from_raw(self.body.target_pos_y),
        )
    }

    pub(super) fn team_speech_line(&self, category: i32) -> AudioClip {
        AudioClip::Speech {
            team: i32::from(self.team),
            category,
        }
    }

    pub(super) fn play_in_worm_voice_slot(
        &self,
        ctx: &mut GameCtx<'_>,
        id: TaskId,
        clip: AudioClip,
        volume: Fix16,
        priority: i32,
    ) {
        let source = if clip == AudioClip::Effect(54) && self.entity.y.raw() <= -655360000 {
            self.target_sound_source()
        } else {
            self.audio_origin(id)
        };
        ctx.emit(GameEvent::Audio(AudioCue {
            clip,
            source,
            action: AudioAction::Start,
            slot: Some((id, WORM_VOICE_SOUND_SLOT)),
            volume,
            priority,
            ..AudioCue::default()
        }));
    }

    pub(super) fn say(&self, ctx: &mut GameCtx<'_>, id: TaskId, clip: AudioClip) {
        self.play_in_worm_voice_slot(ctx, id, clip, Fix16::ONE, 3);
    }

    pub(super) fn play_worm_effect(&self, ctx: &mut GameCtx<'_>, id: TaskId, effect: i32) {
        self.say(ctx, id, AudioClip::Effect(effect));
    }

    pub(super) fn queue_sound(
        &self,
        ctx: &mut GameCtx<'_>,
        id: TaskId,
        clip: AudioClip,
        priority: i32,
    ) {
        ctx.emit(GameEvent::Audio(AudioCue {
            clip,
            source: self.audio_origin(id),
            priority,
            ..AudioCue::default()
        }));
    }

    pub(super) fn action_sound(
        &self,
        ctx: &mut GameCtx<'_>,
        id: TaskId,
        effect: i32,
        looping: bool,
        volume: Fix16,
    ) {
        ctx.emit(GameEvent::Audio(AudioCue {
            action: AudioAction::Start,
            slot: Some((id, WEAPON_ACTION_SOUND_SLOT)),
            looping,
            unless_frame_held: looping,
            volume,
            ..AudioCue::effect(effect, 3, self.audio_origin(id))
        }));
    }

    pub(super) fn local_sound_cue(
        &self,
        ctx: &mut GameCtx<'_>,
        id: TaskId,
        effect: i32,
        volume: Fix16,
        boing: bool,
    ) {
        ctx.emit(GameEvent::Audio(AudioCue {
            action: AudioAction::Start,
            slot: Some((id, ENTITY_SOUND_SLOT)),
            volume,
            boing,
            ..AudioCue::effect(effect, 0, self.audio_origin(id))
        }));
    }
}
