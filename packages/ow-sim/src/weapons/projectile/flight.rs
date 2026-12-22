// SPDX-License-Identifier: 0BSD
use super::*;

pub(super) fn advance_frame(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    mut p: Box<Projectile>,
) -> Result<(), StepError> {
    if ctx.logic() >= 29 {
        p.heading = p.heading.wrapping_add(p.pending_steering_angle_delta);
        p.pending_steering_angle_delta = 0;
    }

    let (x, y) = (p.entity.x, p.entity.y);
    if p.shot().action_mask().cast_unsigned() & 0x40000000 != 0 {
        p.spark_emission_accumulator_fixed = p
            .spark_emission_accumulator_fixed
            .wrapping_add(p.impact_spark_emission_rate_fixed);
        while p.spark_emission_accumulator_fixed >= 65536 {
            p.spark_emission_accumulator_fixed -= 65536;
            effect(
                ctx,
                id,
                EffectEvent::Spark {
                    x,
                    y,
                    flame: false,
                    effects_rng: ctx.state.random.rng_streams.effects.state(),
                },
            );
            for _ in 0..4 {
                ctx.effects_random();
            }
        }
        p.impact_spark_emission_rate_fixed = p
            .impact_spark_emission_rate_fixed
            .wrapping_sub(3276)
            .clamp(0, 65536);
    }
    let spin = if p.homing_guidance_active {
        p.shot().guided_spin()
    } else {
        p.shot().spin()
    };
    if let Some(&divisor) =
        [100, 50, 25].get(usize::try_from(spin.wrapping_sub(4)).unwrap_or(usize::MAX))
    {
        effect(
            ctx,
            id,
            EffectEvent::ProjectileRotationMode {
                sprite_phase_step_fixed: p.sprite_rotation_rate_factor_fixed / divisor,
                initialized_from_zero: false,
            },
        );
    }
    if p.entity.active_physics_object()
        && !p.entity.submerged
        && !p.entity.legacy_water_effects_flag
    {
        let dx = i32::try_from((ctx.game_random() >> 8) & 65535).unwrap() - 32768;
        let dy = i32::try_from((ctx.game_random() >> 8) & 65535).unwrap() - 32768;
        save(ctx, id, p.clone());
        physics::apply_mass_scaled_impulse(
            ctx,
            id,
            p.shot().jitter().wrapping_mul(dx) / 100,
            p.shot().jitter().wrapping_mul(dy) / 100,
            0,
        )?;
        if let Some(after) = load(ctx, id) {
            p = after;
        }
    }
    let vertical_velocity_raw = p.entity.velocity_y.raw();
    advance_fuse(ctx, id, &mut p, x, y)?;
    let width = i32::from(ctx.state.landscape.collision_mask.width());
    if x.floor_pixels().wrapping_sub(width / 2).wrapping_abs()
        >= ctx
            .state
            .bounds
            .projectile_horizontal_termination_distance_px
    {
        p.entity.object_state_code = 1;
    }
    if p.roaming_flight_stage != 0 {
        ctx.state.set_camera_target(x, y);
    }
    if p.entity.submerged && p.roaming_flight_stage == 1 {
        crate::weapons::walking::land(ctx, id, &mut p)?;
    }
    if p.shot().behaviour().bounces()
        && !p.entity.active_physics_object()
        && p.shot().bounces_left() != 0
        && p.shot().bounce_direction_mask() & 8 != 0
    {
        p.entity.object_state_code = 1;
    }
    if y.floor_pixels()
        >= ctx.state.bounds.bottom_despawn_y + if p.homing_guidance_active { 128 } else { 0 }
    {
        ctx.state.delay_turn_resolution(12);
        return retire_projectile(ctx, id, &p);
    }
    match p.shot().behaviour() {
        ProjectileBehaviour::Homing
            if p.entity.submerged
                && p.shot().explosion_collision_mask() & WATER_COLLISION_MASK != 0 =>
        {
            p.active_shot.disable_guidance()
        }
        ProjectileBehaviour::Homing => update_homing_guidance(ctx, id, &mut p)?,
        ProjectileBehaviour::Walking => crate::weapons::walking::frame(ctx, id, &mut p)?,
        ProjectileBehaviour::Digging => crate::weapons::walking::dig(ctx, id, &mut p)?,
        ProjectileBehaviour::Collecting => {
            crate::weapons::walking::collect_crates_with_roaming_weapon(ctx, id, &mut p)?
        }
        _ => {}
    }
    if p.launch.team > 0
        && p.shot().remote_trigger_mode() != 0
        && ctx
            .state
            .teams
            .roster
            .get(usize::try_from(p.launch.team - 1).unwrap())
            .is_some_and(|team| team.worm_in_control == 0)
    {
        p.fuse_remaining_ms = p.fuse_remaining_ms.min(3000);
        p.active_shot.cancel_trigger();
    }
    if p.entity.object_state_code != 0 {
        ctx.state.delay_turn_resolution(12);
        save(ctx, id, p.clone());
        return detonate(ctx, id, p, x, y);
    }
    emit_trail(ctx, id, &mut p, x, y);
    if p.entity.legacy_water_effects_flag
        && !p.previous_legacy_water_effects_flag
        && vertical_velocity_raw.wrapping_abs() > 65536
    {
        emit_object_sound(ctx, id, 57, x, y);
    }
    p.previous_legacy_water_effects_flag = p.entity.legacy_water_effects_flag;
    effect(
        ctx,
        id,
        EffectEvent::AudioVoiceSlot {
            field: 1,
            action: SoundSlotAction::Release,
        },
    );
    if p.burrow_clearance_frames_left != 0 {
        start_sound(ctx, id, 2, p.shot().digging_sound(), &p.entity);
    } else {
        halt_sound_playback(ctx, id, 2, true);
    }
    if p.entity.submerged && !p.submersion_cleanup_applied {
        p.active_shot.disable_remote();
        p.entity.collision_layer_mask = WATER_COLLISION_MASK;
        halt_sound_playback(ctx, id, 1, false);
        p.submersion_cleanup_applied = true;
    }
    ctx.state.delay_turn_resolution(12);
    ctx.state
        .track_weapon_camera_target(x, y, p.entity.submerged);
    p.roll_phase =
        (p.roll_phase + 3276 + (p.entity.velocity_x.raw().unsigned_abs() / 100).cast_signed())
            & 0xffff;
    p.newly_launched = false;

    save(ctx, id, p);
    Ok(())
}
fn advance_fuse(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    p: &mut Projectile,
    x: Fix16,
    y: Fix16,
) -> Result<(), StepError> {
    if !p.entity.submerged {
        if p.fuse_remaining_ms != 0 {
            p.fuse_remaining_ms = p.fuse_remaining_ms.wrapping_sub(20).max(0);
            if p.fuse_remaining_ms == 0 {
                halt_sound_playback(ctx, id, 1, false);
            }
            if p.fuse_remaining_ms < 800
                && p.launch_definition.warn_worms_to_run != 0
                && p.launch.fragment_index == 0
            {
                play_fuse_warning_speech(ctx, p);
                p.launch_definition.warn_worms_to_run = 0;
            }
        } else if p.post_fuse_delay_remaining_ms != 0 {
            if p.shot().delay_requires_rest() == 0 || !p.entity.active_physics_object() {
                p.post_fuse_delay_remaining_ms =
                    p.post_fuse_delay_remaining_ms.wrapping_sub(20).max(0);
                if !p.post_fuse_sound_handled && p.shot().post_fuse_sound() != 0 {
                    ctx.emit(GameEvent::Audio(crate::AudioCue::effect(
                        p.shot().post_fuse_sound() & 65535,
                        4,
                        crate::SoundOrigin::Object(id, x, y),
                    )))
                }
                p.post_fuse_sound_handled = true;
            }
        } else if p.shot().behaviour() == ProjectileBehaviour::Walking
            && p.shot().flight_sprite() != 0
            && p.roaming_flight_stage == 1
        {
            crate::weapons::walking::land(ctx, id, p)?;
        } else {
            p.entity.object_state_code = 1;
        }
    }

    Ok(())
}
fn emit_trail(ctx: &mut GameCtx<'_>, id: TaskId, p: &mut Projectile, x: Fix16, y: Fix16) {
    let use_bubble_trail = p.entity.submerged
        || p.entity.legacy_water_effects_flag
        || y.floor_pixels() >= ctx.state.water_surface_y_px;
    let trail = p.shot().trail_settings(p.homing_guidance_active);
    let rate = if use_bubble_trail {
        trail.bubble_rate
    } else {
        trail.air_rate
    };
    p.trail_emission_accumulator = p
        .trail_emission_accumulator
        .wrapping_add((rate << 16) / if use_bubble_trail { 200 } else { 25 });
    while p.trail_emission_accumulator >= 65536 {
        effect(
            ctx,
            id,
            EffectEvent::Trail {
                x,
                y,
                bubble: use_bubble_trail,
                sprite: trail.sprite,
                scale: trail.scale,
                water_surface_y: ctx.state.water_surface_y_px,
                effects_rng: ctx.state.random.rng_streams.effects.state(),
            },
        );
        p.trail_emission_accumulator -= 65536;
        ctx.effects_random();
        if !use_bubble_trail {
            ctx.effects_random();
        }
    }
}
