// SPDX-License-Identifier: 0BSD
use super::{Worm, WormState, queue, runtime};
use crate::{
    GameCtx, StepError, objects, physics,
    tasks::{TaskData, TaskId},
    weapons::{ProjectileLaunchParameters, WeaponDefinition},
};
use ow_math::{Angle, cosine, sine};
use ow_types::{Fix16, WeaponCode};

fn restart_worm_animation(
    ctx: &GameCtx<'_>,
    worm: &mut Worm,
    sprite_code: usize,
) -> Result<(), StepError> {
    worm.animation.reset();
    queue(worm, ctx, sprite_code)
}

fn relocate_to(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    x: Fix16,
    y: Fix16,
) -> Result<bool, StepError> {
    let moved = crate::worms::runtime::with_committed(ctx, id, worm, |ctx| {
        let moved = physics::relocate_to(ctx.state, ctx.tasks, id, x, y);
        Ok(moved)
    })?;
    Ok(moved)
}

fn thrust_vector(degrees: i32, strength: i32, facing: i32) -> (i32, i32) {
    let angle = Angle::from_wrapping_units(degrees.wrapping_shl(16) / 360);
    (
        sine(angle)
            .raw()
            .wrapping_mul(strength)
            .wrapping_div(10)
            .wrapping_mul(facing),
        cosine(angle).raw().wrapping_mul(strength).wrapping_div(-10),
    )
}

struct Strike {
    position: (Fix16, Fix16),
    half_extents_fixed: (i32, i32),
    speed: (i32, i32),
    damage: i32,
    kind: i32,
    layers: u32,
}

