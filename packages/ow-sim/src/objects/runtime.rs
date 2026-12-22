// SPDX-License-Identifier: 0BSD
use super::{
    EffectEvent, Gravestone, Mine, Object, OilDrum, SupplyCrate, WaterBubbleSizeSampling, gas,
};
use crate::{
    GameCtx, GameEvent, GameMessageCode, Message, StepError, physics,
    tasks::{TaskData, TaskId},
};
use ow_types::{Fix16, WeaponCode};

fn get(ctx: &GameCtx<'_>, id: TaskId) -> Option<Object> {
    match ctx.tasks.get(id) {
        Some(TaskData::Object(obj)) => Some(obj.clone()),
        _ => None,
    }
}

pub(crate) fn store(ctx: &mut GameCtx<'_>, id: TaskId, object: Object) {
    if let Some(TaskData::Object(slot)) = ctx.tasks.get_mut(id) {
        *slot = object;
    }
}

pub(crate) fn emit_object_sound(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    sample: i32,
    x: Fix16,
    y: Fix16,
) {
    ctx.emit(GameEvent::Sound {
        source: id,
        id: sample,
        x: x.raw(),
        y: y.raw(),
    });
}

pub(crate) fn effect(ctx: &mut GameCtx<'_>, source: TaskId, event: EffectEvent) {
    ctx.emit(GameEvent::Effect { source, event });
}

pub(crate) fn bubble(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    phase: &mut i32,
    [x, y, velocity_x]: [Fix16; 3],
    sizing: WaterBubbleSizeSampling,
) {
    *phase = phase.wrapping_add(0x4000);
    while *phase >= 65536 {
        *phase -= 65536;
        effect(
            ctx,
            id,
            EffectEvent::Bubble {
                x,
                y,
                velocity_x,
                sizing,
                water_surface_y: ctx.state.water_surface_y_px,
                effects_rng: ctx.state.random.rng_streams.effects.state(),
            },
        );
        ctx.effects_random();
    }
}

fn drop_entity(ctx: &mut GameCtx<'_>, id: TaskId, handle: i32) {
    ctx.state.handles.release(handle);
    ctx.despawn_subtree(id);
}

fn find_target_within_l1_distance(ctx: &GameCtx<'_>, mine: &Mine, radius: i32) -> Option<TaskId> {
    ctx.tasks.physics().find_map(|(id, other)| {
        if mine.target_collision_layers & (1 << other.layer) == 0 {
            return None;
        }
        let dy = mine.entity.y.wrapping_sub(other.y).floor_pixels();
        let dx = mine.entity.x.wrapping_sub(other.x).floor_pixels();
        (dy.wrapping_abs().wrapping_add(dx.wrapping_abs()) <= radius).then_some(id)
    })
}

pub(crate) fn owner(ctx: &GameCtx<'_>, id: TaskId) -> i32 {
    match ctx.tasks.get(id) {
        Some(TaskData::Worm(worm)) => i32::from(worm.team),
        Some(TaskData::Object(object)) => i32::from(object.owning_team()),
        _ => 0,
    }
}

fn mine_ignores_attack_due_to_damage_phasing(
    ctx: &GameCtx<'_>,
    team: i32,
    mine_owner_team: i32,
) -> bool {
    if team <= 0 || mine_owner_team <= 0 {
        return false;
    }
    let options = &ctx.state.round_initialization.rules.extended;
    (if ctx
        .state
        .round_initialization
        .teams
        .same_alliance(team, mine_owner_team)
    {
        options.allied_worm_phasing
    } else {
        options.enemy_worm_phasing
    }) >= 3
}

fn arming_friction(ctx: &mut GameCtx<'_>, id: TaskId) {
    let logic = ctx.logic();
    let friction = ctx
        .state
        .round_initialization
        .rules
        .extended
        .terrain_friction;
    if let Some(TaskData::Object(Object::Mine(mine))) = ctx.tasks.get_mut(id) {
        mine.update_terrain_friction(logic, friction);
    }
}

