// SPDX-License-Identifier: 0BSD
use super::{
    Worm, WormState as S,
    runtime::{GodWormsImmunity, commit, consume_worm_energy, record},
};
use crate::{
    GameCtx, GameMessageCode, Message, StepError,
    physics::{self, BlastParameters},
    tasks::TaskId,
};
use ow_math::{Angle, cosine, sine};
use ow_types::Fix16;

fn immune(state: S) -> bool {
    matches!(
        state,
        S::CollapsedOnTerrain
            | S::DeathState131
            | S::Drowning
            | S::Kamikaze
            | S::SuicideBomber
            | S::Dead
    )
}

fn damage_blocked_by_phasing(ctx: &GameCtx<'_>, worm: &Worm, attacker_team: i32) -> bool {
    let Some(attacker) = ctx.state.team(attacker_team) else {
        return false;
    };
    let rules = &ctx.state.round_initialization.rules.extended;
    (if attacker.alliance_index == worm.alliance {
        rules.allied_worm_phasing
    } else {
        rules.enemy_worm_phasing
    }) >= 3
}

fn blast_reaches_rope(worm: &Worm, logic: i32, blast: BlastParameters) -> bool {
    let entity = &worm.entity;
    if !entity.rope_attached {
        return false;
    }
    let reach = blast.strength.wrapping_add(2) << 17;
    if reach == 0 {
        return false;
    }
    let near = |x: Fix16, y: Fix16| {
        let distance = (x - blast.x)
            .raw()
            .wrapping_abs()
            .wrapping_add((y - blast.y).raw().wrapping_abs());
        distance < reach && (logic < 153 || distance >= 0)
    };
    let (mut x, mut y, mut angle) = (entity.rope_anchor_x, entity.rope_anchor_y, 0_u16);
    for step in entity
        .rope_trace_steps
        .iter()
        .take(usize::try_from(entity.rope_trace_step_count).unwrap_or_default())
    {
        if near(x, y) {
            return true;
        }
        let [lo, hi, ..] = step.heading_delta.to_le_bytes();
        angle = angle.wrapping_add(u16::from_le_bytes([lo, hi]));
        x += sine(Angle(angle)) * Fix16::from_pixels(8);
        y -= cosine(Angle(angle)) * Fix16::from_pixels(8);
    }
    near(entity.x, entity.y)
}

pub(super) fn explosion(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    msg: &mut Message,
) -> Result<(), StepError> {
    let blast = BlastParameters::from_message(msg);
    let (entry_pos_x, entry_pos_y) = (worm.entity.x, worm.entity.y);
    if immune(worm.state()) || damage_blocked_by_phasing(ctx, worm, blast.team) {
        return Ok(());
    }
    let logic = ctx.logic();
    if msg.kind == GameMessageCode::GUN_IMPACT_TERRAIN_EFFECT {
        if blast_reaches_rope(worm, logic, blast) {
            worm.replace_runtime_state(S::RopeRoll, ctx, id)?;
        }
        return Ok(());
    }
    let frozen = worm.state() == S::Frozen;
    let old_speed_x = worm.entity.velocity_x;
    if !frozen
        && ctx
            .state
            .round_initialization
            .rules
            .extended
            .explosions_trigger_fall_damage
            != 0
    {
        worm.body.fall_damage_scale =
            i32::from(ctx.state.round_initialization.rules.base.fall_damage_scale);
    }
    if logic < 217 && worm.state() == S::Teleporting {
        worm.replace_runtime_state(S::UncontrolledFlight, ctx, id)?;
    }
    crate::worms::runtime::with_committed(ctx, id, worm, |ctx| {
        physics::handle_physics_object_message(ctx, id, msg)?;
        Ok(())
    })?;
    let hit = worm.entity.accumulated_blast_hit_strength;
    worm.entity.accumulated_blast_hit_strength = 0;
    if frozen {
        worm.entity.velocity_x = if logic >= 499 {
            old_speed_x
        } else {
            Fix16::ZERO
        };
        return Ok(());
    }
    if blast_reaches_rope(worm, logic, blast) {
        worm.replace_runtime_state(S::RopeRoll, ctx, id)?;
    }
    if hit == 0 {
        return Ok(());
    }
    worm.body.idle_reaction_damage_total = worm.body.idle_reaction_damage_total.wrapping_add(hit);
    let half = worm.entity.legacy_water_effects_flag;
    let hit = if half { hit / 2 + 1 } else { hit };
    physics::emit_loose_particles(ctx, id, hit, entry_pos_x, entry_pos_y, blast.x, blast.y)?;
    let scaled = hit.wrapping_mul(ctx.state.turn_control.damage_multiplier.cast_signed());
    consume_worm_energy(ctx, id, worm, scaled, GodWormsImmunity::Respect)?;
    if !half {
        let x = worm.entity.velocity_x.raw();
        let speed = x
            .wrapping_abs()
            .wrapping_add(worm.entity.velocity_y.raw().wrapping_abs());
        worm.replace_runtime_state(
            if speed >= 0x70000 {
                S::UncontrolledRoll
            } else {
                S::UncontrolledFlight
            },
            ctx,
            id,
        )?;
        if x.wrapping_abs() > 0x6666 {
            worm.facing = x.signum();
        }
    }
    Ok(())
}

