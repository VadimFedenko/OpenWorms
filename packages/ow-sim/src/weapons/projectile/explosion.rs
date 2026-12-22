// SPDX-License-Identifier: 0BSD
use super::*;

pub(super) fn roll_blast_strength(
    ctx: &mut GameCtx<'_>,
    base_strength: i32,
    reduction_percent: i32,
) -> i32 {
    let spread = base_strength.wrapping_mul(reduction_percent) / 100;
    let roll = i32::try_from(ctx.game_random() & 255).unwrap();
    (roll.wrapping_mul(spread).cast_unsigned() / 255)
        .cast_signed()
        .wrapping_sub(spread)
        .wrapping_add(base_strength)
}
pub(super) fn retire_projectile(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    p: &Projectile,
) -> Result<(), StepError> {
    ctx.state.transient.projectile_budget_used = ctx
        .state
        .transient
        .projectile_budget_used
        .wrapping_sub(PROJECTILE_BUDGET_COST);
    notify(ctx, id, GameMessageCode::PROJECTILE_REMOVED, p.launch.team)?;
    ctx.state.handles.release(p.handle);
    halt_sound_playback(ctx, id, 1, false);
    halt_sound_playback(ctx, id, 2, false);
    if p.remote_trigger_registered {
        notify(
            ctx,
            id,
            GameMessageCode::REMOTE_TRIGGER_REMOVED,
            p.launch.team,
        )?;
    }
    if p.roaming_flight_stage == 1 {
        notify(ctx, id, GameMessageCode::EXIT_FLIGHT_STATE, p.launch.team)?;
    }
    if p.roaming_flight_stage != 0 {
        notify(
            ctx,
            id,
            GameMessageCode::FLIGHT_PHASE_PROJECTILE_REMOVED,
            p.launch.team,
        )?;
    }
    ctx.despawn_subtree(id);
    Ok(())
}
pub(super) fn detonate(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    p: Box<Projectile>,
    x: Fix16,
    y: Fix16,
) -> Result<(), StepError> {
    if p.shot().sprite() == 74 {
        emit_object_sound(ctx, id, 64, p.entity.x, p.entity.y);
    }
    let size = roll_blast_strength(
        ctx,
        p.shot().base_explosion_damage(),
        p.shot().damage_variance(),
    );
    if size != 0 {
        let vertical_blast_offset_pixels = p
            .shot()
            .explosion_bias_percent()
            .wrapping_mul(p.shot().base_explosion_damage())
            / 200;
        physics::trigger_explosion(
            ctx,
            id,
            x,
            y.wrapping_add(Fix16::from_pixels(vertical_blast_offset_pixels)),
            p.shot().blast_knockback_percentage(),
            size,
            1,
            p.launch.team,
        )?;
    }
    let effect = p.launch_definition.secondary_effect;
    if let Some(fire) = effect.fire() {
        spawn_fire_spread(ctx, x, y, fire, p.launch.team)?;
        emit_object_sound(ctx, id, 59, x, y);
    } else if p.launch.fragment_index == 0
        && let Some(fragments) = effect.fragments()
    {
        let owner = ctx
            .tasks
            .projectile_listener()
            .ok_or(StepError::Fatal("projectile fragments without launcher"))?;
        let parent_detonation_deferred = p.entity.object_state_code == 2;
        let mut degrees = fragments.direction_degrees;
        let (sx, sy) = (p.impact_velocity_x.raw(), p.impact_velocity_y.raw());
        if degrees < 0 {
            degrees = if sy.wrapping_abs() <= sx.wrapping_abs() {
                if sx >= 0 { 270 } else { 90 }
            } else if sy >= 0 {
                0
            } else {
                180
            };
        }
        for fragment_index in 1..=fragments.count {
            if projectile_budget_exhausted(ctx) {
                break;
            }
            let speed = ratio_from_whole_percent(fragments.speed_percent).raw();
            let spread = speed.wrapping_mul(fragments.speed_variation_percent) / 100;
            let first = i32::try_from(ctx.game_random() & 65535).unwrap();
            let fragment_speed_raw = mul(first, spread).wrapping_sub(spread).wrapping_add(speed);
            let second = i32::try_from(ctx.game_random() & 65535).unwrap();
            let turn = fragments.spread_degrees.wrapping_mul(second - 32768) / 360;
            let angle = Angle(low_u16(((degrees << 16) / 360).wrapping_add(turn)));
            let mut launch = ProjectileLaunchParameters {
                fragment_index,
                x,
                y,
                ..p.launch
            };
            if matches!(
                p.launch_definition.cluster_projectile.behaviour(),
                ProjectileBehaviour::Walking | ProjectileBehaviour::Digging
            ) {
                launch.velocity_x = if p.entity.velocity_x == Fix16::ZERO {
                    Fix16::from_raw(if p.ground_travel_direction >= 0 {
                        0
                    } else {
                        -1
                    })
                } else {
                    p.entity.velocity_x
                };
                launch.velocity_y = p.entity.velocity_y;
            } else {
                let (s, c) = (sine(angle).raw(), cosine(angle).raw());
                launch.velocity_x = Fix16::from_raw(24i32.wrapping_mul(mul(fragment_speed_raw, s)));
                launch.velocity_y =
                    Fix16::from_raw((-24i32).wrapping_mul(mul(fragment_speed_raw, c)));
                launch.x = x.wrapping_add(Fix16::from_raw(8i32.wrapping_mul(s)));
                launch.y = y.wrapping_sub(Fix16::from_raw(20i32.wrapping_mul(c)));
            }
            spawn(
                ctx,
                owner,
                p.launch_definition,
                launch,
                parent_detonation_deferred,
            )?;
        }
        if p.legacy_remote_cluster_detonation {
            notify(
                ctx,
                id,
                GameMessageCode::PENDING_REMOTE_DETONATION,
                p.launch.team,
            )?;
        }
    }
    retire_projectile(ctx, id, &p)
}
