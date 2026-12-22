// SPDX-License-Identifier: 0BSD
use super::{
    EffectEvent, FlameSmoke, Object,
    entity::write_words,
    runtime::{effect, owner, store},
};
use crate::{
    GameCtx, GameMessageCode, Message, StepError, physics,
    sync::ByteSink,
    tasks::{TaskData, TaskId},
};
use ow_types::{EmulatedEngineVersion, Fix16};

#[derive(Clone, Copy, Debug, Default)]
pub struct FlameletLaunchParameters {
    pub x: Fix16,
    pub y: Fix16,
    pub velocity_x: Fix16,
    pub velocity_y: Fix16,
    pub spread_direction: i32,
    /// Raw launch word, at native Class24 +0x8C. Its purpose is unknown.
    pub unknown_launch_word_5: i32,
    pub damage: i32,
    pub nominal_flame_lifetime_ms: i32,
    pub spread_interval_ms: i32,
    pub remaining_spread_generations: i32,
    /// Historical Stay between turns flag in the fire explosion target block.
    pub persists_between_turns: i32,
    pub team: i32,
}
#[derive(Clone, Debug)]
pub struct Flamelet {
    /// A nested spread callback reuses the parent movement result instead of moving again.
    pub spread_callback_moved: Option<bool>,
    pub registry_eviction_pending: bool,
    pub spread_elapsed_ms_or_done: i32,
    pub flame_intensity_fixed: i32,
    pub flicker_phase: i32,
    pub intensity_decay_per_frame: i32,
    pub x: Fix16,
    pub y: Fix16,
    pub velocity_x: Fix16,
    pub velocity_y: Fix16,
    pub smoke_emission_accumulator: i32,
    pub sprite_jitter_x_fixed: i32,
    pub sprite_jitter_y_fixed: i32,
    pub scorch_accumulator: i32,
    pub damage_cooldown_ms: i32,
    pub blast_scatter_active: bool,
    pub collided_with_terrain_since_scatter: bool,
    pub damage_and_scorch_enabled: bool,
    pub creation_frame: u32,
    pub object_registry_index: usize,
    registered: bool,
    pub launch: FlameletLaunchParameters,
}
impl Flamelet {
    pub(super) fn write_body(&self, logic: i32, out: &mut impl ByteSink) {
        out.write(&[2, 24]);
        let l = self.launch;
        let words = [
            self.spread_elapsed_ms_or_done,
            self.flame_intensity_fixed,
            self.flicker_phase,
            self.intensity_decay_per_frame,
            self.x.raw(),
            self.y.raw(),
            self.velocity_x.raw(),
            self.velocity_y.raw(),
            self.smoke_emission_accumulator,
            self.sprite_jitter_x_fixed,
            self.sprite_jitter_y_fixed,
            self.scorch_accumulator,
            self.damage_cooldown_ms,
            i32::from(self.blast_scatter_active),
            i32::from(self.collided_with_terrain_since_scatter),
            i32::from(self.damage_and_scorch_enabled),
            self.creation_frame.cast_signed(),
            i32::try_from(self.object_registry_index).unwrap(),
            l.x.raw(),
            l.y.raw(),
            l.velocity_x.raw(),
            l.velocity_y.raw(),
            l.spread_direction,
            l.unknown_launch_word_5,
            l.damage,
            l.nominal_flame_lifetime_ms,
            l.spread_interval_ms,
            l.remaining_spread_generations,
            l.persists_between_turns,
            l.team,
        ];
        write_words(
            out,
            &words[..words.len() - usize::from(!stores_fire_team(logic))],
        );
    }
}
fn stores_fire_team(logic: i32) -> bool {
    logic >= 41
}

fn movement_step(adaptive: bool, sx: i32, sy: i32) -> i32 {
    let max_axis_speed_raw = sx.wrapping_abs().max(sy.wrapping_abs());
    if adaptive && max_axis_speed_raw > 2 {
        let step = 65_500i64 * 65536 / i64::from(max_axis_speed_raw);
        i32::try_from(step).unwrap_or(i32::MAX).min(655)
    } else {
        655
    }
}

fn random_low_word(draw: u32) -> i32 {
    i32::try_from(draw & 65535).unwrap()
}
fn scale(value: i32, factor: i32) -> i32 {
    Fix16::from_raw(value)
        .wrapping_mul(Fix16::from_raw(factor))
        .raw()
}

