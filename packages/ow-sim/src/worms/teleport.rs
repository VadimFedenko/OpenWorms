// SPDX-License-Identifier: 0BSD
use super::{Worm, WormState, queue, runtime};
use crate::{GameCtx, StepError, physics, tasks::TaskId};
use ow_types::Fix16;

fn collision_queries(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    x: i32,
    y: i32,
    collision_probe_layers: u32,
) -> bool {
    let Some(entity) = ctx.tasks.physics_body_mut(id) else {
        return false;
    };
    let saved_collision_layer_mask =
        core::mem::replace(&mut entity.collision_layer_mask, collision_probe_layers);
    let from = (entity.x, entity.y);
    let (x, y) = (Fix16::from_pixels(x), Fix16::from_pixels(y));
    let clear = if ctx.logic() >= 364 {
        physics::query_collision_position(ctx.state, ctx.tasks, id, x, y).is_none()
    } else {
        let moved = physics::relocate_to(ctx.state, ctx.tasks, id, x, y);
        if let Some(entity) = ctx.tasks.physics_body_mut(id) {
            entity.collision_layer_mask = 2;
            physics::relocate_to(ctx.state, ctx.tasks, id, from.0, from.1);
        }
        moved
    };
    if let Some(entity) = ctx.tasks.physics_body_mut(id) {
        entity.collision_layer_mask = saved_collision_layer_mask;
    }
    clear
}

include!("teleport_offsets.in");

fn ordered_offsets() -> impl Iterator<Item = (i32, i32)> {
    OFFSETS.iter().map(|&(x, y)| (i32::from(x), i32::from(y)))
}

pub(super) fn empty_space_clearance(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    x: i32,
    y: i32,
    layers: u32,
) -> Option<(i32, i32)> {
    let logic = ctx.logic();
    let border = ctx.state.has_cavern_ceiling_or_indestructible_border;
    if logic < 2 {
        if logic >= -1 && y >= 896 {
            return None;
        }
        if collision_queries(ctx, id, x, y, layers) {
            return (!border || y >= 8).then_some((x, y));
        }
        for row in (1..32).map(|distance| y - distance) {
            if border && row < 8 {
                break;
            }
            if collision_queries(ctx, id, x, row, layers) {
                return Some((x, row));
            }
        }
        for row in (1..32).map(|distance| y + distance) {
            if collision_queries(ctx, id, x, row, layers) {
                return Some((x, row));
            }
        }
        return None;
    }
    if y >= ctx.state.bounds.bottom_despawn_y {
        return None;
    }
    let count = if logic >= 31 { 1 } else { LEGACY_PREFIX };
    for (dx, dy) in ordered_offsets().take(count) {
        let (x, y) = (x + dx, y + dy);
        if border && y < 8 {
            if logic < 26 {
                return None;
            }
            continue;
        }
        if ctx.state.round_initialization.map_indestructible_border
            && logic < 53
            && ((logic >= 26
                && (x < 8 || x >= i32::from(ctx.state.landscape.collision_mask.width()) - 8))
                || (logic >= 31 && y >= ctx.state.water_surface_y_px - 8))
        {
            continue;
        }
        if collision_queries(ctx, id, x, y, layers) {
            return Some((x, y));
        }
    }
    None
}

pub(super) fn pick_target(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
) -> Result<bool, StepError> {
    runtime::commit(ctx, id, worm.clone())?;
    let found = empty_space_clearance(
        ctx,
        id,
        worm.body.target_pos_x >> 16,
        worm.body.target_pos_y >> 16,
        worm.body.collision_probe_layers.cast_unsigned(),
    );
    *worm = runtime::take_view(ctx, id)?;
    if let Some((x, y)) = found {
        worm.body.target_pos_x = x << 16;
        worm.body.target_pos_y = y << 16;
    }
    Ok(found.is_some())
}

