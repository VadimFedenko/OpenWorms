// SPDX-License-Identifier: 0BSD
//! Ordered world physics, collision queries, and terrain changes.

mod collision;
mod drop_points;
mod effects;
mod explosion;
mod motion;
mod probe_forward_path;
mod responses;
mod rope;
mod terrain;
mod versions;

pub use collision::*;
pub use drop_points::*;
pub(crate) use effects::*;
pub use explosion::*;
pub use ow_math::{atan2, screen_heading};
pub use probe_forward_path::*;
pub(crate) use responses::*;
pub use rope::*;
pub use terrain::*;

use crate::environment_forces::{FieldBody, PhysicsBodyClass, PhysicsForceField};
use crate::objects::PhysicsObjectState;
use crate::state::RoundSimulationState;
use crate::tasks::{TaskData, TaskId, TaskTree};
use crate::{GameCtx, StepError};
use ow_types::Fix16;

const WATER_COLLISION_MASK: u32 = 1 << 22;
const TANGENTIAL_SPEED_THRESHOLD_INDEX: usize = 0;
const TOTAL_ABSOLUTE_SPEED_THRESHOLD_INDEX: usize = 2;

pub(crate) use ow_types::wrapping_low_i32 as low_i32;

pub(crate) fn step(ctx: &mut GameCtx<'_>) -> Result<(), StepError> {
    for index in 0..ctx.tasks.physics_slot_count() {
        if let Some(id) = ctx.tasks.physics_id_at(index)
            && let Some(entity) = ctx.tasks.physics_body_mut(id)
        {
            entity.processed_during_physics_pass = false;
        }
    }

    let integrate_once_per_object = ctx
        .state
        .round_initialization
        .rules
        .version
        .integrate_each_object_once();
    let mut index = 0;
    while index < ctx.tasks.physics_slot_count() {
        let entity = ctx.tasks.physics_id_at(index);
        index += 1;
        if let Some(id) = entity
            && ctx
                .tasks
                .get(id)
                .and_then(TaskData::physics_body)
                .is_some_and(|entity| !entity.processed_during_physics_pass)
        {
            step_physics_object(
                ctx,
                id,
                u32::try_from(index).expect("physics order fits game counter"),
            )?;
            if let Some(entity) = ctx.tasks.physics_body_mut(id) {
                entity.processed_during_physics_pass = integrate_once_per_object;
            }
        }
    }
    Ok(())
}

