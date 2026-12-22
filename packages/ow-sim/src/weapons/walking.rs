// SPDX-License-Identifier: 0BSD
use super::projectile::{Projectile, halt_sound_playback, start_sound};
use crate::worms::WormState;
use crate::{
    GameCtx, GameEvent, GameMessageCode, Message, StepError,
    objects::{EffectEvent, runtime::effect, spawn_gas},
    physics::{self, GroundSlideResult},
    tasks::{TaskData, TaskId},
};

use ow_math::{Angle, cosine, screen_heading, sine};
use ow_types::{Fix16, mul_q16_raw};

fn sync_entity(ctx: &mut GameCtx<'_>, id: TaskId, p: &Projectile) {
    if let Some(entity) = ctx.tasks.physics_body_mut(id) {
        *entity = p.entity.clone();
    }
}
fn restore_entity(ctx: &GameCtx<'_>, id: TaskId, p: &mut Projectile) {
    if let Some(entity) = ctx.tasks.get(id).and_then(TaskData::physics_body) {
        p.entity = entity.clone();
    }
}
fn relocate(ctx: &mut GameCtx<'_>, id: TaskId, p: &mut Projectile, x: Fix16, y: Fix16) -> bool {
    sync_entity(ctx, id, p);
    let moved = physics::relocate_to(ctx.state, ctx.tasks, id, x, y);
    restore_entity(ctx, id, p);
    moved
}
fn say(ctx: &mut GameCtx<'_>, id: TaskId, sample: i32, p: &Projectile) {
    if sample != 0 {
        ctx.emit(GameEvent::Sound {
            source: id,
            id: sample,
            x: p.entity.x.raw(),
            y: p.entity.y.raw(),
        });
    }
}
fn notify(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    p: &Projectile,
    kind: GameMessageCode,
) -> Result<(), StepError> {
    if p.launch.team != 0 {
        ctx.round_manager(&mut Message::new(id, kind, &[p.launch.team]))?;
    }
    Ok(())
}
pub(super) fn begin_flight(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    p: &mut Projectile,
) -> Result<(), StepError> {
    p.roaming_flight_stage = 1;
    p.entity.motion_lock = 1;
    p.entity.velocity_x = Fix16::ZERO;
    p.entity.velocity_y = Fix16::ZERO;
    p.heading = 0;
    effect(
        ctx,
        id,
        EffectEvent::ProjectileRotationMode {
            sprite_phase_step_fixed: 0,
            initialized_from_zero: true,
        },
    );
    notify(ctx, id, p, GameMessageCode::ENTER_FLIGHT_STATE)?;
    say(ctx, id, p.shot().flight_speech(), p);
    if p.shot().flight_sound() != 0 {
        start_sound(ctx, id, 1, p.shot().flight_sound(), &p.entity);
    }
    p.entity.collision_layer_mask = (p.shot().explosion_collision_mask().cast_signed()
        | p.shot().flight_mask())
    .cast_unsigned();
    Ok(())
}

pub(super) fn land(ctx: &mut GameCtx<'_>, id: TaskId, p: &mut Projectile) -> Result<(), StepError> {
    p.entity.velocity_x = Fix16::from_raw(p.entity.velocity_x.raw() / 3);
    p.entity.velocity_y = Fix16::from_raw(p.entity.velocity_y.raw() / 3);
    p.roaming_flight_stage = 2;
    p.entity.motion_lock = 0;
    p.ground_travel_direction = if Angle::from_wrapping_units(p.heading).0 < 32768 {
        1
    } else {
        -1
    };
    notify(ctx, id, p, GameMessageCode::EXIT_FLIGHT_STATE)?;
    notify(ctx, id, p, GameMessageCode::FLYING_WEAPON_LANDED)?;
    if p.shot().flight_sound() != 0 {
        halt_sound_playback(ctx, id, 1, false);
    }
    p.entity.collision_layer_mask = (p.shot().explosion_collision_mask().cast_signed()
        | p.shot().action_mask())
    .cast_unsigned();
    Ok(())
}

