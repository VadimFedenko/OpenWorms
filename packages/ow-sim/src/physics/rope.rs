// SPDX-License-Identifier: 0BSD

use super::versions::LineWrapRule;
use super::{handle_rope_collision, low_i32, on_rope_terrain_contact_lost, relocate_to};
use crate::objects::PhysicsObjectState;
use crate::state::RoundSimulationState;
use crate::tasks::{TaskData, TaskId, TaskTree};
use crate::{GameCtx, StepError};
use ow_math::{Angle, cosine, distance, screen_heading, sine};
use ow_types::Fix16;

pub const MAXIMUM_ROPE_TRACE_STEPS: usize = 64;
const PIXEL: i32 = Fix16::FIXED16_UNIT_RAW;
const ROPE_TRACE_SEGMENT: i32 = 8 * PIXEL;
// Minimum total attached length, independent of the eight-pixel trace spacing.
const MINIMUM_ROPE_LENGTH: i32 = 10 * PIXEL;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RopeTraceSegment {
    pub start: [i32; 2],
    pub heading: i32,
    pub sine: i32,
    /// Cosine of the heading; the vertical component is subtracted when applying the offset.
    pub cosine: i32,
    pub full_trace_step_end: [i32; 2],
}

#[derive(Clone, Copy, Debug)]
pub struct RopeRoute {
    pub trace_segments: [RopeTraceSegment; MAXIMUM_ROPE_TRACE_STEPS],
    pub free_rope_heading: i32,
    pub free_rope_length: i32,
    pub swing_pivot_step_index: usize,
}

/// Includes the terminal trace record even when its physical length is zero.
fn rope_trace_record_count(length: i32) -> i32 {
    ((length / 8) >> 16) + 1
}

/// Sine and cosine of a W:A heading, in 16.16 units.
pub fn components(heading: i32) -> [Fix16; 2] {
    let heading = Angle::from_wrapping_units(heading);
    [sine(heading), cosine(heading)]
}

fn rope_endpoint([x, y]: [i32; 2], [sine, cosine]: [Fix16; 2], length: i32) -> [i32; 2] {
    let length = Fix16::from_raw(length);
    [
        x.wrapping_add((sine * length).raw()),
        y.wrapping_sub((cosine * length).raw()),
    ]
}

pub(crate) fn is_terrain_solid(state: &RoundSimulationState, x: i32, y: i32) -> bool {
    state.landscape.collision_mask.get(x, y)
}

pub(crate) fn first_solid_terrain_ray_step(
    state: &RoundSimulationState,
    mut x: i32,
    mut y: i32,
    dx: i32,
    dy: i32,
    steps: i32,
) -> i32 {
    for step in 0..=steps {
        if is_terrain_solid(state, x >> 16, y >> 16) {
            return step;
        }
        x = x.wrapping_add(dx);
        y = y.wrapping_add(dy);
    }
    -1
}

pub(crate) fn attach_rope_or_bungee(
    state: &RoundSimulationState,
    entity: &mut PhysicsObjectState,
    x: i32,
    y: i32,
    length: i32,
    heading: i32,
) -> Result<bool, StepError> {
    entity.rope_length = length;
    entity.rope_anchor_x = Fix16::from_raw(x);
    entity.rope_anchor_y = Fix16::from_raw(y);
    let steps = rope_trace_record_count(length);
    entity.rope_trace_step_count = steps;
    let count = usize::try_from(steps)
        .ok()
        .filter(|&count| count != 0)
        .ok_or(StepError::Fatal("line has no segments"))?;
    if count > MAXIMUM_ROPE_TRACE_STEPS {
        return Ok(false);
    }
    entity.rope_trace_steps.clear();
    entity.rope_trace_steps.resize(count, Default::default());
    entity.rope_trace_steps[0].heading_delta = heading;
    entity.orientation_angle_raw = heading.wrapping_sub(0x8000).cast_unsigned() & 0xffff;
    entity.rope_attached = true;
    if state
        .round_initialization
        .rules
        .version
        .rope_attachment_wakes_object()
    {
        entity.motion_update_state = entity.motion_update_state.min(0);
    }
    Ok(true)
}

