// SPDX-License-Identifier: 0BSD
mod effects;
mod entity;
mod fire;
mod gas;
mod gas_canister;
mod gravestone;
mod mine;
mod placement;
pub(crate) mod runtime;
mod supply_crate;
mod weighted_choices;

use crate::sprite_wire::SpriteCodec;
use crate::state::{ReloadError, stream::Reader};
use crate::{
    RoundWorld,
    init::StartError,
    sync::ByteSink,
    tasks::{TaskData, TaskId},
};
pub use effects::{EffectEvent, FlameSmoke, SoundSlotAction, WaterBubbleSizeSampling};
use entity::write_words;
pub use entity::{PhysicsObjectState, RopeTraceStep};
pub use fire::{Flamelet, FlameletLaunchParameters};
pub(crate) use fire::{spawn_fire_spread, spawn_flamelet};
pub use gas::PoisonGasCloud;
pub(crate) use gas::spawn_gas;
pub use gas_canister::GasCanister;
pub(crate) use gas_canister::spawn_gas_canister;
pub use gravestone::Gravestone;
pub(crate) use gravestone::create_worm_gravestone;
pub(crate) use mine::spawn_mine;
pub use mine::{Mine, MinePlacementSettings};
use ow_math::LinearCongruentialRng;
use ow_types::Fix16;
pub use supply_crate::{CrateContents, CrateDropMode, CrateKind, SupplyCrate};
pub(crate) use supply_crate::{collect_supply_crate, create_supply_crate};
pub use weighted_choices::WeightedChoices;
pub(crate) use weighted_choices::pick_weighted;

#[derive(Clone, Debug)]
pub struct TaskMessageForwarder {
    pub registration_group: u8,
    pub forwarded_message_code_flags: [u8; 100],
}

impl TaskMessageForwarder {
    fn accepts(&self, code: crate::GameMessageCode) -> bool {
        usize::try_from(code.0)
            .ok()
            .and_then(|i| self.forwarded_message_code_flags.get(i))
            .is_some_and(|&pass| pass != 0)
    }

    fn new(kind: u8, messages: &[crate::GameMessageCode]) -> Self {
        let mut forwarded_message_code_flags = [0; 100];
        for &message in messages {
            forwarded_message_code_flags[usize::try_from(message.0).expect("message index")] = 1;
        }
        Self {
            registration_group: kind,
            forwarded_message_code_flags,
        }
    }
}

#[derive(Clone, Debug)]
pub struct BackgroundCloud {
    pub depth: i32,
    pub animation_phase_fixed: i32,
    pub animation_phase_step_fixed: i32,
    pub sprite: i32,
    pub x: i32,
    pub y: i32,
    pub base_horizontal_drift_fixed: i32,
    pub visual_wind_smoothed: i32,
    pub visual_wind_target: i32,
}

#[derive(Clone, Debug)]
pub struct LandscapeTask {
    pub entity: PhysicsObjectState,
    pub width: i32,
    pub height: i32,
    pub visual_wind_smoothed: i32,
    pub visual_wind_target: i32,
}

#[derive(Clone, Debug)]
pub struct OilDrum {
    pub entity: PhysicsObjectState,
    pub handle: i32,
    pub has_entered_water: bool,
    pub accumulated_fire_damage: i32,
    pub water_bubble_emission_accumulator: i32,
    pub detonation_source_team: i32,
}

#[derive(Clone, Debug)]
pub enum Object {
    Landscape(LandscapeTask),
    TaskMessageForwarder(TaskMessageForwarder),
    BackgroundCloud(BackgroundCloud),
    Mine(Mine),
    OilDrum(OilDrum),
    SupplyCrate(alloc::boxed::Box<SupplyCrate>),
    PoisonGasCloud(PoisonGasCloud),
    Flamelet(Flamelet),
    GasCanister(GasCanister),
    AirStrikeRun(alloc::boxed::Box<crate::weapons::air_strike::AirStrikeRun>),
    Arrow(crate::weapons::arrow::Arrow),
    DragonBall(crate::weapons::melee::DragonBall),
    Projectile(alloc::boxed::Box<crate::weapons::projectile::Projectile>),
    Gravestone(Gravestone),
}

