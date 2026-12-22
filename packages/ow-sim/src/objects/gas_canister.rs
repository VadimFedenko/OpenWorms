// SPDX-License-Identifier: 0BSD
use super::{
    Object, PhysicsObjectState, WaterBubbleSizeSampling,
    entity::write_words,
    runtime::{bubble, emit_object_sound, store},
    spawn_gas,
};
use crate::sprite_wire::SpriteCodec;
use crate::{
    GameCtx, GameMessageCode, Message, StepError, physics,
    sync::ByteSink,
    tasks::{TaskData, TaskId},
    weapons::ProjectileLaunchParameters,
};
use ow_types::{Fix16, TimerMs};

/// [Gas Canister](https://worms2d.info/index.php?oldid=34055), an unreleased weapon with a delayed gas phase and explosion.
#[derive(Clone, Copy, Debug)]
pub(super) struct GasCharge {
    inactive_sprite: i32,
    active_sprite: i32,
    poison_strength: i32,
    blast_strength: i32,
}
impl GasCharge {
    pub(super) fn from_words(
        [
            inactive_sprite,
            active_sprite,
            poison_strength,
            blast_strength,
        ]: [i32; 4],
    ) -> Self {
        Self {
            inactive_sprite,
            active_sprite,
            poison_strength,
            blast_strength,
        }
    }
    fn words(self) -> [i32; 4] {
        [
            self.inactive_sprite,
            self.active_sprite,
            self.poison_strength,
            self.blast_strength,
        ]
    }
}
#[derive(Clone, Debug)]
pub struct GasCanister {
    pub entity: PhysicsObjectState,
    pub gas_activation_delay_ms: i32,
    pub explosion_countdown_ms: i32,
    pub(super) explosion_duration: TimerMs,
    /// Previous Entity::legacy_water_effects_flag for detecting the splash-sound transition.
    pub previous_legacy_water_effects_flag: bool,
    pub handle: i32,
    pub has_entered_water: bool,
    pub animation_phase: i32,
    pub gas_emission_accumulator: i32,
    pub water_bubble_emission_accumulator: i32,
    pub launch: ProjectileLaunchParameters,
    pub(super) charge_parameters: GasCharge,
}
const EXPLOSION_DURATION: TimerMs = TimerMs(5000);

impl GasCanister {
    pub fn sprite_pose(&self) -> (i32, i32) {
        if self.gas_activation_delay_ms != 0 {
            return (self.charge_parameters.inactive_sprite, self.animation_phase);
        }
        let duration = self.explosion_duration.0;
        let elapsed = duration.wrapping_sub(self.explosion_countdown_ms);
        // The native renderer shifts in 32 bits before signed division.
        let phase = (elapsed << 16).checked_div(duration).unwrap_or_default();
        (self.charge_parameters.active_sprite, phase)
    }

    pub(super) fn write_body(&self, logic: i32, indices: [u32; 2], out: &mut impl ByteSink) {
        self.entity.write(indices, out);
        out.write(&[9]);
        write_words(
            out,
            &[
                self.gas_activation_delay_ms,
                self.explosion_countdown_ms,
                self.explosion_duration.0,
                i32::from(self.previous_legacy_water_effects_flag),
                self.handle,
                i32::from(self.has_entered_water),
                self.animation_phase,
                self.gas_emission_accumulator,
                self.water_bubble_emission_accumulator,
            ],
        );
        write_words(out, &self.launch.words());
        write_words(
            out,
            &SpriteCodec::encode(logic).gas_charge(self.charge_parameters.words()),
        );
    }
}