fn apply_walking_jump(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    p: &mut Projectile,
    angle_degrees: i32,
    jump_power: i32,
) -> Result<(), StepError> {
    let roll = i32::try_from(ctx.game_random() & 65535).unwrap();
    let product = (roll + 0x28000).wrapping_mul(jump_power);
    let strength = Fix16::from_raw(product.wrapping_add(product) / 100);
    let aim = Angle::from_wrapping_units((angle_degrees << 16) / 360);
    let dx = (strength * sine(aim))
        .raw()
        .wrapping_mul(p.ground_travel_direction);
    let dy = (strength * cosine(aim)).raw().wrapping_neg();
    sync_entity(ctx, id, p);
    physics::apply_mass_scaled_impulse(ctx, id, dx, dy, 0)?;
    restore_entity(ctx, id, p);
    Ok(())
}
fn play_jump_sound(ctx: &mut GameCtx<'_>, id: TaskId, p: &mut Projectile, sample: i32) {
    let frame = ctx.state.frame.0.cast_signed();
    if sample != 0 && frame.wrapping_sub(p.last_jump_sound_frame) > 25 {
        ctx.emit(GameEvent::Audio(crate::AudioCue {
            slot: Some((id, 0)),
            action: crate::AudioAction::Start,
            ..crate::AudioCue::effect(
                sample & 65535,
                0,
                crate::SoundOrigin::Object(id, p.entity.x, p.entity.y),
            )
        }));
        p.last_jump_sound_frame = frame;
    }
}

fn update_walking(ctx: &mut GameCtx<'_>, id: TaskId, p: &mut Projectile) -> Result<(), StepError> {
    if p.newly_launched
        && p.launch.team > 0
        && p.launch.worm > 0
        && ctx
            .state
            .teams
            .roster
            .get(usize::try_from(p.launch.team - 1).unwrap())
            .and_then(|t| t.worms.get(usize::try_from(p.launch.worm - 1).unwrap()))
            .is_some_and(|worm| worm.state() == WormState::Jumping)
    {
        return apply_walking_jump(ctx, id, p, 40, 25);
    }
    if p.entity.legacy_water_effects_flag || p.entity.submerged || p.entity.active_physics_object()
    {
        return Ok(());
    }
    let (mut x, mut y) = (p.entity.x, p.entity.y);
    let initial_position_y = y;
    let speed = (p.shot().walking_speed() << 17) / 100;
    let dx = Fix16::from_raw(speed.wrapping_mul(p.ground_travel_direction));
    sync_entity(ctx, id, p);
    let slide_result = physics::slide_position_x(
        ctx.state,
        ctx.tasks,
        id,
        dx,
        &mut x,
        &mut y,
        p.shot().step_height(),
    );
    restore_entity(ctx, id, p);
    if slide_result != GroundSlideResult::SlideObstructed {
        relocate(ctx, id, p, x, y);
    }
    let retained_angle_degrees = p.shot().obstacle_jump_angle();
    let mut stuck = false;
    match slide_result {
        GroundSlideResult::Falling => {
            if p.shot().jump_angle() < 0 {
                p.entity.object_state_code = 1;
                return Ok(());
            }
            if p.shot().jump_angle() > 0 && retained_angle_degrees != 1 {
                apply_walking_jump(ctx, id, p, p.shot().jump_angle(), p.shot().jump_speed())?;
                play_jump_sound(ctx, id, p, p.shot().jump_sound());
                return Ok(());
            }
            stuck = retained_angle_degrees >= 0;
        }
        GroundSlideResult::SlideObstructed => {
            if retained_angle_degrees >= 0 {
                p.ground_travel_direction = p.ground_travel_direction.wrapping_neg();
            }
            stuck = true;
        }
        _ => {}
    }
    if y.floor_pixels() >= ctx.state.water_surface_y_px {
        y = Fix16::from_pixels(ctx.state.water_surface_y_px.wrapping_sub(1));
        stuck = true;
    }
    if retained_angle_degrees > 0 {
        if y.wrapping_sub(initial_position_y).raw().wrapping_abs() >= 0x40000 {
            stuck = true;
        }
        let direction = p.ground_travel_direction;
        let ahead = |n: i32| x.wrapping_add(Fix16::from_pixels(direction.wrapping_mul(n)));
        if !relocate(ctx, id, p, ahead(60), y.wrapping_sub(Fix16::from_pixels(8)))
            || !relocate(ctx, id, p, ahead(30), y)
        {
            stuck = true;
        }
        if stuck && !relocate(ctx, id, p, x, y.wrapping_sub(Fix16::from_pixels(48))) {
            stuck = false;
        }
    }
    let layers = p.entity.collision_layer_mask;
    p.entity.collision_layer_mask = 2;
    relocate(ctx, id, p, x, y);
    p.entity.collision_layer_mask = layers;
    if stuck && retained_angle_degrees < 0 {
        p.entity.object_state_code = 1;
    }
    if stuck && retained_angle_degrees > 0 {
        apply_walking_jump(
            ctx,
            id,
            p,
            retained_angle_degrees,
            p.shot().obstacle_jump_speed(),
        )?;
        play_jump_sound(ctx, id, p, p.shot().obstacle_jump_sound());
    }
    Ok(())
}
fn fly(ctx: &mut GameCtx<'_>, id: TaskId, p: &mut Projectile) -> Result<(), StepError> {
    let water = ctx.state.water_surface_y_px;
    let speed = if p.entity.y.floor_pixels() < water {
        8i32
    } else {
        4
    };
    let aim = Angle::from_wrapping_units(p.heading);
    let sx = speed.wrapping_mul(sine(aim).raw());
    let sy = speed.wrapping_mul(cosine(aim).raw()).wrapping_neg();
    p.entity.velocity_x = Fix16::from_raw(sx);
    p.entity.velocity_y = Fix16::from_raw(sy);
    let saturate_position_addition = ctx.logic() >= 60;
    let move_axis = |axis: Fix16, speed| {
        Fix16::from_raw(if saturate_position_addition {
            axis.raw().saturating_add(speed)
        } else {
            axis.raw().wrapping_add(speed)
        })
    };
    let (x, y) = (move_axis(p.entity.x, sx), move_axis(p.entity.y, sy));
    if !relocate(ctx, id, p, x, y) {
        p.entity.object_state_code = 1;
    }
    if y.floor_pixels() < water {
        p.water_entry_announced = false;
    } else if p.entity.collision_layer_mask & (1 << 22) != 0 {
        land(ctx, id, p)?;
    } else if !p.water_entry_announced {
        sync_entity(ctx, id, p);
        physics::play_water_splash(ctx, id);
        p.water_entry_announced = true;
        if p.shot().flight_sound() != 0 {
            start_sound(ctx, id, 1, 32, &p.entity);
        }
    }
    ctx.round_manager(&mut Message::new(
        id,
        GameMessageCode::SET_CAMERA_FOCUS_HOLD,
        &[1],
    ))?;
    if y.floor_pixels() < water {
        effect(
            ctx,
            id,
            EffectEvent::Spark {
                x,
                y,
                flame: true,
                effects_rng: ctx.state.random.rng_streams.effects.state(),
            },
        );
        for _ in 0..4 {
            ctx.effects_random();
        }
    } else {
        effect(ctx, id, EffectEvent::WeaponPanelHeldOpen);
    }
    Ok(())
}
pub(super) fn frame(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    p: &mut Projectile,
) -> Result<(), StepError> {
    collect_crates_with_roaming_weapon(ctx, id, p)?;
    if p.roaming_flight_stage == 1 {
        fly(ctx, id, p)?;
    } else {
        update_walking(ctx, id, p)?;
    }
    if p.poison_gas_active && !p.submersion_cleanup_applied {
        let owner = ctx
            .tasks
            .projectile_listener()
            .ok_or(StepError::Fatal("gas without launcher"))?;
        let x = p.entity.x.wrapping_sub(Fix16::from_pixels(
            p.ground_travel_direction.wrapping_mul(4),
        ));
        let y = p.entity.y.wrapping_add(Fix16::from_pixels(4));
        spawn_gas(
            ctx,
            owner,
            x,
            y,
            p.shot().gas_poison_strength(),
            p.launch.team,
        );
    }
    if p.tick_gas_delay() {
        p.poison_gas_active = true;
    }
    Ok(())
}