fn move_target(ctx: &mut GameCtx<'_>, id: TaskId, worm: &mut Worm) -> Result<(), StepError> {
    let saved_collision_layer_mask = worm.entity.collision_layer_mask;
    worm.entity.collision_layer_mask = worm.body.collision_probe_layers.cast_unsigned();
    let x = Fix16::from_raw(worm.body.target_pos_x);
    let y = Fix16::from_raw(worm.body.target_pos_y);
    crate::worms::runtime::with_committed(ctx, id, worm, |ctx| {
        physics::relocate_to(ctx.state, ctx.tasks, id, x, y);
        Ok(())
    })?;
    worm.entity.collision_layer_mask = saved_collision_layer_mask;
    Ok(())
}

pub(super) fn start(ctx: &mut GameCtx<'_>, id: TaskId, worm: &mut Worm) -> Result<(), StepError> {
    if worm.body.pending_manual_placement != 0 {
        worm.play_worm_effect(ctx, id, 54);
        move_target(ctx, id, worm)?;
        worm.replace_runtime_state(
            if ctx.logic() >= 455 {
                WormState::PlacedAwaitingTurn
            } else {
                WormState::Idle
            },
            ctx,
            id,
        )?;
        worm.entity.motion_lock = 0;
        worm.body.pending_manual_placement = 0;
        worm.body.sampled_terrain_slope_fixed = 0;
        worm.body.terrain_slope_sample_pending = 0;
        worm.body.facing_relative_slope_class = 0;
    } else {
        worm.replace_runtime_state(WormState::Teleporting, ctx, id)?;
        let record = runtime::record_mut(ctx.state, worm);
        record.legacy_weighted_teleport_and_terrain_tool_uses = record
            .legacy_weighted_teleport_and_terrain_tool_uses
            .wrapping_add(1);
        worm.animation.reset();
        queue(worm, ctx, 424)?;
        worm.body.teleport_animation_progress = 0;
    }
    crate::worms::runtime::synchronize(ctx, id, worm)?;
    runtime::record_worm_camera_target(ctx, worm);
    Ok(())
}

pub(super) fn tick(ctx: &mut GameCtx<'_>, id: TaskId, worm: &mut Worm) -> Result<(), StepError> {
    let progress = worm.body.teleport_animation_progress.wrapping_add(0x28f);
    if worm.body.teleport_animation_progress <= 0x8000 && progress > 0x8000 {
        move_target(ctx, id, worm)?;
        worm.body.sampled_terrain_slope_fixed = 0;
        worm.body.facing_relative_slope_class = 0;
        worm.body.terrain_slope_sample_pending = i32::from(ctx.logic() >= 95);
        runtime::record_worm_camera_target(ctx, worm);
    }
    worm.body.teleport_animation_progress = progress;
    if progress >= 65536 {
        worm.replace_runtime_state(WormState::Idle, ctx, id)?;
    }
    Ok(())
}

pub(super) fn check_teleport_target(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    msg: &mut crate::Message,
) -> Result<(), StepError> {
    let poll = crate::messages::TeleportTargetPoll::read(msg);
    let crate::messages::TargetPoint { x, y } = poll.point;
    runtime::commit(ctx, id, worm.clone())?;
    let result = if poll.search_mode >= 2 {
        let layers = worm.body.collision_probe_layers.cast_unsigned();
        let bounds = PlacementBounds::new(ctx.state);
        bounds.nearest(x, y, |cx, cy| collision_queries(ctx, id, cx, cy, layers))
    } else {
        empty_space_clearance(
            ctx,
            id,
            x,
            y,
            worm.body.collision_probe_layers.cast_unsigned(),
        )
    };
    *worm = runtime::take_view(ctx, id)?;
    crate::messages::TeleportTargetPoll::reply(msg, result);
    Ok(())
}

struct PlacementBounds {
    top: i32,
    sides: Option<(i32, i32)>,
    despawn: i32,
}

