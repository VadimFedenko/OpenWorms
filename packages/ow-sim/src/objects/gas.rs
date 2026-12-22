// SPDX-License-Identifier: 0BSD
use super::{Object, entity::write_words};
use crate::sprite_wire::SpriteCodec;
use crate::{
    GameCtx, StepError,
    sync::ByteSink,
    tasks::{TaskData, TaskId},
};
use alloc::vec::Vec;
use ow_types::Fix16;

#[derive(Clone, Debug)]
pub struct PoisonGasCloud {
    pub poison_strength: i32,
    pub x: Fix16,
    pub y: Fix16,
    pub velocity_x: Fix16,
    pub velocity_y: Fix16,
    /// Normalized lifetime in 16.16 units; one ends the cloud and determines radius interpolation.
    pub lifetime_progress_fixed: i32,
    pub lifetime_progress_per_frame: i32,
    pub sprite: i32,
    pub initial_gas_radius_pixels: i32,
    pub final_gas_radius_pixels: i32,
    pub animation_sprite_frame: i32,
    pub velocity_retention: Fix16,
    pub buoyant_acceleration_y: Fix16,
    pub team: i32,
}

impl PoisonGasCloud {
    pub(super) fn write_body(&self, logic: i32, out: &mut impl ByteSink) {
        out.write(&[2, 25]);
        let words = [
            self.poison_strength,
            self.x.raw(),
            self.y.raw(),
            self.velocity_x.raw(),
            self.velocity_y.raw(),
            self.lifetime_progress_fixed,
            self.lifetime_progress_per_frame,
            SpriteCodec::encode(logic).convert(self.sprite),
            self.initial_gas_radius_pixels,
            self.final_gas_radius_pixels,
            self.animation_sprite_frame,
            self.velocity_retention.raw(),
            self.buoyant_acceleration_y.raw(),
            self.team,
        ];
        write_words(out, &words[..words.len() - usize::from(logic < 52)]);
    }
}

pub fn spawn_gas(
    ctx: &mut GameCtx<'_>,
    owner: TaskId,
    x: Fix16,
    y: Fix16,
    poison_strength: i32,
    team: i32,
) -> TaskId {
    let draw = ctx.game_random();
    let cloud = PoisonGasCloud {
        poison_strength,
        x,
        y,
        velocity_x: Fix16::ZERO,
        velocity_y: Fix16::ZERO,
        lifetime_progress_fixed: 0,
        lifetime_progress_per_frame: i32::try_from(draw & 65535).unwrap() / 200 + 983,
        sprite: 0x200260,
        initial_gas_radius_pixels: 1,
        final_gas_radius_pixels: 23,
        animation_sprite_frame: (ctx.state.frame.0 & 1023).cast_signed() + 0x70000,
        velocity_retention: Fix16::from_raw(0xf333),
        buoyant_acceleration_y: Fix16::from_raw(-9830),
        team,
    };
    ctx.spawn(owner, TaskData::Object(Object::PoisonGasCloud(cloud)))
}

pub(super) fn frame(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    mut cloud: PoisonGasCloud,
) -> Result<(), StepError> {
    let logic = ctx.logic();
    cloud.x = cloud.x.wrapping_add(cloud.velocity_x);
    if (84..=132).contains(&logic) {
        cloud.velocity_y = cloud.velocity_y.wrapping_add(cloud.buoyant_acceleration_y);
        cloud.y = cloud.y.wrapping_add(cloud.velocity_y);
    } else {
        cloud.y = cloud.y.wrapping_add(cloud.velocity_y);
        cloud.velocity_y = cloud.velocity_y.wrapping_add(cloud.buoyant_acceleration_y);
    }
    let jitter = |value| i32::try_from(value & 65535u32).unwrap() - 32768;
    let dx = jitter(ctx.game_random()).wrapping_add(ctx.state.wind.raw()) / 2;
    let dy = jitter(ctx.game_random()) / 2;
    let velocity_retention = if ctx
        .state
        .participants
        .legacy_poison_gas_inverted_velocity_retention
    {
        Fix16::ONE.wrapping_sub(cloud.velocity_retention)
    } else {
        cloud.velocity_retention
    };
    cloud.velocity_x =
        velocity_retention.wrapping_mul(cloud.velocity_x.wrapping_add(Fix16::from_raw(dx)));
    cloud.velocity_y =
        velocity_retention.wrapping_mul(cloud.velocity_y.wrapping_add(Fix16::from_raw(dy)));
    cloud.lifetime_progress_fixed = cloud
        .lifetime_progress_fixed
        .wrapping_add(cloud.lifetime_progress_per_frame);
    if cloud.lifetime_progress_fixed >> 16 >= 1 {
        ctx.despawn_subtree(id);
        return Ok(());
    }
    let poisons = ctx.state.frame.0.is_multiple_of(11);
    let reach = (cloud.lifetime_progress_fixed.wrapping_mul(
        cloud
            .final_gas_radius_pixels
            .wrapping_sub(cloud.initial_gas_radius_pixels),
    ) >> 16)
        .wrapping_add(cloud.initial_gas_radius_pixels)
        .wrapping_add(12);
    let poison_payload = crate::messages::Poison {
        amount: cloud.poison_strength,
        mask: 1,
        source: cloud.team,
    };
    let (x, y) = (cloud.x, cloud.y);
    if let Some(TaskData::Object(object)) = ctx.tasks.get_mut(id) {
        *object = Object::PoisonGasCloud(cloud);
    }
    if poisons {
        let targets: Vec<_> = ctx
            .tasks
            .physics()
            .filter_map(|(id, entity)| {
                let dx = x.wrapping_sub(entity.x).floor_pixels();
                let dy = y.wrapping_sub(entity.y).floor_pixels();
                (0x3c & (1u32 << entity.layer) != 0
                    && dx.wrapping_abs().wrapping_add(dy.wrapping_abs()) <= reach)
                    .then_some(id)
            })
            .collect();
        for target in targets {
            ctx.send(target, &mut poison_payload.message(id))?;
        }
    }
    ctx.state.delay_turn_resolution(50);
    Ok(())
}
