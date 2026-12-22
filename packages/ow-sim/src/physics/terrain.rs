// SPDX-License-Identifier: 0BSD

use super::{
    BlastParameters, emit_explosion_rings, handle_physics_object_message, scatter_embers,
    visible_masks_overlap,
};
use crate::state::RoundSimulationState;
use crate::tasks::{TaskData, TaskId, TaskTree};
use crate::{GameCtx, GameEvent, GameMessageCode, Message, StepError};
use ow_types::Fix16;

pub(crate) fn erase_terrain_shape(
    ctx: &mut GameCtx<'_>,
    kind: usize,
    x: i32,
    y: i32,
) -> Result<(), StepError> {
    let shape = ctx
        .state
        .round_game_resources
        .terrain_eraser_shapes
        .get(kind)
        .and_then(Option::as_ref)
        .ok_or(StepError::Fatal("requested landscape cut is missing"))?;
    let [left, top] = [
        x.wrapping_sub(shape.hotspot_x),
        y.wrapping_sub(shape.hotspot_y),
    ];
    ctx.state.landscape.cut(&shape.mask, left, top);
    Ok(())
}

pub(crate) fn eraser_intersects_land(
    state: &RoundSimulationState,
    kind: usize,
    x: i32,
    y: i32,
) -> Result<bool, StepError> {
    let shape = state
        .round_game_resources
        .terrain_eraser_shapes
        .get(kind)
        .and_then(Option::as_ref)
        .ok_or(StepError::Fatal("requested landscape cut is missing"))?;
    let left = x.wrapping_sub(shape.hotspot_x);
    let top = y.wrapping_sub(shape.hotspot_y);
    for row in 0..i32::from(shape.mask.height()) {
        for col in 0..i32::from(shape.mask.width()) {
            if shape.mask.get(col, row)
                && state
                    .landscape
                    .collision_mask
                    .get(left.wrapping_add(col), top.wrapping_add(row))
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

pub(crate) fn erase_blast_crater(ctx: &mut GameCtx<'_>, radius: i32, x: i32, y: i32) {
    let logic = ctx.logic();
    let legacy_build_165_compatibility = ctx
        .state
        .round_initialization
        .rules
        .version
        .legacy_build_165_compatibility;
    ctx.state
        .landscape
        .cut_terrain(radius, x, y, logic, legacy_build_165_compatibility);
}

pub(crate) fn land_arrow(
    ctx: &mut GameCtx<'_>,
    index: usize,
    x: i32,
    y: i32,
) -> Result<(), StepError> {
    let shape = ctx
        .state
        .round_game_resources
        .longbow_arrow_terrain_masks
        .get(index)
        .ok_or(StepError::Fatal("requested arrow image is missing"))?;
    ctx.state.landscape.stamp_object(
        crate::state::TerrainStampKind::Arrow(
            u8::try_from(index).expect("arrow mask index fits in u8"),
        ),
        shape,
        x,
        y,
    );
    Ok(())
}

pub(crate) fn deploy_girder(
    ctx: &mut GameCtx<'_>,
    handle: i32,
    x: i32,
    y: i32,
) -> Result<(), StepError> {
    let index = usize::try_from(handle).map_err(|_| StepError::Fatal("invalid girder handle"))?;
    let shape = ctx
        .state
        .round_game_resources
        .placement_cursor_masks
        .get(index)
        .ok_or(StepError::Fatal("requested target image is missing"))?;
    ctx.state.landscape.stamp_object(
        crate::state::TerrainStampKind::Girder(
            u8::try_from(index).expect("girder mask index fits in u8"),
        ),
        shape,
        x,
        y,
    );
    Ok(())
}

pub fn girder_placement_valid(
    state: &RoundSimulationState,
    tasks: &TaskTree,
    worm: TaskId,
    handle: i32,
    x: i32,
    y: i32,
) -> Result<bool, StepError> {
    let index = usize::try_from(handle).map_err(|_| StepError::Fatal("invalid girder handle"))?;
    let girder = state
        .round_game_resources
        .placement_cursor_masks
        .get(index)
        .ok_or(StepError::Fatal("requested target image is missing"))?;
    let rules = state.round_initialization.rules.version;
    let width = i32::from(girder.width());
    let height = i32::from(girder.height());
    let left = x.wrapping_sub(width / 2);
    let top = y.wrapping_sub(height / 2);
    let bottom = top.wrapping_add(height);
    if left < 0
        || top < 0
        || left.wrapping_add(width) > i32::from(state.landscape.collision_mask.width())
        || bottom > i32::from(state.landscape.collision_mask.height())
        || (rules.require_dry_girder_placement() && bottom > state.water_surface_y_px)
    {
        return Ok(false);
    }
    let reach = i32::from(
        state
            .round_initialization
            .rules
            .base
            .girder_placement_radius,
    );
    if reach != 0 {
        let Some(entity) = tasks.get(worm).and_then(TaskData::physics_body) else {
            return Ok(false);
        };
        let [source_pos_x, source_pos_y] = if rules.girder_radius_from_centre() {
            [x, y]
        } else {
            [left, top]
        };
        let distance = source_pos_x
            .wrapping_sub(entity.x.floor_pixels())
            .wrapping_abs()
            .wrapping_add(
                source_pos_y
                    .wrapping_sub(entity.y.floor_pixels())
                    .wrapping_abs(),
            );
        if distance > reach {
            return Ok(false);
        }
    }
    for layer in (0..32).filter(|&layer| layer != 13 || !rules.ignore_layer_13_for_girders()) {
        for id in tasks.physics_layer(layer) {
            let Some(entity) = tasks
                .get(id)
                .and_then(TaskData::physics_body)
                .filter(|e| e.physics_enabled)
            else {
                continue;
            };
            let (mask, [hotspot_x, hotspot_y]) = if entity.collision_shape_id == 1 {
                (state.landscape.collision_mask.as_ref(), [0; 2])
            } else {
                let Some(shape) = usize::try_from(entity.collision_shape_id)
                    .ok()
                    .and_then(|index| state.round_game_resources.collision_shapes.get(index))
                    .and_then(Option::as_ref)
                else {
                    continue;
                };
                (&shape.mask, [shape.hotspot_x, shape.hotspot_y])
            };
            let at = [
                left - entity.x.floor_pixels() + hotspot_x,
                top - entity.y.floor_pixels() + hotspot_y,
            ];
            if visible_masks_overlap(mask, girder, at) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

pub(crate) fn smooth_wind_change(wind: i32, target: i32) -> i32 {
    if target.wrapping_sub(wind).wrapping_abs() < 327 {
        target
    } else if wind < target {
        wind.wrapping_add(327)
    } else {
        wind.wrapping_sub(327)
    }
}

pub(crate) fn landscape_handler(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    message: &mut Message,
) -> Result<(), StepError> {
    match message.kind {
        GameMessageCode::UPDATE_WIND_STRENGTH => {
            if let Some(TaskData::Object(crate::objects::Object::Landscape(land))) =
                ctx.tasks.get_mut(id)
            {
                land.visual_wind_target = crate::messages::WindChange::read(message).strength;
            }
            Ok(())
        }
        GameMessageCode::SIMULATION_FRAME_END => {
            handle_physics_object_message(ctx, id, message)?;
            if let Some(TaskData::Object(crate::objects::Object::Landscape(land))) =
                ctx.tasks.get_mut(id)
            {
                // The gauge scrolls one texture cycle per second at rest.
                // Integrate the speed visible during the completed tick.
                const BASE_SCROLL: u32 = (1 << 16) / 50;
                let drift = land.visual_wind_smoothed.unsigned_abs() / 3;
                let phase = &mut ctx.state.transient.wind_travel;
                *phase = phase.wrapping_add(BASE_SCROLL + drift);
                land.visual_wind_smoothed =
                    smooth_wind_change(land.visual_wind_smoothed, land.visual_wind_target);
            }
            Ok(())
        }
        GameMessageCode::APPLY_EXPLOSION | GameMessageCode::GUN_IMPACT_TERRAIN_EFFECT => {
            let blast = BlastParameters::from_message(message);
            let damage_multiplier = ctx.state.turn_control.damage_multiplier.cast_signed();
            let radius = blast.strength.wrapping_mul(damage_multiplier);
            ctx.emit(GameEvent::BlastVisualEffects {
                source: id,
                blast,
                cause: message.kind,
                effects_rng: ctx.state.random.rng_streams.effects.state(),
                blast_crater_radius: radius,
            });
            let sample = match blast.kind {
                1 => {
                    let draw = ctx.effects_random().to_le_bytes()[0] % 3;
                    Some(69 + i32::from(draw))
                }
                3..=5 => (ctx.effects_random() & 15 == 0).then_some(83),
                _ => None,
            };
            if let Some(sample) = sample {
                ctx.emit(GameEvent::Sound {
                    source: id,
                    id: sample,
                    x: blast.x.raw(),
                    y: blast.y.raw(),
                });
            }
            erase_blast_crater(ctx, radius, blast.x.floor_pixels(), blast.y.floor_pixels());
            let scale = Fix16::from_pixels(blast.strength).raw() / 8 + 2;
            scatter_embers(ctx, id, blast.x, blast.y, blast.strength / 6, scale);
            emit_explosion_rings(ctx, id, blast)?;
            Ok(())
        }
        GameMessageCode::DRAW_SCENE | GameMessageCode::UPDATE_PRESENTATION => Ok(()),
        _ => handle_physics_object_message(ctx, id, message),
    }
}
