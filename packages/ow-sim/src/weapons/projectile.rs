// SPDX-License-Identifier: 0BSD
use super::{Launch, ProjectileBehaviour, ProjectileLaunchParameters, WeaponShotRecord};
use crate::sprite_wire::SpriteCodec;
use crate::{
    GameCtx, GameEvent, GameMessageCode, Message, StepError,
    objects::{
        EffectEvent, FlameletLaunchParameters, Object, PhysicsObjectState, SoundSlotAction,
        runtime::{effect, emit_object_sound},
        spawn_fire_spread, spawn_flamelet,
    },
    physics::{self, CollisionApproachSide},
    sync::ByteSink,
    tasks::{TaskData, TaskId},
};
use alloc::boxed::Box;
use ow_math::{Angle, cosine, normalize, screen_heading, sine};
use ow_types::{EmulatedEngineVersion, Fix16};

const WATER_COLLISION_MASK: u32 = 1 << 22;
pub(crate) const PROJECTILE_BUDGET_COST: i32 = 7;

#[derive(Clone, Copy, Debug)]
pub struct ProjectileLauncherRecord {
    pub collision_shape_id: i32,
    pub fixed_launch_speed_percent: i32,
    pub warn_worms_to_run: i32,
    pub primary_projectile: WeaponShotRecord,
    secondary_effect: super::SecondaryEffect,
    pub cluster_projectile: WeaponShotRecord,
}
impl ProjectileLauncherRecord {
    pub(crate) fn from_launch(launch: Launch<'_>) -> Self {
        Self {
            collision_shape_id: launch.collision_shape_id(),
            fixed_launch_speed_percent: launch.fixed_launch_speed_percent(),
            warn_worms_to_run: launch.warn_worms_to_run(),
            primary_projectile: launch.primary_projectile(),
            secondary_effect: launch.secondary_effect(),
            cluster_projectile: launch.cluster_projectile(),
        }
    }
}
#[derive(Clone, Debug)]
pub struct Projectile {
    pub entity: PhysicsObjectState,
    pub launch: ProjectileLaunchParameters,
    pub launch_definition: ProjectileLauncherRecord,
    active_shot: WeaponShotRecord,
    pub homing_guidance_active: bool,
    pub homing_velocity_x: i32,
    pub homing_velocity_y: i32,
    pub previous_legacy_water_effects_flag: bool,
    pub submersion_cleanup_applied: bool,
    pub trail_emission_accumulator: i32,
    /// Double Time pickups in logic 210 through 483. Older logic initializes the historical word +0x118 to 32768.
    pub double_time_pickup_count: i32,
    /// Native word +0x11C is initialized to 8 before logic 210, otherwise zero. Its purpose is unknown.
    pub legacy_word_0x11c: i32,
    pub spark_emission_accumulator_fixed: i32,
    pub impact_spark_emission_rate_fixed: i32,
    pub sprite_rotation_rate_factor_fixed: i32,
    pub handle: i32,
    pub fuse_remaining_ms: i32,
    pub post_fuse_delay_remaining_ms: i32,
    pub post_fuse_sound_handled: bool,
    pub roll_phase: i32,
    pub newly_launched: bool,
    pub water_entry_announced: bool,
    pub last_jump_sound_frame: i32,
    /// 0 before roaming flight, 1 during flight, 2 after landing.
    pub roaming_flight_stage: i32,
    /// Accumulated steering angle, in 1/65536 turns, kept as a signed snapshot word.
    pub heading: i32,
    pub impact_velocity_x: Fix16,
    pub impact_velocity_y: Fix16,
    pub poison_gas_active: bool,
    pub remote_trigger_registered: bool,
    pub burrow_clearance_frames_left: i32,
    pub burrow_finished: bool,
    pub burrow_trajectory_time_fixed: i32,
    pub burrow_entry_x: Fix16,
    pub burrow_entry_y: Fix16,
    pub burrow_entry_velocity_x: Fix16,
    pub burrow_entry_velocity_y: Fix16,
    pub ground_travel_direction: i32,
    pub pending_steering_angle_delta: i32,
    pub legacy_remote_cluster_detonation: bool,
}
impl Projectile {
    pub(crate) fn write_body(&self, logic: i32, indices: [u32; 2], out: &mut impl ByteSink) {
        self.entity.write(indices, out);
        out.write(&[11]);
        out.align(4);
        let mut words = [0; PROJECTILE_WORDS];
        words[..13].copy_from_slice(&[
            0,
            i32::from(self.homing_guidance_active),
            self.homing_velocity_x,
            self.homing_velocity_y,
            i32::from(self.previous_legacy_water_effects_flag),
            i32::from(self.submersion_cleanup_applied),
            self.trail_emission_accumulator,
            self.double_time_pickup_count,
            self.legacy_word_0x11c,
            self.spark_emission_accumulator_fixed,
            self.impact_spark_emission_rate_fixed,
            self.sprite_rotation_rate_factor_fixed,
            self.handle,
        ]);
        words[13..24].copy_from_slice(&self.launch.words());
        words[24..27].copy_from_slice(&[
            self.launch_definition.collision_shape_id,
            self.launch_definition.fixed_launch_speed_percent,
            self.launch_definition.warn_worms_to_run,
        ]);
        words[27..69].copy_from_slice(&self.launch_definition.primary_projectile.0);
        words[69..76].copy_from_slice(&self.launch_definition.secondary_effect.0);
        words[76..118].copy_from_slice(&self.launch_definition.cluster_projectile.0);
        words[118..160].copy_from_slice(&self.active_shot.0);
        if logic < -1 {
            SpriteCodec::Encode.launcher(&mut words[24..118]);
            SpriteCodec::Encode.shot(&mut words[118..160]);
        }
        words[160..].copy_from_slice(&[
            self.fuse_remaining_ms,
            self.post_fuse_delay_remaining_ms,
            i32::from(self.post_fuse_sound_handled),
            i32::from(self.newly_launched),
            i32::from(self.water_entry_announced),
            self.last_jump_sound_frame,
            self.roaming_flight_stage,
            self.heading,
            self.impact_velocity_x.raw(),
            self.impact_velocity_y.raw(),
            i32::from(self.poison_gas_active),
            i32::from(self.remote_trigger_registered),
            self.burrow_clearance_frames_left,
            i32::from(self.burrow_finished),
            self.burrow_trajectory_time_fixed,
            self.burrow_entry_x.raw(),
            self.burrow_entry_y.raw(),
            self.burrow_entry_velocity_x.raw(),
            self.burrow_entry_velocity_y.raw(),
            self.ground_travel_direction,
            self.pending_steering_angle_delta,
            0,
        ]);
        for &word in &words[..projectile_words(logic)] {
            out.write(&word.to_le_bytes());
        }
    }
}
const PROJECTILE_WORDS: usize = 182;
fn stores_steering(logic: i32) -> bool {
    logic >= 30
}
fn projectile_words(logic: i32) -> usize {
    // Older records omit the steering delta and its reserved companion.
    PROJECTILE_WORDS - if stores_steering(logic) { 0 } else { 2 }
}

