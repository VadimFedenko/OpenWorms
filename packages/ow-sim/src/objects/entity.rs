// SPDX-License-Identifier: 0BSD
use crate::{
    state::{ReloadError, stream::Reader},
    sync::ByteSink,
};
use alloc::vec::Vec;

use ow_types::Fix16;

/// One stored eight-pixel rope trace step (the last step may be partial); the wrap marker's sign and encoding
/// depend on the emulated game version.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RopeTraceStep {
    /// Signed wrap direction and version-specific angular offset at a terrain contact.
    pub signed_wrap_angle_marker: i32,
    /// Absolute heading in record zero, then relative heading changes in subsequent records.
    pub heading_delta: i32,
}

/// Shared physics state. Only the protocol writer chooses field order.
#[derive(Clone, Debug, Default)]
pub struct PhysicsObjectState {
    pub layer: u8,
    pub collision_layer_mask: u32,
    pub collision_shape_id: u32,
    /// Enables regular physics integration and participation in collision queries.
    pub physics_enabled: bool,
    pub allow_wall_step: bool,
    pub object_state_code: i32,
    /// A signed motion lock; nonzero skips regular motion and a negative
    /// value is cleared by an explosion or knockback message.
    pub motion_lock: i32,
    pub x: Fix16,
    pub y: Fix16,
    pub orientation_angle_raw: u32,
    pub velocity_x: Fix16,
    pub velocity_y: Fix16,
    pub angular_step_raw: i32,
    pub object_mass: Fix16,
    pub rotation_radius_fixed: i32,
    pub underwater_velocity_retention: Fix16,
    pub per_step_velocity_retention: Fix16,
    pub wind_strength_multiplier: Fix16,
    pub gravity_multiplier: Fix16,
    pub restitution_x: Fix16,
    pub restitution_y: Fix16,
    pub tangential_velocity_retention: Fix16,
    /// Per-step velocity multiplier for an attached Ninja Rope or Bungee.
    pub rope_velocity_retention: Fix16,
    pub rope_collision_rebound_factor: Fix16,
    pub rope_damping_angle_threshold: i32,
    /// Native Class3 word +0xA4. Used for reduced damage, splash sound and underwater rendering.
    /// The nonzero writer and exact historical water condition are still unverified.
    pub legacy_water_effects_flag: bool,
    pub water_skimming_horizontal_speed_multiplier: Fix16,
    /// Positive: resting update can be skipped; zero: normal update; negative: force the motion path.
    pub motion_update_state: i32,
    /// Water submersion for the current physics step.
    pub submerged: bool,
    /// Native Class3 word +0xB4. Included in the active-object predicate and cleared each physics step.
    /// Its nonzero writer is still unverified.
    pub(crate) legacy_activity_flag: bool,
    pub environmental_motion_active_this_step: bool,
    /// The Ninja Rope or Bungee constrains the entity's movement.
    /// See [Ninja Rope](https://worms2d.info/index.php?oldid=35848).
    pub rope_attached: bool,
    pub rope_anchor_x: Fix16,
    pub rope_anchor_y: Fix16,
    /// Total rope length in raw 16.16 pixel units.
    pub rope_length: i32,
    pub rope_trace_step_count: i32,
    pub rope_trace_steps: Vec<RopeTraceStep>,
    pub blast_impulse_multiplier: Fix16,
    /// Accumulated scalar blast hit strength, consumed by the object's damage handler.
    pub accumulated_blast_hit_strength: i32,
    /// Cached pixel-mask overlap with the queried object's original position.
    pub initial_shape_overlap: bool,
    /// Prevents repeated integration when a task changes physics layers during the pass.
    pub processed_during_physics_pass: bool,
}