pub fn spawn_flamelet(
    ctx: &mut GameCtx<'_>,
    launch: FlameletLaunchParameters,
) -> Result<Option<TaskId>, StepError> {
    spawn(ctx, launch, None)
}
fn spawn(
    ctx: &mut GameCtx<'_>,
    mut launch: FlameletLaunchParameters,
    parent: Option<TaskId>,
) -> Result<Option<TaskId>, StepError> {
    let owner = ctx
        .tasks
        .registered(0x17, 0)
        .ok_or(StepError::Fatal("fire without listener"))?;
    if launch.nominal_flame_lifetime_ms == 0 {
        if ctx.logic() < 52 {
            ctx.state.random.round_end_result_code = 6;
            return Ok(None);
        }
        launch.nominal_flame_lifetime_ms = 1;
    }
    let base = 65_536_000i32
        .checked_div(50i32.wrapping_mul(launch.nominal_flame_lifetime_ms))
        .ok_or(StepError::Fatal("fire lifetime division"))?;
    let flicker_phase = random_low_word(ctx.game_random());
    let intensity_decay_per_frame = random_low_word(ctx.game_random()) / 500 + base;
    let fire = Flamelet {
        launch,
        x: launch.x,
        y: launch.y,
        velocity_x: launch.velocity_x,
        velocity_y: launch.velocity_y,
        flame_intensity_fixed: 65535,
        spread_elapsed_ms_or_done: 0,
        spread_callback_moved: None,
        registry_eviction_pending: false,
        flicker_phase,
        intensity_decay_per_frame,
        smoke_emission_accumulator: 0,
        sprite_jitter_x_fixed: 0,
        sprite_jitter_y_fixed: 0,
        scorch_accumulator: 0,
        damage_cooldown_ms: 0,
        blast_scatter_active: true,
        collided_with_terrain_since_scatter: false,
        damage_and_scorch_enabled: true,
        creation_frame: ctx.state.frame.0,
        object_registry_index: 0,
        registered: false,
    };
    let id = ctx.spawn(owner, TaskData::Object(Object::Flamelet(fire)));
    let limit = usize::try_from(
        ctx.state
            .round_initialization
            .rules
            .extended
            .maximum_flamelet_count,
    )
    .unwrap();
    if limit == 0 {
        return Ok(Some(id));
    }
    // Rebuild before each spawn, including nested callbacks and snapshot reloads.
    let occupied = &mut ctx.state.transient.flamelets;
    occupied.clear();
    occupied.resize(limit, None);
    for id in ctx.tasks.child_task_slots(owner) {
        if let Some(TaskData::Object(Object::Flamelet(fire))) = ctx.tasks.get(id)
            && fire.registered
            && let Some(slot) = occupied.get_mut(fire.object_registry_index)
        {
            *slot = Some(id);
        }
    }
    let (slot, retired) = if let Some(slot) = occupied.iter().position(Option::is_none) {
        (slot, None)
    } else {
        let (slot, (old, _)) = occupied
            .iter()
            .enumerate()
            .filter_map(|(i, &id)| {
                let id = id?;
                let TaskData::Object(Object::Flamelet(fire)) = ctx.tasks.get(id)? else {
                    return None;
                };
                Some((i, (id, fire.creation_frame.cast_signed())))
            })
            .min_by_key(|(_, (_, stamp))| *stamp)
            .ok_or(StepError::Fatal("empty fire registry"))?;
        if parent != Some(old) {
            ctx.despawn_subtree(old);
        } else {
            let logic = ctx.logic();
            let water = ctx.state.water_surface_y_px;
            if let Some(TaskData::Object(Object::Flamelet(old_fire))) = ctx.tasks.get_mut(old) {
                if logic >= 60 {
                    old_fire.flame_intensity_fixed = 0;
                } else if old_fire.spread_callback_moved.is_none() {
                    old_fire.registry_eviction_pending = true;
                } else if old_fire.flame_intensity_fixed > 0 && old_fire.y.floor_pixels() < water {
                    ctx.send(
                        old,
                        &mut Message::new(old, GameMessageCode::SIMULATION_FRAME_END, &[]),
                    )?;
                    // W:A clears the surviving parent after the nested frame.
                    let Some(TaskData::Object(Object::Flamelet(parent))) = ctx.tasks.get_mut(old)
                    else {
                        // The callback removed the parent; keep the child outside the registry.
                        return Ok(Some(id));
                    };
                    parent.flame_intensity_fixed = 0;
                }
            }
        }
        (slot, Some(old))
    };
    if let Some(old) = retired
        && let Some(TaskData::Object(Object::Flamelet(fire))) = ctx.tasks.get_mut(old)
    {
        fire.registered = false;
    }
    if let Some(TaskData::Object(Object::Flamelet(fire))) = ctx.tasks.get_mut(id) {
        fire.object_registry_index = slot;
        fire.registered = true;
    }
    if retired.is_none() {
        return Ok(Some(id));
    }
    let inherited = parent.and_then(|id| match ctx.tasks.get(id) {
        Some(TaskData::Object(Object::Flamelet(fire))) if fire.registry_eviction_pending => {
            fire.spread_callback_moved
        }
        _ => None,
    });
    if let Some(moved) = inherited {
        if let Some(TaskData::Object(Object::Flamelet(fire))) = ctx.tasks.get_mut(id) {
            fire.spread_callback_moved = Some(moved);
        }
        ctx.send(
            id,
            &mut Message::new(id, GameMessageCode::SIMULATION_FRAME_END, &[]),
        )?;
    }
    Ok(Some(id))
}