pub(crate) fn try_attach_rope_nearby(
    state: &mut RoundSimulationState,
    tasks: &mut TaskTree,
    id: TaskId,
    x: i32,
    y: i32,
) -> Result<bool, StepError> {
    let Some(entity) = tasks.get(id).and_then(TaskData::physics_body) else {
        return Ok(false);
    };
    let [initial_position_x, initial_position_y] = [entity.x, entity.y];
    for row in -1..=1 {
        for column in -1..=1 {
            relocate_to(
                state,
                tasks,
                id,
                initial_position_x + Fix16::from_pixels(column),
                initial_position_y + Fix16::from_pixels(row),
            );
            let Some(entity) = tasks.get(id).and_then(TaskData::physics_body) else {
                return Ok(false);
            };
            if entity.rope_attached {
                continue;
            }

            let dx = entity.x - Fix16::from_raw(x);
            let dy = entity.y - Fix16::from_raw(y);
            let heading = screen_heading(dx, dy);
            let length = distance(dx, dy).raw();
            if length < MINIMUM_ROPE_LENGTH {
                continue;
            }
            let direction = [sine(heading), cosine(heading)];
            // The one-pixel-shorter retry does not recheck the full-length minimum.
            for candidate_length_raw in [length, length.wrapping_sub(PIXEL)] {
                let [nx, ny] =
                    rope_endpoint([x, y], direction, candidate_length_raw).map(Fix16::from_raw);
                if relocate_to(state, tasks, id, nx, ny) {
                    let Some(entity) = tasks.physics_body_mut(id) else {
                        return Ok(false);
                    };
                    return attach_rope_or_bungee(
                        state,
                        entity,
                        x,
                        y,
                        candidate_length_raw,
                        i32::from(heading.0),
                    );
                }
            }
        }
    }
    relocate_to(state, tasks, id, initial_position_x, initial_position_y);
    Ok(false)
}

pub(crate) fn try_set_rope_length(
    state: &mut RoundSimulationState,
    tasks: &mut TaskTree,
    id: TaskId,
    length: i32,
) -> Result<bool, StepError> {
    let Some(entity) = tasks.get(id).and_then(TaskData::physics_body) else {
        return Ok(false);
    };
    if !entity.rope_attached || length < MINIMUM_ROPE_LENGTH {
        return Ok(false);
    }
    let steps = rope_trace_record_count(length);
    let count = usize::try_from(steps).expect("line is at least ten pixels");
    if count > MAXIMUM_ROPE_TRACE_STEPS {
        return Ok(false);
    }
    let last = if length >= entity.rope_length {
        entity.rope_trace_steps.len()
    } else {
        count
    };
    let mut position = [entity.rope_anchor_x.raw(), entity.rope_anchor_y.raw()];
    let mut heading = 0i32;
    let segments = entity
        .rope_trace_steps
        .get(..last)
        .ok_or(StepError::Fatal("line length exceeds its segment record"))?;
    let Some((end, rest)) = segments.split_last() else {
        return Err(StepError::Fatal("line has no segments"));
    };
    for segment in rest {
        heading = heading.wrapping_add(segment.heading_delta);
        position = rope_endpoint(position, components(heading), ROPE_TRACE_SEGMENT);
    }
    heading = heading.wrapping_add(end.heading_delta);
    let final_index = i32::try_from(last - 1).expect("64 segments");
    let final_segment_length_raw =
        length.wrapping_sub(final_index.wrapping_mul(ROPE_TRACE_SEGMENT));
    let [sine, cosine] = components(heading);
    let final_segment_length = Fix16::from_raw(final_segment_length_raw);
    let x = Fix16::from_raw(position[0]) + sine * final_segment_length;
    // Resizing rounds the signed vertical component; swinging uses offset.
    let y = Fix16::from_raw(position[1]) + (-cosine) * final_segment_length;
    if !relocate_to(state, tasks, id, x, y) {
        return Ok(false);
    }
    if let Some(entity) = tasks.physics_body_mut(id) {
        entity.rope_trace_steps.resize(count, Default::default());
        entity.rope_trace_step_count = steps;
        let scale = low_i32((i64::from(entity.rope_length) << 16) / i64::from(length));
        entity.velocity_x *= Fix16::from_raw(scale);
        entity.velocity_y *= Fix16::from_raw(scale);
        entity.rope_length = length;
    }
    Ok(true)
}

