// SPDX-License-Identifier: 0BSD
use crate::{
    AudioAction, AudioClip, AudioCue, GameCtx, GameEvent, GameMessageCode, Message, SoundOrigin,
    StepError,
    objects::{CrateKind, Object, collect_supply_crate},
    tasks::{TaskData, TaskId},
};

fn give_weapon(
    ctx: &mut GameCtx<'_>,
    source: TaskId,
    team: i32,
    slot: i32,
    weapon: usize,
    amount: i32,
) -> Result<(), StepError> {
    let Some(row) = ctx.state.team(team) else {
        return Ok(());
    };
    let alliance = row.alliance_index;
    let instant = ctx
        .state
        .round_initialization
        .rules
        .extended
        .expedite_instant_utilities
        != 0
        && weapon >= 67
        && (row.worm_in_control == 0
            || (ctx.logic() >= 484 && ctx.state.teams.manual_worm_placement_phase_pending));
    let inventory = &mut ctx.state.teams.inventories[alliance];
    if instant {
        if inventory.weapon_delay_turns_or_lock[weapon] == 0 {
            ctx.round_manager(&mut Message::new(
                source,
                GameMessageCode::UTILITY_ACTIVATED,
                &[team, slot, i32::try_from(weapon).unwrap()],
            ))?;
        }
    } else if inventory.weapon_ammo_counts[weapon] >= 0 {
        inventory.weapon_ammo_counts[weapon] = if amount >= 0 {
            inventory.weapon_ammo_counts[weapon].wrapping_add(amount)
        } else {
            -1
        };
    }
    Ok(())
}

pub(crate) fn collect_crates_at(
    ctx: &mut GameCtx<'_>,
    collector: TaskId,
    team: i32,
    slot: i32,
) -> Result<i32, StepError> {
    let mut picked = 0;
    while collect_crate_at(ctx, collector, team, slot)?.is_some() {
        picked += 1;
        if ctx.logic() < 434 {
            break;
        }
    }
    Ok(picked)
}

pub(crate) fn collect_crate_at(
    ctx: &mut GameCtx<'_>,
    collector: TaskId,
    team: i32,
    slot: i32,
) -> Result<Option<bool>, StepError> {
    let Some(entity) = ctx.tasks.get(collector).and_then(TaskData::physics_body) else {
        return Ok(None);
    };
    let (x, y) = (entity.x, entity.y);
    let voice = ctx
        .state
        .team(team)
        .map_or(17, |row| 17 + i32::from(row.team_colour_index));
    {
        let found = ctx.tasks.physics().find_map(|(id, entity)| {
            if id == collector
                || !matches!(entity.layer, 11 | 12)
                || (x - entity.x).raw().wrapping_abs() >= 0x200000
                || (y - entity.y).raw().wrapping_abs() >= 0x200000
            {
                return None;
            }
            match ctx.tasks.get(id) {
                Some(TaskData::Object(Object::SupplyCrate(krate)))
                    if !krate.crate_destruction_started =>
                {
                    Some(id)
                }
                _ => None,
            }
        });
        let Some(id) = found else {
            return Ok(None);
        };
        let Some(krate) = collect_supply_crate(ctx, id)? else {
            return Ok(None);
        };
        let source = SoundOrigin::Object(collector, x, y);
        let pickup_voice_line = AudioClip::Speech { team, category: 7 };
        let uses_russian_voice_pack = usize::try_from(team.wrapping_sub(1))
            .ok()
            .and_then(|index| ctx.state.round_initialization.russian_voice_pack.get(index))
            .copied()
            .unwrap_or(false);
        if krate.kind != CrateKind::DonorCard && ctx.logic() >= 35 && uses_russian_voice_pack {
            ctx.emit(GameEvent::Audio(AudioCue::effect(124, 8, source)));
            ctx.emit(GameEvent::Audio(AudioCue {
                clip: pickup_voice_line,
                priority: 8,
                source,
                ..AudioCue::default()
            }));
        } else {
            ctx.emit(GameEvent::Audio(AudioCue {
                clip: if krate.kind == CrateKind::DonorCard {
                    AudioClip::Effect(21)
                } else {
                    pickup_voice_line
                },
                action: AudioAction::Start,
                slot: Some((collector, super::sound::ENTITY_SOUND_SLOT)),
                priority: 0,
                source,
                ..AudioCue::default()
            }));
        }
        let taken = match krate.kind {
            CrateKind::Weapon | CrateKind::Utility => {
                if let Ok(weapon @ 0..=70) = usize::try_from(krate.weapon_id) {
                    give_weapon(ctx, collector, team, slot, weapon, krate.weapon_ammo)?;
                    let words = [
                        team,
                        1,
                        0,
                        0,
                        voice,
                        5,
                        krate.weapon_id,
                        0,
                        krate.weapon_ammo,
                        0,
                        1,
                    ];
                    ctx.round_manager(&mut Message::new(
                        collector,
                        GameMessageCode::HUD_STATUS_MESSAGE,
                        &words,
                    ))?;
                }
                1
            }
            CrateKind::Health => {
                let waits = ctx.logic() >= 31;
                if let Some(record) = ctx.state.worm_mut(team, slot)
                    && (!waits || record.health >= record.unsettled_damage.cast_signed())
                {
                    record.health = record.health.wrapping_add(krate.health_crate_energy);
                    let words = [0, 0, 0, 0, voice, 3, 0, 0, krate.health_crate_energy];
                    ctx.round_manager(&mut Message::new(
                        collector,
                        GameMessageCode::HUD_STATUS_MESSAGE,
                        &words,
                    ))?;
                }
                2
            }
            CrateKind::DonorCard => {
                for (weapon, &amount) in krate
                    .donor_card_ammo
                    .iter()
                    .enumerate()
                    .filter(|&(_, &amount)| amount != 0)
                {
                    give_weapon(ctx, collector, team, slot, weapon, amount)?;
                    if let Some(donor) = ctx.state.team(krate.donor_team) {
                        let alliance = donor.alliance_index;
                        ctx.state.teams.inventories[alliance].weapon_ammo_counts[weapon] = 0;
                    }
                    let shown = i32::from(ctx.logic() < 94 || amount >= 0);
                    let words = [
                        team,
                        1,
                        0,
                        0,
                        voice,
                        5,
                        i32::try_from(weapon).unwrap(),
                        0,
                        amount,
                        0,
                        shown,
                    ];
                    ctx.round_manager(&mut Message::new(
                        collector,
                        GameMessageCode::HUD_STATUS_MESSAGE,
                        &words,
                    ))?;
                }
                5
            }
            _ => 0,
        };
        ctx.round_manager(
            &mut crate::messages::CratePickup {
                team,
                slot,
                kind: taken,
            }
            .message(collector),
        )?;
        if let Some(record) = ctx.state.worm_mut(team, slot) {
            let count = match taken {
                1 => Some(&mut record.weapon_crates_collected),
                2 => Some(&mut record.health_crates_collected),
                5 => Some(&mut record.donor_cards_collected),
                _ => None,
            };
            if let Some(count) = count {
                *count = count.wrapping_add(1);
            }
        }
        ctx.round_manager(
            &mut crate::messages::CrateBonus {
                points: krate.bonus_points,
                extra_seconds: krate.bonus_turn_time_seconds,
            }
            .message(collector),
        )?;
        if taken == 0 {
            return Ok(None);
        }
        Ok(Some(
            (matches!(krate.kind, CrateKind::Weapon | CrateKind::Utility) && krate.weapon_id == 69)
                || (krate.kind == CrateKind::DonorCard && krate.donor_card_ammo[69] != 0),
        ))
    }
}