pub(crate) fn throw_corners(
    ctx: &mut GameCtx<'_>,
    x: Fix16,
    y: Fix16,
    nominal_flame_lifetime_ms: i32,
    remaining_spread_generations: i32,
    team: i32,
) -> Result<(), StepError> {
    for (dx, dy) in [(-8, -8), (8, -8), (-8, 8), (8, 8)] {
        spawn_flamelet(
            ctx,
            FlameletLaunchParameters {
                x,
                y,
                velocity_x: Fix16::from_pixels(dx),
                velocity_y: Fix16::from_pixels(dy),
                unknown_launch_word_5: 4,
                damage: 1,
                nominal_flame_lifetime_ms,
                spread_interval_ms: 100,
                remaining_spread_generations,
                team,
                ..Default::default()
            },
        )?;
    }
    Ok(())
}

pub fn spawn_fire_spread(
    ctx: &mut GameCtx<'_>,
    x: Fix16,
    y: Fix16,
    fire: crate::weapons::FireSpread,
    team: i32,
) -> Result<(), StepError> {
    spawn_flamelet(
        ctx,
        FlameletLaunchParameters {
            x,
            y,
            velocity_y: Fix16::from_pixels(4),
            unknown_launch_word_5: 8,
            damage: 1,
            nominal_flame_lifetime_ms: fire.lifetime_ms,
            spread_interval_ms: fire.interval_ms,
            remaining_spread_generations: fire.generations,
            persists_between_turns: fire.persists_between_turns,
            team,
            ..Default::default()
        },
    )?;
    Ok(())
}
fn emit_flame_smoke(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    fire: &Flamelet,
    kind: FlameSmoke,
    count: i32,
) {
    if count <= 0 {
        return;
    }
    effect(
        ctx,
        id,
        EffectEvent::FlameSmoke {
            x: fire.x,
            y: fire.y,
            kind,
            count,
            effects_rng: ctx.state.random.rng_streams.effects.state(),
        },
    );
    for _ in 0..count {
        for _ in 0..3 {
            ctx.effects_random();
        }
    }
}

