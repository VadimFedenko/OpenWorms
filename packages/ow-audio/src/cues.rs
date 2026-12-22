// SPDX-License-Identifier: 0BSD
use super::*;
use ow_sim::objects::{EffectEvent, SoundSlotAction};

/// Adapt the original simple one-shots and projectile slot messages.
pub(super) fn decode(event: &GameEvent) -> Option<Cue> {
    Some(match *event {
        GameEvent::Audio(cue) => cue,
        GameEvent::Speech { team, category } => Cue {
            clip: SoundClip::Speech { team, category },
            priority: 8,
            ..Default::default()
        },
        GameEvent::Sound { source, id, x, y } => {
            let (x, y) = (Fix16::from_raw(x), Fix16::from_raw(y));
            let (priority, position) = match id {
                44 => (8, Source::Point(x, y)),
                81 | 122 => (8, Source::Screen),
                69..=71 => (7, Source::Point(x, y)),
                83 => (6, Source::Point(x, y)),
                _ => (5, Source::Object(source, x, y)),
            };
            Cue::effect(id, priority, position)
        }
        GameEvent::Effect {
            source,
            event: EffectEvent::AudioVoiceSlot { field, action },
        } => {
            let slot = Some((source, field));
            match action {
                SoundSlotAction::Stop { continue_waiting } => Cue {
                    slot,
                    action: Action::Stop,
                    continue_waiting,
                    ..Default::default()
                },
                SoundSlotAction::Release => Cue {
                    slot,
                    action: Action::Release,
                    ..Default::default()
                },
                SoundSlotAction::Start {
                    sample,
                    x,
                    y,
                    priority,
                    volume,
                    looping,
                    retry_when_audio_idle,
                    unless_frame_held,
                } => Cue {
                    slot,
                    action: Action::Start,
                    volume,
                    looping,
                    retry_when_audio_idle,
                    unless_frame_held,
                    ..Cue::effect(sample, priority, Source::Object(source, x, y))
                },
            }
        }
        _ => return None,
    })
}
