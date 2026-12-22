// SPDX-License-Identifier: 0BSD

use super::{
    CollisionApproachSide, TANGENTIAL_SPEED_THRESHOLD_INDEX, TOTAL_ABSOLUTE_SPEED_THRESHOLD_INDEX,
    initialize_default_forces, low_i32, physics_force_field, query_collision_position,
};
use crate::objects::PhysicsObjectState;
use crate::tasks::{TaskData, TaskId, TaskTree};
use crate::{GameCtx, GameEvent, StepError};
use ow_types::Fix16;

pub(crate) fn handle_collision_impact(
    ctx: &mut GameCtx<'_>,
    receiver: TaskId,
    moving: TaskId,
    side: CollisionApproachSide,
) -> Result<i32, StepError> {
    match ctx.tasks.get(receiver) {
        Some(TaskData::Worm(_)) => {
            crate::worms::handle_collision_impact(ctx, receiver, moving, side)
        }
        Some(TaskData::Object(_)) => {
            crate::objects::handle_collision_impact(ctx, receiver, moving, side)
        }
        _ => Ok(0),
    }
}

pub(crate) fn confirm_collision_contact(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    other: TaskId,
    side: CollisionApproachSide,
) -> Result<bool, StepError> {
    match ctx.tasks.get(id) {
        Some(TaskData::Worm(_)) => crate::worms::confirm_collision_contact(ctx, id, other, side),
        Some(TaskData::Object(_)) => {
            crate::objects::confirm_collision_contact(ctx, id, other, side)
        }
        _ => Ok(true),
    }
}

pub(crate) fn push(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    dx: Fix16,
    dy: Fix16,
) -> Result<(), StepError> {
    match ctx.tasks.get(id) {
        Some(TaskData::Worm(_)) => crate::worms::push(ctx, id, dx, dy),
        Some(TaskData::Object(_)) => crate::objects::push(ctx, id, dx, dy),
        _ => Ok(()),
    }
}

pub(crate) fn base_push(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    dx: Fix16,
    dy: Fix16,
) -> Result<(), StepError> {
    if let Some(entity) = ctx.tasks.physics_body_mut(id) {
        entity.velocity_x += dx;
        entity.velocity_y += dy;
    }
    Ok(())
}

pub(crate) fn apply_mass_scaled_impulse(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    dx: i32,
    dy: i32,
    spin: i32,
) -> Result<bool, StepError> {
    let Some(entity) = ctx.tasks.physics_body_mut(id) else {
        return Ok(false);
    };
    if entity.motion_lock != 0 {
        return Ok(false);
    }
    entity.velocity_x += by_mass(dx, entity.object_mass)?;
    entity.velocity_y += by_mass(dy, entity.object_mass)?;
    entity.angular_step_raw = entity.angular_step_raw.wrapping_add(spin);
    Ok(true)
}

fn by_mass(apply_impulse: i32, object_mass: Fix16) -> Result<Fix16, StepError> {
    Fix16::from_raw(apply_impulse)
        .checked_div(object_mass)
        .ok_or(StepError::Fatal("entity impulse mass division"))
}

pub(crate) fn on_submersion_changed(ctx: &mut GameCtx<'_>, id: TaskId) {
    if let Some(TaskData::Object(crate::objects::Object::Projectile(shot))) = ctx.tasks.get_mut(id)
        && core::mem::take(&mut shot.water_entry_announced)
    {
        return;
    }
    play_water_splash(ctx, id);
}

pub(crate) fn skimmed_water(ctx: &mut GameCtx<'_>, id: TaskId) -> Result<(), StepError> {
    sound_at_entity(ctx, id, 58);
    if matches!(ctx.tasks.get(id), Some(TaskData::Worm(_))) {
        crate::worms::skimmed_water(ctx, id)?;
    }
    Ok(())
}

pub(crate) fn play_water_splash(ctx: &mut GameCtx<'_>, id: TaskId) {
    sound_at_entity(ctx, id, 57);
}

