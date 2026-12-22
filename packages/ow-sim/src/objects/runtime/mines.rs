// SPDX-License-Identifier: 0BSD
use super::*;

fn mine_blast(ctx: &mut GameCtx<'_>, id: TaskId, mine: Mine) -> Result<(), StepError> {
    let x = mine.entity.x;
    let y = mine.entity.y.wrapping_add(Fix16::from_pixels(16));
    let (strength, team, handle) = (mine.maximum_damage, mine.launch.team, mine.handle);
    store(ctx, id, Object::Mine(mine));
    physics::trigger_explosion(ctx, id, x, y, 100, strength, 0, team)?;
    drop_entity(ctx, id, handle);
    Ok(())
}

pub(super) fn frame_mine(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    mut mine: Mine,
) -> Result<(), StepError> {
    let logic = ctx.logic();
    let (x, y) = (mine.entity.x, mine.entity.y);
    let frame = ctx.state.frame.0.cast_signed();
    let active = mine.entity.active_physics_object();
    let checks = mine.should_check_proximity(logic, frame);
    if mine.arming_delay_remaining_ms != 0 {
        if mine.arming_delay_remaining_ms > 0 {
            mine.arming_delay_remaining_ms = mine.arming_delay_remaining_ms.wrapping_sub(20);
        }
        if mine.arming_delay_remaining_ms <= 0
            && (mine.placement_definition.initial_arming_delay_ms > 0 || !active)
        {
            mine.complete_weapon_arming(
                ctx.state
                    .round_initialization
                    .rules
                    .extended
                    .terrain_friction,
            );
        }
    } else if mine.fuse_countdown_active {
        if !mine.entity.submerged {
            mine.fuse_remaining_ms = mine.fuse_remaining_ms.wrapping_sub(20);
            if mine.fuse_remaining_ms > 0 {
                let quarter = mine.fuse_remaining_ms / 250;
                if mine.last_fuse_tick_index != quarter {
                    emit_object_sound(ctx, id, 89, x, y);
                }
                mine.last_fuse_tick_index = quarter;
            } else {
                let roll = ctx.game_random() & 65535;
                let dud = ctx
                    .state
                    .random
                    .choose_from_shuffle_bag(0, u16::try_from(roll).unwrap())
                    .ok_or(StepError::Fatal("empty mine dud bag"))?;
                let reach = mine.maximum_damage.wrapping_mul(2).wrapping_add(10);
                if mine.legacy_dud_override
                    || find_target_within_l1_distance(ctx, &mine, reach).is_none()
                    || ctx
                        .state
                        .round_initialization
                        .rules
                        .base
                        .hazard_placement
                        .dud_mines_enabled
                        == 0
                    || dud == 0
                    || mine.cannot_be_dud
                {
                    return mine_blast(ctx, id, mine);
                }
                mine.fuse_remaining_ms = 0;
                mine.fuse_countdown_active = false;
                mine.dud = true;
                mine.proximity_l1_limit_px = if logic >= 31 { -1 } else { 0 };
                emit_object_sound(ctx, id, 90, x, y);
                effect(
                    ctx,
                    id,
                    EffectEvent::DudSmoke {
                        x,
                        y,
                        effects_rng: ctx.state.random.rng_streams.effects.state(),
                    },
                );
                for _ in 0..30 {
                    ctx.effects_random();
                }
            }
        }
    } else if !mine.entity.submerged
        && checks
        && mine.proximity_trigger_enabled
        && let Some(triggering_entity) =
            find_target_within_l1_distance(ctx, &mine, mine.proximity_l1_limit_px)
    {
        if !ctx
            .state
            .transient
            .turn_checksum_checkpoint
            .checksum_expected
        {
            ctx.state.transient.turn_checksum_checkpoint.arm_pending = true;
        }
        emit_object_sound(ctx, id, 88, x, y);
        let options = &ctx.state.round_initialization.rules.extended;
        let friendly = options.allied_worm_phasing >= 3;
        let enemy = options.enemy_worm_phasing >= 3;
        if mine.launch.team == 0
            && if logic >= 486 {
                friendly || enemy
            } else {
                friendly != enemy
            }
        {
            mine.launch.team = owner(ctx, triggering_entity);
        }
        if mine.fuse_remaining_ms < 0 {
            mine.fuse_remaining_ms = i32::try_from(ctx.game_random() % 3000).unwrap();
        }
        mine.fuse_countdown_active = true;
        mine.last_fuse_tick_index = mine.fuse_remaining_ms / 250;
    }
    if y.floor_pixels() >= ctx.state.bounds.bottom_despawn_y {
        drop_entity(ctx, id, mine.handle);
        return Ok(());
    }
    if active || mine.fuse_countdown_active || mine.arming_delay_remaining_ms != 0 {
        ctx.state.handles.touch(mine.handle);
        ctx.state
            .record_camera_target(x, y, if mine.entity.submerged { 10 } else { 5 });
        ctx.state.delay_turn_resolution(12);
    }
    if mine.entity.submerged {
        bubble(
            ctx,
            id,
            &mut mine.water_bubble_emission_accumulator,
            [x, y, Fix16::ZERO],
            WaterBubbleSizeSampling::HighBitsFourSizes,
        );
        if !mine.has_entered_water {
            mine.entity.collision_layer_mask = 1 << 22;
            mine.has_entered_water = true;
        }
    }
    if !mine.previous_legacy_water_effects_flag
        && mine.entity.legacy_water_effects_flag
        && mine.entity.velocity_y > Fix16::ONE
    {
        emit_object_sound(ctx, id, 57, x, y);
    }
    mine.previous_legacy_water_effects_flag = mine.entity.legacy_water_effects_flag;
    if !active {
        mine.legacy_dud_override = false;
    }
    if mine.entity.object_state_code != 0 {
        return mine_blast(ctx, id, mine);
    }
    store(ctx, id, Object::Mine(mine));
    Ok(())
}