pub(super) fn collect_crates_with_roaming_weapon(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    p: &mut Projectile,
) -> Result<(), StepError> {
    if p.launch.team == 0 || !(1..=8).contains(&p.launch.worm) {
        return Ok(());
    }
    let logic = ctx.logic();
    let limit = i32::from(
        ctx.state
            .round_initialization
            .rules
            .extended
            .double_time_stack_limit,
    );
    while let Some(double_time) =
        crate::worms::collect_crate_at(ctx, id, p.launch.team, p.launch.worm)?
    {
        if double_time
            && (210..484).contains(&logic)
            && (limit == 0 || p.double_time_pickup_count < limit)
        {
            p.double_time_pickup_count = p.double_time_pickup_count.wrapping_add(1);
            let extra = p
                .fuse_remaining_ms
                .checked_div(p.double_time_pickup_count)
                .ok_or(StepError::Fatal("walking shot double-time fuse division"))?;
            p.fuse_remaining_ms = p.fuse_remaining_ms.wrapping_add(extra);
        }
        if logic < 434 {
            break;
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum GravityDropRounding {
    RoundAfterEachProduct,
    SingleWideProduct,
}
impl GravityDropRounding {
    fn for_logic(logic: i32, first_wide_logic: i32) -> Self {
        if logic >= first_wide_logic {
            Self::SingleWideProduct
        } else {
            Self::RoundAfterEachProduct
        }
    }

    fn displacement(self, time: i32, gravity: i32) -> i32 {
        match self {
            Self::SingleWideProduct => {
                let time_squared = (i64::from(time) * i64::from(time)).cast_unsigned();
                let product = time_squared.wrapping_mul(u64::from(gravity.cast_unsigned()));
                u32::try_from(product >> 32).unwrap().cast_signed()
            }
            Self::RoundAfterEachProduct => mul_q16_raw(gravity, mul_q16_raw(time, time)),
        }
    }
}
pub(super) fn dig(ctx: &mut GameCtx<'_>, id: TaskId, p: &mut Projectile) -> Result<(), StepError> {
    if p.burrow_clearance_frames_left == 0 {
        return Ok(());
    }
    let logic = ctx.logic();
    let gravity = ctx.state.gravity.raw();
    p.burrow_trajectory_time_fixed = p.burrow_trajectory_time_fixed.wrapping_add(6553);
    let t = p.burrow_trajectory_time_fixed;
    let next = t.wrapping_add(6553);
    let flight_rounding = GravityDropRounding::for_logic(logic, 95);
    let drop = flight_rounding.displacement(t, gravity);
    let next_gravity_displacement = flight_rounding.displacement(next, gravity);
    let x = mul_q16_raw(p.burrow_entry_velocity_x.raw(), t).wrapping_add(p.burrow_entry_x.raw());
    let y = mul_q16_raw(p.burrow_entry_velocity_y.raw(), t)
        .wrapping_add(p.burrow_entry_y.raw())
        .wrapping_add(drop / 2);
    let vx = mul_q16_raw(p.burrow_entry_velocity_x.raw(), next)
        .wrapping_add(p.burrow_entry_x.raw())
        .wrapping_sub(x);
    let vy = (next_gravity_displacement / 2)
        .wrapping_sub(y)
        .wrapping_add(
            mul_q16_raw(p.burrow_entry_velocity_y.raw(), next).wrapping_add(p.burrow_entry_y.raw()),
        );
    if ctx.state.frame.0.is_multiple_of(3) {
        let direction = i32::from(screen_heading(Fix16::from_raw(vx), Fix16::from_raw(vy)).0);
        physics::emit_terrain_chips(
            ctx,
            id,
            Fix16::from_raw(x),
            Fix16::from_raw(y),
            direction,
            0x2666,
            20,
        );
    }
    let (px, py) = (x >> 16, y >> 16);
    if physics::eraser_intersects_land(ctx.state, 1, px, py)?
        || physics::eraser_intersects_land(ctx.state, 1, px, py + 6)?
    {
        p.burrow_clearance_frames_left = 10;
    } else {
        p.burrow_clearance_frames_left -= 1;
    }
    physics::erase_terrain_shape(ctx, 1, px, py)?;
    p.entity.velocity_x = Fix16::from_raw(vx);
    p.entity.velocity_y = Fix16::from_raw(vy);
    if !relocate(ctx, id, p, Fix16::from_raw(x), Fix16::from_raw(y)) {
        p.entity.object_state_code = 1;
    }
    if py < ctx.state.water_surface_y_px && p.burrow_clearance_frames_left != 0 {
        return Ok(());
    }
    p.entity.motion_lock = 0;
    p.burrow_clearance_frames_left = 0;
    p.burrow_finished = true;
    let out = t.wrapping_add(65536);
    let across = mul_q16_raw(p.burrow_entry_velocity_x.raw(), out)
        .wrapping_add(p.burrow_entry_x.raw())
        .wrapping_sub(x);
    let down = mul_q16_raw(p.burrow_entry_velocity_y.raw(), out)
        .wrapping_add(p.burrow_entry_y.raw())
        .wrapping_add(GravityDropRounding::for_logic(logic, 399).displacement(out, gravity) / 2)
        .wrapping_sub(y);
    let rise = down.clamp(-0x640000, 0x20000);
    if let Some(factor) = Fix16::from_raw(rise).checked_div(Fix16::from_raw(down)) {
        p.entity.velocity_x = factor * Fix16::from_raw(across);
        p.entity.velocity_y = Fix16::from_raw(rise);
    }
    Ok(())
}
