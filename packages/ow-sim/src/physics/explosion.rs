// SPDX-License-Identifier: 0BSD

use super::{apply_mass_scaled_impulse, low_i32};
use crate::tasks::{TaskData, TaskId};
use crate::{GameCtx, GameEvent, GameMessageCode, Message, StepError};
use ow_math::normalize;
use ow_types::Fix16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlastParameters {
    pub kind: i32,
    pub x: Fix16,
    pub y: Fix16,
    pub knockback_percentage: i32,
    pub strength: i32,
    pub report_explosion_hits: i32,
    pub team: i32,
}

impl BlastParameters {
    pub(crate) fn from_message(message: &Message) -> Self {
        Self {
            kind: message.word(0),
            x: Fix16::from_raw(message.word(1)),
            y: Fix16::from_raw(message.word(2)),
            knockback_percentage: message.word(3),
            strength: message.word(4),
            report_explosion_hits: message.word(5),
            team: message.word(6),
        }
    }

    pub fn words(self) -> [i32; 7] {
        [
            self.kind,
            self.x.raw(),
            self.y.raw(),
            self.knockback_percentage,
            self.strength,
            self.report_explosion_hits,
            self.team,
        ]
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn trigger_explosion(
    ctx: &mut GameCtx<'_>,
    sender: TaskId,
    x: Fix16,
    y: Fix16,
    knockback_percentage: i32,
    strength: i32,
    report_explosion_hits: i32,
    team: i32,
) -> Result<(), StepError> {
    let blast = BlastParameters {
        kind: 1,
        x,
        y,
        knockback_percentage,
        strength,
        report_explosion_hits,
        team,
    };
    ctx.round_manager(&mut Message::new(
        sender,
        GameMessageCode::APPLY_EXPLOSION,
        &blast.words(),
    ))
}

pub(crate) fn explosion_knockback(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    knockback_percentage: i32,
    strength: i32,
    x: Fix16,
    y: Fix16,
) -> Result<i32, StepError> {
    let reach = ctx
        .state
        .turn_control
        .damage_multiplier
        .cast_signed()
        .wrapping_mul(strength)
        .wrapping_add(2)
        << 17;
    if reach == 0 {
        return Ok(0);
    }
    let Some(entity) = ctx.tasks.get(id).and_then(TaskData::physics_body) else {
        return Ok(0);
    };
    let (mut dx, mut dy) = (entity.x - x, entity.y - y);
    let scale = entity.blast_impulse_multiplier;
    let distance = normalize(
        &mut dx,
        &mut dy,
        ctx.state.round_initialization.rules.version.logic,
    )
    .ok_or(StepError::Fatal("blast direction normalization"))?
    .raw();
    if distance > reach {
        return Ok(0);
    }
    let blast_attenuation = Fix16::from_raw(reach.wrapping_sub(distance))
        .checked_div(Fix16::from_raw(reach))
        .ok_or(StepError::Fatal("blast distance division"))?;
    let hit = low_i32((i64::from(blast_attenuation.raw()) * i64::from(strength)) >> 16);
    if hit == 0 {
        return Ok(0);
    }
    let axis = |direction: Fix16| {
        let fifth = hit.wrapping_mul(direction.raw()) / 5;
        (Fix16::from_raw(fifth) * scale)
            .raw()
            .wrapping_mul(knockback_percentage)
            / 100
    };
    apply_mass_scaled_impulse(ctx, id, axis(dx), axis(dy), 0)?;
    Ok(hit)
}

/// A silent receiver may also suppress the report for subsequent receivers.
/// The shared packet is modified only when required by that receiver.
pub(crate) enum HitReport {
    FollowVersion,
    SuppressForAll,
    Projectile { explosions_push_all_objects: bool },
}

pub(crate) fn receive_blast(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    message: &mut Message,
    hit_reporting: HitReport,
) -> Result<(), StepError> {
    let retain = ctx
        .state
        .round_initialization
        .rules
        .version
        .retain_explosion_hit_flags();
    let mut blast = BlastParameters::from_message(message);
    match hit_reporting {
        HitReport::Projectile {
            explosions_push_all_objects: false,
        } if !retain => {}
        HitReport::SuppressForAll | HitReport::FollowVersion
            if !retain || matches!(hit_reporting, HitReport::SuppressForAll) =>
        {
            if let Some(flag) = message.words.get_mut(5) {
                *flag = 0;
            }
            blast.report_explosion_hits = 0;
        }
        _ => blast.report_explosion_hits = 0,
    }
    apply_blast(ctx, id, blast)
}

pub(crate) fn handle_physics_object_message(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    message: &mut Message,
) -> Result<(), StepError> {
    match message.kind {
        GameMessageCode::SIMULATION_FRAME_END => Ok(()),
        GameMessageCode::APPLY_EXPLOSION => {
            apply_blast(ctx, id, BlastParameters::from_message(message))
        }
        GameMessageCode::APPLY_KNOCKBACK => {
            if let Some(entity) = ctx.tasks.physics_body_mut(id) {
                entity.motion_lock = entity.motion_lock.max(0);
            }
            let [dx, dy] = crate::messages::Knockback::read(message).impulse;
            apply_mass_scaled_impulse(ctx, id, dx, dy, 0)?;
            Ok(())
        }
        _ => ctx.deliver_task_message(id, message),
    }
}

pub(crate) fn scatter_embers(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    x: Fix16,
    y: Fix16,
    count: i32,
    scale: i32,
) {
    let before = ctx.state.random.rng_streams.effects.state();
    ctx.emit(GameEvent::EmbersScattered {
        source: id,
        x,
        y,
        count,
        scale,
        effects_rng: before,
    });
    for _ in 0..count {
        for _ in 0..4 {
            ctx.effects_random();
        }
    }
}

pub(crate) fn emit_explosion_rings(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    blast: BlastParameters,
) -> Result<(), StepError> {
    let before = ctx.state.random.rng_streams.effects.state();
    let count = blast.strength / 10 + 3;
    for _ in 0..2 {
        for _ in 0..count {
            ctx.effects_random();
        }
    }
    let explosion_caption_variant = if blast.kind == 1 && blast.strength >= 40 {
        let [a, b, _, _] = ctx.effects_random().to_le_bytes();
        Some(
            ctx.state
                .random
                .choose_from_shuffle_bag(4, u16::from_le_bytes([a, b]))
                .ok_or(StepError::Fatal("empty explosion word bag"))?,
        )
    } else {
        None
    };
    ctx.emit(GameEvent::SmokeParticleEmitted {
        source: id,
        blast,
        effects_rng: before,
        explosion_caption_variant,
    });
    Ok(())
}

fn apply_blast(ctx: &mut GameCtx<'_>, id: TaskId, blast: BlastParameters) -> Result<(), StepError> {
    if let Some(entity) = ctx.tasks.physics_body_mut(id) {
        entity.motion_lock = entity.motion_lock.max(0);
    }

    let hit = explosion_knockback(
        ctx,
        id,
        blast.knockback_percentage,
        blast.strength,
        blast.x,
        blast.y,
    )?;
    if let Some(entity) = ctx.tasks.physics_body_mut(id) {
        entity.accumulated_blast_hit_strength =
            entity.accumulated_blast_hit_strength.wrapping_add(hit);
    }
    if blast.report_explosion_hits != 0 {
        let share = hit
            .wrapping_mul(100)
            .checked_div(blast.strength)
            .ok_or(StepError::Fatal("blast report division"))?;
        ctx.round_manager(&mut Message::new(
            id,
            GameMessageCode::REPORT_BLAST_HIT_PERCENTAGE,
            &[share],
        ))?;
    }
    Ok(())
}