fn advance_airborne_flamelet(
    ctx: &mut GameCtx<'_>,
    fire: &mut Flamelet,
) -> Result<bool, StepError> {
    if fire.velocity_x == Fix16::ZERO
        && fire.velocity_y == Fix16::ZERO
        && ctx
            .state
            .landscape
            .solid(fire.x.floor_pixels(), fire.y.floor_pixels() + 1)
    {
        return Ok(false);
    }
    ctx.state.delay_turn_resolution(12);
    let dx = random_low_word(ctx.game_random()) - 32768;
    let dy = random_low_word(ctx.game_random()) - 32768;
    let sx = scale(
        58982,
        fire.velocity_x
            .raw()
            .wrapping_add(ctx.state.wind.raw())
            .wrapping_add(dx),
    );
    let sy = scale(
        58982,
        fire.velocity_y
            .raw()
            .wrapping_add(ctx.state.gravity.raw().wrapping_mul(2))
            .wrapping_add(dy),
    );
    fire.velocity_x = Fix16::from_raw(sx);
    fire.velocity_y = Fix16::from_raw(sy);
    let (x, y) = (fire.x.raw(), fire.y.raw());
    let mut to = (x, y);
    let mut time = 0;
    let logic = ctx.logic();
    let adaptive = logic >= 487;
    let step = movement_step(adaptive, sx, sy);
    if step == 0 {
        return Err(StepError::Fatal("zero fire movement step"));
    }
    let advance = |at: i32, delta| {
        if logic >= 392 {
            at.saturating_add(delta)
        } else {
            at.wrapping_add(delta)
        }
    };
    loop {
        let next = (advance(x, scale(time, sx)), advance(y, scale(time, sy)));
        if ctx.state.landscape.solid(next.0 >> 16, next.1 >> 16) {
            fire.velocity_x = Fix16::ZERO;
            fire.velocity_y = Fix16::ZERO;
            fire.collided_with_terrain_since_scatter = true;
            break;
        }
        to = next;
        if !adaptive {
            time += 655;
            if time > 65536 {
                break;
            }
        } else {
            if time >= 65500 {
                break;
            }
            time = (time + step).min(65500);
        }
    }
    if to == (x, y) {
        return Ok(false);
    }
    fire.x = Fix16::from_raw(to.0);
    fire.y = Fix16::from_raw(to.1);
    if ctx.state.landscape.solid(to.0 >> 16, (to.1 >> 16) + 1) {
        fire.velocity_x = Fix16::ZERO;
        fire.velocity_y = Fix16::ZERO;
    }
    Ok(true)
}

fn burn(ctx: &mut GameCtx<'_>, id: TaskId, fire: &mut Flamelet) -> Result<(), StepError> {
    if !fire.damage_and_scorch_enabled {
        return Ok(());
    }
    let team = fire.launch.team;
    let reach = fire
        .flame_intensity_fixed
        .wrapping_mul(15)
        .wrapping_add(0x50000);
    // The first eligible target wins. Read live positions even during nested messages.
    let target = ctx.tasks.fire_targets().find_map(|(id, entity)| {
        let (dx, dy) = (entity.x.wrapping_sub(fire.x), entity.y.wrapping_sub(fire.y));
        if dx.raw().wrapping_abs() >= reach || dy.raw().wrapping_abs() >= reach {
            return None;
        }
        let other = owner(ctx, id);
        let options = &ctx.state.round_initialization.rules.extended;
        if team != 0
            && other != 0
            && (if ctx
                .state
                .round_initialization
                .teams
                .same_alliance(team, other)
            {
                options.allied_worm_phasing
            } else {
                options.enemy_worm_phasing
            }) >= 2
        {
            return None;
        }
        Some((id, dx, dy))
    });
    if let Some((target, mut dx, dy)) = target {
        let mut dy = dy.wrapping_sub(Fix16::from_pixels(8));
        ow_math::normalize(&mut dx, &mut dy, EmulatedEngineVersion(ctx.logic()));
        let up = dy
            .raw()
            .wrapping_add(if dy.raw() >= 0 { 19660 } else { -19660 });
        let impact = crate::messages::Knockback {
            kind: 1,
            origin: [fire.x, fire.y],
            impulse: [
                dx.raw().wrapping_add(fire.velocity_x.raw() / 8),
                up.wrapping_add(fire.velocity_y.raw() / 8),
            ],
            damage: fire.launch.damage,
            team,
        };
        store(ctx, id, Object::Flamelet(fire.clone()));
        ctx.send(target, &mut impact.message(id))?;
        if let Some(TaskData::Object(Object::Flamelet(after))) = ctx.tasks.get(id) {
            *fire = after.clone();
        }
        fire.damage_cooldown_ms = i32::try_from(ctx.game_random() & 127).unwrap() + 100;
        emit_flame_smoke(ctx, id, fire, FlameSmoke::ObjectBurning, 1);
        if fire.launch.persists_between_turns != 0 {
            fire.flame_intensity_fixed = fire.flame_intensity_fixed.wrapping_sub(
                fire.intensity_decay_per_frame.wrapping_mul(i32::from(
                    ctx.state
                        .round_initialization
                        .rules
                        .extended
                        .petrol_touch_decay,
                )),
            );
            ctx.state.delay_turn_resolution(12);
        }
    }
    Ok(())
}

