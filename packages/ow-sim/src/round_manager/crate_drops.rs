// SPDX-License-Identifier: 0BSD

use super::*;
use crate::objects::{
    CrateContents, CrateDropMode, CrateKind, WeightedChoices, create_supply_crate,
};
use crate::physics::{
    NearbyObjects, PlacementEdge, PlacementRngSource, SUPPLY_CRATE_BOUNDS,
    fallback_placement_position, find_placement_position, select_worm_respawn_location,
};

// Historical boosted crate probability weight. See [Sheep Heaven's Gate](https://worms2d.info/index.php?oldid=33805#Extended_options).
const SHEEP_HEAVEN_CRATE_WEIGHT: i32 = 400;

fn eligible_for_crate_reward(
    state: &RoundSimulationState,
    team: i32,
    kind: i32,
    after_turn_completed: bool,
) -> bool {
    let Some(row) = state.team(team) else {
        return false;
    };
    let Some(inventory) = state.teams.inventories.get(row.alliance_index) else {
        return false;
    };
    let index = usize::try_from(kind).expect("known weapon kind");
    let delay = inventory.weapon_delay_turns_or_lock[index];
    let time = if after_turn_completed && state.teams.alliance_turn_counts[row.alliance_index] != 0
    {
        1
    } else {
        0
    };
    if delay.cast_unsigned() > time {
        return false;
    }

    state.usable_weapon_ammo(team, kind) >= 0
}

fn sheep_heaven_boosts_crate_probability(state: &RoundSimulationState, kind: i32) -> bool {
    if state.random.sheep_heaven_enabled == 0
        || state
            .round_initialization
            .rules
            .extended
            .sheep_heavens_gate_flags
            & 4
            == 0
    {
        return false;
    }
    matches!(kind, 23..=25 | 50)
        || (kind == 5 && state.round_initialization.rules.version.logic.0 >= 490)
}

fn weighted_crate_weapon_choices(
    state: &RoundSimulationState,
    team: i32,
    crate_kind: CrateKind,
    super_weapons_only: bool,
) -> WeightedChoices {
    let mut list = WeightedChoices::default();
    let logic = state.round_initialization.rules.version.logic.0;
    let excluded_sheep_weapon =
        25 - i32::from(state.round_initialization.rules.base.aqua_sheep_enabled != 0);
    for weapon in state.weapons.weapon_definitions().iter().skip(1) {
        let kind = weapon.id.0;
        if crate::weapons::is_super(
            usize::try_from(kind).expect("known weapon kind"),
            state.participants.select_worm_counts_as_super_weapon,
        ) != super_weapons_only
        {
            continue;
        }
        let count = if super_weapons_only {
            let weight = weapon.crate_probability_weight();
            if weight == 0 || (logic >= 406 && !eligible_for_crate_reward(state, team, kind, true))
            {
                continue;
            }
            if logic >= 406 && sheep_heaven_boosts_crate_probability(state, kind) {
                if logic >= 490 {
                    weight.wrapping_mul(4)
                } else {
                    SHEEP_HEAVEN_CRATE_WEIGHT
                }
            } else {
                weight
            }
        } else {
            if (crate_kind == CrateKind::Weapon) == (kind >= 62)
                || kind == excluded_sheep_weapon
                || !eligible_for_crate_reward(state, team, kind, logic >= 406)
            {
                continue;
            }
            if sheep_heaven_boosts_crate_probability(state, kind) {
                SHEEP_HEAVEN_CRATE_WEIGHT
            } else {
                weapon.crate_probability_weight()
            }
        };
        list.add_weighted(kind, count);
    }
    list
}

fn initialize_weapon_entry(
    ctx: &mut GameCtx<'_>,
    choices: &WeightedChoices,
    contents: &mut CrateContents,
) -> bool {
    if ctx
        .state
        .round_initialization
        .rules
        .extended
        .undetermined_crates
        != 0
    {
        if choices.is_empty() {
            return false;
        }
        contents.undetermined_reward_mode = 1;
        let count = choices.len();
        contents.candidate_count = i32::try_from(count).expect("70 weapons");
        contents.weighted_crate_weapon_choices[..count].copy_from_slice(choices.entries());
        true
    } else {
        // Fixed crates spend the loot roll even when no reward is eligible.
        let Some(kind) = choices.pick(ctx.game_random() >> 8) else {
            return false;
        };
        contents.set_fixed_weapon(WeaponCode(kind), &ctx.state.weapons);
        true
    }
}