fn strike(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    strike: Strike,
) -> Result<bool, StepError> {
    runtime::commit(ctx, id, worm.clone())?;
    let (x, y) = strike.position;
    let team = i32::from(worm.team);
    let batty_rope_mode = ctx.state.participants.batty_rope_mode;
    let min_batty_mode_for_layer_5 = if strike.kind == 7 { 2 } else { 3 };
    let layers = strike.layers
        | if batty_rope_mode >= min_batty_mode_for_layer_5 {
            0x20
        } else {
            0
        }
        | if batty_rope_mode >= 8 { 0x10 } else { 0 };
    let mut struck_by_weapon = false;
    let mut index = 0;
    while index < ctx.tasks.physics_slot_count() {
        let target = ctx.tasks.physics_id_at(index);
        index += 1;
        let Some(target) = target else {
            continue;
        };
        let Some(body) = ctx.tasks.get(target).and_then(TaskData::physics_body) else {
            continue;
        };
        if target == id || layers & (1 << body.layer) == 0 {
            continue;
        }
        if body.active_physics_object() && !(batty_rope_mode >= 2 && body.layer == 5) {
            continue;
        }
        if (x - body.x).raw().wrapping_abs() >= strike.half_extents_fixed.0
            || (y - body.y).raw().wrapping_abs() >= strike.half_extents_fixed.1
            || !crate::weapons::melee::phasing_allows_hit(ctx, team, target, 3)
        {
            continue;
        }
        ctx.send(
            target,
            &mut crate::messages::Knockback {
                kind: strike.kind,
                origin: [x, y],
                impulse: [strike.speed.0, strike.speed.1],
                damage: strike.damage,
                team,
            }
            .message(id),
        )?;
        let sound = match strike.kind {
            2 => 85,
            4 | 8 => 101,
            7 => 55,
            10 => 33,
            _ => 0,
        };
        if sound != 0 {
            worm.queue_sound(ctx, id, crate::AudioClip::Effect(sound), 3);
        }
        if matches!(strike.kind, 4 | 8) {
            objects::runtime::effect(
                ctx,
                id,
                objects::EffectEvent::StrikePuff { x, y, sprite: 79 },
            );
        }
        struck_by_weapon = true;
    }
    *worm = runtime::take_view(ctx, id)?;
    Ok(struck_by_weapon)
}
pub(super) fn start(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    weapon: &WeaponDefinition,
    launch_parameters: ProjectileLaunchParameters,
) -> Result<(), StepError> {
    let values = weapon.effect_words();
    match weapon.subtype() {
        1 => {
            worm.replace_runtime_state(WormState::FirePunchStrike, ctx, id)?;
            restart_worm_animation(ctx, worm, 512)?;
            worm.entity.velocity_x = Fix16::ZERO;
            worm.entity.velocity_y = Fix16::from_raw((-0x60000_i32).wrapping_mul(values[3]) / 100);
            cut_punch(ctx, worm)?;
        }
        4 => {
            worm.replace_runtime_state(WormState::Kamikaze, ctx, id)?;
            worm.body.kamikaze_time_remaining_ms = values[0];
            let angle = (worm
                .body
                .crosshair_angle
                .wrapping_mul(4)
                .wrapping_add(0x8000))
                >> 16;
            restart_worm_animation(
                ctx,
                worm,
                usize::try_from(225 - angle)
                    .map_err(|_| StepError::Fatal("invalid kamikaze aim"))?,
            )?;
            let mut x = worm.entity.x.floor_pixels();
            let mut y = worm.entity.y.floor_pixels();
            if ctx.state.round_initialization.map_indestructible_border {
                x = x
                    .max(24)
                    .min(i32::from(ctx.state.landscape.collision_mask.width()) - 24);
                y = y
                    .max(24)
                    .min(i32::from(ctx.state.landscape.collision_mask.height()) - 24);
            } else if ctx.state.has_cavern_ceiling_or_indestructible_border {
                y = y.max(24);
            }
            relocate_to(ctx, id, worm, Fix16::from_pixels(x), Fix16::from_pixels(y))?;
            worm.entity.velocity_x = launch_parameters.velocity_x;
            worm.entity.velocity_y = launch_parameters.velocity_y;
            worm.entity.angular_step_raw = 0;
            if ctx
                .state
                .round_initialization
                .rules
                .base
                .checkpoint_kill_threshold
                < 20
            {
                ctx.state.transient.checkpoint_invalidation_hint = true;
            }
        }
        5 => worm.replace_runtime_state(WormState::SuicideBomber, ctx, id)?,
        8 => {
            worm.replace_runtime_state(WormState::PneumaticDrill, ctx, id)?;
            let record = runtime::record_mut(ctx.state, worm);
            record.legacy_weighted_teleport_and_terrain_tool_uses = record
                .legacy_weighted_teleport_and_terrain_tool_uses
                .wrapping_add(3);
            restart_worm_animation(ctx, worm, 361)?;
            worm.body.tunneling_time_remaining_ms = values[3].wrapping_mul(1000) / 1000;
            if ctx.logic() >= 53 && !runtime::active_physics_object(worm) {
                worm.entity.velocity_x = Fix16::ZERO;
                worm.entity.velocity_y = Fix16::from_raw(1);
            }
        }
        11 => {
            worm.replace_runtime_state(WormState::BlowTorch, ctx, id)?;
            let record = runtime::record_mut(ctx.state, worm);
            record.weighted_turn_time_seconds = record.weighted_turn_time_seconds.wrapping_add(3);
            record.legacy_weighted_teleport_and_terrain_tool_uses = record
                .legacy_weighted_teleport_and_terrain_tool_uses
                .wrapping_add(5);
            let x = Fix16::from_pixels(worm.entity.x.floor_pixels());
            let y = Fix16::from_pixels(worm.entity.y.floor_pixels());
            relocate_to(ctx, id, worm, x, y)?;
            worm.body.walk_cycle_origin_x = x.raw();
            worm.body.walking_animation_cycle = 0;
            worm.body.walking_animation_phase = 0;
            restart_worm_animation(ctx, worm, 140)?;
            worm.body.crosshair_visible = 0;
            worm.body.tunneling_time_remaining_ms = values[3].wrapping_mul(1000) / 1000;
            worm.entity.motion_lock = if ctx.logic() >= 217 { -1 } else { 1 };
        }
        18 => worm.replace_runtime_state(WormState::BattleAxe, ctx, id)?,
        _ => {}
    }
    Ok(())
}

fn cut_punch(ctx: &mut GameCtx<'_>, worm: &Worm) -> Result<(), StepError> {
    if worm.entity.velocity_y >= Fix16::ZERO {
        return Ok(());
    }
    let x = worm.entity.x.floor_pixels();
    let y = (worm.entity.y + worm.entity.velocity_y).floor_pixels();
    physics::erase_terrain_shape(ctx, 3, x, y)
}