pub(super) fn handle(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    msg: &mut Message,
) -> Result<(), StepError> {
    if ctx
        .state
        .round_initialization
        .rules
        .extended
        .rubberworm_crate_rate
        != 0
        && ctx.state.round_initialization.rules.version.emulation != 4
        && let Some(TaskData::Object(Object::SupplyCrate(krate))) = ctx.tasks.get_mut(id)
    {
        krate.contents.bonus_points = 1;
    }
    let Some(TaskData::Object(object)) = ctx.tasks.get(id) else {
        return Ok(());
    };
    match (object, msg.kind) {
        (Object::TaskMessageForwarder(listener), kind) => {
            if listener.accepts(kind) {
                ctx.deliver_task_message(id, msg)?;
            }
        }
        (Object::Projectile(_), _) => crate::weapons::projectile::handle(ctx, id, msg)?,
        (Object::Arrow(_), _) => crate::weapons::arrow::handle(ctx, id, msg)?,
        (Object::DragonBall(ball), GameMessageCode::SIMULATION_FRAME_END) => {
            crate::weapons::melee::dragon_frame(ctx, id, ball.clone())?;
        }
        (Object::DragonBall(_), _) => {}
        (Object::Landscape(_), _) => physics::landscape_handler(ctx, id, msg)?,
        (Object::GasCanister(_), _) => super::gas_canister::handle(ctx, id, msg)?,
        (Object::AirStrikeRun(strike), GameMessageCode::SIMULATION_FRAME_END) => {
            crate::weapons::air_strike::frame(ctx, id, strike.clone())?;
        }
        (Object::AirStrikeRun(_), _) => {}
        (Object::BackgroundCloud(_), kind) => {
            if let Some(TaskData::Object(Object::BackgroundCloud(scenery))) = ctx.tasks.get_mut(id)
            {
                if kind == GameMessageCode::UPDATE_WIND_STRENGTH {
                    scenery.visual_wind_target = crate::messages::WindChange::read(msg).strength;
                }
                if kind == GameMessageCode::SIMULATION_FRAME_END {
                    scenery.animation_phase_fixed = scenery
                        .animation_phase_fixed
                        .wrapping_add(scenery.animation_phase_step_fixed);
                    scenery.x = scenery.x.wrapping_add(
                        scenery
                            .base_horizontal_drift_fixed
                            .wrapping_add(scenery.visual_wind_smoothed.wrapping_mul(10)),
                    );
                    let left = ctx.state.bounds.left.raw().wrapping_sub(128 << 16);
                    let right = ctx.state.bounds.right.raw().wrapping_add(128 << 16);
                    if scenery.x < left {
                        scenery.x = right;
                    } else if scenery.x > right {
                        scenery.x = left;
                    }
                    let delta = scenery
                        .visual_wind_target
                        .wrapping_sub(scenery.visual_wind_smoothed)
                        .clamp(-327, 327);
                    scenery.visual_wind_smoothed = scenery.visual_wind_smoothed.wrapping_add(delta);
                }
            }
            ctx.deliver_task_message(id, msg)?;
        }
        (Object::PoisonGasCloud(cloud), GameMessageCode::SIMULATION_FRAME_END) => {
            gas::frame(ctx, id, cloud.clone())?;
        }
        (Object::PoisonGasCloud(_), _) => {}
        (Object::Flamelet(fire), _) => super::fire::handle(ctx, id, msg, fire.clone())?,
        (
            Object::Mine(_) | Object::OilDrum(_) | Object::Gravestone(_) | Object::SupplyCrate(_),
            GameMessageCode::SIMULATION_FRAME_END,
        ) => {
            physics::handle_physics_object_message(ctx, id, msg)?;
            match get(ctx, id) {
                Some(Object::Mine(mine)) => frame_mine(ctx, id, mine)?,
                Some(Object::OilDrum(drum)) => frame_drum(ctx, id, drum)?,
                Some(Object::Gravestone(stone)) => frame_gravestone(ctx, id, stone)?,
                Some(Object::SupplyCrate(krate)) => frame_crate(ctx, id, krate)?,
                _ => {}
            }
        }
        (Object::Mine(_), GameMessageCode::ROUND_FINISHED) => {
            if let Some(TaskData::Object(Object::Mine(mine))) = ctx.tasks.get_mut(id) {
                mine.fuse_countdown_active = false;
                mine.proximity_trigger_enabled = false;
            }
        }
        (
            Object::Mine(mine),
            GameMessageCode::APPLY_EXPLOSION | GameMessageCode::APPLY_KNOCKBACK,
        ) => {
            if !mine_ignores_attack_due_to_damage_phasing(ctx, impact_team(msg), mine.launch.team) {
                arming_friction(ctx, id);
                if msg.kind == GameMessageCode::APPLY_EXPLOSION {
                    physics::receive_blast(ctx, id, msg, physics::HitReport::FollowVersion)?;
                } else {
                    physics::handle_physics_object_message(ctx, id, msg)?;
                }
            }
        }
        (Object::OilDrum(drum), GameMessageCode::APPLY_EXPLOSION) => {
            if !drum.has_entered_water {
                let options = &ctx.state.round_initialization.rules.extended;
                let team = if ctx.logic() < 486
                    && options.allied_worm_phasing >= 3
                    && options.enemy_worm_phasing >= 3
                {
                    0
                } else {
                    physics::BlastParameters::from_message(msg).team
                };
                physics::receive_blast(ctx, id, msg, physics::HitReport::FollowVersion)?;
                if let Some(TaskData::Object(Object::OilDrum(drum))) = ctx.tasks.get_mut(id)
                    && core::mem::take(&mut drum.entity.accumulated_blast_hit_strength) != 0
                {
                    drum.entity.object_state_code = 1;
                    drum.detonation_source_team = team;
                }
            }
        }
        (Object::OilDrum(_), GameMessageCode::APPLY_KNOCKBACK) => {
            if let Some(TaskData::Object(Object::OilDrum(drum))) = ctx.tasks.get_mut(id)
                && !drum.has_entered_water
            {
                let hit = crate::messages::Knockback::read(msg);
                let fire = hit.kind == 1;
                if fire {
                    drum.accumulated_fire_damage =
                        drum.accumulated_fire_damage.wrapping_add(hit.damage);
                }
                if !fire || drum.accumulated_fire_damage >= crate::objects::OIL_DRUM_FIRE_LIMIT {
                    drum.entity.object_state_code = 1;
                    drum.detonation_source_team = hit.team;
                }
            }
        }
        (
            Object::Gravestone(stone),
            GameMessageCode::APPLY_EXPLOSION | GameMessageCode::APPLY_KNOCKBACK,
        ) => {
            if !stone.has_entered_water {
                if msg.kind == GameMessageCode::APPLY_KNOCKBACK
                    && let Some(word) = msg.words.get_mut(5)
                {
                    *word = 0;
                }
                physics::handle_physics_object_message(ctx, id, msg)?;
                if let Some(TaskData::Object(Object::Gravestone(stone))) = ctx.tasks.get_mut(id) {
                    stone.entity.velocity_x = Fix16::ZERO;
                    if msg.kind == GameMessageCode::APPLY_EXPLOSION {
                        stone.entity.accumulated_blast_hit_strength = 0;
                    }
                }
            }
        }
        (Object::SupplyCrate(_), GameMessageCode::APPLY_EXPLOSION) => {
            physics::receive_blast(ctx, id, msg, physics::HitReport::FollowVersion)?;
            if let Some(TaskData::Object(Object::SupplyCrate(krate))) = ctx.tasks.get_mut(id)
                && core::mem::take(&mut krate.entity.accumulated_blast_hit_strength) != 0
            {
                krate.replace_runtime_state(103);
                krate.destroyed_by_team = physics::BlastParameters::from_message(msg).team;
            }
        }
        (
            Object::SupplyCrate(_),
            GameMessageCode::CUT_CRATE_PARACHUTES
            | GameMessageCode::APPLY_KNOCKBACK
            | GameMessageCode::DETONATE_CRATE,
        ) => {
            if let Some(TaskData::Object(Object::SupplyCrate(krate))) = ctx.tasks.get_mut(id) {
                if msg.kind == GameMessageCode::CUT_CRATE_PARACHUTES {
                    if matches!(krate.entity.object_state_code, 100 | 101) {
                        krate.entity.restitution_y = Fix16::from_raw(0x3333);
                        krate.replace_runtime_state(104);
                    }
                } else {
                    krate.replace_runtime_state(103);
                    if msg.kind == GameMessageCode::APPLY_KNOCKBACK {
                        krate.destroyed_by_team = crate::messages::Knockback::read(msg).team;
                    }
                }
            }
        }
        (_, GameMessageCode::DRAW_SCENE | GameMessageCode::UPDATE_PRESENTATION) => {}
        _ => physics::handle_physics_object_message(ctx, id, msg)?,
    }
    Ok(())
}