fn load(ctx: &GameCtx<'_>, id: TaskId) -> Option<Box<Projectile>> {
    match ctx.tasks.get(id) {
        Some(TaskData::Object(Object::Projectile(shot))) => Some(shot.clone()),
        _ => None,
    }
}
fn save(ctx: &mut GameCtx<'_>, id: TaskId, projectile: Box<Projectile>) {
    if let Some(TaskData::Object(Object::Projectile(value))) = ctx.tasks.get_mut(id) {
        *value = projectile;
    }
}
fn ratio_from_whole_percent(whole_percent: i32) -> Fix16 {
    Fix16::from_raw((whole_percent << 16) / 100)
}
fn mul(a: i32, b: i32) -> i32 {
    Fix16::from_raw(a).wrapping_mul(Fix16::from_raw(b)).raw()
}
fn low_u16(value: i32) -> u16 {
    let [a, b, ..] = value.to_le_bytes();
    u16::from_le_bytes([a, b])
}
fn play_fuse_warning_speech(ctx: &mut GameCtx<'_>, p: &Projectile) {
    let count = if ctx.logic() >= 35 && (ctx.logic() < 44 || matches!(p.shot().sprite(), 50 | 56)) {
        4
    } else {
        3
    };
    let draw = ctx.game_random();
    let category = [46, 48, 53, 19][usize::try_from(((draw >> 16) & 255) % count).unwrap()];
    let warning_distance_limit_px = p
        .launch_definition
        .primary_projectile
        .base_explosion_damage()
        .wrapping_mul(2);
    let nearest = ctx
        .tasks
        .physics()
        .filter_map(|(id, entity)| {
            if !matches!(entity.layer, 2 | 3) {
                return None;
            }
            let x = (p.entity.x - entity.x).floor_pixels().wrapping_abs();
            let y = (p.entity.y - entity.y).floor_pixels().wrapping_abs();
            let distance = x.wrapping_add(y);
            (distance <= warning_distance_limit_px).then_some((id, distance))
        })
        .min_by_key(|(_, distance)| *distance);
    if let Some((id, _)) = nearest
        && let Some(TaskData::Worm(worm)) = ctx.tasks.get(id)
    {
        ctx.emit(GameEvent::Audio(crate::AudioCue {
            clip: crate::AudioClip::Speech {
                team: i32::from(worm.team),
                category,
            },
            source: crate::SoundOrigin::Point(p.entity.x, p.entity.y),
            ..Default::default()
        }));
    }
}
pub(super) fn halt_sound_playback(
    ctx: &mut GameCtx<'_>,
    source: TaskId,
    field: u8,
    continue_waiting: bool,
) {
    effect(
        ctx,
        source,
        EffectEvent::AudioVoiceSlot {
            field,
            action: SoundSlotAction::Stop { continue_waiting },
        },
    );
}