fn sound_at_entity(ctx: &mut GameCtx<'_>, source: TaskId, id: i32) {
    if let Some(entity) = ctx.tasks.get(source).and_then(TaskData::physics_body) {
        let mut volume = Fix16::ONE;
        if id == 57 {
            let raw = (sum_absolute_velocity_raw(entity) / 5).wrapping_add(32768);
            volume = Fix16::from_raw(
                if matches!(
                    ctx.tasks.get(source),
                    Some(TaskData::Object(crate::objects::Object::Arrow(_)))
                ) {
                    raw / 20
                } else {
                    raw
                },
            );
        }
        ctx.emit(GameEvent::Audio(crate::AudioCue {
            volume,
            ..crate::AudioCue::effect(
                id,
                0,
                crate::SoundOrigin::Object(source, entity.x, entity.y),
            )
        }));
    }
}

fn sum_absolute_velocity_raw(entity: &PhysicsObjectState) -> i32 {
    entity
        .velocity_x
        .raw()
        .wrapping_abs()
        .wrapping_add(entity.velocity_y.raw().wrapping_abs())
}

fn stop_if_l1_speed_below(tasks: &mut TaskTree, id: TaskId, threshold: i32) {
    if let Some(entity) = tasks.physics_body_mut(id)
        && sum_absolute_velocity_raw(entity) < threshold
    {
        entity.velocity_x = Fix16::ZERO;
        entity.velocity_y = Fix16::ZERO;
    }
}

fn axis_speed(entity: &PhysicsObjectState, vertical: bool) -> (Fix16, Fix16) {
    if vertical {
        (entity.velocity_y, entity.velocity_x)
    } else {
        (entity.velocity_x, entity.velocity_y)
    }
}

pub(crate) fn ordinary_collision_response(
    ctx: &mut GameCtx<'_>,
    receiver: TaskId,
    moving: TaskId,
    side: CollisionApproachSide,
) -> Result<i32, StepError> {
    let Some(mover) = ctx.tasks.get(moving).and_then(TaskData::physics_body) else {
        return Ok(0);
    };
    let Some(hit) = ctx.tasks.get(receiver).and_then(TaskData::physics_body) else {
        return Ok(0);
    };
    let mut impulses = [0; 2];
    let (source_mass, target_mass) = (mover.object_mass, hit.object_mass);
    if side != CollisionApproachSide::None {
        let vertical = side.vertical();
        let (source, cross) = axis_speed(mover, vertical);
        let (target, _) = axis_speed(hit, vertical);
        let source_momentum = source * source_mass;
        let target_momentum = target * target_mass;
        let tangential_speed_cutoff_raw =
            ctx.state.collision_stop_thresholds[TANGENTIAL_SPEED_THRESHOLD_INDEX].raw();
        let cross = cross * hit.tangential_velocity_retention;
        let cross = if cross.raw().wrapping_abs() < tangential_speed_cutoff_raw {
            Fix16::ZERO
        } else {
            cross
        };
        if let Some(mover) = ctx.tasks.physics_body_mut(moving) {
            if vertical {
                mover.velocity_x = cross;
            } else {
                mover.velocity_y = cross;
            }
        }
        if source_momentum.raw().signum() == target_momentum.raw().signum()
            && source.raw().wrapping_abs() <= target.raw().wrapping_abs()
        {
            return Ok(1);
        }

        let momentum_delta = source_momentum - target_momentum;
        impulses[usize::from(vertical)] =
            if momentum_delta.raw().wrapping_abs() >= tangential_speed_cutoff_raw {
                (momentum_delta * Fix16::from_raw(0x8000)).raw()
            } else {
                momentum_delta.raw()
            };
    }

    if let Some(target) = ctx.tasks.physics_body_mut(receiver) {
        target.velocity_x += by_mass(impulses[0], target_mass)?;
        target.velocity_y += by_mass(impulses[1], target_mass)?;
    }
    if let Some(source) = ctx.tasks.physics_body_mut(moving) {
        source.velocity_x -= by_mass(impulses[0], source_mass)?;
        source.velocity_y -= by_mass(impulses[1], source_mass)?;
    }
    let threshold = ctx.state.collision_stop_thresholds[TOTAL_ABSOLUTE_SPEED_THRESHOLD_INDEX].raw();
    stop_if_l1_speed_below(ctx.tasks, moving, threshold);
    stop_if_l1_speed_below(ctx.tasks, receiver, threshold);
    Ok(1)
}