impl Object {
    pub fn native_class_code(&self) -> u8 {
        match self {
            Self::Landscape(_) => 28,
            Self::TaskMessageForwarder(_) => 7,
            Self::BackgroundCloud(_) => 23,
            Self::Mine(_) => 8,
            Self::OilDrum(_) => 30,
            Self::SupplyCrate(_) => 15,
            Self::PoisonGasCloud(_) => 25,
            Self::Flamelet(_) => 24,
            Self::GasCanister(_) => 9,
            Self::AirStrikeRun(_) => 17,
            Self::Arrow(_) => 12,
            Self::DragonBall(_) => 26,
            Self::Projectile(_) => 11,
            Self::Gravestone(_) => 21,
        }
    }

    pub fn physics_body(&self) -> Option<&PhysicsObjectState> {
        match self {
            Self::Landscape(land) => Some(&land.entity),
            Self::Mine(mine) => Some(&mine.entity),
            Self::OilDrum(drum) => Some(&drum.entity),
            Self::SupplyCrate(krate) => Some(&krate.entity),
            Self::Gravestone(stone) => Some(&stone.entity),
            Self::GasCanister(charge) => Some(&charge.entity),
            Self::Arrow(arrow) => Some(&arrow.entity),
            Self::Projectile(shot) => Some(&shot.entity),
            _ => None,
        }
    }

    pub fn physics_body_mut(&mut self) -> Option<&mut PhysicsObjectState> {
        match self {
            Self::Landscape(land) => Some(&mut land.entity),
            Self::Mine(mine) => Some(&mut mine.entity),
            Self::OilDrum(drum) => Some(&mut drum.entity),
            Self::SupplyCrate(krate) => Some(&mut krate.entity),
            Self::Gravestone(stone) => Some(&mut stone.entity),
            Self::GasCanister(charge) => Some(&mut charge.entity),
            Self::Arrow(arrow) => Some(&mut arrow.entity),
            Self::Projectile(shot) => Some(&mut shot.entity),
            _ => None,
        }
    }

    pub fn owning_team(&self) -> u8 {
        match self {
            Self::Mine(mine) => u8::try_from(mine.launch.team).unwrap_or_default(),
            Self::PoisonGasCloud(cloud) => u8::try_from(cloud.team).unwrap_or_default(),
            Self::Flamelet(fire) => u8::try_from(fire.launch.team).unwrap_or_default(),
            Self::GasCanister(charge) => u8::try_from(charge.launch.team).unwrap_or_default(),
            Self::AirStrikeRun(strike) => u8::try_from(strike.launch.team).unwrap_or_default(),
            Self::Arrow(arrow) => u8::try_from(arrow.launch.team).unwrap_or_default(),
            Self::DragonBall(ball) => u8::try_from(ball.launch.team).unwrap_or_default(),
            Self::Projectile(shot) => u8::try_from(shot.launch.team).unwrap_or_default(),
            Self::Gravestone(stone) => u8::try_from(stone.team).unwrap_or_default(),
            _ => 0,
        }
    }

    pub fn task_registration_keys(&self) -> [u8; 2] {
        let second = match self {
            Self::Landscape(_) => 1,
            Self::TaskMessageForwarder(listener) => listener.registration_group,
            _ => 0,
        };
        [second, 0]
    }