pub(crate) fn handle_collision_impact(
    ctx: &mut GameCtx<'_>,
    struck_task: TaskId,
    moving_task: TaskId,
    side: physics::CollisionApproachSide,
) -> Result<i32, StepError> {
    if let Some(TaskData::Object(x)) = ctx.tasks.get(struck_task)
        && matches!(
            x,
            Object::Landscape(_) | Object::OilDrum(_) | Object::SupplyCrate(_)
        )
    {
        return Ok(0);
    }
    arming_friction(ctx, struck_task);
    physics::ordinary_collision_response(ctx, struck_task, moving_task, side)
}

pub(crate) fn confirm_collision_contact(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    other: TaskId,
    side: physics::CollisionApproachSide,
) -> Result<bool, StepError> {
    if matches!(ctx.tasks.get(id), Some(TaskData::Object(Object::Arrow(_)))) {
        return crate::weapons::arrow::confirm_collision_contact(ctx, id, other);
    }
    if matches!(
        ctx.tasks.get(id),
        Some(TaskData::Object(Object::Projectile(_)))
    ) {
        return crate::weapons::projectile::confirm_collision_contact(ctx, id, other, side);
    }
    if ctx.state.random.earthquake_impulse_amplitude == 0
        && let Some(TaskData::Object(obj)) = ctx.tasks.get(id)
    {
        let Some(entity) = obj.physics_body() else {
            return Ok(true);
        };
        let speed = entity
            .velocity_x
            .raw()
            .wrapping_abs()
            .wrapping_add(entity.velocity_y.raw().wrapping_abs())
            / 5;
        let sample = match obj {
            Object::Mine(_) if speed != 0 => Some(107),
            Object::GasCanister(_) => Some(107),
            Object::Gravestone(_) => Some(109),
            Object::SupplyCrate(_) => Some(110),
            Object::OilDrum(_) => Some(114),
            _ => None,
        };
        let (x, y) = (entity.x, entity.y);
        if let Some(sample) = sample {
            ctx.emit(GameEvent::Audio(crate::AudioCue {
                action: crate::AudioAction::Start,
                slot: Some((id, 0)),
                volume: Fix16::from_raw(speed),
                ..crate::AudioCue::effect(sample, 0, crate::SoundOrigin::Object(id, x, y))
            }));
        }
    }
    let counted = physics::confirm_default_collision(ctx, id, other, side)?;
    if let Some(TaskData::Object(Object::Mine(mine))) = ctx.tasks.get_mut(id)
        && mine.legacy_dud_override
        && mine.dud
    {
        mine.entity.object_state_code = 1;
    }
    Ok(counted)
}

pub(crate) fn push(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    dx: Fix16,
    dy: Fix16,
) -> Result<(), StepError> {
    arming_friction(ctx, id);
    physics::base_push(ctx, id, dx, dy)
}

fn impact_team(message: &crate::Message) -> i32 {
    if message.kind == GameMessageCode::APPLY_KNOCKBACK {
        crate::messages::Knockback::read(message).team
    } else {
        physics::BlastParameters::from_message(message).team
    }
}

mod mines;
use mines::frame_mine;

mod scenery;
use scenery::{frame_drum, frame_gravestone};

mod crates;
pub(super) use crates::{frame_crate, reveal_crate};