fn step_physics_object(ctx: &mut GameCtx<'_>, id: TaskId, order: u32) -> Result<(), StepError> {
    let Some(entity) = ctx.tasks.physics_body_mut(id) else {
        return Ok(());
    };
    if !entity.physics_enabled || entity.motion_lock != 0 {
        return Ok(());
    }

    if entity.motion_update_state > 0 {
        if !order.wrapping_add(ctx.state.frame.0).is_multiple_of(13)
            && !entity.active_physics_object()
        {
            if ctx.state.random.earthquake_impulse_amplitude != 0 {
                apply_earthquake_impulse(ctx, id)?;
            }
            return Ok(());
        }
        entity.motion_update_state = 0;
    }

    let was_submerged = entity.begin_motion_step();
    update_collision_overlaps(ctx.state, ctx.tasks, id);
    if !apply_water_physics(ctx, id, was_submerged)? {
        integrate_forces(ctx.state, ctx.tasks, id);
    }

    let Some(entity) = ctx.tasks.get(id).and_then(TaskData::physics_body) else {
        return Ok(());
    };
    if entity.submerged != was_submerged {
        on_submersion_changed(ctx, id);
    }
    let Some(entity) = ctx.tasks.get(id).and_then(TaskData::physics_body) else {
        return Ok(());
    };
    let moved_on_line = entity.rope_attached && swing_on_rope(ctx, id)?;
    if !moved_on_line {
        let mut time = Fix16::FIXED16_UNIT_RAW;
        let mut counted = 0;
        while time != 0 && counted < 2 {
            let hit = integrate_velocity(ctx.state, ctx.tasks, id, &mut time)?;
            let Some(other) = hit.other else { break };
            if confirm_collision_contact(ctx, id, other, hit.direction)? {
                counted += 1;
            }
            if ctx.tasks.get(id).is_none() {
                return Ok(());
            }
        }
        if let Some(entity) = ctx.tasks.physics_body_mut(id)
            && entity.rotation_radius_fixed != 0
        {
            entity.angular_step_raw = rolling_angular_step(
                entity.velocity_x,
                entity.velocity_y,
                entity.rotation_radius_fixed,
            )?;
            entity.orientation_angle_raw = entity
                .orientation_angle_raw
                .wrapping_add(entity.angular_step_raw.cast_unsigned());
        }
    }

    let floater_clips = ctx
        .state
        .round_initialization
        .rules
        .version
        .mark_submerged_at_bottom();
    let Some(entity) = ctx.tasks.physics_body_mut(id) else {
        return Ok(());
    };
    let floor = ctx.state.bounds.bottom_despawn_y;
    if floater_clips
        && entity.collision_layer_mask & WATER_COLLISION_MASK != 0
        && !entity.submerged
        && entity.y.floor_pixels() >= floor
    {
        entity.submerged = true;
        entity.y = Fix16::from_pixels(floor);
        on_submersion_changed(ctx, id);
    }
    let Some(entity) = ctx.tasks.physics_body_mut(id) else {
        return Ok(());
    };
    let projectile_axis_speed_limit = ctx
        .state
        .round_initialization
        .rules
        .extended
        .maximum_projectile_speed;
    if projectile_axis_speed_limit != Fix16::ZERO {
        entity.velocity_x = limit_speed(entity.velocity_x, projectile_axis_speed_limit);
        entity.velocity_y = limit_speed(entity.velocity_y, projectile_axis_speed_limit);
    }
    let stationary = entity.velocity_x == Fix16::ZERO && entity.velocity_y == Fix16::ZERO;
    let [x, y] = [entity.x, entity.y];
    if stationary
        && query_collision_position(ctx.state, ctx.tasks, id, x, y + Fix16::ONE).is_some()
        && let Some(entity) = ctx.tasks.physics_body_mut(id)
    {
        entity.environmental_motion_active_this_step = false;
    }

    if ctx.state.random.earthquake_impulse_amplitude != 0
        && ctx
            .tasks
            .get(id)
            .and_then(TaskData::physics_body)
            .is_some_and(|e| !e.environmental_motion_active_this_step)
    {
        apply_earthquake_impulse(ctx, id)?;
    }
    if let Some(entity) = ctx.tasks.physics_body_mut(id)
        && !entity.active_physics_object()
    {
        entity.motion_update_state = 1;
    }
    Ok(())
}

fn limit_speed(value: Fix16, limit: Fix16) -> Fix16 {
    if value < -limit {
        -limit
    } else {
        value.min(limit)
    }
}

fn apply_earthquake_impulse(ctx: &mut GameCtx<'_>, id: TaskId) -> Result<(), StepError> {
    let Some(entity) = ctx.tasks.get(id).and_then(TaskData::physics_body) else {
        return Ok(());
    };
    if entity.submerged {
        return Ok(());
    }
    let team = owning_team(ctx.tasks, id);
    let active = u8::try_from(ctx.state.random.earthquake_source_team.0).unwrap_or_default();
    if active != 0 && team != 0 {
        let allied = alliance(ctx.state, active) == alliance(ctx.state, team);
        let options = &ctx.state.round_initialization.rules.extended;
        let phasing = if allied {
            options.allied_worm_phasing
        } else {
            options.enemy_worm_phasing
        };
        if phasing >= 3 {
            return Ok(());
        }
    }
    let impulse_amplitude_raw = i64::from(ctx.state.random.earthquake_impulse_amplitude);
    let draw = |ctx: &mut GameCtx<'_>| {
        let bytes = ctx.game_random().to_le_bytes();
        let displacement = i32::from(u16::from_le_bytes([bytes[1], bytes[2]])) - 0x8000;
        Fix16::from_raw(low_i32(
            (impulse_amplitude_raw * i64::from(displacement)) >> 16,
        ))
    };
    let dx = draw(ctx);
    let dy = draw(ctx);
    if dx != Fix16::ZERO || dy != Fix16::ZERO {
        push(ctx, id, dx, dy)?;
    }
    Ok(())
}

