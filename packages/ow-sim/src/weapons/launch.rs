// SPDX-License-Identifier: 0BSD
use ow_types::Fix16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProjectileLaunchParameters {
    pub team: i32,
    pub worm: i32,
    pub x: Fix16,
    pub y: Fix16,
    pub velocity_x: Fix16,
    pub velocity_y: Fix16,
    pub target_pos_x: Fix16,
    pub target_pos_y: Fix16,
    /// Zero for the initial projectile, positive for a secondary fragment.
    pub fragment_index: i32,
    pub launch_bounciness_percent: i32,
    pub fuse_duration_ms: i32,
}

impl ProjectileLaunchParameters {
    pub(crate) fn words(self) -> [i32; 11] {
        [
            self.team,
            self.worm,
            self.x.raw(),
            self.y.raw(),
            self.velocity_x.raw(),
            self.velocity_y.raw(),
            self.target_pos_x.raw(),
            self.target_pos_y.raw(),
            self.fragment_index,
            self.launch_bounciness_percent,
            self.fuse_duration_ms,
        ]
    }
}

use super::{
    WeaponActivationType, WeaponDefinition, air_strike, arrow, melee,
    projectile::{ProjectileLauncherRecord, release_projectile},
};
use crate::{
    GameCtx, GameMessageCode, Message, StepError,
    objects::{
        FlameletLaunchParameters, MinePlacementSettings, spawn_flamelet, spawn_gas_canister,
        spawn_mine,
    },
    physics,
    tasks::{TaskData, TaskId},
};
use ow_types::WeaponCode;

pub fn trigger_nuclear_blast(
    ctx: &mut GameCtx<'_>,
    source: TaskId,
    weapon: WeaponDefinition,
    team: i32,
) -> Result<(), StepError> {
    ctx.round_manager(
        &mut crate::messages::WaterRise {
            pixels: weapon.activation_options_word(),
            seconds: 8,
        }
        .message(source),
    )?;
    ctx.round_manager(&mut Message::new(
        source,
        GameMessageCode::SCREEN_FLASH,
        &[8],
    ))?;
    ctx.emit(crate::GameEvent::Audio(crate::AudioCue::effect(
        7,
        8,
        crate::SoundOrigin::Screen,
    )));
    ctx.round_manager(
        &mut crate::messages::Poison {
            amount: weapon.activation_parameter_word(),
            mask: 2,
            source: team,
        }
        .message(source),
    )?;
    ctx.emit(crate::GameEvent::Audio(crate::AudioCue::effect(
        30,
        5,
        crate::SoundOrigin::Screen,
    )));
    Ok(())
}