fn reflect_collision_velocity(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    other: TaskId,
    direction: CollisionApproachSide,
) -> Result<(), StepError> {
    let Some(entity) = ctx.tasks.physics_body_mut(id) else {
        return Ok(());
    };
    if direction.vertical() {
        entity.velocity_x *= entity.tangential_velocity_retention;
        entity.velocity_y = -(entity.velocity_y * entity.restitution_y);
        return Ok(());
    }
    if direction == CollisionApproachSide::None {
        return Ok(());
    }

    if entity.allow_wall_step {
        let dx = Fix16::from_pixels(if entity.velocity_x >= Fix16::ZERO {
            1
        } else {
            -1
        });
        let worm = matches!(ctx.tasks.get(id), Some(TaskData::Worm(_)));
        'steps: for dy in [-Fix16::ONE, Fix16::ONE] {
            let mut blocking_contacts = 0;
            loop {
                let Some(entity) = ctx.tasks.get(id).and_then(TaskData::physics_body) else {
                    return Ok(());
                };
                let (x, y) = (entity.x + dx, entity.y + dy);
                let Some(blocker) = query_collision_position(ctx.state, ctx.tasks, id, x, y) else {
                    if let Some(entity) = ctx.tasks.physics_body_mut(id) {
                        entity.update_position(x, y);
                        entity.motion_update_state = entity.motion_update_state.min(0);
                        let wall_step_velocity_retention_raw =
                            entity.tangential_velocity_retention.raw().wrapping_mul(30) / 32;
                        entity.velocity_x *= Fix16::from_raw(wall_step_velocity_retention_raw);
                    }
                    return Ok(());
                };
                if blocker == other
                    || !ctx
                        .state
                        .round_initialization
                        .rules
                        .version
                        .wall_slip_tests_blockers()
                    || handle_collision_impact(ctx, blocker, id, direction)? == 0
                {
                    continue 'steps;
                }
                if !worm
                    || ctx
                        .tasks
                        .get(blocker)
                        .and_then(TaskData::physics_body)
                        .is_none_or(|entity| entity.layer != 3)
                {
                    blocking_contacts += 1;
                    if blocking_contacts == 2 {
                        return Ok(());
                    }
                }
            }
        }
    }

    if let Some(entity) = ctx.tasks.physics_body_mut(id) {
        entity.velocity_x = -(entity.velocity_x * entity.restitution_x);
        entity.velocity_y *= entity.tangential_velocity_retention;
    }
    Ok(())
}

fn resolve_collision_pair(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    other: TaskId,
    direction: CollisionApproachSide,
) -> Result<(), StepError> {
    reflect_collision_velocity(ctx, id, other, direction)?;
    let threshold = ctx.state.collision_stop_thresholds[TOTAL_ABSOLUTE_SPEED_THRESHOLD_INDEX].raw();
    stop_if_l1_speed_below(ctx.tasks, id, threshold);
    stop_if_l1_speed_below(ctx.tasks, other, threshold);
    Ok(())
}

fn force_holds(speed: Fix16, bounce: Fix16, force: Fix16) -> bool {
    let (speed, bounce, force) = (speed.raw(), bounce.raw(), force.raw());
    if !(1..65_536).contains(&bounce) || speed == 0 || speed.signum() != force.signum() {
        return false;
    }
    let lhs = i64::from(force.wrapping_abs()) * i64::from(65_536 + bounce);
    let rhs = i64::from(speed.wrapping_abs()) * i64::from(65_536 - bounce);
    lhs >= rhs
}

