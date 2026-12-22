// SPDX-License-Identifier: 0BSD
use crate::{GameCtx, GameEvent, StepError, tasks::TaskId};
use ow_math::{Angle, cosine, normalize, sine};
use ow_types::Fix16;

pub(crate) fn emit_terrain_chips(
    ctx: &mut GameCtx<'_>,
    source: TaskId,
    x: Fix16,
    y: Fix16,
    direction: i32,
    spread: i32,
    sample_distance_px: i32,
) {
    let mut across: i32 = 0;
    for _ in 0..6 {
        let angle =
            Angle::from_wrapping_units(direction.wrapping_add(across / 5).wrapping_sub(spread / 2));
        let pixel_pos_x = x
            .raw()
            .wrapping_add(sample_distance_px.wrapping_mul(sine(angle).raw()))
            >> 16;
        let pixel_pos_y = y
            .raw()
            .wrapping_sub(sample_distance_px.wrapping_mul(cosine(angle).raw()))
            >> 16;
        let land = &ctx.state.landscape;
        if land.solid(pixel_pos_x, pixel_pos_y)
            && land.solid_in_legacy_initial_mask(pixel_pos_x, pixel_pos_y)
        {
            let velocity_x_random_draw = ctx.game_random();
            let velocity_y_random_draw = ctx.game_random();
            ctx.emit(GameEvent::TerrainChipEjected {
                source,
                x,
                y,
                direction,
                velocity_x_random_draw,
                velocity_y_random_draw,
                pixel_pos_x,
                pixel_pos_y,
            });
        }
        across = across.wrapping_add(spread);
    }
}

pub(crate) fn emit_loose_particles(
    ctx: &mut GameCtx<'_>,
    source: TaskId,
    hit: i32,
    x: Fix16,
    y: Fix16,
    source_pos_x: Fix16,
    source_pos_y: Fix16,
) -> Result<(), StepError> {
    emit_impact_particles(
        ctx,
        source,
        hit,
        (x, y),
        (source_pos_x, source_pos_y),
        ctx.state
            .round_initialization
            .rules
            .version
            .jitter_impact_particles(),
    );
    Ok(())
}

fn emit_impact_particles(
    ctx: &mut GameCtx<'_>,
    source: TaskId,
    hit: i32,
    (x, y): (Fix16, Fix16),
    (source_pos_x, source_pos_y): (Fix16, Fix16),
    jitter: bool,
) {
    if hit <= 2 {
        return;
    }
    let mut dx = x - source_pos_x;
    let mut dy = y - source_pos_y;
    if normalize(
        &mut dx,
        &mut dy,
        ctx.state.round_initialization.rules.version.logic,
    )
    .unwrap_or(Fix16::ZERO)
        == Fix16::ZERO
    {
        return;
    }
    let spread = if jitter {
        hit.wrapping_mul(i32::from(
            ctx.state.round_initialization.rules.extended.blood_level,
        )) / 500
    } else {
        hit / 20
    };
    ctx.emit(GameEvent::EffectParticlesEmitted {
        source,
        x,
        y,
        dx,
        dy,
        hit,
        spread,
        jitter,
        blood_enabled: ctx.state.random.blood_enabled != 0,
        gravity: ctx.state.gravity,
        match_logic_rng: ctx.state.random.rng_streams.game.state(),
        frame: ctx.state.frame,
    });
    for _ in -spread..=spread {
        for _ in 0..if jitter { 5 } else { 3 } {
            ctx.game_random();
        }
    }
}
