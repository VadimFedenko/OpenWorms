// SPDX-License-Identifier: 0BSD
use super::{Object, PhysicsObjectState, entity::write_words};
use crate::{
    GameCtx, StepError,
    sync::ByteSink,
    tasks::{TaskData, TaskId},
};
use ow_types::Fix16;

#[derive(Clone, Debug)]
pub struct Gravestone {
    pub entity: PhysicsObjectState,
    pub has_entered_water: bool,
    pub handle: i32,
    pub water_bubble_emission_accumulator: i32,
    pub sprite_rotation: i32,
    pub spawn_pos_x: Fix16,
    pub spawn_pos_y: Fix16,
    pub team: i32,
    /// Facing copied from the original worm, independent of the physical spin and sprite rotation.
    pub source_worm_facing: i32,
}
impl Gravestone {
    pub(super) fn write_body(&self, indices: [u32; 2], out: &mut impl ByteSink) {
        self.entity.write(indices, out);
        out.write(&[21]);
        write_words(
            out,
            &[
                i32::from(self.has_entered_water),
                self.handle,
                self.water_bubble_emission_accumulator,
                self.sprite_rotation,
                self.spawn_pos_x.raw(),
                self.spawn_pos_y.raw(),
                self.team,
                self.source_worm_facing,
            ],
        );
    }
}
pub fn create_worm_gravestone(
    ctx: &mut GameCtx<'_>,
    team: i32,
    x: Fix16,
    y: Fix16,
    facing: i32,
) -> Result<TaskId, StepError> {
    let key =
        u8::try_from(team).map_err(|_| StepError::Fatal("gravestone owner team out of range"))?;
    let owner = ctx
        .tasks
        .registered(21, key)
        .ok_or(StepError::Fatal("gravestone without a team"))?;
    let handle = ctx.state.handles.take();
    ctx.state.handles.touch(handle);
    let mut entity = PhysicsObjectState::new(
        13,
        2,
        ctx.state
            .round_initialization
            .rules
            .extended
            .terrain_friction,
    );
    entity.blast_impulse_multiplier = Fix16::from_raw(0x8000);
    entity.collision_layer_mask = 0x400002;
    let id = ctx.spawn(
        owner,
        TaskData::Object(Object::Gravestone(Gravestone {
            entity,
            has_entered_water: false,
            handle,
            water_bubble_emission_accumulator: 0,
            sprite_rotation: 0,
            spawn_pos_x: x,
            spawn_pos_y: y,
            team,
            source_worm_facing: facing,
        })),
    );
    ctx.tasks.register_in_physics_layer(id, 13);
    crate::physics::relocate_to(ctx.state, ctx.tasks, id, x, y);
    if let Some(TaskData::Object(Object::Gravestone(stone))) = ctx.tasks.get_mut(id) {
        stone.entity.restitution_x = Fix16::from_raw(0x9999);
        stone.entity.restitution_y = Fix16::from_raw(0x9999);
        stone.entity.velocity_y = Fix16::from_pixels(-2);
        stone.entity.physics_enabled = true;
    }
    Ok(id)
}
