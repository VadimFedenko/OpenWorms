use super::*;
use crate::weapons::{ProjectileLaunchParameters, projectile::PROJECTILE_BUDGET_COST};

fn advance_phase(phase: &mut i32, seconds: i32) -> Result {
    let step = 65536i32
        .checked_div(seconds.wrapping_mul(50))
        .ok_or(StepError::Fatal("invalid event duration"))?;
    *phase = phase.wrapping_add(step);
    if *phase >= 65536 {
        *phase = -1
    }
    Ok(())
}
fn water(ctx: &mut GameCtx<'_>) -> Result {
    let t = &ctx.state.turn;
    if t.water_rise_phase_fixed_or_inactive < 0 {
        return Ok(());
    }
    let target = (t.water_rise_start_y_fixed
        + Fix16::from_raw(t.water_rise_phase_fixed_or_inactive)
            * (t.water_rise_target_y_fixed - t.water_rise_start_y_fixed))
        .floor_pixels();
    while ctx.state.water_surface_y_px > target {
        ctx.state.water_surface_y_px -= 1;
        ctx.state.landscape.flood_row(ctx.state.water_surface_y_px);
    }
    let s = &mut *ctx.state;
    let floor = Fix16::from_pixels(s.water_surface_y_px + 160)
        .max(s.bounds.top + Fix16::from_pixels(768))
        .floor_pixels()
        + 40;
    s.bounds.bottom_despawn_y = if s.round_initialization.rules.version.logic.0 >= 287 {
        floor.min(32767)
    } else {
        floor
    };
    advance_phase(
        &mut s.turn.water_rise_phase_fixed_or_inactive,
        s.turn.water_rise_duration_seconds,
    )?;
    s.delay_turn_resolution(12);
    Ok(())
}
fn strength(current: i32, phase: &mut i32, seconds: i32) -> Result<(i32, i32)> {
    let target = if *phase < 0 {
        0
    } else {
        let n = 2 * (*phase).min(65536 - *phase) + 13107;
        advance_phase(phase, seconds)?;
        n
    };
    let mut value = current;
    if value < target {
        value += 3276
    }
    if value > target {
        value -= 3276
    }
    Ok((value.clamp(0, 65536), target))
}
fn rain(ctx: &mut GameCtx<'_>, id: TaskId) -> Result {
    let t = &mut ctx.state.turn;
    if t.remaining_rain_projectiles == 0 {
        return Ok(());
    }
    t.time_until_next_rain_projectile_ms = t.time_until_next_rain_projectile_ms.wrapping_sub(20);
    if t.time_until_next_rain_projectile_ms > 0 {
        return Ok(());
    }
    let wait = (ctx.game_random() & 65535).cast_signed() % 100;
    let t = &mut ctx.state.turn;
    t.time_until_next_rain_projectile_ms = t
        .time_until_next_rain_projectile_ms
        .wrapping_add(t.weapon_rain_interval_ms)
        .wrapping_add(wait);
    if ctx
        .state
        .transient
        .projectile_budget_used
        .wrapping_add(PROJECTILE_BUDGET_COST)
        > 700
    {
        if ctx.logic() < 60 {
            ctx.state.random.round_end_result_code = 6
        }
        return Ok(());
    }
    let width = i32::from(ctx.state.landscape.collision_mask.width());
    let height = i32::from(ctx.state.landscape.collision_mask.height());
    let start = (ctx.game_random() & 65535)
        .cast_signed()
        .checked_rem(width)
        .ok_or(StepError::Fatal("rain on empty landscape"))?;
    let lean = (ctx.game_random() & 65535).cast_signed() % 401 - 200;
    let h = ctx.state.bounds.weapon_rain_spawn_height_above_map_px;
    let launch = ProjectileLaunchParameters {
        team: if ctx.logic() >= 101 {
            ctx.state.turn.weapon_rain_owner_team
        } else {
            0
        },
        target_pos_x: Fix16::from_raw(Fix16::from_pixels(width).raw() / 2),
        target_pos_y: Fix16::from_raw(Fix16::from_pixels(height).raw() / 2),
        x: Fix16::from_pixels(start - h.wrapping_mul(lean) / 100),
        y: Fix16::from_pixels(-h),
        velocity_x: Fix16::from_raw(lean * 0xa0000 / 100),
        velocity_y: Fix16::from_pixels(20),
        ..Default::default()
    };
    if ctx.game_random().cast_signed() >= 0 {
        ctx.emit(GameEvent::Sound {
            source: id,
            id: 44,
            x: launch.x.raw(),
            y: launch.y.raw(),
        })
    }
    crate::objects::rain_shot(ctx, ctx.state.turn.weapon_rain_weapon_id, launch)?;
    ctx.state.turn.remaining_rain_projectiles -= 1;
    Ok(())
}
pub(super) fn update_frame_effects_and_standings(ctx: &mut GameCtx<'_>, id: TaskId) -> Result {
    team_standings::tick(ctx, id);
    water(ctx)?;
    rain(ctx, id)?;
    let s = &mut *ctx.state;
    if s.turn.earthquake_phase_fixed_or_inactive >= 0
        || s.turn.screen_flash_phase_fixed_or_inactive >= 0
    {
        s.delay_turn_resolution(12)
    }
    let t = &mut s.turn;
    let (value, target) = strength(
        t.earthquake_strength.raw(),
        &mut t.earthquake_phase_fixed_or_inactive,
        t.earthquake_duration_seconds,
    )?;
    t.earthquake_strength = Fix16::from_raw(value);
    t.earthquake_target_strength = Fix16::from_raw(target);
    s.random.earthquake_impulse_amplitude = value * 8;
    s.transient.lines.tick(&mut t.long_status_message_active);
    let flags = usize::try_from(t.active_team_number.saturating_sub(1))
        .ok()
        .filter(|_| t.active_team_number > 0)
        .and_then(|i| s.teams.roster.get(i))
        .map_or(0, |t| t.active_utility_flags);
    let ui = &mut s.transient;
    if flags != 0 {
        ui.previous_utilities = flags;
    }
    let change = if flags == 0 { -4096 } else { 4096 };
    ui.utility_slide = (ui.utility_slide + change).clamp(0, 65536);
    (t.screen_flash_intensity, t.flash_target_value) = strength(
        t.screen_flash_intensity,
        &mut t.screen_flash_phase_fixed_or_inactive,
        t.flash_duration_seconds,
    )?;
    for (field, volume) in [
        (1, t.earthquake_strength),
        (3, Fix16::from_raw(t.screen_flash_intensity)),
    ] {
        for offset in 0..2u8 {
            ctx.events.emit(GameEvent::Audio(crate::AudioCue {
                volume,
                slot: Some((id, field + offset)),
                action: crate::AudioAction::Hold,
                looping: true,
                ..crate::AudioCue::effect(4 + i32::from(offset), 10, crate::SoundOrigin::Screen)
            }));
        }
    }
    Ok(())
}