pub(super) fn start_sound(
    ctx: &mut GameCtx<'_>,
    source: TaskId,
    field: u8,
    sample: i32,
    entity: &PhysicsObjectState,
) {
    effect(
        ctx,
        source,
        EffectEvent::AudioVoiceSlot {
            field,
            action: SoundSlotAction::Start {
                sample: sample & 65535,
                x: entity.x,
                y: entity.y,
                priority: 4,
                volume: Fix16::ONE,
                looping: sample & 65536 != 0,
                retry_when_audio_idle: true,
                unless_frame_held: field == 2,
            },
        },
    );
}
fn notify(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    kind: GameMessageCode,
    team: i32,
) -> Result<(), StepError> {
    if team != 0 {
        ctx.round_manager(&mut Message::new(id, kind, &[team]))?;
    }
    Ok(())
}
pub(crate) fn projectile_budget_exhausted(ctx: &mut GameCtx<'_>) -> bool {
    let full = ctx
        .state
        .transient
        .projectile_budget_used
        .wrapping_add(PROJECTILE_BUDGET_COST)
        > 700;
    if full && ctx.logic() < 60 {
        ctx.state.random.round_end_result_code = 6;
    }
    full
}
pub fn release_projectile(
    ctx: &mut GameCtx<'_>,
    owner: TaskId,
    launch_definition: ProjectileLauncherRecord,
    launch: ProjectileLaunchParameters,
) -> Result<Option<TaskId>, StepError> {
    if projectile_budget_exhausted(ctx) {
        return Ok(None);
    }
    Ok(Some(spawn(ctx, owner, launch_definition, launch, false)?))
}
fn spawn(
    ctx: &mut GameCtx<'_>,
    owner: TaskId,
    launch_definition: ProjectileLauncherRecord,
    mut launch: ProjectileLaunchParameters,
    parent_detonation_deferred: bool,
) -> Result<TaskId, StepError> {
    let logic = ctx.logic();
    let mut entity = PhysicsObjectState::new(
        15,
        launch_definition.collision_shape_id.cast_unsigned(),
        ctx.state
            .round_initialization
            .rules
            .extended
            .terrain_friction,
    );
    let mut shot = if launch.fragment_index == 0 {
        launch_definition.primary_projectile
    } else {
        launch_definition.cluster_projectile
    };
    shot.prepare(&launch);
    let notification_sent = shot.remote_trigger_mode() != 0 && launch.team != 0;
    let direction = if matches!(
        shot.behaviour(),
        ProjectileBehaviour::Walking | ProjectileBehaviour::Digging
    ) && launch.velocity_x < Fix16::ZERO
    {
        -1
    } else {
        1
    };
    let start = launch.y.raw().wrapping_add(launch.x.raw()) / 256;
    let sprite_rotation_rate_factor_fixed = i32::from(low_u16(start)) / 20 + 65536;
    entity.collision_layer_mask = shot.explosion_collision_mask() | 2;
    entity.velocity_x = launch.velocity_x;
    entity.velocity_y = launch.velocity_y;
    entity.restitution_x = Fix16::from_raw(0x9999);
    match shot.behaviour() {
        ProjectileBehaviour::Bouncing | ProjectileBehaviour::Collecting => {
            entity.restitution_y = ratio_from_whole_percent(shot.bounciness_percent());
            let options = &ctx.state.round_initialization.rules.extended;
            entity.tangential_velocity_retention = if options.terrain_retention_has_exact_percent {
                ratio_from_whole_percent(
                    i32::from(options.terrain_retention_percent)
                        .wrapping_mul(shot.terrain_retention())
                        / 100,
                )
            } else {
                Fix16::from_raw(
                    options
                        .terrain_friction
                        .raw()
                        .wrapping_mul(shot.terrain_retention())
                        / 100,
                )
            };
        }
        ProjectileBehaviour::Walking => {
            entity.restitution_y = Fix16::ZERO;
            entity.tangential_velocity_retention = Fix16::ZERO;
        }
        ProjectileBehaviour::Digging => {
            entity.restitution_y = Fix16::ZERO;
            entity.restitution_x = Fix16::ZERO;
            entity.tangential_velocity_retention = Fix16::ZERO;
            if launch.fragment_index != 0 {
                entity.velocity_x = Fix16::from_pixels(2 * direction);
                launch.y = launch.y.wrapping_sub(Fix16::from_pixels(8));
                entity.velocity_y = Fix16::from_pixels(-8);
            }
            physics::erase_terrain_shape(ctx, 1, launch.x.floor_pixels(), launch.y.floor_pixels())?;
            entity.collision_shape_id = 4;
        }
        _ => {}
    }
    entity.per_step_velocity_retention = ratio_from_whole_percent(shot.velocity_retention());
    entity.wind_strength_multiplier = ratio_from_whole_percent(shot.wind_strength_percentage());
    entity.gravity_multiplier = ratio_from_whole_percent(shot.gravity_percentage());
    entity.physics_enabled = true;
    let handle = ctx.state.handles.take();
    let projectile = Projectile {
        entity,
        launch,
        launch_definition,
        active_shot: shot,
        homing_guidance_active: false,
        homing_velocity_x: 0,
        homing_velocity_y: 0,
        previous_legacy_water_effects_flag: false,
        submersion_cleanup_applied: false,
        trail_emission_accumulator: 0,
        double_time_pickup_count: if logic < 210 { 32768 } else { 0 },
        legacy_word_0x11c: if logic < 210 { 8 } else { 0 },
        spark_emission_accumulator_fixed: 0,
        impact_spark_emission_rate_fixed: 0,
        sprite_rotation_rate_factor_fixed,
        handle,
        fuse_remaining_ms: shot.fuse().0,
        post_fuse_delay_remaining_ms: shot.post_fuse_delay(),
        post_fuse_sound_handled: false,
        roll_phase: 0,
        newly_launched: true,
        water_entry_announced: false,
        last_jump_sound_frame: 0,
        roaming_flight_stage: 0,
        heading: 0,
        impact_velocity_x: Fix16::ZERO,
        impact_velocity_y: Fix16::ZERO,
        poison_gas_active: false,
        remote_trigger_registered: notification_sent,
        burrow_clearance_frames_left: 0,
        burrow_finished: false,
        burrow_trajectory_time_fixed: 0,
        burrow_entry_x: Fix16::ZERO,
        burrow_entry_y: Fix16::ZERO,
        burrow_entry_velocity_x: Fix16::ZERO,
        burrow_entry_velocity_y: Fix16::ZERO,
        ground_travel_direction: direction,
        pending_steering_angle_delta: 0,
        legacy_remote_cluster_detonation: false,
    };
    let id = ctx.spawn(
        owner,
        TaskData::Object(Object::Projectile(Box::new(projectile))),
    );
    ctx.tasks.register_in_physics_layer(id, 15);
    ctx.state.transient.projectile_budget_used = ctx
        .state
        .transient
        .projectile_budget_used
        .wrapping_add(PROJECTILE_BUDGET_COST);
    notify(ctx, id, GameMessageCode::PROJECTILE_CREATED, launch.team)?;
    if launch.fragment_index == 0 && launch_definition.secondary_effect.launch_sound() != 0 {
        ctx.emit(GameEvent::Audio(crate::AudioCue::effect(
            launch_definition.secondary_effect.launch_sound() & 65535,
            5,
            crate::SoundOrigin::Point(launch.x, launch.y),
        )))
    }
    if notification_sent {
        notify(
            ctx,
            id,
            GameMessageCode::REMOTE_TRIGGER_ENABLED,
            launch.team,
        )?;
    }
    if shot.loop_sound() != 0
        && let Some(entity) = ctx.tasks.get(id).and_then(TaskData::physics_body).cloned()
    {
        start_sound(ctx, id, 1, shot.loop_sound(), &entity);
    }
    if !physics::relocate_to(ctx.state, ctx.tasks, id, launch.x, launch.y) {
        if let Some(projectile) = load(ctx, id) {
            detonate(ctx, id, projectile, launch.x, launch.y)?;
        }
        if !ctx
            .state
            .participants
            .skip_legacy_launch_cleanup_settle_delay
        {
            ctx.state.delay_turn_resolution(12);
        }
        return Ok(id);
    }
    if let Some(TaskData::Object(Object::Projectile(p))) = ctx.tasks.get_mut(id) {
        p.entity.collision_layer_mask = match shot.behaviour() {
            ProjectileBehaviour::Homing => shot.explosion_collision_mask(),
            ProjectileBehaviour::Bouncing
            | ProjectileBehaviour::Walking
            | ProjectileBehaviour::Collecting => {
                shot.explosion_collision_mask() | shot.action_mask().cast_unsigned()
            }
            ProjectileBehaviour::Digging => {
                shot.explosion_collision_mask() | WATER_COLLISION_MASK | 2
            }
            _ => p.entity.collision_layer_mask,
        };
        if ctx
            .state
            .round_initialization
            .rules
            .extended
            .floating_weapon_glitch
            == 0
        {
            p.entity.motion_update_state = -1;
        }
        if parent_detonation_deferred {
            p.entity.object_state_code = 1;
        }
    }
    ctx.state.delay_turn_resolution(12);
    Ok(id)
}