pub fn plan_rope_route(entity: &PhysicsObjectState) -> Result<RopeRoute, StepError> {
    let count = usize::try_from(entity.rope_trace_step_count).unwrap_or_default();
    if count != entity.rope_trace_steps.len() || count == 0 || count > MAXIMUM_ROPE_TRACE_STEPS {
        return Err(StepError::Fatal("invalid planned line segment count"));
    }

    let mut result = RopeRoute {
        trace_segments: [RopeTraceSegment::default(); MAXIMUM_ROPE_TRACE_STEPS],
        free_rope_heading: 0,
        free_rope_length: entity.rope_length % ROPE_TRACE_SEGMENT,
        swing_pivot_step_index: count - 1,
    };
    let mut position = [entity.rope_anchor_x.raw(), entity.rope_anchor_y.raw()];
    for (segment, step) in result
        .trace_segments
        .iter_mut()
        .zip(&entity.rope_trace_steps)
    {
        result.free_rope_heading = result.free_rope_heading.wrapping_add(step.heading_delta);
        let direction = components(result.free_rope_heading);
        let end = rope_endpoint(position, direction, ROPE_TRACE_SEGMENT);
        *segment = RopeTraceSegment {
            start: position,
            heading: result.free_rope_heading,
            sine: direction[0].raw(),
            cosine: direction[1].raw(),
            full_trace_step_end: end,
        };
        position = end;
    }
    while result.swing_pivot_step_index > 0
        && entity.rope_trace_steps[result.swing_pivot_step_index - 1].signed_wrap_angle_marker == 0
    {
        result.swing_pivot_step_index -= 1;
        result.free_rope_length = result.free_rope_length.wrapping_add(ROPE_TRACE_SEGMENT);
    }
    Ok(result)
}

pub(crate) fn rope_hold_lost(
    state: &RoundSimulationState,
    entity: &PhysicsObjectState,
    plan: &RopeRoute,
    is_worm_object: bool,
) -> bool {
    let rules = state.round_initialization.rules.version;
    if !rules.check_rope_terrain_contacts() {
        return false;
    }
    let [x, y] = plan.trace_segments[0].start;
    if (!rules.skip_bungee_anchor_check() || !is_worm_object || entity.object_state_code != 124)
        && !is_terrain_solid(state, x >> 16, y >> 16)
    {
        return true;
    }
    let mut heading = 0i32;
    let mut from = 0;
    for (index, step) in entity
        .rope_trace_steps
        .iter()
        .take(plan.swing_pivot_step_index)
        .enumerate()
    {
        heading = heading.wrapping_add(step.heading_delta);
        if step.signed_wrap_angle_marker == 0 || (index == 0 && !rules.skip_bungee_anchor_check()) {
            continue;
        }
        let edge = wrap_contact_position(plan, from, index, heading, step.signed_wrap_angle_marker);
        if !is_terrain_solid(state, edge[0] >> 16, edge[1] >> 16) {
            return true;
        }
        from = index + 1;
    }
    false
}

fn wrap_contact_position(
    plan: &RopeRoute,
    from: usize,
    index: usize,
    heading: i32,
    signed_wrap_angle_marker: i32,
) -> [i32; 2] {
    let steps = i32::try_from(index - from + 1).expect("64 segments");
    rope_endpoint(
        plan.trace_segments[from].start,
        components(heading.wrapping_add(signed_wrap_angle_marker)),
        steps * ROPE_TRACE_SEGMENT,
    )
}

// Compare full signed angles here; reducing them to a turn can hide a corner crossing.
fn crosses_rope_corner(initial_heading: i32, trial_heading: i32, corner_heading: i32) -> bool {
    if initial_heading > corner_heading {
        trial_heading < corner_heading
    } else {
        trial_heading > corner_heading
            || (initial_heading == corner_heading && trial_heading < corner_heading)
    }
}

fn consumed_part(
    remaining_swing_fraction: Option<&mut i32>,
    scaled: i32,
    full_swing_substep_count: i32,
    step: i32,
) {
    if let Some(remaining_swing_fraction) = remaining_swing_fraction {
        *remaining_swing_fraction = scaled
            .wrapping_sub(step.wrapping_mul(PIXEL))
            .wrapping_add(PIXEL)
            / full_swing_substep_count.wrapping_sub(step).wrapping_add(1);
    }
}

