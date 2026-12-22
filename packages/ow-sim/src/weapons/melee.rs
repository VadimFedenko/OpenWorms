// SPDX-License-Identifier: 0BSD
use super::{ProjectileLaunchParameters, WeaponDefinition};
use crate::sprite_wire::SpriteCodec;
use crate::{
    GameCtx, GameMessageCode, Message, StepError,
    objects::{
        EffectEvent, Object,
        runtime::{effect, emit_object_sound, owner},
    },
    physics::{self, BlastParameters},
    sync::ByteSink,
    tasks::{TaskData, TaskId},
};
use ow_math::{Angle, cosine, sine};
use ow_types::Fix16;

pub(crate) fn phasing_allows_hit(
    ctx: &GameCtx<'_>,
    attacker_team: i32,
    target: TaskId,
    phasing_threshold: u8,
) -> bool {
    let victim = owner(ctx, target);
    if attacker_team == 0 || victim == 0 {
        return true;
    }
    let ext = &ctx.state.round_initialization.rules.extended;
    (if ctx
        .state
        .round_initialization
        .teams
        .same_alliance(attacker_team, victim)
    {
        ext.allied_worm_phasing
    } else {
        ext.enemy_worm_phasing
    }) < phasing_threshold
}
fn control_layers(ctx: &GameCtx<'_>, base: u32) -> u32 {
    let control = ctx.state.participants.batty_rope_mode;
    base | if control >= 2 { 0x20 } else { 0 } | if control >= 8 { 0x10 } else { 0 }
}
struct Strike {
    x: Fix16,
    y: Fix16,
    rx: i32,
    ry: i32,
    dx: i32,
    dy: i32,
    damage: i32,
    kind: i32,
    team: i32,
    layers: u32,
    require_resting_target_and_exclude_attacker: bool,
    sound: i32,
    emit_melee_effect: u32,
}
fn strike(ctx: &mut GameCtx<'_>, source: TaskId, strike: Strike) -> Result<(), StepError> {
    let reach = strike.rx.wrapping_add(strike.ry) >> 16;
    let mut index = 0;
    while index < ctx.tasks.physics_slot_count() {
        let id = ctx.tasks.physics_id_at(index);
        index += 1;
        let Some(id) = id else {
            continue;
        };
        let Some(entity) = ctx.tasks.get(id).and_then(TaskData::physics_body) else {
            continue;
        };
        if strike.layers & !2 & (1 << entity.layer) == 0 {
            continue;
        }
        let rest = entity.velocity_x == Fix16::ZERO
            && entity.velocity_y == Fix16::ZERO
            && !entity.submerged
            && !entity.legacy_activity_flag
            && !entity.environmental_motion_active_this_step;
        if strike.require_resting_target_and_exclude_attacker
            && (id == source
                || !(ctx.state.participants.batty_rope_mode >= 2 && entity.layer == 5 || rest))
        {
            continue;
        }
        let x_distance = strike.x.wrapping_sub(entity.x).raw().wrapping_abs();
        let y_distance = strike.y.wrapping_sub(entity.y).raw().wrapping_abs();
        if x_distance >= strike.rx
            || y_distance >= strike.ry
            || !phasing_allows_hit(ctx, strike.team, id, 3)
        {
            continue;
        }
        let (mut dx, mut dy, mut damage) = (strike.dx, strike.dy, strike.damage);
        if !strike.require_resting_target_and_exclude_attacker {
            let distance = (y_distance.wrapping_add(x_distance) >> 16) - 4;
            let distance = if distance < 4 { 0 } else { distance };
            damage = damage
                .wrapping_mul(reach - distance)
                .checked_div(reach)
                .ok_or(StepError::Fatal("melee reach below one pixel"))?;
            if id == source {
                dx = dx.wrapping_neg();
                dy = dy.wrapping_neg();
            }
        }
        ctx.send(
            id,
            &mut crate::messages::Knockback {
                kind: strike.kind,
                origin: [strike.x, strike.y],
                impulse: [dx, dy],
                damage,
                team: strike.team,
            }
            .message(source),
        )?;
        if strike.sound != 0
            && let Some(entity) = ctx.tasks.get(source).and_then(TaskData::physics_body)
        {
            ctx.emit(crate::GameEvent::Audio(crate::AudioCue::effect(
                strike.sound,
                3,
                crate::SoundOrigin::Object(source, entity.x, entity.y),
            )));
        }
        if strike.emit_melee_effect != 0 {
            effect(
                ctx,
                source,
                EffectEvent::StrikePuff {
                    x: strike.x,
                    y: strike.y,
                    sprite: strike.emit_melee_effect,
                },
            );
        }
    }
    Ok(())
}
pub(super) fn melee(
    ctx: &mut GameCtx<'_>,
    source: TaskId,
    weapon: WeaponDefinition,
    launch: ProjectileLaunchParameters,
) -> Result<(), StepError> {
    let facing = match ctx.tasks.get(source) {
        Some(TaskData::Worm(worm)) => worm.facing,
        _ => {
            if launch.velocity_x < Fix16::ZERO {
                -1
            } else {
                1
            }
        }
    };
    let strength = weapon.activation_parameter_word();
    let bat = weapon.subtype() == 2;
    let (ahead, rx, ry, dx, dy, layers, kind, sample) = if bat {
        (
            26,
            26,
            30,
            strength.wrapping_mul(launch.velocity_x.raw()) / 10,
            strength.wrapping_mul(launch.velocity_y.raw()) / 10,
            0x21c4c,
            6,
            97,
        )
    } else {
        let degrees = weapon.effect_words()[2];
        let angle = Angle::from_wrapping_units((degrees << 16) / 360);
        (
            6,
            12,
            12,
            facing.wrapping_mul(strength.wrapping_mul(sine(angle).raw()) / 10),
            strength.wrapping_mul(cosine(angle).raw()) / -10,
            0xc4c,
            0,
            0,
        )
    };
    strike(
        ctx,
        source,
        Strike {
            x: launch
                .x
                .wrapping_add(Fix16::from_pixels(facing.wrapping_mul(ahead))),
            y: launch.y,
            rx: rx << 16,
            ry: ry << 16,
            dx,
            dy,
            damage: weapon.activation_options_word(),
            kind,
            team: launch.team,
            layers: control_layers(ctx, layers),
            require_resting_target_and_exclude_attacker: true,
            sound: sample,
            emit_melee_effect: if bat { 81 } else { 0 },
        },
    )
}
pub(super) fn discharge_firearm(
    ctx: &mut GameCtx<'_>,
    source: TaskId,
    weapon: WeaponDefinition,
    launch: ProjectileLaunchParameters,
) -> Result<(), StepError> {
    let super::Gun {
        bullet_count,
        spread,
        layers,
        knockback: push,
        damage,
        variation,
        kind,
        range,
        ..
    } = weapon
        .gun()
        .ok_or(StepError::Fatal("expected firearm definition"))?;
    let (burst_shot_index, burst_shot_count) = match ctx.tasks.get(source) {
        Some(TaskData::Worm(worm)) => (worm.body.burst_shot_index, worm.body.burst_shot_count),
        _ => (1, 1),
    };
    for _ in 0..bullet_count {
        let roll = i32::try_from(ctx.game_random() & 65535).unwrap() - 32768;
        let direction = Angle::from_wrapping_units(spread.wrapping_mul(roll) / 360);
        let s = sine(direction);
        let c = cosine(direction);
        let dx = launch.velocity_y * s + launch.velocity_x * c;
        let dy = launch.velocity_y * c - launch.velocity_x * s;
        let damage_variation_amount = variation.wrapping_mul(damage) / 100;
        let roll = ctx.game_random() & 255;
        let hit = damage
            .wrapping_add(
                (damage_variation_amount.cast_unsigned().wrapping_mul(roll) / 255).cast_signed(),
            )
            .wrapping_sub(damage_variation_amount);
        let mut nearest = range;
        for (target, e) in ctx.tasks.physics() {
            if target == source || layers & 0xffbffffd & (1 << e.layer) == 0 {
                continue;
            }
            let radius = if e.layer == 10 { 0x80000 } else { 0x100000 };
            let displacement_x = e.x - Fix16::from_pixels(launch.x.floor_pixels());
            let displacement_y = e.y - Fix16::from_pixels(launch.y.floor_pixels());
            let along = (dy * displacement_y + dx * displacement_x).raw();
            if along > 0xa0000
                && (along >> 16) < nearest
                && (dx * displacement_y - dy * displacement_x)
                    .raw()
                    .wrapping_abs()
                    < radius
                && phasing_allows_hit(ctx, launch.team, target, 2)
            {
                nearest = along >> 16;
            }
        }
        let mut distance = if nearest < range { nearest } else { -1 };
        if layers & 2 != 0 {
            let from = |p: Fix16| {
                if ctx.logic() >= 107 {
                    p.raw()
                } else {
                    p.raw() & !65535
                }
            };
            let ground = physics::first_solid_terrain_ray_step(
                ctx.state,
                from(launch.x),
                from(launch.y),
                dx.raw(),
                dy.raw(),
                range,
            );
            if distance < 0 || ground >= 0 && ground < distance {
                distance = ground;
            }
        }
        if distance < 0 {
            let down = i32::try_from(ctx.game_random() & 65535).unwrap();
            let across = i32::try_from(ctx.game_random() & 65535).unwrap();
            let beyond = |from: Fix16, speed: Fix16, damage_variation_amount| {
                Fix16::from_raw(
                    from.raw()
                        .wrapping_add(range.wrapping_mul(speed.raw()))
                        .wrapping_add(
                            (Fix16::from_raw(damage_variation_amount) * speed).raw() << 4,
                        ),
                )
            };
            physics::emit_explosion_rings(
                ctx,
                source,
                BlastParameters {
                    kind,
                    x: beyond(launch.x, dx, across),
                    y: beyond(launch.y, dy, down),
                    strength: hit,
                    knockback_percentage: push,
                    report_explosion_hits: 0,
                    team: launch.team,
                },
            )?;
            continue;
        }
        let (x, y) = (
            launch.x + Fix16::from_raw(distance.wrapping_mul(dx.raw())),
            launch.y + Fix16::from_raw(distance.wrapping_mul(dy.raw())),
        );
        let mut warning = Message::new(
            source,
            GameMessageCode::GUN_IMPACT_TERRAIN_EFFECT,
            &[kind, x.raw(), y.raw(), push, hit, 0, launch.team],
        );
        if ctx.state.participants.batty_rope_mode < 7 {
            ctx.send_to_registered_object(1, 0, &mut warning)?;
        } else {
            ctx.round_manager(&mut warning)?;
        }
        let reach = damage
            .wrapping_mul(ctx.state.turn_control.damage_multiplier.cast_signed())
            .max(16)
            << 16;
        let accelerate = |velocity: Fix16| {
            burst_shot_index
                .wrapping_mul(velocity.raw().wrapping_mul(push) / 30)
                .checked_div(burst_shot_count)
                .ok_or(StepError::Fatal("gun pellet burst division"))
        };
        strike(
            ctx,
            source,
            Strike {
                x,
                y,
                rx: reach,
                ry: reach,
                dx: accelerate(dx)?,
                dy: accelerate(dy)?,
                damage,
                kind: 3,
                team: launch.team,
                layers: control_layers(ctx, 0x21c4c),
                require_resting_target_and_exclude_attacker: false,
                sound: 0,
                emit_melee_effect: 0,
            },
        )?;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct DragonBallSettings {
    activation: i32,
    sound: i32,
    sprite: i32,
    damage: i32,
    angle_degrees: i32,
    strength: i32,
    delay_ms: i32,
}
impl DragonBallSettings {
    pub(crate) fn from_words(words: [i32; 7]) -> Self {
        let [
            activation,
            sound,
            sprite,
            damage,
            angle_degrees,
            strength,
            delay_ms,
        ] = words;
        Self {
            activation,
            sound,
            sprite,
            damage,
            angle_degrees,
            strength,
            delay_ms,
        }
    }
    fn words(self) -> [i32; 7] {
        [
            self.activation,
            self.sound,
            self.sprite,
            self.damage,
            self.angle_degrees,
            self.strength,
            self.delay_ms,
        ]
    }
}

#[derive(Clone, Debug)]
pub struct DragonBall {
    pub x: Fix16,
    pub y: Fix16,
    pub spin: i32,
    pub(crate) options: DragonBallSettings,
    pub launch: ProjectileLaunchParameters,
}
impl DragonBall {
    pub fn sprite(&self) -> i32 {
        self.options.sprite
    }
    pub(crate) fn write_body(&self, logic: i32, out: &mut impl ByteSink) {
        out.write(&[2, 26]);
        out.align(4);
        for word in [self.x.raw(), self.y.raw(), self.spin]
            .into_iter()
            .chain(SpriteCodec::encode(logic).dragon_ball(self.options.words()))
            .chain(self.launch.words())
        {
            out.write(&word.to_le_bytes());
        }
    }
}
pub(super) fn spawn_dragon(
    ctx: &mut GameCtx<'_>,
    weapon: WeaponDefinition,
    launch: ProjectileLaunchParameters,
) -> Result<(), StepError> {
    let owner = ctx
        .tasks
        .projectile_listener()
        .ok_or(StepError::Fatal("dragon ball without launcher"))?;
    ctx.spawn(
        owner,
        TaskData::Object(Object::DragonBall(DragonBall {
            x: launch.x,
            y: launch.y,
            spin: 0,
            options: DragonBallSettings::from_words(weapon.effect_words()[..7].try_into().unwrap()),
            launch,
        })),
    );
    ctx.state.delay_turn_resolution(12);
    Ok(())
}
pub(crate) fn dragon_frame(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    mut ball: DragonBall,
) -> Result<(), StepError> {
    ball.spin = ball.spin.wrapping_add(6553);
    ball.x += Fix16::from_raw(6i32.wrapping_mul(ball.launch.velocity_x.raw()));
    if ball.options.delay_ms != 0 {
        ball.options.delay_ms = ball.options.delay_ms.wrapping_sub(20).max(0);
    }
    let layers = control_layers(ctx, 0x21c0c);
    let target = if ball.options.delay_ms == 0 {
        None
    } else {
        ctx.tasks.physics().find_map(|(id, e)| {
            (layers & (1 << e.layer) != 0
                && (ball.x - e.x).raw().wrapping_abs() < 0x40000
                && (ball.y - e.y).raw().wrapping_abs() < 0x140000
                && phasing_allows_hit(ctx, ball.launch.team, id, 2))
            .then_some(id)
        })
    };
    if let Some(target) = target {
        let angle = Angle::from_wrapping_units((ball.options.angle_degrees << 16) / 360);
        let strength = ball.options.strength;
        let (dx, dy) = (
            strength.wrapping_mul(sine(angle).raw())
                / if ball.launch.velocity_x < Fix16::ZERO {
                    -10
                } else {
                    10
                },
            strength.wrapping_mul(cosine(angle).raw()) / -10,
        );
        ctx.send(
            target,
            &mut crate::messages::Knockback {
                kind: 5,
                origin: [ball.x, ball.y],
                impulse: [dx, dy],
                damage: ball.options.damage,
                team: ball.launch.team,
            }
            .message(id),
        )?;
        emit_object_sound(ctx, id, ball.options.sound & 65535, ball.x, ball.y);
    }
    let signed_pixel = |axis: Fix16| {
        let [a, b, ..] = axis.floor_pixels().to_le_bytes();
        i32::from(i16::from_le_bytes([a, b]))
    };
    let bursts = ball.options.delay_ms == 0
        || target.is_some()
        || physics::is_terrain_solid(ctx.state, signed_pixel(ball.x), signed_pixel(ball.y));
    if bursts {
        effect(
            ctx,
            id,
            EffectEvent::StrikePuff {
                x: ball.x,
                y: ball.y,
                sprite: 79,
            },
        );
    }
    if bursts
        || ball.x.raw() < ctx.state.bounds.left.raw().wrapping_sub(0x200000)
        || ball.x.raw() > ctx.state.bounds.right.raw().wrapping_add(0x200000)
    {
        ctx.despawn_subtree(id);
    } else {
        ctx.state.record_camera_target(ball.x, ball.y, 5);
        ctx.state.delay_turn_resolution(12);
        if let Some(TaskData::Object(slot)) = ctx.tasks.get_mut(id) {
            *slot = Object::DragonBall(ball);
        }
    }
    Ok(())
}