fn emit_spark(ctx: &mut GameCtx<'_>, id: TaskId, x: Fix16, y: Fix16, with_flame: bool) {
    objects::runtime::effect(
        ctx,
        id,
        objects::EffectEvent::Spark {
            x,
            y,
            flame: with_flame,
            effects_rng: ctx.state.random.rng_streams.effects.state(),
        },
    );
    for _ in 0..4 {
        ctx.effects_random();
    }
}
fn return_worm_to_idle(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
) -> Result<(), StepError> {
    worm.replace_runtime_state(WormState::Idle, ctx, id)
}

pub(super) fn leave_torch(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
) -> Result<(), StepError> {
    worm.entity.motion_lock = 0;
    let (x, y) = (worm.entity.x, worm.entity.y);
    let collision = |ctx: &mut GameCtx<'_>, downward_probe_px| {
        physics::query_collision_position(
            ctx.state,
            ctx.tasks,
            id,
            x,
            y + Fix16::from_pixels(downward_probe_px),
        )
        .is_some()
    };
    if !collision(ctx, 6) {
        return Ok(());
    }
    for downward_probe_px in 1..=6 {
        if collision(ctx, downward_probe_px) {
            break;
        }
        worm.entity.y = y + Fix16::from_pixels(downward_probe_px);
        worm.entity.motion_update_state = worm.entity.motion_update_state.min(0);
    }
    if worm.state().is_standing() {
        let sprite_code = ctx
            .state
            .weapons
            .get(WeaponCode(worm.body.selected_weapon_id))
            .map_or(0, super::weapons::crosshair_sprite);
        worm.animation.reset();
        super::weapons::anim(ctx, worm, sprite_code, worm.body.crosshair_angle)?;
    }
    worm.body.terrain_slope_sample_pending = 1;
    Ok(())
}

pub(super) fn tick(ctx: &mut GameCtx<'_>, id: TaskId, worm: &mut Worm) -> Result<(), StepError> {
    let Some(weapon) = ctx
        .state
        .weapons
        .get(WeaponCode(worm.body.selected_weapon_id))
        .copied()
        .filter(|weapon| weapon.usable_in_cavern())
    else {
        return Err(StepError::Fatal("worm tool has no weapon definition"));
    };
    let values = weapon.effect_words();
    let [sprite_code, frame, ..] = worm.animation.current;
    let (x, y) = (worm.entity.x, worm.entity.y);
    match worm.state() {
        WormState::BattleAxe => match sprite_code {
            400 if frame >= 65536 => {
                restart_worm_animation(ctx, worm, 403)?;
                worm.action_sound(ctx, id, 34, false, Fix16::ONE);
            }
            403 if frame >= 65536 => restart_worm_animation(ctx, worm, 406)?,
            403 if frame >= 0x4000 => {
                strike(
                    ctx,
                    id,
                    worm,
                    Strike {
                        position: (x + Fix16::from_pixels(20 * worm.facing), y),
                        half_extents_fixed: (0x1c0000, 0x1e0000),
                        speed: (0, 0xa0000),
                        damage: values[0] & 255,
                        kind: 10,
                        layers: 0x21844,
                    },
                )?;
            }
            406 if frame >= 65536 => return_worm_to_idle(ctx, id, worm)?,
            400 | 403 | 406 => {}
            _ => return_worm_to_idle(ctx, id, worm)?,
        },
        WormState::FirePunchStrike => fire_punch(ctx, id, worm, values)?,
        WormState::PneumaticDrill => advance_pneumatic_drill(ctx, id, worm, values)?,
        WormState::BlowTorch if sprite_code == 140 => torch(ctx, id, worm, &weapon)?,
        WormState::Kamikaze => kamikaze(ctx, id, worm, &weapon)?,
        WormState::SuicideBomber if frame >= 65536 => {
            let owner = ctx.tasks.projectile_listener();
            let team = i32::from(worm.team);
            for _ in 0..20 {
                let dx = i32::try_from(ctx.game_random() & 65535).unwrap_or_default() - 0x8000;
                let dy = i32::try_from(ctx.game_random() & 65535).unwrap_or_default() - 0x8000;
                if let Some(owner) = owner {
                    objects::spawn_gas(
                        ctx,
                        owner,
                        x + Fix16::from_raw(16 * dx),
                        y + Fix16::from_raw(16 * dy),
                        weapon.activation_options_word(),
                        team,
                    );
                }
            }
            let health = runtime::record(ctx, worm).health;
            if health != 0 {
                runtime::consume_worm_energy(
                    ctx,
                    id,
                    worm,
                    health,
                    runtime::GodWormsImmunity::Bypass,
                )?;
            }
            super::damage::emit_status_reaction(ctx, worm, -3, 1695);
            physics::trigger_explosion(
                ctx,
                id,
                x,
                y,
                100,
                weapon.activation_parameter_word(),
                1,
                team,
            )?;
            *worm = runtime::take_view(ctx, id)?;
            worm.replace_runtime_state(WormState::Dead, ctx, id)?;
            runtime::commit(ctx, id, worm.clone())?;
            super::damage::destroy(ctx, id, worm)?;
        }
        _ => {}
    }
    Ok(())
}