fn apply_water_physics(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    was_submerged: bool,
) -> Result<bool, StepError> {
    let Some(entity) = ctx.tasks.get(id).and_then(TaskData::physics_body) else {
        return Ok(false);
    };
    let water = ctx.state.water_surface_y_px;
    if entity.collision_layer_mask & WATER_COLLISION_MASK == 0 || entity.y.floor_pixels() <= water {
        return Ok(false);
    }
    let scaled_horizontal_speed = (entity.velocity_x
        * entity.water_skimming_horizontal_speed_multiplier)
        .raw()
        .wrapping_abs();
    let velocity_y = entity.velocity_y.raw().wrapping_abs();
    let velocity_x = entity.velocity_x.raw().wrapping_abs();
    let x = entity.x;
    let water = Fix16::from_pixels(water);
    if !was_submerged
        && scaled_horizontal_speed > velocity_y.wrapping_mul(3)
        && velocity_y < 0x8_0000
        && velocity_x > 0x6_0000
        && query_collision_position(ctx.state, ctx.tasks, id, x, water).is_none()
    {
        if let Some(entity) = ctx.tasks.physics_body_mut(id) {
            entity.velocity_x *= Fix16::from_raw(0xcccc);
            entity.y = water;
            entity.velocity_y = -entity.velocity_y;
        }
        skimmed_water(ctx, id)?;
        return Ok(false);
    }
    if let Some(entity) = ctx.tasks.physics_body_mut(id) {
        entity.velocity_x = entity.underwater_velocity_retention * entity.velocity_x;
        entity.velocity_y =
            entity.underwater_velocity_retention * entity.velocity_y + Fix16::from_raw(19_660);
        entity.submerged = true;
    }
    Ok(true)
}

pub(crate) fn field_body(entity: &PhysicsObjectState, tag: Option<u8>) -> FieldBody {
    let kind = match tag {
        Some(8) => PhysicsBodyClass::Mine,
        Some(15) => PhysicsBodyClass::Crate,
        Some(18) => PhysicsBodyClass::Worm,
        Some(21) => PhysicsBodyClass::Gravestone,
        Some(30) => PhysicsBodyClass::OilDrum,
        _ => PhysicsBodyClass::Other,
    };
    FieldBody {
        kind,
        position: [entity.x, entity.y],
        velocity: [entity.velocity_x, entity.velocity_y],
        restitution: [entity.restitution_x, entity.restitution_y],
        collision_layers: entity.collision_layer_mask,
        rope_attached: entity.rope_attached,
        gravity_multiplier: entity.gravity_multiplier,
        wind_strength_multiplier: entity.wind_strength_multiplier,
        per_step_velocity_retention: entity.per_step_velocity_retention,
        tangential_velocity_retention: entity.tangential_velocity_retention,
        environmental_motion_active_this_step: entity.environmental_motion_active_this_step,
    }
}

fn apply_field_body(entity: &mut PhysicsObjectState, body: FieldBody) {
    [entity.velocity_x, entity.velocity_y] = body.velocity;
    [entity.restitution_x, entity.restitution_y] = body.restitution;
    entity.collision_layer_mask = body.collision_layers;
    entity.rope_attached = body.rope_attached;
    entity.gravity_multiplier = body.gravity_multiplier;
    entity.wind_strength_multiplier = body.wind_strength_multiplier;
    entity.per_step_velocity_retention = body.per_step_velocity_retention;
    entity.environmental_motion_active_this_step = body.environmental_motion_active_this_step;
}

pub(crate) fn physics_force_field(state: &RoundSimulationState) -> PhysicsForceField {
    let rules = &state.round_initialization.rules;
    let options = &rules.extended;
    PhysicsForceField {
        width: state.landscape.collision_mask.width().into(),
        height: state.landscape.collision_mask.height().into(),
        rubberworm_gravity_type: options.rubberworm_gravity_type,
        engine_emulation_mode: rules.version.emulation.cast_signed(),
        legacy_black_hole_repels_at_center: options.legacy_black_hole_repels_at_center,
        legacy_build_165_compatibility: rules.version.legacy_build_165_compatibility,
        gravity: state.gravity,
        wind: state.wind,
        rubberworm_gravity_strength: options.rubberworm_gravity_strength,
        worm_restitution: options.rubberworm_bounciness,
        tangential_speed_cutoff: state.collision_stop_thresholds[TANGENTIAL_SPEED_THRESHOLD_INDEX],
        total_absolute_speed_cutoff: state.collision_stop_thresholds
            [TOTAL_ABSOLUTE_SPEED_THRESHOLD_INDEX],
    }
}