pub fn spawn_gas_canister(
    ctx: &mut GameCtx<'_>,
    charge_parameters: [i32; 4],
    launch: ProjectileLaunchParameters,
) -> Result<TaskId, StepError> {
    let owner = ctx
        .tasks
        .projectile_listener()
        .ok_or(StepError::Fatal("timed charge without launcher"))?;
    let handle = ctx.state.handles.take();
    ctx.state.handles.touch(handle);
    let mut entity = PhysicsObjectState::new(
        9,
        2,
        ctx.state
            .round_initialization
            .rules
            .extended
            .terrain_friction,
    );
    entity.collision_layer_mask = 2;
    let id = ctx.spawn(
        owner,
        TaskData::Object(Object::GasCanister(GasCanister {
            entity,
            gas_activation_delay_ms: 5000,
            explosion_countdown_ms: EXPLOSION_DURATION.0,
            explosion_duration: EXPLOSION_DURATION,
            previous_legacy_water_effects_flag: false,
            handle,
            has_entered_water: false,
            animation_phase: 0,
            gas_emission_accumulator: 0,
            water_bubble_emission_accumulator: 0,
            launch,
            charge_parameters: GasCharge::from_words(charge_parameters),
        })),
    );
    ctx.tasks.register_in_physics_layer(id, 9);
    physics::relocate_to(ctx.state, ctx.tasks, id, launch.x, launch.y);
    let rules = ctx.state.participants.batty_rope_mode;
    if let Some(entity) = ctx.tasks.physics_body_mut(id) {
        entity.velocity_x = launch.velocity_x;
        entity.velocity_y = launch.velocity_y;
        entity.collision_layer_mask =
            0x421806 | if rules >= 8 { 0x10 } else { 0 } | if rules >= 2 { 0x20 } else { 0 };
        entity.restitution_x = Fix16::from_raw(0x9999);
        entity.restitution_y = Fix16::from_raw(0x9999);
        let start = launch.x.raw().wrapping_add(launch.y.raw()) / 256;
        entity.underwater_velocity_retention = Fix16::from_raw((start & 65535) / 20 + 0xcccc);
        entity.tangential_velocity_retention = Fix16::ZERO;
        entity.physics_enabled = true;
    }
    ctx.state.delay_turn_resolution(12);
    Ok(id)
}
pub(super) fn handle(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    msg: &mut Message,
) -> Result<(), StepError> {
    match msg.kind {
        GameMessageCode::DRAW_SCENE => Ok(()),
        GameMessageCode::APPLY_EXPLOSION | GameMessageCode::APPLY_KNOCKBACK => {
            let Some(TaskData::Object(Object::GasCanister(charge))) = ctx.tasks.get(id) else {
                return Ok(());
            };
            if charge.has_entered_water {
                return Ok(());
            }
            if msg.kind == GameMessageCode::APPLY_EXPLOSION {
                physics::receive_blast(ctx, id, msg, physics::HitReport::SuppressForAll)?;
            } else {
                physics::handle_physics_object_message(ctx, id, msg)?;
            }
            if let Some(entity) = ctx.tasks.physics_body_mut(id) {
                entity.velocity_x = Fix16::ZERO;
            }
            Ok(())
        }
        GameMessageCode::SIMULATION_FRAME_END => {
            physics::handle_physics_object_message(ctx, id, msg)?;
            let Some(TaskData::Object(Object::GasCanister(charge))) = ctx.tasks.get(id) else {
                return Ok(());
            };
            let mut charge = charge.clone();
            let (x, y) = (charge.entity.x, charge.entity.y);
            charge.animation_phase = charge.animation_phase.wrapping_add(1310);
            if charge.gas_activation_delay_ms != 0 {
                charge.gas_activation_delay_ms =
                    charge.gas_activation_delay_ms.wrapping_sub(20).max(0);
            } else {
                ctx.state.record_camera_target(x, y, 5);
                charge.explosion_countdown_ms = charge.explosion_countdown_ms.wrapping_sub(20);
                if charge.explosion_countdown_ms <= 0 {
                    store(ctx, id, Object::GasCanister(charge.clone()));
                    physics::trigger_explosion(
                        ctx,
                        id,
                        x,
                        y,
                        100,
                        charge.charge_parameters.blast_strength,
                        0,
                        charge.launch.team,
                    )?;
                    ctx.state.delay_turn_resolution(12);
                    ctx.state.handles.release(charge.handle);
                    ctx.despawn_subtree(id);
                    return Ok(());
                }
            }
            if charge.entity.active_physics_object() || charge.gas_activation_delay_ms != 0 {
                ctx.state.handles.touch(charge.handle);
                ctx.state
                    .record_camera_target(x, y, if charge.entity.submerged { 10 } else { 5 });
                ctx.state.delay_turn_resolution(12);
            }
            if charge.entity.submerged {
                bubble(
                    ctx,
                    id,
                    &mut charge.water_bubble_emission_accumulator,
                    [charge.entity.x, charge.entity.y, Fix16::ZERO],
                    WaterBubbleSizeSampling::HighBitsFourSizes,
                );
                if !charge.has_entered_water {
                    charge.entity.collision_layer_mask = 1 << 22;
                    charge.has_entered_water = true;
                }
            }
            if !charge.previous_legacy_water_effects_flag
                && charge.entity.legacy_water_effects_flag
                && charge.entity.velocity_y > Fix16::ONE
            {
                emit_object_sound(ctx, id, 57, x, y);
            }
            charge.previous_legacy_water_effects_flag = charge.entity.legacy_water_effects_flag;
            if y.floor_pixels() >= ctx.state.bounds.bottom_despawn_y {
                ctx.state.handles.release(charge.handle);
                ctx.despawn_subtree(id);
                return Ok(());
            }
            if !charge.has_entered_water && charge.gas_activation_delay_ms == 0 {
                charge.gas_emission_accumulator =
                    charge.gas_emission_accumulator.wrapping_add(59637);
                while charge.gas_emission_accumulator >= 65536 {
                    let owner = ctx
                        .tasks
                        .projectile_listener()
                        .ok_or(StepError::Fatal("timed charge gas without launcher"))?;
                    spawn_gas(
                        ctx,
                        owner,
                        x,
                        y - Fix16::from_pixels(10),
                        charge.charge_parameters.poison_strength,
                        charge.launch.team,
                    );
                    charge.gas_emission_accumulator -= 65536;
                }
            }
            ctx.state.delay_turn_resolution(12);
            store(ctx, id, Object::GasCanister(charge));
            Ok(())
        }
        _ => physics::handle_physics_object_message(ctx, id, msg),
    }
}
