// SPDX-License-Identifier: 0BSD
use super::*;

pub(super) fn frame_drum(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    mut drum: OilDrum,
) -> Result<(), StepError> {
    let (x, y) = (drum.entity.x, drum.entity.y);
    if drum.entity.submerged {
        drum.has_entered_water = true;
    }
    if drum.entity.active_physics_object() {
        ctx.state.handles.touch(drum.handle);
        ctx.state.record_camera_target(x, y, 12);
        ctx.state.delay_turn_resolution(12);
    }
    if drum.entity.submerged {
        bubble(
            ctx,
            id,
            &mut drum.water_bubble_emission_accumulator,
            [x, y, Fix16::ZERO],
            WaterBubbleSizeSampling::HighBitsFourSizes,
        );
    }
    if y.floor_pixels() < ctx.state.bounds.bottom_despawn_y {
        if drum.entity.object_state_code == 0 {
            store(ctx, id, Object::OilDrum(drum));
            return Ok(());
        }
        let team = drum.detonation_source_team;
        let handle = drum.handle;
        store(ctx, id, Object::OilDrum(drum));
        physics::trigger_explosion(ctx, id, x, y, 100, 50, 0, team)?;
        super::super::fire::throw_corners(ctx, x, y, 5000, 15, team)?;
        emit_object_sound(ctx, id, 59, x, y);
        drop_entity(ctx, id, handle);
    } else {
        drop_entity(ctx, id, drum.handle);
    }
    Ok(())
}

pub(super) fn frame_gravestone(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    mut stone: Gravestone,
) -> Result<(), StepError> {
    if stone.entity.active_physics_object() {
        ctx.state.handles.touch(stone.handle);
        ctx.state
            .record_camera_target(stone.entity.x, stone.entity.y, 13);
        ctx.state.delay_turn_resolution(12);
    }
    if stone.entity.submerged && !stone.has_entered_water {
        stone.entity.collision_layer_mask = 1 << 22;
        stone.has_entered_water = true;
    }
    if stone.entity.y.floor_pixels() >= ctx.state.bounds.bottom_despawn_y {
        drop_entity(ctx, id, stone.handle);
        return Ok(());
    }
    stone.sprite_rotation = stone.sprite_rotation.wrapping_add(1310);
    if stone.has_entered_water {
        bubble(
            ctx,
            id,
            &mut stone.water_bubble_emission_accumulator,
            [stone.entity.x, stone.entity.y, Fix16::ZERO],
            WaterBubbleSizeSampling::LowBitsFourSizes,
        );
    }
    store(ctx, id, Object::Gravestone(stone));
    Ok(())
}