fn spend(fire: &mut Flamelet) {
    fire.spread_callback_moved = None;
    fire.spread_elapsed_ms_or_done = -1;
    fire.launch.remaining_spread_generations = 0;
}

fn spread_one_flamelet(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    launch: &mut FlameletLaunchParameters,
) -> Result<(), StepError> {
    let clamp_fire_coordinates = ctx.logic() >= 392;
    let offset = i32::try_from(ctx.game_random() & 3).unwrap() + 3;
    let mut x = launch
        .x
        .floor_pixels()
        .wrapping_add(launch.spread_direction.wrapping_mul(offset));
    if clamp_fire_coordinates {
        x = x.clamp(-32768, 32767);
    }
    let y = launch.y.floor_pixels();
    for dy in 0..=6 {
        let row = if clamp_fire_coordinates {
            (y - dy).max(-32768)
        } else {
            y - dy
        };
        if !ctx.state.landscape.solid(x, row) {
            launch.x = Fix16::from_pixels(x);
            launch.y = Fix16::from_pixels(row);
            spawn(ctx, *launch, Some(id))?;
            return Ok(());
        }
    }
    launch.spread_direction = launch.spread_direction.wrapping_neg();
    spawn(ctx, *launch, Some(id))?;
    Ok(())
}
fn spread(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    fire: &mut Flamelet,
    moved: bool,
) -> Result<(), StepError> {
    fire.registry_eviction_pending = false;
    let mut launch = fire.launch;
    launch.remaining_spread_generations = launch.remaining_spread_generations.wrapping_sub(1);
    launch.x = fire.x;
    launch.y = fire.y;
    launch.velocity_x = Fix16::from_raw(fire.velocity_x.raw().wrapping_mul(3) / 4);
    launch.velocity_y = Fix16::from_raw(fire.velocity_y.raw().wrapping_mul(3) / 4);
    store(ctx, id, Object::Flamelet(fire.clone()));
    if launch.spread_direction == 0 {
        launch.spread_direction = -1;
        spread_one_flamelet(ctx, id, &mut launch)?;
        launch.spread_direction = 1;
    }
    if let Some(TaskData::Object(Object::Flamelet(after))) = ctx.tasks.get(id) {
        *fire = after.clone();
    }
    fire.spread_callback_moved = Some(moved);
    store(ctx, id, Object::Flamelet(fire.clone()));
    spread_one_flamelet(ctx, id, &mut launch)?;
    if let Some(TaskData::Object(Object::Flamelet(after))) = ctx.tasks.get(id) {
        *fire = after.clone();
    }
    spend(fire);
    Ok(())
}
fn cool_flamelet(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    mut fire: Flamelet,
    moved: bool,
) -> Result<(), StepError> {
    if fire.launch.persists_between_turns == 0 && !moved {
        fire.flame_intensity_fixed = fire
            .flame_intensity_fixed
            .wrapping_sub(fire.intensity_decay_per_frame);
    }
    if fire.flame_intensity_fixed <= 0 || fire.registry_eviction_pending {
        ctx.despawn_subtree(id);
        return Ok(());
    }
    if fire.y.floor_pixels() >= ctx.state.water_surface_y_px {
        emit_flame_smoke(
            ctx,
            id,
            &fire,
            FlameSmoke::Steam,
            fire.launch
                .remaining_spread_generations
                .wrapping_mul(4)
                .wrapping_add(4),
        );
        ctx.emit(crate::GameEvent::Audio(crate::AudioCue::effect(
            55,
            1,
            crate::SoundOrigin::Point(fire.x, fire.y),
        )));
        ctx.despawn_subtree(id);
        return Ok(());
    }
    fire.flicker_phase = fire.flicker_phase.wrapping_add(1507) & 65535;
    if fire.launch.persists_between_turns == 0 {
        ctx.state.record_camera_target(fire.x, fire.y, 6);
    }
    fire.sprite_jitter_x_fixed = 3 * (random_low_word(ctx.game_random()) - 32768);
    fire.sprite_jitter_y_fixed = 3 * (random_low_word(ctx.game_random()) - 32768);
    let scorch_due = if fire.launch.persists_between_turns != 0 {
        false
    } else if fire.collided_with_terrain_since_scatter && fire.blast_scatter_active {
        fire.blast_scatter_active = false;
        true
    } else {
        fire.scorch_accumulator = fire
            .scorch_accumulator
            .wrapping_add(fire.flame_intensity_fixed / 40);
        if fire.scorch_accumulator >= 65536 {
            fire.scorch_accumulator &= 65535;
            true
        } else {
            false
        }
    };
    if scorch_due && fire.damage_and_scorch_enabled {
        let size = match fire.flame_intensity_fixed {
            0xc000.. => 12,
            0x8000.. => 13,
            0x4000.. => 14,
            _ => 15,
        };
        physics::erase_terrain_shape(ctx, size, fire.x.floor_pixels(), fire.y.floor_pixels())?;
    }
    if fire.blast_scatter_active
        && fire
            .velocity_x
            .raw()
            .wrapping_abs()
            .wrapping_add(fire.velocity_y.raw().wrapping_abs())
            < 0x50000
    {
        fire.blast_scatter_active = false;
    }
    store(ctx, id, Object::Flamelet(fire));
    Ok(())
}