mod explosion;
use explosion::{detonate, retire_projectile, roll_blast_strength};

mod guidance;
use guidance::update_homing_guidance;

pub(crate) fn handle(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    msg: &mut Message,
) -> Result<(), StepError> {
    if !matches!(
        msg.kind,
        GameMessageCode::SIMULATION_FRAME_END
            | GameMessageCode::APPLY_EXPLOSION
            | GameMessageCode::SELF_MANAGED_WEAPON_TRIGGER
            | GameMessageCode::STEER_FLYING_WEAPON_LEFT
            | GameMessageCode::STEER_FLYING_WEAPON_RIGHT
            | GameMessageCode::TURN_TIMER_EXTENDED
    ) {
        return Ok(());
    }
    let Some(mut p) = load(ctx, id) else {
        return Ok(());
    };
    match msg.kind {
        GameMessageCode::SIMULATION_FRAME_END => return advance_frame(ctx, id, p),
        GameMessageCode::APPLY_EXPLOSION => {
            let explosions_push_all_objects = ctx
                .state
                .round_initialization
                .rules
                .extended
                .explosions_push_all_objects
                != 0;
            if p.shot().wind_strength_percentage() == 0 && !explosions_push_all_objects {
                return Ok(());
            }
            return physics::receive_blast(
                ctx,
                id,
                msg,
                physics::HitReport::Projectile {
                    explosions_push_all_objects,
                },
            );
        }
        GameMessageCode::SELF_MANAGED_WEAPON_TRIGGER
            if msg.word(0) == p.launch.team && !p.entity.submerged =>
        {
            if p.shot().behaviour() == ProjectileBehaviour::Walking
                && p.shot().flight_sprite() != 0
                && p.roaming_flight_stage == 0
            {
                super::walking::begin_flight(ctx, id, &mut p)?;
            } else if p.shot().behaviour() == ProjectileBehaviour::Walking
                && p.shot().flight_sprite() != 0
                && p.roaming_flight_stage == 1
                && p.entity.y.floor_pixels() < ctx.state.water_surface_y_px
            {
                super::walking::land(ctx, id, &mut p)?;
            } else if p.shot().remote_trigger_mode() == 1 {
                p.entity.object_state_code = if p.launch_definition.secondary_effect.kind()
                    == super::EffectKind::DeferredCluster
                {
                    2
                } else {
                    1
                };
                if p.launch_definition.secondary_effect.kind() == super::EffectKind::Cluster
                    && ctx.logic() < 496
                    && p.launch_definition.primary_projectile.sprite() == 65
                {
                    p.legacy_remote_cluster_detonation = true;
                }
            } else if p.shot().remote_trigger_mode() == 2 {
                p.active_shot.cancel_trigger();
                p.fuse_remaining_ms = i32::try_from((ctx.game_random() & 65535) % 500).unwrap();
            }
        }
        GameMessageCode::STEER_FLYING_WEAPON_LEFT | GameMessageCode::STEER_FLYING_WEAPON_RIGHT
            if msg.word(0) == p.launch.team && p.roaming_flight_stage == 1 =>
        {
            p.steer(ctx.logic(), msg.kind);
        }
        GameMessageCode::TURN_TIMER_EXTENDED
            if crate::messages::TimerScale::read(msg).team == p.launch.team
                && p.shot().behaviour() == ProjectileBehaviour::Walking =>
        {
            let scale = crate::messages::TimerScale::read(msg);
            let amount = scale.numerator;
            if amount < 0 {
                p.fuse_remaining_ms = i32::MAX;
            } else {
                p.fuse_remaining_ms = p.fuse_remaining_ms.wrapping_add(
                    p.fuse_remaining_ms
                        .wrapping_mul(amount)
                        .checked_div(scale.denominator)
                        .ok_or(StepError::Fatal("projectile extended fuse division"))?,
                );
            }
        }
        _ => return Ok(()),
    }
    save(ctx, id, p);
    Ok(())
}