pub fn execute_weapon_activation(
    ctx: &mut GameCtx<'_>,
    source: TaskId,
    id: WeaponCode,
    launch: ProjectileLaunchParameters,
) -> Result<(), StepError> {
    let weapon = *ctx
        .state
        .weapons
        .get(id)
        .ok_or(StepError::Fatal("missing fired weapon definition"))?;
    match (weapon.activation_type(), weapon.activation_options_word()) {
        (WeaponActivationType::Crosshair, 1) => {
            for (field, sample, looping) in [(4, 22, false), (3, 23, true)] {
                ctx.emit(crate::GameEvent::Audio(crate::AudioCue {
                    slot: Some((source, field)),
                    action: crate::AudioAction::Start,
                    looping,
                    unless_frame_held: looping,
                    unless_held_in_frame: Some((source, 3)),
                    ..crate::AudioCue::effect(
                        sample,
                        3,
                        crate::SoundOrigin::Object(source, launch.x, launch.y),
                    )
                }));
            }
            let flame_parameters = weapon.effect_words();
            spawn_flamelet(
                ctx,
                FlameletLaunchParameters {
                    x: launch.x,
                    y: launch.y,
                    velocity_x: launch.velocity_x,
                    velocity_y: launch.velocity_y,
                    unknown_launch_word_5: 4,
                    damage: 1,
                    nominal_flame_lifetime_ms: flame_parameters[4],
                    spread_interval_ms: flame_parameters[3],
                    remaining_spread_generations: flame_parameters[2],
                    persists_between_turns: flame_parameters[5],
                    team: launch.team,
                    ..Default::default()
                },
            )?;
            Ok(())
        }
        (WeaponActivationType::Crosshair, 2) => {
            melee::discharge_firearm(ctx, source, weapon, launch)
        }
        (WeaponActivationType::Crosshair, 4) => {
            arrow::spawn_arrow(ctx, weapon.activation_parameter_word(), launch)
        }
        (WeaponActivationType::Crosshair, 3) | (WeaponActivationType::Throw, 2) => {
            let owner = ctx
                .tasks
                .projectile_listener()
                .ok_or(StepError::Fatal("shot without launcher"))?;
            let launch_definition = ProjectileLauncherRecord::from_launch(
                weapon
                    .launch()
                    .ok_or(StepError::Fatal("short launch definition"))?,
            );
            release_projectile(ctx, owner, launch_definition, launch)?;
            Ok(())
        }
        (WeaponActivationType::Throw, 1) => {
            spawn_mine(
                ctx,
                MinePlacementSettings::from_words(weapon.effect_words()[1..9].try_into().unwrap()),
                launch,
                true,
            )?;
            Ok(())
        }
        (WeaponActivationType::Throw, 3) => {
            spawn_gas_canister(ctx, weapon.effect_words()[1..5].try_into().unwrap(), launch)?;
            Ok(())
        }
        (WeaponActivationType::AirStrike, _) => air_strike::launch_strike(ctx, weapon, launch),
        (WeaponActivationType::Spacebar, _) => match weapon.subtype() {
            2 | 9 => melee::melee(ctx, source, weapon, launch),
            3 => melee::spawn_dragon(ctx, weapon, launch),
            16 => {
                if matches!(
                    ctx.tasks
                        .get(source)
                        .and_then(TaskData::physics_body)
                        .map(|entity| entity.object_state_code),
                    Some(120 | 123 | 124 | 125)
                ) {
                    trigger_nuclear_blast(ctx, source, weapon, launch.team)?;
                }
                Ok(())
            }
            17 => {
                let handle = match ctx.tasks.get(source) {
                    Some(TaskData::Worm(worm)) => worm.body.placement_cursor_mask_index,
                    _ => 0,
                };
                let sample = if handle == 0 && ctx.logic() >= 33 {
                    115
                } else {
                    112
                };
                ctx.emit(crate::GameEvent::Audio(crate::AudioCue::effect(
                    sample,
                    3,
                    crate::SoundOrigin::Point(launch.target_pos_x, launch.target_pos_y),
                )));
                if handle != 0 {
                    physics::deploy_girder(
                        ctx,
                        handle,
                        launch.target_pos_x.floor_pixels(),
                        launch.target_pos_y.floor_pixels(),
                    )?;
                    if let Some(record) = ctx.state.worm_mut(launch.team, launch.worm) {
                        record.weighted_turn_time_seconds =
                            record.weighted_turn_time_seconds.wrapping_add(3);
                        record.legacy_weighted_teleport_and_terrain_tool_uses = record
                            .legacy_weighted_teleport_and_terrain_tool_uses
                            .wrapping_add(10);
                    }
                }
                Ok(())
            }
            20 => {
                ctx.round_manager(&mut Message::new(
                    source,
                    GameMessageCode::FREEZE_TEAM,
                    &[launch.team],
                ))?;
                if let Some(record) = ctx.state.worm_mut(launch.team, launch.worm) {
                    record.weighted_turn_time_seconds =
                        record.weighted_turn_time_seconds.wrapping_add(14);
                }
                Ok(())
            }
            21 => ctx.round_manager(
                &mut crate::messages::Earthquake {
                    seconds: 8,
                    team: launch.team,
                }
                .message(source),
            ),
            22 => {
                ctx.round_manager(&mut Message::new(
                    source,
                    GameMessageCode::SCALES_OF_JUSTICE,
                    &[],
                ))?;
                if let Some(TaskData::Worm(worm)) = ctx.tasks.get(source) {
                    let name = worm.name;
                    crate::round_manager::lines::emit_status_reaction(ctx, -21, 23, &name, 1739);
                }
                Ok(())
            }
            24 => {
                ctx.round_manager(
                    &mut crate::messages::WeaponRain {
                        count: 100,
                        interval_ms: 166,
                        weapon: id.0,
                        team: launch.team,
                    }
                    .message(source),
                )?;
                let firing = ctx
                    .tasks
                    .get(source)
                    .and_then(TaskData::physics_body)
                    .is_some_and(|entity| entity.object_state_code == 105);
                if ctx.logic() < 80 || firing {
                    let x = Fix16::from_raw(
                        i32::from(ctx.state.landscape.collision_mask.width()) << 15,
                    );
                    let y = Fix16::from_raw(
                        i32::from(ctx.state.landscape.collision_mask.height()) << 15,
                    );
                    ctx.state.set_camera_target(x, y);
                }
                Ok(())
            }
            // These are transitions of the firing worm's own state machine.
            _ => Ok(()),
        },
        _ => Ok(()),
    }
}

impl ProjectileLaunchParameters {
    pub(crate) fn from_serialized_record(words: [i32; 11]) -> Self {
        let [
            team,
            worm,
            x,
            y,
            velocity_x,
            velocity_y,
            target_pos_x,
            target_pos_y,
            fragment_index,
            launch_bounciness_percent,
            fuse_duration_ms,
        ] = words;
        let [x, y, velocity_x, velocity_y, target_pos_x, target_pos_y] =
            [x, y, velocity_x, velocity_y, target_pos_x, target_pos_y].map(Fix16::from_raw);
        Self {
            team,
            worm,
            x,
            y,
            velocity_x,
            velocity_y,
            target_pos_x,
            target_pos_y,
            fragment_index,
            launch_bounciness_percent,
            fuse_duration_ms,
        }
    }
}