pub(super) fn strike(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    msg: &mut Message,
) -> Result<(), StepError> {
    let impact = crate::messages::Knockback::read(msg);
    if damage_blocked_by_phasing(ctx, worm, impact.team) {
        return Ok(());
    }
    let frozen = worm.state() == S::Frozen;
    let old_speed_x = worm.entity.velocity_x;
    let kind = impact.kind;
    let (entry_pos_x, entry_pos_y) = (worm.entity.x, worm.entity.y);
    if !frozen {
        if worm.body.knockback_message_handled_this_frame != 0 {
            return Ok(());
        }
        worm.body.knockback_message_handled_this_frame = 1;
        if kind == 6 {
            worm.body.hit_by_baseball_bat = 1;
        }
        if immune(worm.state()) {
            return Ok(());
        }
    } else {
        worm.local_sound_cue(ctx, id, 106, Fix16::ONE, false);
    }
    crate::worms::runtime::with_committed(ctx, id, worm, |ctx| {
        physics::handle_physics_object_message(ctx, id, msg)?;
        Ok(())
    })?;
    if frozen {
        worm.entity.velocity_x = if ctx.logic() >= 499 {
            old_speed_x
        } else {
            Fix16::ZERO
        };
        return Ok(());
    }
    if ctx
        .state
        .round_initialization
        .rules
        .extended
        .explosions_trigger_fall_damage
        != 0
        && (ctx.logic() < 144 || kind != 10)
    {
        worm.body.fall_damage_scale =
            i32::from(ctx.state.round_initialization.rules.base.fall_damage_scale);
    }
    let mut hit = impact.damage;
    worm.body.idle_reaction_damage_total = worm.body.idle_reaction_damage_total.wrapping_add(hit);
    match kind {
        0 | 4..=6 | 8 => {
            worm.body.fall_damage_scale =
                i32::from(ctx.state.round_initialization.rules.base.fall_damage_scale)
        }
        1 => worm.body.fire_hit_dust_emission_rate = Fix16::FIXED16_UNIT_RAW,
        2 | 7 => {
            worm.body.burst_hit_count = worm.body.burst_hit_count.wrapping_add(1);
            if worm.body.burst_hit_count <= 0 {
                return Ok(());
            }
            hit /= worm.body.burst_hit_count;
        }
        _ => {}
    }
    let frame = ctx.state.frame.0.cast_signed();
    if frame.wrapping_sub(worm.body.last_strike_voice_frame) >= 25 {
        let draw = ctx.game_random();
        worm.say(
            ctx,
            id,
            worm.team_speech_line(38 + (draw & 255).cast_signed() % 3),
        );
        worm.body.last_strike_voice_frame = frame;
    }
    if !worm.entity.legacy_water_effects_flag {
        worm.replace_runtime_state(
            match kind {
                1 => S::Sliding,
                9 => S::UncontrolledRoll,
                _ => S::UncontrolledFlight,
            },
            ctx,
            id,
        )?;
    }
    if hit == 0 && kind != 10 {
        return Ok(());
    }
    if worm.entity.legacy_water_effects_flag {
        hit = hit / 2 + 1;
    }
    physics::emit_loose_particles(
        ctx,
        id,
        hit,
        entry_pos_x,
        entry_pos_y,
        impact.origin[0],
        impact.origin[1],
    )?;
    if kind == 10 {
        let health = record(ctx, worm).health;
        let percent = impact.damage;
        hit = if percent != 0 && health == 1 {
            1
        } else {
            health.wrapping_mul(percent) / 100
        };
    }
    let scaled = if kind == 10 {
        hit
    } else {
        hit.wrapping_mul(ctx.state.turn_control.damage_multiplier.cast_signed())
    };
    consume_worm_energy(ctx, id, worm, scaled, GodWormsImmunity::Respect)
}
pub(super) fn emit_status_reaction(ctx: &mut GameCtx<'_>, worm: &Worm, trigger: i32, list: i32) {
    let team = &ctx.state.teams.roster[usize::from(worm.team - 1)];
    if team.is_playing_team() {
        crate::round_manager::lines::emit_status_reaction(
            ctx,
            trigger,
            17 + i32::from(team.team_colour_index),
            &worm.name,
            list,
        );
    }
}