pub(crate) fn confirm_collision_contact(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    other: TaskId,
    side: CollisionApproachSide,
) -> Result<bool, StepError> {
    let Some(mut p) = load(ctx, id) else {
        return Ok(true);
    };
    let (sx, sy) = (p.entity.velocity_x, p.entity.velocity_y);
    let abs_vertical_speed = sy.raw().wrapping_abs();
    p.impact_spark_emission_rate_fixed = p
        .impact_spark_emission_rate_fixed
        .wrapping_add(sx.raw().wrapping_abs().wrapping_add(abs_vertical_speed) / 2);
    let contact_layer_triggers_blast = ctx
        .tasks
        .get(other)
        .and_then(TaskData::physics_body)
        .is_some_and(|e| p.shot().explosion_collision_mask().cast_signed() & (1 << e.layer) != 0);
    if contact_layer_triggers_blast
        || p.roaming_flight_stage == 2
        || (p.shot().behaviour() == ProjectileBehaviour::Digging && p.burrow_finished)
    {
        p.entity.physics_enabled = false;
        p.entity.object_state_code = 1;
        p.impact_velocity_x = sx;
        p.impact_velocity_y = sy;
        save(ctx, id, p);
        return Ok(true);
    }
    if p.shot().behaviour() == ProjectileBehaviour::Digging && p.burrow_clearance_frames_left == 0 {
        p.burrow_entry_x = p.entity.x;
        p.burrow_entry_y = p.entity.y;
        p.burrow_entry_velocity_x = sx;
        p.burrow_entry_velocity_y = sy;
        p.entity.motion_lock = 1;
        p.burrow_trajectory_time_fixed = 0;
        p.burrow_clearance_frames_left = 10;
        save(ctx, id, p);
        return Ok(true);
    }
    if p.shot().behaviour() == ProjectileBehaviour::Walking
        && physics::query_collision_position(
            ctx.state,
            ctx.tasks,
            id,
            p.entity.x,
            p.entity.y + Fix16::ONE,
        )
        .is_some()
    {
        p.entity.velocity_x = Fix16::ZERO;
        p.entity.velocity_y = Fix16::ZERO;
        save(ctx, id, p);
        return Ok(true);
    }
    let direction = match side {
        CollisionApproachSide::Up => 1,
        CollisionApproachSide::Right => 2,
        CollisionApproachSide::Down => 3,
        CollisionApproachSide::Left => 4,
        _ => 0,
    };
    let bounces =
        p.shot().behaviour().bounces() && p.shot().bounce_direction_mask() & (1 << direction) != 0;
    if bounces {
        if p.shot().bounces_left() != 0 {
            p.active_shot.consume_bounce();
            if p.shot().bounces_left() <= 0 {
                p.entity.physics_enabled = false;
                p.entity.object_state_code = 1;
                save(ctx, id, p);
                return Ok(true);
            }
        }
        if i32::try_from((ctx.game_random() & 1023) % 100).unwrap() < p.shot().reversal_chance() {
            let back = sx.raw().wrapping_neg();
            p.entity.velocity_x = Fix16::from_raw(if back >= 0 {
                back.wrapping_add(abs_vertical_speed)
            } else {
                back.wrapping_sub(abs_vertical_speed)
            });
            p.entity.velocity_y = sy;
        }
    }
    let run = p.entity.velocity_x;
    if p.shot().behaviour().bounces() && p.shot().bounce_sound() != 0 {
        let speed = p
            .entity
            .velocity_x
            .raw()
            .wrapping_abs()
            .wrapping_add(p.entity.velocity_y.raw().wrapping_abs());
        ctx.emit(GameEvent::Audio(crate::AudioCue {
            slot: Some((id, 0)),
            action: crate::AudioAction::Start,
            volume: Fix16::from_raw(speed / 5),
            ..crate::AudioCue::effect(
                p.shot().bounce_sound() & 65535,
                0,
                crate::SoundOrigin::Object(id, p.entity.x, p.entity.y),
            )
        }));
    }
    save(ctx, id, p);
    physics::confirm_default_collision(ctx, id, other, side)?;
    let Some(mut p) = load(ctx, id) else {
        return Ok(true);
    };
    if bounces && p.shot().bounce_damage() != 0 {
        if p.shot().sprite() == 64 {
            let saturate = ctx.logic() >= 392;
            let position = |value: Fix16, offset: i32| {
                Fix16::from_raw(if saturate {
                    value.raw().saturating_add(offset)
                } else {
                    value.raw().wrapping_add(offset)
                })
            };
            for _ in 0..12 {
                let dx = ((ctx.game_random() >> 8) & 65535).cast_signed() - 0x8000;
                let dy = ((ctx.game_random() >> 8) & 65535).cast_signed() - 0x8000;
                spawn_flamelet(
                    ctx,
                    FlameletLaunchParameters {
                        x: position(p.entity.x, 16 * dx),
                        y: position(p.entity.y, 16 * dy),
                        velocity_y: Fix16::from_pixels(4),
                        unknown_launch_word_5: 8,
                        damage: 1,
                        nominal_flame_lifetime_ms: 5000,
                        spread_interval_ms: 100,
                        team: p.launch.team,
                        ..Default::default()
                    },
                )?;
            }
        }
        let size = roll_blast_strength(ctx, p.shot().bounce_damage(), p.shot().bounce_variance());
        physics::trigger_explosion(
            ctx,
            id,
            p.entity.x,
            p.entity.y,
            p.shot().bounce_knockback(),
            size,
            0,
            p.launch.team,
        )?;
    }
    if p.shot().behaviour() == ProjectileBehaviour::Walking
        && ctx.game_random() & 0xf0000000 == 0
        && matches!(
            side,
            CollisionApproachSide::Left | CollisionApproachSide::Right
        )
    {
        p.ground_travel_direction = if run >= Fix16::ZERO { 1 } else { -1 };
        save(ctx, id, p);
    }
    Ok(true)
}

