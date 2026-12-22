// SPDX-License-Identifier: 0BSD

use super::{motion::Prediction, plan_rope_route, rope::advance_rope_swing, rope_hold_lost};
use crate::objects::PhysicsObjectState;
use crate::tasks::{TaskData, TaskId, TaskTree};
use crate::{RoundSimulationState, StepError};
use ow_types::Fix16;

#[derive(Clone, Debug)]
pub struct LookaheadResult {
    pub entity: PhysicsObjectState,
    pub rope_swing_input_cancelled: bool,
}

/// Predict one body using an immutable world, including the contact cache.
pub fn probe_forward_path(
    state: &RoundSimulationState,
    tasks: &TaskTree,
    id: TaskId,
    requested_frame_fraction: Fix16,
    ignore_collisions_and_forces: bool,
) -> Result<Option<LookaheadResult>, StepError> {
    let Some(data) = tasks.get(id) else {
        return Ok(None);
    };
    let Some(body) = data.physics_body() else {
        return Ok(None);
    };
    let mut motion = Prediction {
        state,
        tasks,
        id,
        entity: body.clone(),
    };
    let fraction = requested_frame_fraction
        .raw()
        .clamp(0, Fix16::FIXED16_UNIT_RAW);
    let mut rope_swing_input_cancelled = false;
    if fraction > 0 {
        let entity = &mut motion.entity;
        entity.environmental_motion_active_this_step = false;
        if ignore_collisions_and_forces {
            entity.collision_layer_mask = 0;
        } else if entity.collision_layer_mask & super::WATER_COLLISION_MASK != 0
            && entity.y.floor_pixels() > state.water_surface_y_px
        {
            entity.velocity_x = entity.underwater_velocity_retention * entity.velocity_x;
            entity.velocity_y =
                entity.underwater_velocity_retention * entity.velocity_y + Fix16::from_raw(19_660);
        } else {
            super::accelerate(&mut motion, data.native_class_code());
        }
        if motion.entity.rope_attached {
            rope_swing_input_cancelled = swing(&mut motion, data, fraction)?;
        } else {
            let mut time = fraction;
            super::collision::move_body(&mut motion, &mut time)?;
        }
    }
    Ok(Some(LookaheadResult {
        entity: motion.entity,
        rope_swing_input_cancelled,
    }))
}

fn swing(
    motion: &mut Prediction<'_>,
    data: &TaskData,
    requested_frame_fraction: i32,
) -> Result<bool, StepError> {
    let state = motion.state;
    let entity = &mut motion.entity;
    let is_worm_object = matches!(data, TaskData::Worm(_));
    let mut rope_horizontal_swing_input_active =
        matches!(data, TaskData::Worm(worm) if worm.body.rope_horizontal_swing_input_active != 0);
    let mut plan = plan_rope_route(entity)?;
    if rope_hold_lost(state, entity, &plan, is_worm_object) {
        return Ok(false);
    }
    entity.velocity_x *= entity.rope_velocity_retention;
    entity.velocity_y *= entity.rope_velocity_retention;
    let mut time = Fix16::FIXED16_UNIT_RAW;
    let mut remaining_swing_fraction = requested_frame_fraction;
    let mut rope_swing_input_cancelled = false;
    for collision_attempt in 0..10 {
        if let Some(hit) = advance_rope_swing(
            motion,
            &plan,
            &mut time,
            Some(&mut remaining_swing_fraction),
        )? && bounce(
            motion,
            hit,
            is_worm_object,
            rope_horizontal_swing_input_active,
        )? {
            rope_swing_input_cancelled = true;
            rope_horizontal_swing_input_active = false;
        }
        if time == 0 || collision_attempt == 9 {
            break;
        }
        plan = plan_rope_route(&motion.entity)?;
    }
    let entity = &mut motion.entity;
    let heading = entity
        .rope_trace_steps
        .iter()
        .fold(0x8000i32, |sum, step| sum.wrapping_add(step.heading_delta));
    entity.orientation_angle_raw = heading.cast_unsigned() & 0xffff;
    Ok(rope_swing_input_cancelled)
}

fn bounce(
    motion: &mut Prediction<'_>,
    hit: TaskId,
    worm: bool,
    rope_horizontal_swing_input_active: bool,
) -> Result<bool, StepError> {
    let state = motion.state;
    let Some(other) = motion.tasks.physics_body(hit) else {
        return Ok(false);
    };
    if worm && matches!(other.layer, 11 | 12) {
        return Ok(false);
    }
    let stop = other.layer == 5 && state.participants.batty_rope_mode >= 2;
    let entity = &mut motion.entity;
    if stop {
        entity.velocity_x = Fix16::ZERO;
        entity.velocity_y = Fix16::ZERO;
    } else {
        entity.velocity_x = -(entity.velocity_x * entity.rope_collision_rebound_factor);
        entity.velocity_y = -(entity.velocity_y * entity.rope_collision_rebound_factor);
    }
    let speed = entity
        .velocity_x
        .raw()
        .wrapping_abs()
        .wrapping_add(entity.velocity_y.raw().wrapping_abs());
    if !rope_horizontal_swing_input_active
        || (!state
            .round_initialization
            .rules
            .version
            .keep_high_speed_rope_thrust()
            && speed >= 0x10_0000)
    {
        return Ok(false);
    }
    if entity.motion_lock == 0 {
        let dx = entity
            .velocity_x
            .checked_div(entity.object_mass)
            .ok_or(StepError::Fatal("draw-time thrust mass division"))?;
        let dy = entity
            .velocity_y
            .checked_div(entity.object_mass)
            .ok_or(StepError::Fatal("draw-time thrust mass division"))?;
        entity.velocity_x += dx;
        entity.velocity_y += dy;
    }
    Ok(state.round_initialization.rules.extended.maximum_rope_speed != Fix16::ZERO)
}