fn consume_time(t: &mut i32, elapsed_tick_fraction: Fix16) {
    *t = t.wrapping_sub((Fix16::from_raw(*t) * elapsed_tick_fraction).raw());
}

pub(super) fn advance_rope_swing(
    motion: &mut impl super::motion::Motion,
    plan: &RopeRoute,
    remaining_duration: &mut i32,
    remaining_swing_fraction: Option<&mut i32>,
) -> Result<Option<TaskId>, StepError> {
    if plan.free_rope_length <= PIXEL {
        *remaining_duration = 0;
        return Ok(None);
    }
    let entity = motion.body();
    let heading = plan.free_rope_heading;
    let [sine, cosine] = components(heading);
    let mut tangential_speed = (sine * entity.velocity_y + cosine * entity.velocity_x).raw();
    if tangential_speed == 0 {
        {
            let entity = motion.body_mut();
            entity.velocity_x = Fix16::ZERO;
            entity.velocity_y = Fix16::ZERO;
        }
        *remaining_duration = 0;
        return Ok(None);
    }
    let limit = motion
        .world()
        .round_initialization
        .rules
        .extended
        .maximum_rope_speed
        .raw();
    if limit != 0 {
        let low = limit.wrapping_neg();
        tangential_speed = if tangential_speed < low {
            low
        } else {
            tangential_speed.min(limit)
        };
    }
    let direction = if tangential_speed >= 0 { 1i32 } else { -1i32 };
    let circumference = Fix16::from_raw(0x6_487e) * Fix16::from_raw(plan.free_rope_length);
    let rate = i64::from(tangential_speed) * i64::from(PIXEL) / i64::from(circumference.raw());
    let angular_step = Fix16::from_raw(low_i32(rate).clamp(-0x1999, 0x1999));
    let full_swing_substep_count = (tangential_speed.wrapping_abs() >> 16).wrapping_add(1);
    let scaled = remaining_swing_fraction
        .as_ref()
        .map_or(0, |remaining_swing_fraction| {
            full_swing_substep_count.wrapping_mul(**remaining_swing_fraction)
        });
    let swing_substeps = if remaining_swing_fraction.is_some() {
        scaled.wrapping_add(0x8000) >> 16
    } else {
        full_swing_substep_count
    };
    if swing_substeps < 1 {
        *remaining_duration = 0;
        return Ok(None);
    }

    let mut elapsed = Fix16::ZERO;
    let free = plan.swing_pivot_step_index;
    let free_start = plan.trace_segments[free].start;
    let rules = motion.world().round_initialization.rules.version;
    let wrap_rule = rules.rope_corner_direction_rule();
    let before_free = if free == 0 {
        0
    } else {
        plan.trace_segments[free - 1].heading
    };
    for step in 1..=swing_substeps {
        let fraction = Fix16::from_raw(step.wrapping_mul(PIXEL) / full_swing_substep_count);
        let trial_heading = heading.wrapping_add((angular_step * fraction).raw());
        let delta = components(trial_heading);

        if free > 0 {
            let entity = motion.body();
            if (entity.rope_trace_steps[free - 1].signed_wrap_angle_marker < 0) != (direction < 0)
                && crosses_rope_corner(heading, trial_heading, before_free)
            {
                let [x, y] =
                    rope_endpoint(free_start, components(before_free), plan.free_rope_length)
                        .map(Fix16::from_raw);
                if !rules.unwrap_requires_clear_end() || motion.collision(x, y).is_none() {
                    let entity = motion.body_mut();
                    entity.rope_trace_steps[free].heading_delta = 0;
                    entity.rope_trace_steps[free - 1].signed_wrap_angle_marker = 0;
                    consumed_part(
                        remaining_swing_fraction,
                        scaled,
                        full_swing_substep_count,
                        step,
                    );
                    return Ok(None);
                }
            }
        }

        let (state, entity) = motion.world_and_body_mut();
        let mut segment = free_start;
        for index in free..entity.rope_trace_steps.len() - 1 {
            segment = rope_endpoint(segment, delta, ROPE_TRACE_SEGMENT);
            if is_terrain_solid(state, segment[0] >> 16, segment[1] >> 16) {
                let heading_change = trial_heading
                    .wrapping_sub(entity.rope_trace_steps[free].heading_delta)
                    .wrapping_sub(before_free);
                let signed_wrap_angle_marker = match wrap_rule {
                    LineWrapRule::Direction => direction,
                    LineWrapRule::HeadingDeltaOrShiftedSign if heading_change == 0 => {
                        direction >> 16
                    }
                    LineWrapRule::HeadingDeltaOrFixedSign if heading_change == 0 => {
                        direction * PIXEL
                    }
                    _ => heading_change,
                };
                entity.rope_trace_steps[index].signed_wrap_angle_marker = signed_wrap_angle_marker;
                consume_time(remaining_duration, elapsed);
                consumed_part(
                    remaining_swing_fraction,
                    scaled,
                    full_swing_substep_count,
                    step,
                );
                return Ok(None);
            }
        }

        let [x, y] = rope_endpoint(free_start, delta, plan.free_rope_length).map(Fix16::from_raw);
        if let Some(hit) = motion.collision(x, y) {
            consume_time(remaining_duration, elapsed);
            consumed_part(
                remaining_swing_fraction,
                scaled,
                full_swing_substep_count,
                step,
            );
            return Ok(Some(hit));
        }

        {
            let entity = motion.body_mut();
            entity.rope_trace_steps[free].heading_delta = trial_heading.wrapping_sub(before_free);
            entity.velocity_x = Fix16::from_raw(tangential_speed) * delta[1];
            entity.velocity_y = Fix16::from_raw(tangential_speed) * delta[0];
            entity.update_position(x, y);
        }
        elapsed = fraction;
    }
    *remaining_duration = 0;
    Ok(None)
}