impl PhysicsObjectState {
    pub fn new(layer: u8, shape: u32, friction: Fix16) -> Self {
        Self {
            layer,
            collision_shape_id: shape,
            tangential_velocity_retention: friction,
            object_mass: Fix16::ONE,
            rotation_radius_fixed: 0x100000,
            underwater_velocity_retention: Fix16::from_raw(0xcccc),
            per_step_velocity_retention: Fix16::ONE,
            gravity_multiplier: Fix16::ONE,
            rope_velocity_retention: Fix16::from_raw(0xfeb8),
            rope_collision_rebound_factor: Fix16::from_raw(0x9999),
            rope_damping_angle_threshold: 0x3ae1,
            y: Fix16::from_pixels(-1024),
            water_skimming_horizontal_speed_multiplier: Fix16::ONE,
            blast_impulse_multiplier: Fix16::ONE,
            ..Default::default()
        }
    }
    pub fn update_position(&mut self, x: Fix16, y: Fix16) {
        self.x = x;
        self.y = y
    }
    pub(crate) fn pixel_position(&self) -> (i32, i32) {
        (self.x.floor_pixels(), self.y.floor_pixels())
    }

    pub fn uses_water_sprite(&self) -> bool {
        self.submerged || self.legacy_water_effects_flag
    }

    pub(crate) fn begin_motion_step(&mut self) -> bool {
        let was_submerged = self.submerged;
        self.submerged = false;
        self.legacy_activity_flag = false;
        self.environmental_motion_active_this_step = false;
        was_submerged
    }

    pub fn active_physics_object(&self) -> bool {
        self.velocity_x != Fix16::ZERO
            || self.velocity_y != Fix16::ZERO
            || self.submerged
            || self.legacy_activity_flag
            || self.environmental_motion_active_this_step
    }

    pub fn write(&self, indices: [u32; 2], out: &mut impl ByteSink) {
        out.write(&[2, 3]);
        // Four constant physics parameters have no reader during startup.
        let words: [i32; 42] = [
            self.layer.into(),
            self.collision_layer_mask.cast_signed(),
            self.collision_shape_id.cast_signed(),
            self.physics_enabled.into(),
            self.allow_wall_step.into(),
            self.object_state_code,
            self.motion_lock,
            self.object_mass.raw(),
            self.rotation_radius_fixed,
            self.underwater_velocity_retention.raw(),
            self.per_step_velocity_retention.raw(),
            self.wind_strength_multiplier.raw(),
            self.gravity_multiplier.raw(),
            0x20000,
            0xf333,
            self.restitution_x.raw(),
            self.restitution_y.raw(),
            self.tangential_velocity_retention.raw(),
            self.rope_velocity_retention.raw(),
            self.rope_collision_rebound_factor.raw(),
            self.rope_damping_angle_threshold,
            self.x.raw(),
            self.y.raw(),
            self.orientation_angle_raw.cast_signed(),
            self.velocity_x.raw(),
            self.velocity_y.raw(),
            self.angular_step_raw,
            0x3333,
            0x4ccc,
            self.legacy_water_effects_flag.into(),
            self.water_skimming_horizontal_speed_multiplier.raw(),
            self.motion_update_state,
            self.submerged.into(),
            self.legacy_activity_flag.into(),
            self.environmental_motion_active_this_step.into(),
            self.rope_attached.into(),
            self.rope_anchor_x.raw(),
            self.rope_anchor_y.raw(),
            self.rope_length,
            self.blast_impulse_multiplier.raw(),
            self.rope_trace_step_count,
            self.accumulated_blast_hit_strength,
        ];
        write_words(out, &words);
        for index in indices {
            out.write(&index.to_le_bytes());
        }
        if self.rope_attached {
            out.align(4);
            for step in &self.rope_trace_steps {
                out.write(&step.signed_wrap_angle_marker.to_le_bytes());
                out.write(&step.heading_delta.to_le_bytes());
            }
        }
    }
}
pub(super) fn write_words(out: &mut impl ByteSink, words: &[i32]) {
    out.align(4);
    for value in words {
        out.write(&value.to_le_bytes());
    }
}