impl Projectile {
    pub(crate) fn read_body(
        h: &mut crate::state::stream::Reader<'_>,
        entity: PhysicsObjectState,
        logic: i32,
    ) -> Result<Self, crate::state::ReloadError> {
        use crate::state::ReloadError;
        if h.word()? != 0 {
            return Err(ReloadError::InvalidRecord);
        }
        let shot = Self {
            entity,
            homing_guidance_active: h.boolean()?,
            homing_velocity_x: h.int()?,
            homing_velocity_y: h.int()?,
            previous_legacy_water_effects_flag: h.boolean()?,
            submersion_cleanup_applied: h.boolean()?,
            trail_emission_accumulator: h.int()?,
            double_time_pickup_count: h.int()?,
            legacy_word_0x11c: h.int()?,
            spark_emission_accumulator_fixed: h.int()?,
            impact_spark_emission_rate_fixed: h.int()?,
            sprite_rotation_rate_factor_fixed: h.int()?,
            handle: h.int()?,
            launch: ProjectileLaunchParameters::from_serialized_record(h.ints()?),
            launch_definition: {
                let mut words = h.ints::<{ super::LAUNCH_WORDS }>()?;
                SpriteCodec::decode(logic).launcher(&mut words);
                ProjectileLauncherRecord::from_launch(Launch(&words))
            },
            active_shot: {
                let mut words = h.ints::<{ super::SHOT_WORDS }>()?;
                SpriteCodec::decode(logic).shot(&mut words);
                WeaponShotRecord(words)
            },
            fuse_remaining_ms: h.int()?,
            post_fuse_delay_remaining_ms: h.int()?,
            post_fuse_sound_handled: h.boolean()?,
            roll_phase: 0,
            newly_launched: h.boolean()?,
            water_entry_announced: h.boolean()?,
            last_jump_sound_frame: h.int()?,
            roaming_flight_stage: h.int()?,
            heading: h.int()?,
            impact_velocity_x: h.fixed()?,
            impact_velocity_y: h.fixed()?,
            poison_gas_active: h.boolean()?,
            remote_trigger_registered: h.boolean()?,
            burrow_clearance_frames_left: h.int()?,
            burrow_finished: h.boolean()?,
            burrow_trajectory_time_fixed: h.int()?,
            burrow_entry_x: h.fixed()?,
            burrow_entry_y: h.fixed()?,
            burrow_entry_velocity_x: h.fixed()?,
            burrow_entry_velocity_y: h.fixed()?,
            ground_travel_direction: h.int()?,
            pending_steering_angle_delta: if stores_steering(logic) { h.int()? } else { 0 },
            legacy_remote_cluster_detonation: false,
        };
        if stores_steering(logic) && h.word()? != 0 {
            return Err(ReloadError::InvalidRecord);
        }
        Ok(shot)
    }
}

mod flight;
use flight::advance_frame;

impl Projectile {
    fn steer(&mut self, logic: i32, kind: GameMessageCode) {
        let turn = if kind == GameMessageCode::STEER_FLYING_WEAPON_LEFT {
            -0x5b0
        } else {
            0x5b0
        };
        if logic < 29 {
            self.heading = self.heading.wrapping_add(turn);
        } else {
            self.pending_steering_angle_delta = self
                .pending_steering_angle_delta
                .wrapping_add(turn)
                .clamp(-0x5b0, 0x5b0);
        }
    }
    pub fn shot(&self) -> &WeaponShotRecord {
        &self.active_shot
    }
    pub(super) fn tick_gas_delay(&mut self) -> bool {
        self.active_shot.tick_gas_delay()
    }
}
