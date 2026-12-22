// SPDX-License-Identifier: 0BSD
use ow_sim::{RoundSimulationState, RoundWorld, SoundOrigin, objects::Object, tasks::TaskData};
use ow_types::Fix16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Listener {
    pub center: (Fix16, Fix16),
    pub width: i32,
    /// 16.16 separation. Zero disables attenuation and panning.
    pub stereo: i32,
}
impl Default for Listener {
    fn default() -> Self {
        Self {
            center: (Fix16::ZERO, Fix16::ZERO),
            width: 1280,
            stereo: 65536,
        }
    }
}
impl Listener {
    pub fn gain_pan(self, source: SoundOrigin) -> (u32, i32) {
        let (SoundOrigin::Point(x, y) | SoundOrigin::Object(_, x, y)) = source else {
            return (65536, 0);
        };
        if self.stereo == 0 {
            return (65536, 0);
        }
        let dx = (x - self.center.0).raw();
        let dy = (y - self.center.1).raw();
        let span = ((i64::from(self.width.wrapping_shl(16)) << 16) / i64::from(self.stereo))
            .clamp(-i64::from(i32::MAX), i64::from(i32::MAX)) as i32;
        // The listener's ears and the centre source form an equilateral triangle.
        let square = |v: i32| (i64::from(v) * i64::from(v)) >> 16;
        let depth = square(((56755 * i64::from(span.abs())) >> 16) as i32);
        let ear = |offset: i32| {
            let divisor = depth + square(dy) + square(dx.wrapping_sub(offset));
            ((depth << 16).checked_div(divisor).unwrap_or(0)) as i32
        };
        let (left, right) = (ear(-(span / 2)), ear(span / 2));
        (left.max(right) as u32, right - left)
    }
}

pub(super) fn resolve_followed_sound_origin(
    source: SoundOrigin,
    world: &RoundWorld,
) -> SoundOrigin {
    let SoundOrigin::Object(id, x, y) = source else {
        return source;
    };
    let position = match world.tasks().get(id) {
        Some(TaskData::Object(Object::Flamelet(f))) => Some((f.x, f.y)),
        Some(TaskData::Object(Object::AirStrikeRun(a))) => Some((a.x, a.y)),
        Some(TaskData::Object(Object::DragonBall(d))) => Some((d.x, d.y)),
        Some(task) => task.physics_body().map(|e| (e.x, e.y)),
        None => None,
    };
    position.map_or(SoundOrigin::Point(x, y), |(x, y)| {
        SoundOrigin::Object(id, x, y)
    })
}

#[derive(Default)]
pub(super) struct AmbientAudio {
    drowning_loop_gain: i32,
    crowd_volume_target: i32,
    crowd: i32,
    morse_sound_cue: i32,
}

impl AmbientAudio {
    /// The mixer plays the levels from the previous accepted step.
    pub fn advance_for_step(&mut self, state: &RoundSimulationState) -> [i32; 4] {
        let previous = [
            self.drowning_loop_gain,
            self.crowd,
            self.crowd,
            self.morse_sound_cue,
        ];
        let approach = |value: i32, target: i32, minimum_step: i32| {
            let gap = target - value;
            let step = (((i64::from(gap) * 6553) >> 16) as i32)
                .abs()
                .max(minimum_step);
            value + gap.clamp(-step, step)
        };
        self.drowning_loop_gain = approach(
            self.drowning_loop_gain,
            state.transient.registered_drowning_worm_count.min(32) as i32 * 16384,
            131,
        );
        let rise = |v: i32, target: i32, up: i32| {
            (v + match v.cmp(&target) {
                std::cmp::Ordering::Less => up,
                std::cmp::Ordering::Greater => -196,
                _ => 0,
            })
            .clamp(0, 65536)
        };
        self.crowd_volume_target = if state.turn.round_end_crowd_loop_active != 0 {
            rise(self.crowd_volume_target, 29491, 1638)
        } else {
            0
        };
        self.crowd = rise(self.crowd, self.crowd_volume_target, 655);
        self.morse_sound_cue = if state.turn.long_status_message_active != 0 {
            65536
        } else {
            approach(self.morse_sound_cue, 0, 458)
        };
        previous
    }
}