pub(crate) fn swing_on_rope(ctx: &mut GameCtx<'_>, id: TaskId) -> Result<bool, StepError> {
    let Some(data) = ctx.tasks.get(id) else {
        return Ok(true);
    };
    let Some(entity) = data.physics_body() else {
        return Ok(true);
    };
    let mut plan = plan_rope_route(entity)?;
    if rope_hold_lost(ctx.state, entity, &plan, data.native_class_code() == 18) {
        on_rope_terrain_contact_lost(ctx, id)?;
    }
    let Some(entity) = ctx.tasks.physics_body_mut(id) else {
        return Ok(true);
    };
    if !entity.rope_attached {
        // Losing the anchor happens before any movement; the full free step remains.
        return Ok(false);
    }

    entity.velocity_x *= entity.rope_velocity_retention;
    entity.velocity_y *= entity.rope_velocity_retention;
    let mut remaining_duration = PIXEL;
    for swing_pass in 0..10 {
        let Some(mut motion) = super::motion::Live::new(ctx.state, ctx.tasks, id) else {
            return Ok(false);
        };
        if let Some(hit) = advance_rope_swing(&mut motion, &plan, &mut remaining_duration, None)? {
            handle_rope_collision(ctx, id, hit)?;
        }
        let Some(entity) = ctx.tasks.get(id).and_then(TaskData::physics_body) else {
            return Ok(true);
        };
        if remaining_duration == 0 || swing_pass == 9 || !entity.rope_attached {
            break;
        }
        plan = plan_rope_route(entity)?;
    }

    let Some(entity) = ctx.tasks.physics_body_mut(id) else {
        return Ok(true);
    };
    let heading = entity
        .rope_trace_steps
        .iter()
        .fold(0i32, |sum, step| sum.wrapping_add(step.heading_delta));
    entity.orientation_angle_raw = heading.wrapping_sub(0x8000).cast_unsigned() & 0xffff;
    let mut angle = heading & 0xffff;
    let [sine, cosine] = components(angle);
    let mut along = (entity.velocity_y * sine + entity.velocity_x * cosine).raw();
    if angle > 0x8000 {
        angle = PIXEL - angle;
        along = along.wrapping_neg();
    }
    if angle < entity.rope_damping_angle_threshold && along < 0 {
        entity.velocity_x = Fix16::from_raw(entity.velocity_x.raw().wrapping_mul(19) / 20);
        entity.velocity_y = Fix16::from_raw(entity.velocity_y.raw().wrapping_mul(19) / 20);
    }
    entity.angular_step_raw = 0;
    Ok(true)
}
