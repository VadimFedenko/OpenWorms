// SPDX-License-Identifier: 0BSD
use ow_types::Fix16;

/// Chooses the portion of the effects RNG used to select an underwater bubble size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaterBubbleSizeSampling {
    LowBitsFourSizes,
    HighBitsFourSizes,
    HighWordThreeSizes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlameSmoke {
    Burning,
    ObjectBurning,
    Steam,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundSlotAction {
    Start {
        sample: i32,
        x: Fix16,
        y: Fix16,
        priority: i32,
        volume: Fix16,
        looping: bool,
        retry_when_audio_idle: bool,
        unless_frame_held: bool,
    },
    Stop {
        continue_waiting: bool,
    },
    Release,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectEvent {
    AudioVoiceSlot {
        field: u8,
        action: SoundSlotAction,
    },
    LandArrow {
        direction: usize,
        x: i32,
        y: i32,
    },
    CartridgeEjected {
        x: Fix16,
        y: Fix16,
        facing: i32,
        shotgun: bool,
        gravity: Fix16,
        effects_rng: u32,
    },
    Bubble {
        x: Fix16,
        y: Fix16,
        velocity_x: Fix16,
        sizing: WaterBubbleSizeSampling,
        water_surface_y: i32,
        effects_rng: u32,
    },
    Dust {
        x: Fix16,
        y: Fix16,
        rate: i32,
        large_puff: bool,
    },
    Impact {
        x: Fix16,
        y: Fix16,
        blood_enabled: bool,
    },
    DudSmoke {
        x: Fix16,
        y: Fix16,
        effects_rng: u32,
    },
    FlameSmoke {
        x: Fix16,
        y: Fix16,
        kind: FlameSmoke,
        count: i32,
        effects_rng: u32,
    },
    Trail {
        x: Fix16,
        y: Fix16,
        bubble: bool,
        sprite: i32,
        scale: i32,
        water_surface_y: i32,
        effects_rng: u32,
    },
    Spark {
        x: Fix16,
        y: Fix16,
        flame: bool,
        effects_rng: u32,
    },
    ProjectileRotationMode {
        sprite_phase_step_fixed: i32,
        initialized_from_zero: bool,
    },
    RainImpactParticle {
        x: Fix16,
        y: Fix16,
    },
    StrikePuff {
        x: Fix16,
        y: Fix16,
        sprite: u32,
    },
    WeaponPanelHeldOpen,
}
