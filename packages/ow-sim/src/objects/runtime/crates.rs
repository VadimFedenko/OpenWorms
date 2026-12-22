// SPDX-License-Identifier: 0BSD
use super::*;
use crate::objects::weighted_choices::pick_weighted;

pub(in crate::objects) fn frame_crate(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    mut krate: alloc::boxed::Box<SupplyCrate>,
) -> Result<(), StepError> {
    let (x, y) = (krate.entity.x, krate.entity.y);
    let active = krate.entity.active_physics_object();
    if active {
        ctx.state.handles.touch(krate.handle);
        ctx.state.record_camera_target(x, y, 12);
        ctx.state.delay_turn_resolution(12);
    }

    if krate.entity.submerged && krate.entity.object_state_code != 102 {
        krate.replace_runtime_state(102);
    }
    if krate.entity.object_state_code == 103 {
        krate.crate_destruction_started = true;
        let (handle, team) = (krate.handle, krate.destroyed_by_team);
        store(ctx, id, Object::SupplyCrate(krate.clone()));
        physics::trigger_explosion(
            ctx,
            id,
            x,
            y.wrapping_add(Fix16::from_pixels(16)),
            100,
            50,
            0,
            team,
        )?;
        super::super::fire::throw_corners(ctx, x, y, 3000, 5, team)?;
        ctx.emit(GameEvent::Audio(crate::AudioCue::effect(
            59,
            2,
            crate::SoundOrigin::Object(id, x, y),
        )));
        reveal_crate(ctx, &mut krate)?;
        super::super::supply_crate::spawn_sheep_from_crate(ctx, id, &krate)?;
        super::super::supply_crate::despawn_supply_crate(ctx, id, handle);
        return Ok(());
    }
    if y.floor_pixels() >= ctx.state.bounds.bottom_despawn_y {
        super::super::supply_crate::despawn_supply_crate(ctx, id, krate.handle);
        return Ok(());
    }
    let clearance_height = match krate.entity.object_state_code {
        100 => {
            krate.parachute_deployment_progress_fixed =
                krate.parachute_deployment_progress_fixed.wrapping_add(1310);
            (krate.parachute_deployment_progress_fixed >= 65536).then_some(180)
        }
        101 => Some(100),
        102 => {
            bubble(
                ctx,
                id,
                &mut krate.water_bubble_emission_accumulator,
                [x, y, Fix16::ZERO],
                WaterBubbleSizeSampling::LowBitsFourSizes,
            );
            None
        }
        _ => None,
    };
    if let Some(height) = clearance_height {
        let blocked = (0..height).step_by(16).any(|below| {
            physics::query_collision_position(
                ctx.state,
                ctx.tasks,
                id,
                x,
                y.wrapping_add(Fix16::from_pixels(below)),
            )
            .is_some()
        });
        if blocked {
            krate.replace_runtime_state(104);
        } else if height == 180 {
            krate.replace_runtime_state(101);
        }
    }
    if ctx
        .state
        .teams
        .roster
        .iter()
        .any(|team| team.active_utility_flags & crate::state::Team::UTILITY_CRATE_SPY != 0)
    {
        reveal_crate(ctx, &mut krate)?;
    }
    store(ctx, id, Object::SupplyCrate(krate));
    Ok(())
}

pub(in crate::objects) fn reveal_crate(
    ctx: &mut GameCtx<'_>,
    krate: &mut SupplyCrate,
) -> Result<(), StepError> {
    let weapon = match krate.contents.undetermined_reward_mode {
        1 => {
            let roll = ctx.game_random() >> 8;
            krate
                .contents
                .weighted_candidates()
                .and_then(|entries| pick_weighted(entries, roll))
                .ok_or(StepError::Fatal("invalid weighted crate reward"))?
        }
        2 => loop {
            let roll = ctx.game_random() >> 8;
            let number = ctx
                .state
                .random
                .choose_from_shuffle_bag(2, u16::try_from(roll & 65535).unwrap())
                .ok_or(StepError::Fatal("empty crate reveal bag"))?
                .cast_signed();
            let kind = if (62..=70).contains(&number) {
                super::super::CrateKind::Utility
            } else {
                super::super::CrateKind::Weapon
            };
            if kind == krate.contents.kind {
                break number;
            }
        },
        _ => return Ok(()),
    };
    krate
        .contents
        .set_fixed_weapon(WeaponCode(weapon), &ctx.state.weapons);
    krate.contents.undetermined_reward_mode = 0;
    Ok(())
}