pub(crate) fn confirm_default_collision(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    other: TaskId,
    direction: CollisionApproachSide,
) -> Result<bool, StepError> {
    let rules = ctx.state.round_initialization.rules.version;
    let tag = ctx.tasks.get(id).map(TaskData::native_class_code);
    let worm = tag == Some(18);
    if rules.pair_rubberworm_impulses() && !matches!(tag, Some(18 | 28)) {
        if handle_collision_impact(ctx, other, id, direction)? == 0 {
            resolve_collision_pair(ctx, id, other, direction)?;
        }
        return Ok(true);
    }

    let mid = rules.check_response_before_forces();
    if mid && handle_collision_impact(ctx, other, id, direction)? != 0 {
        return Ok(true);
    }
    initialize_default_forces(ctx.state, ctx.tasks, id);
    let Some(entity) = ctx.tasks.get(id).and_then(TaskData::physics_body) else {
        return Ok(true);
    };
    let field = physics_force_field(ctx.state);
    let pull = rules
        .consult_environmental_force_on_collision()
        .then(|| field.pull(&super::field_body(entity, tag), true));
    let weighs = field.worm_restitution != Fix16::ZERO
        || pull
            .is_some_and(|pull| pull.kind != crate::environment_forces::PullKind::OrdinaryGravity);
    let bounces = [entity.restitution_x, entity.restitution_y];
    if weighs && let Some(entity) = ctx.tasks.physics_body_mut(id) {
        let component = pull.filter(|pull| pull.force_direction_defined);
        let use_x_restitution = direction == CollisionApproachSide::Left
            || (direction == CollisionApproachSide::Right && rules.right_hit_uses_x_restitution());
        if use_x_restitution {
            let force = component.map_or(Fix16::from_raw(i32::MAX), |pull| pull.x);
            if force_holds(entity.velocity_x, entity.restitution_x, force) {
                entity.restitution_x = Fix16::ZERO;
            }
        } else {
            let force = component.map_or(Fix16::from_raw(direction.word()), |pull| pull.y);
            if force_holds(entity.velocity_y, entity.restitution_y, force) {
                entity.restitution_y = Fix16::ZERO;
            }
        }
    }
    if mid || handle_collision_impact(ctx, other, id, direction)? == 0 {
        resolve_collision_pair(ctx, id, other, direction)?;
    }
    if weighs && let Some(entity) = ctx.tasks.physics_body_mut(id) {
        entity.restitution_x = bounces[0];
        entity.restitution_y = bounces[1];
    }
    Ok(!weighs || !mid || !worm || (bounces[1].raw() & 255) != 0)
}

pub(crate) fn handle_rope_collision(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    other: TaskId,
) -> Result<(), StepError> {
    if matches!(ctx.tasks.get(id), Some(TaskData::Worm(_))) {
        crate::worms::handle_rope_collision(ctx, id, other)
    } else {
        default_rope_collision(ctx, id, other)
    }
}

pub(crate) fn default_rope_collision(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    other: TaskId,
) -> Result<(), StepError> {
    let transfer_rebound_to_target = ctx.state.participants.batty_rope_mode >= 2
        && ctx
            .tasks
            .get(other)
            .and_then(TaskData::physics_body)
            .is_some_and(|e| e.layer == 5);
    let Some(entity) = ctx.tasks.physics_body_mut(id) else {
        return Ok(());
    };
    let dx = entity.velocity_x * entity.rope_collision_rebound_factor;
    let dy = entity.velocity_y * entity.rope_collision_rebound_factor;
    if transfer_rebound_to_target {
        if let Some(hit) = ctx.tasks.physics_body_mut(other) {
            hit.velocity_x = dx;
            hit.velocity_y = dy;
        }
        if let Some(moving) = ctx.tasks.physics_body_mut(id) {
            moving.velocity_x = Fix16::ZERO;
            moving.velocity_y = Fix16::ZERO;
        }
    } else {
        entity.velocity_x = -dx;
        entity.velocity_y = -dy;
    }
    Ok(())
}

pub(crate) fn on_rope_terrain_contact_lost(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
) -> Result<(), StepError> {
    if matches!(ctx.tasks.get(id), Some(TaskData::Worm(_))) {
        return crate::worms::on_rope_terrain_contact_lost(ctx, id);
    }
    if let Some(entity) = ctx.tasks.physics_body_mut(id) {
        entity.rope_trace_steps.clear();
        entity.rope_attached = false;
    }
    Ok(())
}

pub(crate) fn rolling_angular_step(
    velocity_x: Fix16,
    velocity_y: Fix16,
    rotation_radius_fixed: i32,
) -> Result<i32, StepError> {
    let third_point_y = velocity_y.raw().wrapping_abs() / 3;
    let divisor = Fix16::from_raw(low_i32((411_774 * i64::from(rotation_radius_fixed)) >> 16));
    if third_point_y <= velocity_x.raw().wrapping_abs() {
        return Ok(by_mass(velocity_x.raw(), divisor)?.raw());
    }
    let speed = by_mass(third_point_y, divisor)?;
    Ok(if velocity_x < Fix16::ZERO {
        -speed
    } else {
        speed
    }
    .raw())
}