    pub fn write_body(
        &self,
        logic: i32,
        indices: [u32; 2],
        checksummed_bytes: &mut impl ByteSink,
        _unhashed: &mut impl ByteSink,
    ) {
        let tag = self.native_class_code();
        match self {
            Self::Landscape(land) => {
                land.entity.write(indices, checksummed_bytes);
                checksummed_bytes.write(&[tag]);
                write_words(
                    checksummed_bytes,
                    &[
                        land.width,
                        land.height,
                        land.visual_wind_smoothed,
                        land.visual_wind_target,
                    ],
                );
            }
            Self::TaskMessageForwarder(listener) => {
                checksummed_bytes.write(&[2, tag]);
                checksummed_bytes.align(4);
                checksummed_bytes.write(&listener.forwarded_message_code_flags);
            }
            Self::BackgroundCloud(scenery) => {
                checksummed_bytes.write(&[2, tag]);
                write_words(
                    checksummed_bytes,
                    &[
                        scenery.depth,
                        scenery.animation_phase_fixed,
                        scenery.animation_phase_step_fixed,
                        SpriteCodec::encode(logic).convert(scenery.sprite),
                        scenery.x,
                        scenery.y,
                        scenery.base_horizontal_drift_fixed,
                        scenery.visual_wind_smoothed,
                        scenery.visual_wind_target,
                    ],
                );
            }
            Self::Mine(mine) => {
                mine.entity.write(indices, checksummed_bytes);
                checksummed_bytes.write(&[tag]);
                let words = mine.words();
                write_words(
                    checksummed_bytes,
                    &words[..words.len() - usize::from(logic < 30)],
                );
            }
            Self::OilDrum(drum) => {
                drum.entity.write(indices, checksummed_bytes);
                checksummed_bytes.write(&[tag]);
                let words = [
                    i32::from(drum.has_entered_water),
                    drum.handle,
                    drum.accumulated_fire_damage,
                    50,
                    drum.water_bubble_emission_accumulator,
                    drum.detonation_source_team,
                ];
                write_words(
                    checksummed_bytes,
                    &words[..words.len() - usize::from(logic < 41)],
                );
            }
            Self::SupplyCrate(krate) => krate.write_body(logic, indices, checksummed_bytes),
            Self::PoisonGasCloud(cloud) => cloud.write_body(logic, checksummed_bytes),
            Self::Flamelet(fire) => fire.write_body(logic, checksummed_bytes),
            Self::GasCanister(charge) => charge.write_body(logic, indices, checksummed_bytes),
            Self::AirStrikeRun(strike) => strike.write_body(logic, checksummed_bytes),
            Self::Arrow(arrow) => arrow.write_body(indices, checksummed_bytes),
            Self::DragonBall(ball) => ball.write_body(logic, checksummed_bytes),
            Self::Projectile(shot) => shot.write_body(logic, indices, checksummed_bytes),
            Self::Gravestone(stone) => stone.write_body(indices, checksummed_bytes),
        }
    }
}

fn add_listener(ctx: &mut RoundWorld, parent: TaskId, listener: TaskMessageForwarder) -> TaskId {
    ctx.tasks.add(
        parent,
        TaskData::Object(Object::TaskMessageForwarder(listener)),
    )
}

pub(crate) fn initial_objects(
    ctx: &mut RoundWorld,
    round_manager: TaskId,
) -> Result<(), StartError> {
    let rules = &ctx.state.round_initialization.rules;
    let logic = rules.version.logic.0;
    let mut entity = PhysicsObjectState::new(1, 1, rules.extended.terrain_friction);
    entity.update_position(Fix16::ZERO, Fix16::ZERO);
    entity.physics_enabled = true;
    entity.motion_lock = 1;
    let width = i32::from(ctx.state.landscape.collision_mask.width());
    let height = i32::from(ctx.state.landscape.collision_mask.height());
    let land = Object::Landscape(LandscapeTask {
        entity,
        width,
        height,
        visual_wind_smoothed: 0,
        visual_wind_target: 0,
    });
    let id = ctx.tasks.add(round_manager, TaskData::Object(land));
    ctx.tasks.register_in_physics_layer(id, 1);
    let mut listener = TaskMessageForwarder::new(
        0x19,
        &[
            crate::GameMessageCode::BEFORE_PHYSICS_TICK,
            crate::GameMessageCode::SIMULATION_FRAME_END,
            crate::GameMessageCode::DRAW_SCENE,
            crate::GameMessageCode::POLL_PLAYER_INPUT,
            crate::GameMessageCode::UPDATE_PRESENTATION,
            crate::GameMessageCode::ROUND_FINISHED,
            crate::GameMessageCode::CUT_CRATE_PARACHUTES,
            crate::GameMessageCode::APPLY_EXPLOSION,
            crate::GameMessageCode::SELF_MANAGED_WEAPON_TRIGGER,
            crate::GameMessageCode::STEER_FLYING_WEAPON_LEFT,
            crate::GameMessageCode::STEER_FLYING_WEAPON_RIGHT,
            crate::GameMessageCode::APPLY_KNOCKBACK,
        ],
    );
    listener.forwarded_message_code_flags[14] = u8::from(logic < -1);
    let projectiles = add_listener(ctx, round_manager, listener);
    placement::seed_spawn_locations(ctx, projectiles)
}

