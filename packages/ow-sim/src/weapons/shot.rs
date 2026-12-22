// SPDX-License-Identifier: 0BSD
use ow_types::TimerMs;
#[derive(Clone, Copy, Debug)]
pub struct WeaponShotRecord(pub(super) [i32; super::SHOT_WORDS]);

pub(super) struct TrailSettings {
    pub(super) sprite: i32,
    pub(super) air_rate: i32,
    pub(super) scale: i32,
    pub(super) bubble_rate: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectileBehaviour {
    Homing,
    Bouncing,
    Walking,
    Digging,
    Collecting,
    Passive,
}

impl ProjectileBehaviour {
    pub(crate) fn bounces(self) -> bool {
        matches!(self, Self::Bouncing | Self::Collecting)
    }
}

impl WeaponShotRecord {
    pub(super) fn trail_settings(&self, guided: bool) -> TrailSettings {
        let start = if guided { 27 } else { 8 };
        TrailSettings {
            sprite: self.0[start],
            air_rate: self.0[start + 1],
            scale: self.0[start + 2],
            bubble_rate: self.0[start + 3],
        }
    }

    pub(super) fn prepare(&mut self, launch: &super::ProjectileLaunchParameters) {
        if launch.fragment_index != 0
            && let Some(offset) = launch
                .fragment_index
                .wrapping_sub(1)
                .checked_rem(self.fragment_sprite_count())
        {
            self.0[6] = self.sprite().wrapping_add(offset);
        }
        if self.fuse().0 == 0 {
            self.0[17] = launch.fuse_duration_ms;
        }
        if self.behaviour().bounces() && self.bounciness_percent() == 0 {
            self.0[25] = launch.launch_bounciness_percent;
        }
    }

    pub(super) fn disable_guidance(&mut self) {
        self.0[23] = 0;
    }
    pub(super) fn disable_remote(&mut self) {
        self.0[22] = 0;
    }
    pub(super) fn cancel_trigger(&mut self) {
        self.0[16] = 0;
        self.disable_remote();
    }
    pub(super) fn consume_bounce(&mut self) {
        self.0[34] = self.bounces_left().wrapping_sub(1);
    }
    fn tick(timer: &mut i32) -> bool {
        if *timer == 0 {
            return false;
        }
        *timer = timer.wrapping_sub(20).max(0);
        *timer == 0
    }
    pub(super) fn tick_gas_delay(&mut self) -> bool {
        Self::tick(&mut self.0[35])
    }
    pub(super) fn tick_guidance_delay(&mut self) -> bool {
        Self::tick(&mut self.0[32])
    }
    pub(super) fn tick_guidance_duration(&mut self) -> bool {
        Self::tick(&mut self.0[33])
    }
}

impl WeaponShotRecord {
    pub(crate) fn explosion_collision_mask(&self) -> u32 {
        self.0[0].cast_unsigned()
    }
    /// Vertical explosion offset as a percentage of the nominal blast radius.
    pub(crate) fn explosion_bias_percent(&self) -> i32 {
        self.0[1]
    }
    pub(crate) fn blast_knockback_percentage(&self) -> i32 {
        self.0[2]
    }
    pub(crate) fn base_explosion_damage(&self) -> i32 {
        self.0[3]
    }
    pub fn sprite(&self) -> i32 {
        self.0[6]
    }
    pub(crate) fn gravity_percentage(&self) -> i32 {
        self.0[15]
    }
    pub(crate) fn wind_strength_percentage(&self) -> i32 {
        self.0[13]
    }
    pub fn countdown_window_ms(&self) -> i32 {
        self.0[16]
    }
    pub fn fuse(&self) -> TimerMs {
        TimerMs(self.0[17])
    }
    pub(crate) fn remote_trigger_mode(&self) -> i32 {
        self.0[22]
    }
    /// Projectile behaviour selector: homing, bouncing, roaming or digging.
    pub fn behaviour(&self) -> ProjectileBehaviour {
        match self.0[23] {
            1 => ProjectileBehaviour::Homing,
            2 => ProjectileBehaviour::Bouncing,
            3 => ProjectileBehaviour::Walking,
            4 => ProjectileBehaviour::Digging,
            5 => ProjectileBehaviour::Collecting,
            _ => ProjectileBehaviour::Passive,
        }
    }
    /// The Bounciness word of the [Bounce action](https://worms2d.info/index.php?oldid=35144#Bounce_action).
    /// Other action types interpret the same slot differently.
    pub(crate) fn bounciness_percent(&self) -> i32 {
        self.0[25]
    }
}

// Behaviour-specific records reuse slots. Name each interpretation at the wire boundary.
macro_rules! shot_word_accessors {
    ($($vis:vis $name:ident:$index:literal),+ $(,)?) => {
        impl WeaponShotRecord {
            $( $vis fn $name(&self) -> i32 { self.0[$index] } )+
        }
    };
}
shot_word_accessors! {
    pub(super) damage_variance: 4,
    pub(super) fragment_sprite_count: 5,
    pub spin: 7,
    pub(super) velocity_retention: 12,
    pub(super) jitter: 14,
    pub(super) loop_sound: 18,
    pub(super) delay_requires_rest: 19,
    pub(super) post_fuse_sound: 20,
    pub(super) post_fuse_delay: 21,
    pub(super) action_mask: 24,
    pub(super) terrain_retention: 26,
    pub(super) flight_sprite: 38,
}
shot_word_accessors! {
    pub(super) bounce_sound: 27,
    pub(super) bounce_direction_mask: 28,
    pub(super) reversal_chance: 29,
    pub(super) bounce_knockback: 31,
    pub(super) bounce_damage: 32,
    pub(super) bounce_variance: 33,
    pub(super) bounces_left: 34,
}
shot_word_accessors! {
    pub guided_sprite: 25,
    pub guided_spin: 26,
    pub(super) guidance_mode: 31,
    pub(super) guidance_delay: 32,
    pub(super) guidance_duration: 33,
}
shot_word_accessors! {
    pub(super) flight_mask: 25,
    pub(super) walking_speed: 26,
    pub(super) step_height: 27,
    pub(super) jump_angle: 28,
    pub(super) jump_speed: 29,
    pub(super) jump_sound: 30,
    pub(super) obstacle_jump_angle: 31,
    pub(super) obstacle_jump_speed: 32,
    pub(super) obstacle_jump_sound: 33,
    pub(super) gas_poison_strength: 36,
    pub(super) flight_speech: 40,
    pub(super) flight_sound: 41,
}
shot_word_accessors! {
    pub(super) digging_sound: 26,
    pub walking_sprite_offset: 34,
    pub walking_sprite: 37,
}

impl WeaponShotRecord {
    pub fn flight_animation(&self, alternate: bool) -> i32 {
        self.0[38 + usize::from(alternate)]
    }
    pub fn drilling_sprite(&self, stage: usize) -> i32 {
        self.0[27 + stage.min(3)]
    }
}