pub(super) fn release_supply_crate(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    team: i32,
    announce_drop: bool,
) -> Result<bool> {
    if team == 0
        || ctx.state.transient.crates_on_map
            >= u32::from(
                ctx.state
                    .round_initialization
                    .rules
                    .extended
                    .maximum_crates_on_map,
            )
    {
        return Ok(false);
    }
    let [_, _, a, b] = ctx.game_random().to_le_bytes();
    let Some(rolled_category_code) = ctx
        .state
        .random
        .choose_from_shuffle_bag(3, u16::from_le_bytes([a, b]))
    else {
        return Ok(false);
    };
    let crate_kind = CrateKind::from_code(rolled_category_code.cast_signed())
        .ok_or(StepError::Fatal("invalid crate token"))?;
    if crate_kind == CrateKind::NoCrate {
        return Ok(false);
    }
    let Some((x, y)) = find_placement_position(
        ctx,
        PlacementEdge::Top,
        NearbyObjects::Avoid,
        SUPPLY_CRATE_BOUNDS,
        PlacementRngSource::Match,
    )?
    else {
        return Ok(false);
    };
    let mut contents = CrateContents {
        requested_spawn_x: x,
        requested_spawn_y: y,
        ..CrateContents::default()
    };
    let turn = &ctx.state.turn;
    let super_weapon_crate = turn.regular_weapon_and_utility_crate_count
        >= 5i32.wrapping_mul(turn.super_weapon_crate_count.wrapping_add(1))
        && ctx
            .state
            .round_initialization
            .rules
            .base
            .super_weapons_enabled
            != 0
        && ctx
            .state
            .frame
            .0
            .wrapping_sub(turn.last_super_weapon_crate_frame)
            > 9000
        && ctx.game_random() & 0x7_0000 == 0;
    if super_weapon_crate {
        let list = weighted_crate_weapon_choices(ctx.state, team, crate_kind, true);
        if !initialize_weapon_entry(ctx, &list, &mut contents) {
            return Ok(false);
        }
        contents.kind = CrateKind::Weapon;
        ctx.state.turn.super_weapon_crate_count =
            ctx.state.turn.super_weapon_crate_count.wrapping_add(1);
        ctx.state.turn.last_super_weapon_crate_frame = ctx.state.frame.0;
    } else if crate_kind == CrateKind::Health {
        if ctx.state.turn.turns_until_sudden_death != 0 || ctx.state.turn.sudden_death != 0 {
            return Ok(false);
        }
        contents.kind = CrateKind::Health;
        contents.health_crate_energy = i32::from(
            ctx.state
                .round_initialization
                .rules
                .base
                .health_crate_energy,
        );
    } else {
        if matches!(crate_kind, CrateKind::Weapon | CrateKind::Utility) {
            let list = weighted_crate_weapon_choices(ctx.state, team, crate_kind, false);
            if !initialize_weapon_entry(ctx, &list, &mut contents) {
                return Ok(false);
            }
            contents.kind = crate_kind;
        }
        ctx.state.turn.regular_weapon_and_utility_crate_count = ctx
            .state
            .turn
            .regular_weapon_and_utility_crate_count
            .wrapping_add(1);
    }
    if announce_drop {
        let list = match contents.kind {
            CrateKind::Health => 1742,
            CrateKind::Utility => 1741,
            _ => 1691,
        };
        lines::random(ctx, 23, list);
    }
    if contents.kind != CrateKind::Health {
        ctx.emit(GameEvent::Sound {
            source: id,
            id: 81,
            x: 0,
            y: 0,
        });
    }
    let entry = if y <= Fix16::from_pixels(-100) {
        CrateDropMode::OpenParachute
    } else {
        CrateDropMode::DelayedParachute
    };
    create_supply_crate(ctx, id, contents, entry)?;
    ctx.state.turn.crate_drop_occurred_since_input_poll = 1;
    ctx.state.delay_turn_resolution(12);
    Ok(true)
}