fn anim_after_punch(ctx: &GameCtx<'_>, worm: &mut Worm) -> Result<(), StepError> {
    worm.body.attack_delay_frames = 0;
    queue(worm, ctx, 284)
}

fn fire_punch(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    values: &[i32],
) -> Result<(), StepError> {
    let sprite_code = worm.animation.current[0];
    let x = worm.entity.x;
    let y = worm.entity.y;

    runtime::record_worm_camera_target(ctx, worm);
    let speed = worm.entity.velocity_y.raw();
    if speed >= 0 && sprite_code != 283 {
        restart_worm_animation(ctx, worm, 283)?;
    }
    if !runtime::active_physics_object(worm) {
        worm.replace_runtime_state(WormState::PostFireRecovery, ctx, id)?;
        anim_after_punch(ctx, worm)?;
        if ctx.logic() >= 95 {
            worm.body.terrain_slope_sample_pending = 1;
        }
    } else if speed < 0 {
        emit_spark(ctx, id, x, y, false);
        strike(
            ctx,
            id,
            worm,
            Strike {
                position: (x + Fix16::from_pixels(8 * worm.facing), y),
                half_extents_fixed: (0x100000, 0x1e0000),
                speed: thrust_vector(values[1], values[2], worm.facing),
                damage: values[0],
                kind: 8,
                layers: 0x20c4c,
            },
        )?;
    }
    cut_punch(ctx, worm)?;
    Ok(())
}

fn advance_pneumatic_drill(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    values: &[i32],
) -> Result<(), StepError> {
    let x = worm.entity.x;
    let y = worm.entity.y;

    worm.action_sound(ctx, id, 84, true, Fix16::ZERO);
    let mut drill_contact_position = (x, y);
    runtime::record_worm_camera_target(ctx, worm);
    worm.body.tunneling_time_remaining_ms = worm.body.tunneling_time_remaining_ms.wrapping_sub(20);
    let cuts_terrain = ctx.game_random() & 0xf0000 < 0x50000;
    if cuts_terrain || worm.body.drill_last_cut_frame_or_pending < 0 {
        if worm.body.drill_last_cut_frame_or_pending < 0 {
            worm.body.drill_last_cut_frame_or_pending = 0;
        }
        let across = i32::try_from(ctx.game_random() & 65535).unwrap_or_default() - 0x8000;
        let down = i32::try_from(ctx.game_random() & 65535).unwrap_or_default();
        let (x, y) = (
            x + Fix16::from_raw(3 * across - (worm.facing << 17)),
            y + Fix16::from_raw(down),
        );
        drill_contact_position = (x, y);
        physics::erase_terrain_shape(ctx, 2, x.floor_pixels(), y.floor_pixels())?;
        let way = if ctx.game_random() & 0x100 != 0 {
            -1
        } else {
            1
        };
        let (mut dx, dy) = thrust_vector(values[2], values[1], way);
        if ctx
            .state
            .round_initialization
            .rules
            .extended
            .pneumatic_drill_imparts_velocity
            != 0
        {
            dx = dx.wrapping_add(worm.entity.velocity_x.raw());
        }
        if strike(
            ctx,
            id,
            worm,
            Strike {
                position: (x, y),
                half_extents_fixed: (0x100000, 0x100000),
                speed: (dx, dy),
                damage: values[0],
                kind: 2,
                layers: 0x21c4c,
            },
        )? {
            worm.body.drill_last_cut_frame_or_pending = ctx.state.frame.0.cast_signed();
        }
    }
    let grounded_on_terrain = physics::find_collision_at_read_only(
        ctx.state,
        ctx.tasks,
        id,
        drill_contact_position.0,
        drill_contact_position.1 + Fix16::from_pixels(8),
    )
    .is_some();
    ctx.emit(crate::GameEvent::Audio(crate::AudioCue {
        action: crate::AudioAction::Level,
        slot: Some((id, super::sound::WEAPON_ACTION_SOUND_SLOT)),
        volume: if grounded_on_terrain {
            Fix16::ONE
        } else {
            Fix16::ZERO
        },
        ..crate::AudioCue::default()
    }));
    if worm.body.tunneling_time_remaining_ms <= 0 {
        return_worm_to_idle(ctx, id, worm)?;
    }
    Ok(())
}