fn create_background_cloud(
    width: i32,
    height: i32,
    index: i32,
    random: &mut LinearCongruentialRng,
) -> BackgroundCloud {
    let range = width.wrapping_add(4092).wrapping_shl(16) >> 16;
    let x = i32::try_from(random.state() & 65535)
        .unwrap_or_default()
        .checked_rem(range)
        .unwrap_or_default()
        - 2046;
    let mut drift = i32::try_from((random.next() & 65535) + 0x8000).unwrap_or_default();
    if random.next() & 0x10000 != 0 {
        drift = -drift;
    }
    random.next();
    let (animation_phase_step_fixed, sprite) = match 3 * index / 32 {
        0 => (204, 618),
        1 => (358, 617),
        _ => (512, 616),
    };
    let y = height / 10 * index / 32 - 256 + height / 16;
    BackgroundCloud {
        depth: 0x190000 - index,
        animation_phase_fixed: 0,
        animation_phase_step_fixed,
        sprite,
        x: x << 16,
        y: y << 16,
        base_horizontal_drift_fixed: drift,
        visual_wind_smoothed: 0,
        visual_wind_target: 0,
    }
}

pub(crate) fn final_objects(ctx: &mut RoundWorld, round_manager: TaskId) {
    add_listener(
        ctx,
        round_manager,
        TaskMessageForwarder::new(
            0x18,
            &[
                crate::GameMessageCode::BEFORE_PHYSICS_TICK,
                crate::GameMessageCode::SIMULATION_FRAME_END,
                crate::GameMessageCode::DRAW_SCENE,
                crate::GameMessageCode::UPDATE_PRESENTATION,
            ],
        ),
    );
    add_listener(
        ctx,
        round_manager,
        TaskMessageForwarder::new(
            0x17,
            &[
                crate::GameMessageCode::BEFORE_PHYSICS_TICK,
                crate::GameMessageCode::SIMULATION_FRAME_END,
                crate::GameMessageCode::DRAW_SCENE,
                crate::GameMessageCode::UPDATE_PRESENTATION,
                crate::GameMessageCode::ROUND_FINISHED,
                crate::GameMessageCode::END_CURRENT_TURN,
                crate::GameMessageCode::APPLY_EXPLOSION,
            ],
        ),
    );
    if !ctx.state.has_cavern_ceiling_or_indestructible_border {
        let listener = add_listener(
            ctx,
            round_manager,
            TaskMessageForwarder::new(
                0x1b,
                &[
                    crate::GameMessageCode::BEFORE_PHYSICS_TICK,
                    crate::GameMessageCode::SIMULATION_FRAME_END,
                    crate::GameMessageCode::DRAW_SCENE,
                    crate::GameMessageCode::UPDATE_WIND_STRENGTH,
                ],
            ),
        );
        let mut decor_rng = LinearCongruentialRng::new(0x12345678);
        for index in 0..32 {
            let scenery = create_background_cloud(
                i32::from(ctx.state.landscape.collision_mask.width()),
                i32::from(ctx.state.landscape.collision_mask.height()),
                index,
                &mut decor_rng,
            );
            ctx.tasks
                .add(listener, TaskData::Object(Object::BackgroundCloud(scenery)));
        }
    }
}