impl PhysicsObjectState {
    pub(crate) fn read(h: &mut Reader<'_>) -> Result<(Self, [u32; 2]), ReloadError> {
        h.expect(&[2, 3])?;
        let layer = h.narrow()?;
        let collision_layer_mask = h.word()?;
        let shape = h.word()?;
        let physics_enabled = h.boolean()?;
        let allow_wall_step = h.boolean()?;
        let object_state_code = h.int()?;
        let motion_lock = h.int()?;
        let object_mass = h.fixed()?;
        let rotation_radius_fixed = h.int()?;
        let underwater_velocity_retention = h.fixed()?;
        let per_step_velocity_retention = h.fixed()?;
        let wind_strength_multiplier = h.fixed()?;
        let gravity_multiplier = h.fixed()?;
        if h.word()? != 0x20000 {
            return Err(ReloadError::InvalidRecord);
        }
        if h.word()? != 0xf333 {
            return Err(ReloadError::InvalidRecord);
        }
        let restitution_x = h.fixed()?;
        let restitution_y = h.fixed()?;
        let friction = h.fixed()?;
        let rope_velocity_retention = h.fixed()?;
        let rope_collision_rebound_factor = h.fixed()?;
        let rope_damping_angle_threshold = h.int()?;
        let x = h.fixed()?;
        let y = h.fixed()?;
        let angle = h.word()?;
        let velocity_x = h.fixed()?;
        let velocity_y = h.fixed()?;
        let spin = h.int()?;
        if h.word()? != 0x3333 {
            return Err(ReloadError::InvalidRecord);
        }
        if h.word()? != 0x4ccc {
            return Err(ReloadError::InvalidRecord);
        }
        let legacy_water_effects_flag = h.boolean()?;
        let water_skimming_horizontal_speed_multiplier = h.fixed()?;
        let motion_update_state = h.int()?;
        let submerged = h.boolean()?;
        let legacy_activity_flag = h.boolean()?;
        let environmental_motion_active_this_step = h.boolean()?;
        let rope_attached = h.boolean()?;
        let rope_anchor_x = h.fixed()?;
        let rope_anchor_y = h.fixed()?;
        let rope_length = h.int()?;
        let blast_impulse_multiplier = h.fixed()?;
        let rope_trace_step_count = h.int()?;
        let accumulated_blast_hit_strength = h.int()?;
        if layer >= 32 {
            return Err(ReloadError::InvalidRecord);
        }
        let indices = h.words()?;
        let mut rope_trace_steps = Vec::new();
        if rope_attached {
            let count = usize::try_from(rope_trace_step_count)
                .ok()
                .filter(|&n| n <= crate::physics::MAXIMUM_ROPE_TRACE_STEPS)
                .ok_or(ReloadError::InvalidRecord)?;
            for _ in 0..count {
                rope_trace_steps.push(RopeTraceStep {
                    signed_wrap_angle_marker: h.int()?,
                    heading_delta: h.int()?,
                });
            }
        }
        Ok((
            Self {
                layer,
                collision_layer_mask,
                collision_shape_id: shape,
                physics_enabled,
                allow_wall_step,
                object_state_code,
                motion_lock,
                object_mass,
                rotation_radius_fixed,
                underwater_velocity_retention,
                per_step_velocity_retention,
                wind_strength_multiplier,
                gravity_multiplier,
                restitution_x,
                restitution_y,
                tangential_velocity_retention: friction,
                rope_velocity_retention,
                rope_collision_rebound_factor,
                rope_damping_angle_threshold,
                x,
                y,
                orientation_angle_raw: angle,
                velocity_x,
                velocity_y,
                angular_step_raw: spin,
                legacy_water_effects_flag,
                water_skimming_horizontal_speed_multiplier,
                motion_update_state,
                submerged,
                legacy_activity_flag,
                environmental_motion_active_this_step,
                rope_attached,
                rope_anchor_x,
                rope_anchor_y,
                rope_length,
                blast_impulse_multiplier,
                rope_trace_step_count,
                accumulated_blast_hit_strength,
                rope_trace_steps,
                ..Default::default()
            },
            indices,
        ))
    }
}