fn torch(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    weapon: &WeaponDefinition,
) -> Result<(), StepError> {
    let values = weapon.effect_words();
    let x = worm.entity.x;
    let y = worm.entity.y;

    worm.body.walking_animation_phase = worm.body.walking_animation_phase.wrapping_add(3932);
    if worm.animation.current[2] == 0 {
        worm.animation.current[1] = worm.body.walking_animation_phase;
    }
    let cycle = worm.body.walking_animation_phase >> 16;
    if cycle != worm.body.walking_animation_cycle {
        worm.body.walk_cycle_origin_x = x.raw();
        worm.body.walking_animation_cycle = cycle;
    }
    let dx = 9 * (worm.body.walking_animation_phase & 65535) * worm.facing;
    let dy = super::weapons::build_launch_parameters(ctx, worm, weapon).velocity_y;
    let target_pos_x = Fix16::from_raw(worm.body.walk_cycle_origin_x.wrapping_add(dx));
    let step = (dy * Fix16::from_pixels(9) * Fix16::from_raw(3932)).raw();
    let target_pos_y = y + Fix16::from_raw(step.wrapping_mul(4) / 5);
    let first = if worm.facing >= 0 { 9 } else { 6 };
    let cut = first
        + if dy.raw() < -6553 {
            0
        } else if dy.raw() > 6553 {
            2
        } else {
            1
        };
    strike(
        ctx,
        id,
        worm,
        Strike {
            position: (
                target_pos_x + Fix16::from_pixels(12 * worm.facing),
                target_pos_y,
            ),
            half_extents_fixed: (0xc0000, 0x190000),
            speed: thrust_vector(values[2], values[1], worm.facing),
            damage: values[0],
            kind: 7,
            layers: 0x21c4c,
        },
    )?;
    physics::erase_terrain_shape(
        ctx,
        cut,
        target_pos_x.floor_pixels(),
        target_pos_y.floor_pixels(),
    )?;
    let layers = worm.entity.collision_layer_mask;
    worm.entity.collision_layer_mask = 2;
    let moved = relocate_to(ctx, id, worm, target_pos_x, target_pos_y)?;
    worm.entity.collision_layer_mask = layers;
    if !moved
        || relocate_to(
            ctx,
            id,
            worm,
            target_pos_x,
            target_pos_y + Fix16::from_pixels(6),
        )?
    {
        if moved {
            relocate_to(ctx, id, worm, x, y)?;
        }
        worm.entity.motion_lock = 0;
        return_worm_to_idle(ctx, id, worm)?;
        return Ok(());
    }
    for depth in (3..=5).rev() {
        if relocate_to(
            ctx,
            id,
            worm,
            target_pos_x,
            target_pos_y + Fix16::from_pixels(depth),
        )? {
            relocate_to(
                ctx,
                id,
                worm,
                target_pos_x,
                target_pos_y + Fix16::from_pixels(depth - 2),
            )?;
            break;
        }
    }
    worm.body.tunneling_time_remaining_ms = worm.body.tunneling_time_remaining_ms.wrapping_sub(20);
    if worm.body.tunneling_time_remaining_ms <= 0 {
        worm.entity.motion_lock = 0;
        return_worm_to_idle(ctx, id, worm)?;
    } else {
        runtime::record_worm_camera_target(ctx, worm);
    }
    Ok(())
}