pub(crate) fn initialize_default_forces(
    state: &RoundSimulationState,
    tasks: &mut TaskTree,
    id: TaskId,
) {
    let tag = tasks.get(id).map(TaskData::native_class_code);
    if let Some(entity) = tasks.physics_body_mut(id) {
        default_forces(state, entity, tag);
    }
}
fn default_forces(state: &RoundSimulationState, entity: &mut PhysicsObjectState, tag: Option<u8>) {
    if matches!(tag, Some(15 | 21 | 30)) {
        return;
    }
    let options = &state.round_initialization.rules.extended;
    let worm = tag == Some(18);
    if entity.per_step_velocity_retention == Fix16::ONE
        && options.rubberworm_air_viscosity != Fix16::ZERO
        && (options.air_viscosity_affects_worms != 0 || !worm)
    {
        entity.per_step_velocity_retention = Fix16::ONE - options.rubberworm_air_viscosity;
    }
    if entity.wind_strength_multiplier == Fix16::ZERO
        && options.rubberworm_wind_influence != Fix16::ZERO
        && (options.wind_influence_affects_worms != 0 || !worm)
    {
        entity.wind_strength_multiplier = options.rubberworm_wind_influence;
    }
}

fn apply_vertical_gravity(entity: &mut PhysicsObjectState, gravity: Fix16) {
    let pull = gravity * entity.gravity_multiplier;
    if pull != Fix16::ZERO {
        entity.velocity_y += pull;
        entity.environmental_motion_active_this_step = true;
    }
}

pub(crate) fn integrate_forces(state: &mut RoundSimulationState, tasks: &mut TaskTree, id: TaskId) {
    let Some(data) = tasks.get(id) else {
        return;
    };
    let tag = data.native_class_code();
    if let Some(mut motion) = motion::Live::new(state, tasks, id) {
        accelerate(&mut motion, tag);
    }
}

fn accelerate(motion: &mut impl motion::Motion, tag: u8) {
    let field = physics_force_field(motion.world());
    let entity = motion.body_mut();
    let rubberworm_profile_10 = field.engine_emulation_mode == 10;
    if !rubberworm_profile_10 && entity.rope_attached {
        apply_vertical_gravity(entity, field.gravity);
        return;
    }

    let (state, entity) = motion.world_and_body_mut();
    default_forces(state, entity, Some(tag));
    let mut gravity = field.gravity;
    if field.rubberworm_gravity_type != 0 && field.engine_emulation_mode != 9 {
        let mut body = field_body(motion.body(), Some(tag));
        let resolved =
            field.apply_rubberworm_forces(&mut body, |x, y| motion.collision(x, y).is_some());
        apply_field_body(motion.body_mut(), body);
        let Some(pull) = resolved else { return };
        gravity = pull;
    }

    let entity = motion.body_mut();
    if rubberworm_profile_10 && entity.rope_attached {
        apply_vertical_gravity(entity, gravity);
    } else {
        environmental_acceleration(motion, gravity);
    }
}

fn environmental_acceleration(motion: &mut impl motion::Motion, standard_gravity: Fix16) {
    let entity = motion.body();
    let gravity = standard_gravity * entity.gravity_multiplier;
    if gravity == Fix16::ZERO {
        return;
    }
    let moving = entity.velocity_x != Fix16::ZERO
        || entity.velocity_y != Fix16::ZERO
        || entity.motion_update_state < 0;
    let [x, y] = [entity.x, entity.y];
    let wind = motion.world().wind * entity.wind_strength_multiplier;
    let direction = |force: Fix16| {
        if force > Fix16::ZERO {
            Fix16::ONE
        } else {
            -Fix16::ONE
        }
    };
    if !moving && motion.collision(x, y + direction(gravity)).is_some() {
        return;
    }
    let across = motion.collision(x + direction(wind), y).is_none();
    let entity = motion.body_mut();
    entity.velocity_y += gravity;
    if across {
        entity.velocity_x += wind;
    }
    entity.velocity_x = entity.per_step_velocity_retention * entity.velocity_x;
    entity.velocity_y = entity.per_step_velocity_retention * entity.velocity_y;
    entity.environmental_motion_active_this_step = true;
}
