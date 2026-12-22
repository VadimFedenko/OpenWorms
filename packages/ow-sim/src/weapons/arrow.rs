// SPDX-License-Identifier: 0BSD
use super::ProjectileLaunchParameters;
use crate::{
    GameCtx, GameMessageCode, Message, StepError,
    objects::{
        EffectEvent, Object, PhysicsObjectState, WaterBubbleSizeSampling,
        runtime::{bubble, effect, emit_object_sound, store},
    },
    physics,
    sync::ByteSink,
    tasks::{TaskData, TaskId},
};
use ow_math::screen_heading;
use ow_types::Fix16;

pub(crate) const ARROW_BUDGET_COST: i32 = 2;

#[derive(Clone, Debug)]
pub struct Arrow {
    pub entity: PhysicsObjectState,
    pub handle: i32,
    pub launch: ProjectileLaunchParameters,
    pub damage: i32,
    pub water_bubble_emission_accumulator: i32,
    /// One unsigned turn; the high five bits select the collision shape.
    pub heading: u16,
    /// Previous Entity::legacy_water_effects_flag for detecting the splash-sound transition.
    pub previous_legacy_water_effects_flag: bool,
    pub has_entered_water: bool,
    pub gravity_activated: bool,
    pub terrain_embed_pending: bool,
}
impl Arrow {
    pub(crate) fn write_body(&self, indices: [u32; 2], out: &mut impl ByteSink) {
        self.entity.write(indices, out);
        out.write(&[12]);
        out.align(4);
        for word in [self.handle].into_iter().chain(self.launch.words()).chain([
            self.damage,
            self.water_bubble_emission_accumulator,
            i32::from(self.heading),
            i32::from(self.previous_legacy_water_effects_flag),
            i32::from(self.has_entered_water),
            i32::from(self.gravity_activated),
            i32::from(self.terrain_embed_pending),
        ]) {
            out.write(&word.to_le_bytes());
        }
    }
    fn update_heading_from_velocity(&mut self) {
        if self.entity.velocity_x != Fix16::ZERO || self.entity.velocity_y != Fix16::ZERO {
            self.heading = screen_heading(self.entity.velocity_x, self.entity.velocity_y).0;
        }
    }
    fn shape(&self) -> u32 {
        10 + u32::from(self.heading >> 11)
    }
}
fn arrow_owner_worm(ctx: &GameCtx<'_>, arrow: &Arrow) -> Option<TaskId> {
    let team = u8::try_from(arrow.launch.team).ok()?;
    let slot = u8::try_from(arrow.launch.worm).ok()?;
    if team == 0 || slot == 0 {
        return None;
    }
    ctx.tasks
        .registered(2, team.wrapping_mul(16).wrapping_add(slot))
}
fn arrow_collision_layers(ignore_gravestones: bool) -> u32 {
    !(2 | if ignore_gravestones { 1 << 13 } else { 0 })
}
fn test_collision_shape(ctx: &mut GameCtx<'_>, id: TaskId, arrow: &mut Arrow, shape: u32) -> bool {
    if physics::query_first_collision(
        ctx.state,
        ctx.tasks,
        id,
        arrow.entity.x,
        arrow.entity.y,
        shape,
        arrow.entity.collision_layer_mask,
    )
    .is_some()
    {
        false
    } else {
        arrow.entity.collision_shape_id = shape;
        if let Some(entity) = ctx.tasks.physics_body_mut(id) {
            entity.collision_shape_id = shape;
        }
        true
    }
}
fn apply_arrow_impact(
    ctx: &mut GameCtx<'_>,
    arrow_task: TaskId,
    arrow: &mut Arrow,
    hit_task: TaskId,
) -> Result<(), StepError> {
    let (x, y) = (arrow.entity.x, arrow.entity.y);
    let impact_heading =
        i32::from(screen_heading(arrow.entity.velocity_x, arrow.entity.velocity_y).0);
    physics::emit_terrain_chips(ctx, arrow_task, x, y, impact_heading, 3276, 1);
    emit_object_sound(ctx, arrow_task, 28, x, y);
    let Some(other) = ctx.tasks.get(hit_task).and_then(TaskData::physics_body) else {
        return Ok(());
    };
    if other.layer == 1 {
        arrow.terrain_embed_pending = true;
        return Ok(());
    }
    let sign = if Some(hit_task) == arrow_owner_worm(ctx, arrow) {
        -1
    } else {
        1
    };
    let (dx, dy) = (
        sign * (arrow.entity.velocity_x.raw() / 4),
        sign * (arrow.entity.velocity_y.raw() / 4),
    );
    ctx.send(
        hit_task,
        &mut crate::messages::Knockback {
            kind: 9,
            origin: [x, y],
            impulse: [dx, dy],
            damage: arrow.damage,
            team: arrow.launch.team,
        }
        .message(arrow_task),
    )
}
fn destroy(ctx: &mut GameCtx<'_>, id: TaskId, arrow: &Arrow) -> Result<(), StepError> {
    ctx.state.transient.projectile_budget_used = ctx
        .state
        .transient
        .projectile_budget_used
        .wrapping_sub(ARROW_BUDGET_COST);
    if arrow.launch.team != 0 {
        ctx.round_manager(&mut Message::new(
            id,
            GameMessageCode::PROJECTILE_REMOVED,
            &[arrow.launch.team],
        ))?;
    }
    ctx.state.handles.release(arrow.handle);
    ctx.despawn_subtree(id);
    Ok(())
}
fn embed_arrow(ctx: &mut GameCtx<'_>, id: TaskId, arrow: &mut Arrow) -> Result<(), StepError> {
    if !arrow.terrain_embed_pending {
        return Ok(());
    }
    test_collision_shape(ctx, id, arrow, 6);
    arrow.update_heading_from_velocity();
    let (x, y) = (arrow.entity.x, arrow.entity.y);
    let hit = physics::collision_probe_shape(
        ctx.state,
        ctx.tasks,
        arrow.shape(),
        x,
        y,
        arrow_collision_layers(ctx.logic() >= 7),
    );
    if let Some(hit) = hit {
        apply_arrow_impact(ctx, id, arrow, hit)?;
    } else {
        let direction = usize::from(arrow.heading >> 11);
        let x = x.floor_pixels();
        let y = y.floor_pixels();
        physics::land_arrow(ctx, direction, x, y)?;
        effect(ctx, id, EffectEvent::LandArrow { direction, x, y });
    }
    arrow.terrain_embed_pending = false;
    Ok(())
}
fn hit_at(ctx: &mut GameCtx<'_>, id: TaskId, arrow: &Arrow, layers: u32) -> Option<TaskId> {
    physics::query_first_collision(
        ctx.state,
        ctx.tasks,
        id,
        arrow.entity.x,
        arrow.entity.y,
        arrow.shape(),
        layers,
    )
}
fn fly(ctx: &mut GameCtx<'_>, id: TaskId, arrow: &mut Arrow) -> Result<bool, StepError> {
    arrow.update_heading_from_velocity();
    let layers = arrow_collision_layers(ctx.logic() >= -1);
    let hit = hit_at(ctx, id, arrow, layers).or_else(|| hit_at(ctx, id, arrow, 2));
    if let Some(hit) = hit {
        apply_arrow_impact(ctx, id, arrow, hit)?;
        embed_arrow(ctx, id, arrow)?;
        Ok(false)
    } else {
        Ok(test_collision_shape(ctx, id, arrow, 7))
    }
}
pub(super) fn spawn_arrow(
    ctx: &mut GameCtx<'_>,
    damage: i32,
    launch: ProjectileLaunchParameters,
) -> Result<(), StepError> {
    if ctx
        .state
        .transient
        .projectile_budget_used
        .wrapping_add(ARROW_BUDGET_COST)
        > 700
    {
        if ctx.logic() < 60 {
            ctx.state.random.round_end_result_code = 6;
        }
        return Ok(());
    }
    let owner = ctx
        .tasks
        .projectile_listener()
        .ok_or(StepError::Fatal("arrow without launcher"))?;
    let handle = ctx.state.handles.take();
    let mut entity = PhysicsObjectState::new(
        16,
        6,
        ctx.state
            .round_initialization
            .rules
            .extended
            .terrain_friction,
    );
    entity.physics_enabled = true;
    entity.velocity_x = launch.velocity_x;
    entity.velocity_y = launch.velocity_y;
    entity.gravity_multiplier = Fix16::ZERO;
    entity.update_position(launch.x, launch.y);
    entity.collision_layer_mask = if ctx.logic() >= -1 {
        !(1 << 13)
    } else {
        u32::MAX
    };
    let mut arrow = Arrow {
        entity,
        handle,
        launch,
        damage,
        water_bubble_emission_accumulator: 0,
        heading: 0,
        previous_legacy_water_effects_flag: false,
        has_entered_water: false,
        gravity_activated: false,
        terrain_embed_pending: false,
    };
    arrow.update_heading_from_velocity();
    let id = ctx.spawn(owner, TaskData::Object(Object::Arrow(arrow.clone())));
    ctx.tasks.register_in_physics_layer(id, 16);
    ctx.state.transient.projectile_budget_used = ctx
        .state
        .transient
        .projectile_budget_used
        .wrapping_add(ARROW_BUDGET_COST);
    if launch.team != 0 {
        ctx.round_manager(&mut Message::new(
            id,
            GameMessageCode::PROJECTILE_CREATED,
            &[launch.team],
        ))?;
    }
    if physics::collision_probe_shape(ctx.state, ctx.tasks, arrow.shape(), launch.x, launch.y, 2)
        .is_some()
    {
        if let Some(hit) = arrow_owner_worm(ctx, &arrow) {
            apply_arrow_impact(ctx, id, &mut arrow, hit)?;
        }
        return destroy(ctx, id, &arrow);
    }
    let layers = arrow_collision_layers(ctx.logic() >= 20);
    if let Some(hit) = hit_at(ctx, id, &arrow, layers) {
        apply_arrow_impact(ctx, id, &mut arrow, hit)?;
        return destroy(ctx, id, &arrow);
    }
    if !test_collision_shape(ctx, id, &mut arrow, 7) {
        return destroy(ctx, id, &arrow);
    }
    store(ctx, id, Object::Arrow(arrow));
    Ok(())
}
pub(crate) fn handle(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    msg: &mut Message,
) -> Result<(), StepError> {
    if msg.kind != GameMessageCode::SIMULATION_FRAME_END {
        return Ok(());
    }
    physics::handle_physics_object_message(ctx, id, msg)?;
    let Some(TaskData::Object(Object::Arrow(arrow))) = ctx.tasks.get(id) else {
        return Ok(());
    };
    let mut arrow = arrow.clone();
    let (x, y) = (arrow.entity.x, arrow.entity.y);
    let width = i32::from(ctx.state.landscape.collision_mask.width());
    let wet = y.floor_pixels() >= ctx.state.water_surface_y_px;
    if !arrow.gravity_activated
        && (x < Fix16::from_pixels(-64)
            || x > Fix16::from_pixels(width + 64)
            || ctx.logic() >= 71 && arrow.entity.velocity_x == Fix16::ZERO && y.raw() < -0x8000000)
    {
        arrow.entity.gravity_multiplier = Fix16::from_pixels(2);
        arrow.gravity_activated = true;
    }
    if x.floor_pixels().wrapping_sub(width / 2).wrapping_abs()
        >= ctx
            .state
            .bounds
            .projectile_horizontal_termination_distance_px
    {
        arrow.entity.object_state_code = 1;
    }
    if y.floor_pixels() >= ctx.state.bounds.bottom_despawn_y {
        ctx.state.delay_turn_resolution(12);
        return destroy(ctx, id, &arrow);
    }
    if arrow.entity.submerged || arrow.entity.legacy_water_effects_flag || wet {
        bubble(
            ctx,
            id,
            &mut arrow.water_bubble_emission_accumulator,
            [x, y, Fix16::ZERO],
            WaterBubbleSizeSampling::HighWordThreeSizes,
        );
    }
    if arrow.entity.legacy_water_effects_flag
        && !arrow.previous_legacy_water_effects_flag
        && arrow.entity.velocity_y.raw().wrapping_abs() > 65536
    {
        emit_object_sound(ctx, id, 57, x, y);
    }
    arrow.previous_legacy_water_effects_flag = arrow.entity.legacy_water_effects_flag;
    if arrow.entity.submerged && !arrow.has_entered_water {
        arrow.entity.collision_layer_mask = 1 << 22;
        arrow.has_entered_water = true;
    }
    ctx.state.delay_turn_resolution(12);
    ctx.state
        .track_weapon_camera_target(x, y, arrow.entity.submerged);
    if arrow.has_entered_water || fly(ctx, id, &mut arrow)? {
        if arrow.entity.object_state_code == 0 {
            store(ctx, id, Object::Arrow(arrow));
            return Ok(());
        }
        embed_arrow(ctx, id, &mut arrow)?;
    }
    ctx.state.delay_turn_resolution(12);
    destroy(ctx, id, &arrow)
}
pub(crate) fn confirm_collision_contact(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    other: TaskId,
) -> Result<bool, StepError> {
    let Some(TaskData::Object(Object::Arrow(arrow))) = ctx.tasks.get(id) else {
        return Ok(true);
    };
    let mut arrow = arrow.clone();
    apply_arrow_impact(ctx, id, &mut arrow, other)?;
    arrow.entity.object_state_code = 1;
    arrow.entity.motion_lock = 1;
    store(ctx, id, Object::Arrow(arrow));
    Ok(true)
}