fn heated_by_flame(ctx: &GameCtx<'_>, fire: &mut Flamelet, msg: &Message) -> Result<(), StepError> {
    let blast = crate::physics::BlastParameters::from_message(msg);
    let team = blast.team;
    let options = &ctx.state.round_initialization.rules.extended;
    if ctx.logic() >= 308
        && team != 0
        && fire.launch.team != 0
        && options.enemy_worm_phasing >= 3
        && options.allied_worm_phasing < 3
        && !ctx
            .state
            .round_initialization
            .teams
            .same_alliance(team, fire.launch.team)
    {
        return Ok(());
    }
    let strength = blast.strength;
    let damage_multiplier = ctx.state.turn_control.damage_multiplier.cast_signed();
    let reach = strength
        .wrapping_mul(damage_multiplier)
        .wrapping_add(1)
        .wrapping_shl(18);
    if reach == 0 {
        return Ok(());
    }
    let (dx, dy, distance) = if ctx.logic() >= 427 {
        let dx = fire.x.raw().saturating_sub(blast.x.raw());
        let dy = fire.y.raw().saturating_sub(blast.y.raw());
        (
            dx,
            dy,
            dx.saturating_abs().saturating_add(dy.saturating_abs()),
        )
    } else {
        let dx = fire.x.raw().wrapping_sub(blast.x.raw());
        let dy = fire.y.raw().wrapping_sub(blast.y.raw());
        (dx, dy, dx.wrapping_abs().wrapping_add(dy.wrapping_abs()))
    };
    if distance == 0 || distance > reach {
        return Ok(());
    }
    let fraction = Fix16::from_raw(reach.wrapping_sub(distance.max(0)))
        .checked_div(Fix16::from_raw(reach))
        .ok_or(StepError::Fatal("fire heat division"))?;
    let share = scale(fraction.raw(), strength);
    fire.flame_intensity_fixed = fire
        .flame_intensity_fixed
        .wrapping_add((share << 16) / 100)
        .min(65535);
    let (mut x, mut y) = (Fix16::from_raw(dx), Fix16::from_raw(dy));
    ow_math::normalize(&mut x, &mut y, EmulatedEngineVersion(ctx.logic()));
    fire.velocity_x = fire
        .velocity_x
        .wrapping_add(Fix16::from_raw(share.wrapping_mul(x.raw()) / 2));
    fire.velocity_y = fire
        .velocity_y
        .wrapping_add(Fix16::from_raw(share.wrapping_mul(y.raw()) / 2));
    fire.blast_scatter_active = true;
    fire.collided_with_terrain_since_scatter = false;
    Ok(())
}