fn kamikaze_origin(logic: i32, x: Fix16, y: Fix16) -> (Fix16, Fix16) {
    if logic < 60 {
        (
            Fix16::from_pixels(x.floor_pixels()),
            Fix16::from_pixels(y.floor_pixels()),
        )
    } else {
        (x, y)
    }
}

fn kamikaze(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    weapon: &WeaponDefinition,
) -> Result<(), StepError> {
    let values = weapon.effect_words();
    let x = worm.entity.x;
    let y = worm.entity.y;

    runtime::record_worm_camera_target(ctx, worm);
    let logic = ctx.logic();
    let sign = |value: Fix16| match value.raw() {
        raw if raw < -0x8000 => -Fix16::FIXED16_UNIT_RAW,
        raw if raw > 0x8000 => Fix16::FIXED16_UNIT_RAW,
        _ => 0,
    };
    let aim = super::weapons::build_launch_parameters(ctx, worm, weapon);
    let (mut dx, mut dy) = (sign(aim.velocity_x), sign(aim.velocity_y));
    if dx != 0 && dy != 0 {
        dx = 3 * dx / 5;
        dy = 3 * dy / 5;
    }
    let cut = if dx.abs() < 6553 || dy.abs() < 6553 {
        4
    } else {
        5
    };
    let (x, y) = kamikaze_origin(logic, x, y);
    if worm.body.kamikaze_time_remaining_ms != 0 {
        worm.body.kamikaze_time_remaining_ms =
            worm.body.kamikaze_time_remaining_ms.wrapping_sub(20).max(0);
    }
    if worm.body.kamikaze_time_remaining_ms != 0 {
        physics::erase_terrain_shape(ctx, cut, x.floor_pixels(), y.floor_pixels())?;
    }
    let initial_land_overlap =
        physics::eraser_intersects_land(ctx.state, cut, x.floor_pixels(), y.floor_pixels())?;
    let land_overlap = if worm.body.kamikaze_time_remaining_ms == 0 && logic >= 441 {
        physics::erase_terrain_shape(ctx, cut, x.floor_pixels(), y.floor_pixels())?;
        physics::eraser_intersects_land(ctx.state, cut, x.floor_pixels(), y.floor_pixels())?
    } else {
        initial_land_overlap
    };
    let following_x = x + Fix16::from_raw(16 * dx);
    let following_y = y + Fix16::from_raw(16 * dy);
    relocate_to(ctx, id, worm, following_x, following_y)?;
    strike(
        ctx,
        id,
        worm,
        Strike {
            position: (following_x, following_y),
            half_extents_fixed: (0x180000, 0x180000),
            speed: thrust_vector(values[5], values[4], worm.facing),
            damage: values[3],
            kind: 4,
            layers: 0x20c4c,
        },
    )?;
    let width = i32::from(ctx.state.landscape.collision_mask.width());
    let far_right = if logic < 60 {
        following_x > Fix16::from_pixels(width + 512)
    } else {
        following_x - Fix16::from_pixels(512) > Fix16::from_pixels(width)
    };
    let out = initial_land_overlap
        || far_right
        || following_x < Fix16::from_pixels(-512)
        || following_y < Fix16::from_pixels(-512);
    emit_spark(ctx, id, following_x, following_y, true);
    if following_y.floor_pixels() < ctx.state.water_surface_y_px.wrapping_add(8)
        || (land_overlap && logic >= 441)
    {
        if out || runtime::record(ctx, worm).unsettled_damage != 0 {
            physics::trigger_explosion(
                ctx,
                id,
                following_x,
                following_y,
                100,
                values[1],
                0,
                i32::from(worm.team),
            )?;
            *worm = runtime::take_view(ctx, id)?;
            super::damage::die(ctx, id, worm)?;
        }
    } else {
        worm.entity.velocity_x = Fix16::from_raw(16 * dx);
        worm.entity.velocity_y = Fix16::from_raw(16 * dy);
        worm.replace_runtime_state(WormState::Drowning, ctx, id)?;
    }
    Ok(())
}