impl PlacementBounds {
    fn new(state: &crate::RoundSimulationState) -> Self {
        Self {
            top: if state.has_cavern_ceiling_or_indestructible_border {
                8
            } else {
                i32::MIN
            },
            sides: state
                .round_initialization
                .map_indestructible_border
                .then(|| {
                    (
                        i32::from(state.landscape.collision_mask.width()) - 8,
                        state.water_surface_y_px - 8,
                    )
                }),
            despawn: state.bounds.bottom_despawn_y,
        }
    }

    fn nearest(
        &self,
        x: i32,
        y: i32,
        mut clear: impl FnMut(i32, i32) -> bool,
    ) -> Option<(i32, i32)> {
        if y >= self.despawn {
            return None;
        }
        let mut best = i32::MAX;
        let mut nearest = None;
        // The existing table is ordered by Manhattan distance, including
        // tie order. Only the original click is exempt from the air penalty.
        for (dx, dy) in ordered_offsets().take(LEGACY_PREFIX) {
            let distance = dx.abs() + dy.abs();
            if distance >= best {
                break;
            }
            let (cx, cy) = (x + dx, y + dy);
            if cy < self.top
                || self
                    .sides
                    .is_some_and(|(right, bottom)| !(8..right).contains(&cx) || cy >= bottom)
                || !clear(cx, cy)
            {
                continue;
            }
            let score = distance
                + if distance != 0 && clear(cx, cy + 1) {
                    4
                } else {
                    0
                };
            if score < best {
                nearest = Some((cx, cy));
                best = score;
            }
        }
        nearest
    }
}

impl crate::RoundWorld {
    /// Resolve a local Teleport click before it becomes a recorded target.
    /// Never relocate the worm or update the simulation's contact cache.
    pub fn teleport_spot(
        &self,
        target: ow_types::WormAddress,
        x: i16,
        y: i16,
    ) -> Option<(i16, i16)> {
        let key = u8::try_from(target.team.0.checked_mul(16)?.checked_add(target.worm.0)?).ok()?;
        let id = self.tasks.registered(2, key)?;
        let crate::tasks::TaskData::Worm(worm) = self.tasks.get(id)? else {
            return None;
        };
        let mut probe = worm.entity.clone();
        probe.collision_layer_mask = worm.body.collision_probe_layers.cast_unsigned();
        let (cx, cy) =
            PlacementBounds::new(&self.state).nearest(i32::from(x), i32::from(y), |px, py| {
                physics::query_body(
                    &self.state,
                    &self.tasks,
                    id,
                    &probe,
                    Fix16::from_pixels(px),
                    Fix16::from_pixels(py),
                )
                .is_none()
            })?;
        Some((i16::try_from(cx).ok()?, i16::try_from(cy).ok()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAP: PlacementBounds = PlacementBounds {
        top: 8,
        sides: Some((200, 200)),
        despawn: 256,
    };

    #[test]
    fn exact_click_wins_even_in_air_and_blocked_click_is_bounded() {
        assert_eq!(MAP.nearest(50, 50, |_, _| true), Some((50, 50)));
        assert_eq!(MAP.nearest(50, 50, |x, y| x == 66 && y == 66), None);
        assert_eq!(MAP.nearest(50, 256, |_, _| panic!()), None);
        assert_eq!(MAP.nearest(7, 7, |_, _| true), Some((8, 8)));
    }

    #[test]
    fn prefer_support_and_keep_the_first_equal_score() {
        let fit = |x, y| matches!((x, y), (50, 49) | (50, 51) | (50, 52) | (52, 50));
        assert_eq!(MAP.nearest(50, 50, fit), Some((50, 49)));
        let fit = |x, y| matches!((x, y), (51, 50..=55) | (48, 50));
        assert_eq!(MAP.nearest(50, 50, fit), Some((48, 50)));
        assert_eq!(
            MAP.nearest(50, 50, |x, y| y == 50 && (x == 49 || x == 51)),
            Some((51, 50))
        );
    }
}