pub(super) fn update_crate_shower_utility(ctx: &mut GameCtx<'_>, id: TaskId) -> Result {
    if ctx.logic() < 484 {
        ctx.state.delay_turn_resolution(12);
    }
    let turn = &mut ctx.state.turn;
    turn.crate_shower_utility_drop_timer_ms =
        turn.crate_shower_utility_drop_timer_ms.wrapping_sub(20);
    if turn.crate_shower_utility_drop_timer_ms > 0 {
        return Ok(());
    }
    turn.crate_shower_utility_drop_timer_ms = 4000;

    let Some((x, y)) = find_placement_position(
        ctx,
        PlacementEdge::Bottom,
        NearbyObjects::Avoid,
        SUPPLY_CRATE_BOUNDS,
        PlacementRngSource::Match,
    )?
    else {
        ctx.state.turn.remaining_crate_shower_utility_crates = 0;
        return Ok(());
    };
    let [_, a, b, _] = ctx.game_random().to_le_bytes();
    let shower_weapon_code = ctx
        .state
        .random
        .choose_from_shuffle_bag(2, u16::from_le_bytes([a, b]))
        .ok_or(StepError::Fatal("empty crate shower weapon bag"))?
        .cast_signed();
    let weapon = ctx
        .state
        .weapons
        .get(WeaponCode(shower_weapon_code))
        .ok_or(StepError::Fatal("crate shower weapon lies outside table"))?;
    let contents = if ctx
        .state
        .round_initialization
        .rules
        .extended
        .undetermined_crates
        != 0
    {
        CrateContents {
            kind: if shower_weapon_code >= 62 {
                CrateKind::Utility
            } else {
                CrateKind::Weapon
            },
            undetermined_reward_mode: 2,
            requested_spawn_x: x,
            requested_spawn_y: y,
            ..CrateContents::default()
        }
    } else {
        CrateContents {
            kind: CrateKind::Weapon,
            weapon_id: shower_weapon_code,
            weapon_ammo: weapon.crate_ammo(),
            requested_spawn_x: x,
            requested_spawn_y: y,
            ..CrateContents::default()
        }
    };
    create_supply_crate(ctx, id, contents, CrateDropMode::DelayedParachute)?;
    ctx.state.turn.remaining_crate_shower_utility_crates = ctx
        .state
        .turn
        .remaining_crate_shower_utility_crates
        .wrapping_sub(1);
    Ok(())
}

pub(crate) fn rubberworm_crate_shower(ctx: &mut GameCtx<'_>, id: TaskId) -> Result {
    let early = ctx
        .state
        .round_initialization
        .rules
        .version
        .legacy_rubberworm_emulation;
    let occupied = ctx.tasks.physics().any(|(id, entity)| {
        let crate_entity = if early {
            entity.layer == 11
        } else {
            ctx.tasks
                .get(id)
                .is_some_and(|task| task.native_class_code() == 15)
        };
        crate_entity && (entity.velocity_x != Fix16::ZERO || entity.velocity_y != Fix16::ZERO)
    });
    if occupied {
        return Ok(());
    }
    let next = super::turn::select_next_team(ctx.state, super::turn::CursorUpdate::SaveCurrent);
    if next == 0 {
        return Ok(());
    }
    let count = ctx
        .state
        .round_initialization
        .rules
        .extended
        .rubberworm_crate_rate;
    if (ctx.state.round_initialization.rules.version.emulation < 19 && !early) || count == 0 {
        release_supply_crate(ctx, id, next, true)?;
    } else {
        for _ in 0..count {
            release_supply_crate(ctx, id, next, early)?;
        }
    }
    Ok(())
}

pub(super) fn timeout_point(ctx: &mut GameCtx<'_>) -> Result<(Fix16, Fix16)> {
    if ctx.logic() >= 2 {
        return select_worm_respawn_location(ctx, PlacementRngSource::Match);
    }
    for nearby_objects in [NearbyObjects::Avoid, NearbyObjects::Allow] {
        if let Some(point) = find_placement_position(
            ctx,
            PlacementEdge::Bottom,
            nearby_objects,
            SUPPLY_CRATE_BOUNDS,
            PlacementRngSource::Match,
        )? {
            return Ok(point);
        }
    }
    fallback_placement_position(ctx, PlacementRngSource::Match)
}