fn remove_from_bag(bag: &mut [u32], count: &mut usize, slot: u32) -> bool {
    if let Some(index) = bag[..*count].iter().position(|&entry| entry == slot) {
        bag.copy_within(index + 1..*count, index);
        *count -= 1;
        true
    } else {
        false
    }
}

pub(super) fn destroy(ctx: &mut GameCtx<'_>, id: TaskId, worm: &Worm) -> Result<(), StepError> {
    ctx.state.handles.release(worm.handle);
    super::runtime::record_mut(ctx.state, worm).weapon_action_in_progress = 0;
    if worm.body.drowning_registered != 0 {
        ctx.state.transient.registered_drowning_worm_count = ctx
            .state
            .transient
            .registered_drowning_worm_count
            .wrapping_sub(1);
    }
    let logic = ctx.logic();
    if logic >= 93 {
        let row = &mut ctx.state.teams.roster[usize::from(worm.team - 1)];
        let slot = u32::from(worm.slot);
        if !remove_from_bag(
            &mut row.worm_selection_bag,
            &mut row.worm_selection_bag_size,
            slot,
        ) {
            remove_from_bag(
                &mut row.spent_worm_selection_bag,
                &mut row.spent_worm_selection_count,
                slot,
            );
        }
        if row.worm_selection_bag_size == 0 {
            row.worm_selection_bag[..row.spent_worm_selection_count]
                .copy_from_slice(&row.spent_worm_selection_bag[..row.spent_worm_selection_count]);
            row.worm_selection_bag_size = row.spent_worm_selection_count;
            row.spent_worm_selection_count = 0;
        }
    }
    let all = ctx.state.round_initialization.rules.version.emulation >= 35 && logic >= 59;
    if let Some(collision_pairs) = &mut ctx.state.rubberworm_collision_pair_history {
        let key = 16 * u16::from(worm.team) + u16::from(worm.slot);
        let count = if all { collision_pairs.len() } else { 20 };
        for (first, second, _) in &mut collision_pairs[..count] {
            if *first == key {
                *first = 0;
            }
            if *second == key {
                *second = 0;
            }
        }
    }
    use super::sound::{
        self, ENTITY_SOUND_SLOT, JETPACK_HORIZONTAL_LOOP_SLOT, JETPACK_VERTICAL_LOOP_SLOT,
        WEAPON_ACTION_SOUND_SLOT, WORM_VOICE_SOUND_SLOT,
    };
    for field in [
        WEAPON_ACTION_SOUND_SLOT,
        WORM_VOICE_SOUND_SLOT,
        JETPACK_HORIZONTAL_LOOP_SLOT,
        JETPACK_VERTICAL_LOOP_SLOT,
        ENTITY_SOUND_SLOT,
    ] {
        sound::slot(ctx, id, field, crate::AudioAction::Stop);
    }
    ctx.despawn_subtree(id);
    Ok(())
}