pub(super) fn handle(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    msg: &Message,
    mut fire: Flamelet,
) -> Result<(), StepError> {
    match msg.kind {
        GameMessageCode::SIMULATION_FRAME_END => {
            if let Some(moved) = fire.spread_callback_moved {
                spend(&mut fire);
                return cool_flamelet(ctx, id, fire, moved);
            }
            if fire.launch.persists_between_turns == 0
                || fire.launch.remaining_spread_generations > 0
            {
                ctx.state.delay_turn_resolution(12);
            }
            let moved = advance_airborne_flamelet(ctx, &mut fire)?;
            fire.smoke_emission_accumulator = fire
                .smoke_emission_accumulator
                .wrapping_add(65536i32.wrapping_sub(fire.flame_intensity_fixed) / 24 + 1310);
            emit_flame_smoke(
                ctx,
                id,
                &fire,
                FlameSmoke::Burning,
                fire.smoke_emission_accumulator >> 16,
            );
            fire.smoke_emission_accumulator &= 65535;
            if fire.damage_cooldown_ms != 0 {
                fire.damage_cooldown_ms = (fire.damage_cooldown_ms - 20).max(0);
            }
            if fire.damage_cooldown_ms == 0
                && (fire
                    .launch
                    .remaining_spread_generations
                    .cast_unsigned()
                    .wrapping_add(ctx.state.frame.0)
                    & 15)
                    != 0
            {
                burn(ctx, id, &mut fire)?;
            }
            if fire.spread_elapsed_ms_or_done >= 0
                && fire.flame_intensity_fixed >= 6553
                && fire.launch.remaining_spread_generations > 0
            {
                fire.spread_elapsed_ms_or_done = fire.spread_elapsed_ms_or_done.wrapping_add(20);
                if fire.spread_elapsed_ms_or_done >= fire.launch.spread_interval_ms {
                    spread(ctx, id, &mut fire, moved)?;
                    if ctx.tasks.get(id).is_none() {
                        return Ok(());
                    }
                }
            }
            return cool_flamelet(ctx, id, fire, moved);
        }
        GameMessageCode::ROUND_FINISHED => fire.damage_and_scorch_enabled = false,
        GameMessageCode::END_CURRENT_TURN if fire.launch.persists_between_turns != 0 => {
            fire.flame_intensity_fixed = fire
                .flame_intensity_fixed
                .wrapping_sub(
                    ctx.state
                        .round_initialization
                        .rules
                        .extended
                        .petrol_turn_decay
                        .cast_signed(),
                )
                .min(65535)
        }
        GameMessageCode::APPLY_EXPLOSION => heated_by_flame(ctx, &mut fire, msg)?,
        _ => return Ok(()),
    }
    store(ctx, id, Object::Flamelet(fire));
    Ok(())
}

impl Flamelet {
    pub(super) fn read_body(
        h: &mut crate::state::stream::Reader<'_>,
        logic: i32,
        maximum_flamelet_count: usize,
    ) -> Result<Self, crate::state::ReloadError> {
        h.expect(&[2, 24])?;
        Ok(Self {
            // Callback-local flags are not in the frame snapshot.
            spread_callback_moved: None,
            registry_eviction_pending: false,
            spread_elapsed_ms_or_done: h.int()?,
            flame_intensity_fixed: h.int()?,
            flicker_phase: h.int()?,
            intensity_decay_per_frame: h.int()?,
            x: h.fixed()?,
            y: h.fixed()?,
            velocity_x: h.fixed()?,
            velocity_y: h.fixed()?,
            smoke_emission_accumulator: h.int()?,
            sprite_jitter_x_fixed: h.int()?,
            sprite_jitter_y_fixed: h.int()?,
            scorch_accumulator: h.int()?,
            damage_cooldown_ms: h.int()?,
            blast_scatter_active: h.boolean()?,
            collided_with_terrain_since_scatter: h.boolean()?,
            damage_and_scorch_enabled: h.boolean()?,
            creation_frame: h.word()?,
            object_registry_index: h.limited_count(maximum_flamelet_count.saturating_sub(1))?,
            registered: maximum_flamelet_count > 0,
            launch: FlameletLaunchParameters {
                x: h.fixed()?,
                y: h.fixed()?,
                velocity_x: h.fixed()?,
                velocity_y: h.fixed()?,
                spread_direction: h.int()?,
                unknown_launch_word_5: h.int()?,
                damage: h.int()?,
                nominal_flame_lifetime_ms: h.int()?,
                spread_interval_ms: h.int()?,
                remaining_spread_generations: h.int()?,
                persists_between_turns: h.int()?,
                team: if stores_fire_team(logic) { h.int()? } else { 0 },
            },
        })
    }
}