pub(crate) use runtime::{confirm_collision_contact, handle_collision_impact, push};
pub(crate) fn handle_message(
    ctx: &mut crate::GameCtx<'_>,
    id: TaskId,
    msg: &mut crate::Message,
) -> Result<(), crate::StepError> {
    runtime::handle(ctx, id, msg)
}

pub(crate) fn rain_shot(
    ctx: &mut crate::GameCtx<'_>,
    weapon: i32,
    launch: crate::weapons::ProjectileLaunchParameters,
) -> Result<(), crate::StepError> {
    let owner = ctx
        .tasks
        .projectile_listener()
        .ok_or(crate::StepError::Fatal("rain without launcher"))?;
    let launch_definition = ctx
        .state
        .weapons
        .get(ow_types::WeaponCode(weapon))
        .and_then(|weapon| weapon.launch())
        .ok_or(crate::StepError::Fatal("rain without a shot definition"))?;
    let launch_definition =
        crate::weapons::projectile::ProjectileLauncherRecord::from_launch(launch_definition);
    crate::weapons::projectile::release_projectile(ctx, owner, launch_definition, launch)?;
    if let Some(source) = ctx.tasks.root() {
        runtime::effect(
            ctx,
            source,
            EffectEvent::RainImpactParticle {
                x: launch.x,
                y: launch.y,
            },
        );
    }
    Ok(())
}