pub(super) fn drown(ctx: &mut GameCtx<'_>, id: TaskId, worm: &mut Worm) -> Result<(), StepError> {
    let health = record(ctx, worm).health;
    if ctx.logic() >= 224 && health != 0 {
        consume_worm_energy(ctx, id, worm, health, GodWormsImmunity::Bypass)?;
    }
    emit_status_reaction(ctx, worm, -5, 1698);
    crate::worms::runtime::with_committed(ctx, id, worm, |ctx| {
        ctx.round_manager(&mut Message::new(id, GameMessageCode::WORM_DEATH, &[]))?;
        Ok(())
    })?;
    worm.replace_runtime_state(S::Dead, ctx, id)?;
    commit(ctx, id, worm.clone())?;
    destroy(ctx, id, worm)
}

fn donor_card(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &Worm,
    x: Fix16,
    y: Fix16,
) -> Result<bool, StepError> {
    let state = &*ctx.state;
    if state.round_initialization.rules.base.donor_cards_enabled == 0
        || state.turn.round_finished != 0
        || crate::round_manager::round_finished(state)
    {
        return Ok(false);
    }
    for (index, row) in state.teams.roster.iter().enumerate() {
        if row.alliance_index == worm.alliance
            && row.worms.iter().filter(|w| w.state() != S::Dead).count()
                > usize::from(index == usize::from(worm.team - 1))
        {
            return Ok(false);
        }
    }
    let team = i32::from(worm.team);
    let mut contents = crate::objects::CrateContents {
        donor_team: team,
        requested_spawn_x: x,
        requested_spawn_y: y,
        kind: crate::objects::CrateKind::DonorCard,
        ..Default::default()
    };
    let mut count = 0;
    for weapon in 1..contents.donor_card_ammo.len() {
        if weapon < 62
            && !crate::weapons::is_super(
                weapon,
                state.participants.select_worm_counts_as_super_weapon,
            )
        {
            continue;
        }
        if ctx.logic() >= 94
            && !state
                .teams
                .inventories
                .iter()
                .enumerate()
                .any(|(index, inventory)| {
                    index != worm.alliance && inventory.weapon_ammo_counts[weapon] >= 0
                })
        {
            continue;
        }
        let amount = state.usable_weapon_ammo(team, i32::try_from(weapon).unwrap());
        contents.donor_card_ammo[weapon] = amount;
        if ctx.logic() < 55 || amount != 0 {
            count += 1;
        }
    }
    if count == 0 {
        return Ok(false);
    }
    crate::round_manager::lines::emit_status_reaction(ctx, -20, 23, &worm.name, 1736);
    crate::objects::create_supply_crate(
        ctx,
        id,
        contents,
        crate::objects::CrateDropMode::DelayedParachute,
    )?;
    Ok(true)
}
pub(super) fn die(ctx: &mut GameCtx<'_>, id: TaskId, worm: &mut Worm) -> Result<(), StepError> {
    let special = matches!(worm.state(), S::Kamikaze | S::SuicideBomber);
    if !special {
        let (x, y) = (worm.entity.x, worm.entity.y);
        let team = i32::from(worm.team);
        crate::worms::runtime::with_committed(ctx, id, worm, |ctx| {
            physics::trigger_explosion(ctx, id, x, y + Fix16::from_pixels(10), 100, 30, 0, team)?;
            Ok(())
        })?;
        let name_len = ow_types::bytes_before_nul(&worm.name).len();
        let spread = i32::try_from(name_len / 12 + 1).unwrap();
        for n in -spread..=spread {
            physics::emit_explosion_rings(
                ctx,
                id,
                BlastParameters {
                    x: x + Fix16::from_pixels(n * 24),
                    y: y - Fix16::from_pixels(33),
                    strength: 5,
                    ..BlastParameters::default()
                },
            )?;
        }
        if !donor_card(ctx, id, worm, x, y)? {
            crate::objects::create_worm_gravestone(ctx, team, x, y, worm.facing)?;
        }
        ctx.state.delay_turn_resolution(12);
    }
    let health = record(ctx, worm).health;
    if health != 0 {
        consume_worm_energy(ctx, id, worm, health, GodWormsImmunity::Bypass)?;
    }
    let trigger = if worm.state() == S::DeathState131 {
        -5
    } else {
        -3
    };
    worm.replace_runtime_state(S::Dead, ctx, id)?;
    emit_status_reaction(ctx, worm, trigger, 1695);
    commit(ctx, id, worm.clone())?;
    destroy(ctx, id, worm)
}