impl Object {
    pub(crate) fn read_body(
        tag: u8,
        key: [u8; 2],
        logic: i32,
        maximum_flamelet_count: usize,
        h: &mut Reader<'_>,
    ) -> Result<(Self, Option<[u32; 2]>), ReloadError> {
        use crate::weapons::{
            ProjectileLaunchParameters, air_strike::AirStrikeRun, arrow::Arrow, melee::DragonBall,
            projectile::Projectile,
        };
        use alloc::boxed::Box;
        let object = match tag {
            7 => {
                h.expect(&[2, tag])?;
                h.align(4)?;
                Self::TaskMessageForwarder(TaskMessageForwarder {
                    registration_group: key[0],
                    forwarded_message_code_flags: h.bytes()?,
                })
            }
            23 => {
                h.expect(&[2, tag])?;
                let [
                    depth,
                    frame,
                    animation_phase_step_fixed,
                    sprite,
                    x,
                    y,
                    drift,
                    wind,
                    visual_wind_target,
                ] = h.ints()?;
                Self::BackgroundCloud(BackgroundCloud {
                    depth,
                    animation_phase_fixed: frame,
                    animation_phase_step_fixed,
                    sprite: SpriteCodec::decode(logic).convert(sprite),
                    x,
                    y,
                    base_horizontal_drift_fixed: drift,
                    visual_wind_smoothed: wind,
                    visual_wind_target,
                })
            }
            24 => Self::Flamelet(Flamelet::read_body(h, logic, maximum_flamelet_count)?),
            25 => {
                h.expect(&[2, tag])?;
                Self::PoisonGasCloud(PoisonGasCloud {
                    poison_strength: h.int()?,
                    x: h.fixed()?,
                    y: h.fixed()?,
                    velocity_x: h.fixed()?,
                    velocity_y: h.fixed()?,
                    lifetime_progress_fixed: h.int()?,
                    lifetime_progress_per_frame: h.int()?,
                    sprite: SpriteCodec::decode(logic).convert(h.int()?),
                    initial_gas_radius_pixels: h.int()?,
                    final_gas_radius_pixels: h.int()?,
                    animation_sprite_frame: h.int()?,
                    velocity_retention: h.fixed()?,
                    buoyant_acceleration_y: h.fixed()?,
                    team: if logic >= 52 { h.int()? } else { 0 },
                })
            }
            17 => {
                h.expect(&[2, tag])?;
                Self::AirStrikeRun(Box::new(AirStrikeRun {
                    animation_phase: h.int()?,
                    drop_run_started: h.boolean()?,
                    x: h.fixed()?,
                    y: h.fixed()?,
                    drop_start_distance: h.int()?,
                    plan: {
                        let (header, launch_words) =
                            SpriteCodec::decode(logic).strike(h.ints()?, h.ints()?);
                        crate::weapons::air_strike::StrikePlan::new(header, launch_words)
                            .ok_or(ReloadError::InvalidRecord)?
                    },
                    launch: ProjectileLaunchParameters::from_serialized_record(h.ints()?),
                }))
            }
            26 => {
                h.expect(&[2, tag])?;
                Self::DragonBall(DragonBall {
                    x: h.fixed()?,
                    y: h.fixed()?,
                    spin: h.int()?,
                    options: crate::weapons::melee::DragonBallSettings::from_words(
                        SpriteCodec::decode(logic).dragon_ball(h.ints()?),
                    ),
                    launch: ProjectileLaunchParameters::from_serialized_record(h.ints()?),
                })
            }
            8 | 9 | 11 | 12 | 15 | 21 | 28 | 30 => {
                let (entity, indices) = PhysicsObjectState::read(h)?;
                h.expect(&[tag])?;
                let object = match tag {
                    8 => Self::Mine(Mine::read_body(h, entity, logic)?),
                    9 => Self::GasCanister(GasCanister {
                        entity,
                        gas_activation_delay_ms: h.int()?,
                        explosion_countdown_ms: h.int()?,
                        explosion_duration: ow_types::TimerMs(h.int()?),
                        previous_legacy_water_effects_flag: h.boolean()?,
                        handle: h.int()?,
                        has_entered_water: h.boolean()?,
                        animation_phase: h.int()?,
                        gas_emission_accumulator: h.int()?,
                        water_bubble_emission_accumulator: h.int()?,
                        launch: ProjectileLaunchParameters::from_serialized_record(h.ints()?),
                        charge_parameters: gas_canister::GasCharge::from_words(
                            SpriteCodec::decode(logic).gas_charge(h.ints()?),
                        ),
                    }),
                    11 => Self::Projectile(Box::new(Projectile::read_body(h, entity, logic)?)),
                    12 => Self::Arrow(Arrow {
                        entity,
                        handle: h.int()?,
                        launch: ProjectileLaunchParameters::from_serialized_record(h.ints()?),
                        damage: h.int()?,
                        water_bubble_emission_accumulator: h.int()?,
                        heading: h.narrow()?,
                        previous_legacy_water_effects_flag: h.boolean()?,
                        has_entered_water: h.boolean()?,
                        gravity_activated: h.boolean()?,
                        terrain_embed_pending: h.boolean()?,
                    }),
                    15 => Self::SupplyCrate(Box::new(SupplyCrate::read_body(h, entity, logic)?)),
                    21 => Self::Gravestone(Gravestone {
                        entity,
                        has_entered_water: h.boolean()?,
                        handle: h.int()?,
                        water_bubble_emission_accumulator: h.int()?,
                        sprite_rotation: h.int()?,
                        spawn_pos_x: h.fixed()?,
                        spawn_pos_y: h.fixed()?,
                        team: h.int()?,
                        source_worm_facing: h.int()?,
                    }),
                    28 => Self::Landscape(LandscapeTask {
                        entity,
                        width: h.int()?,
                        height: h.int()?,
                        visual_wind_smoothed: h.int()?,
                        visual_wind_target: h.int()?,
                    }),
                    30 => {
                        let has_entered_water = h.boolean()?;
                        let handle = h.int()?;
                        let accumulated_fire_damage = h.int()?;
                        if h.int()? != 50 {
                            return Err(ReloadError::InvalidRecord);
                        }
                        Self::OilDrum(OilDrum {
                            entity,
                            handle,
                            has_entered_water,
                            accumulated_fire_damage,
                            water_bubble_emission_accumulator: h.int()?,
                            detonation_source_team: if logic >= 41 { h.int()? } else { 0 },
                        })
                    }
                    _ => unreachable!(),
                };
                return Ok((object, Some(indices)));
            }
            tag => return Err(ReloadError::UnsupportedTag(tag)),
        };
        Ok((object, None))
    }
}

/// Damage at which a burning barrel explodes.
pub const OIL_DRUM_FIRE_LIMIT: i32 = 50;
