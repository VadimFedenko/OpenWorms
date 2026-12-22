// SPDX-License-Identifier: 0BSD
use super::PhysicsObjectState;
use crate::weapons::ProjectileLaunchParameters;
use ow_types::Fix16;

#[derive(Clone, Copy, Debug)]
pub struct MinePlacementSettings {
    pub proximity_l1_limit_px: i32,
    pub initial_arming_delay_ms: i32,
    pub target_collision_layers: u32,
    pub initial_fuse_ms: i32,
    /// These two historical slots are documented in the [mine block](https://worms2d.info/index.php?oldid=35144#Mine_2).
    pub explosion_bias: i32,
    pub blast_power_percentage: i32,
    pub maximum_damage: i32,
    /// Eighth serialized word. The documented mine block describes only the preceding seven.
    pub unknown_placement_word_7: i32,
}

impl MinePlacementSettings {
    pub fn from_words(words: [i32; 8]) -> Self {
        let [
            proximity_l1_limit_px,
            initial_arming_delay_ms,
            target_collision_layers,
            initial_fuse_ms,
            explosion_bias,
            blast_power_percentage,
            maximum_damage,
            unknown_placement_word_7,
        ] = words;
        Self {
            proximity_l1_limit_px,
            initial_arming_delay_ms,
            target_collision_layers: target_collision_layers.cast_unsigned(),
            initial_fuse_ms,
            explosion_bias,
            blast_power_percentage,
            maximum_damage,
            unknown_placement_word_7,
        }
    }

    fn words(self) -> [i32; 8] {
        [
            self.proximity_l1_limit_px,
            self.initial_arming_delay_ms,
            self.target_collision_layers.cast_signed(),
            self.initial_fuse_ms,
            self.explosion_bias,
            self.blast_power_percentage,
            self.maximum_damage,
            self.unknown_placement_word_7,
        ]
    }
}

#[derive(Clone, Debug)]
pub struct Mine {
    pub entity: PhysicsObjectState,
    pub creation_frame: i32,
    pub object_registry_index: i32,
    pub proximity_trigger_enabled: bool,
    /// Native word +0x108 bypasses the dud outcome while the mine is active. The nonzero writer is unverified.
    pub legacy_dud_override: bool,
    pub has_entered_water: bool,
    pub handle: i32,
    pub target_collision_layers: u32,
    /// Remaining countdown, or a negative sentinel for an undetermined fuse before triggering.
    pub fuse_remaining_ms: i32,
    /// Positive values count down; historical nonpositive values can wait for motion to settle.
    pub arming_delay_remaining_ms: i32,
    pub proximity_l1_limit_px: i32,
    pub maximum_damage: i32,
    pub fuse_countdown_active: bool,
    pub last_fuse_tick_index: i32,
    /// Previous Entity::legacy_water_effects_flag for detecting the splash-sound transition.
    pub previous_legacy_water_effects_flag: bool,
    /// Native word +0x134 is initialized to zero. Its purpose is unknown.
    pub unknown_word_0x134: i32,
    pub dud: bool,
    /// Player-placed and Mine Strike mines bypass the dud outcome.
    pub cannot_be_dud: bool,
    pub water_bubble_emission_accumulator: i32,
    pub launch: ProjectileLaunchParameters,
    pub placement_definition: MinePlacementSettings,
    pub proximity_check_phase: i32,
}

impl Mine {
    pub fn new(
        entity: PhysicsObjectState,
        object_registry_index: i32,
        handle: i32,
        placement_definition: MinePlacementSettings,
        launch: ProjectileLaunchParameters,
        frame: i32,
        cannot_be_dud: bool,
    ) -> Self {
        Self {
            entity,
            object_registry_index,
            handle,
            placement_definition,
            launch,
            creation_frame: frame,
            proximity_trigger_enabled: true,
            legacy_dud_override: false,
            has_entered_water: false,
            target_collision_layers: placement_definition.target_collision_layers,
            fuse_remaining_ms: placement_definition.initial_fuse_ms,
            arming_delay_remaining_ms: placement_definition.initial_arming_delay_ms,
            proximity_l1_limit_px: placement_definition.proximity_l1_limit_px,
            maximum_damage: placement_definition.maximum_damage,
            fuse_countdown_active: false,
            last_fuse_tick_index: placement_definition.initial_fuse_ms / 250,
            previous_legacy_water_effects_flag: false,
            unknown_word_0x134: 0,
            dud: false,
            cannot_be_dud,
            water_bubble_emission_accumulator: 0,
            proximity_check_phase: (frame % 10) * 6554,
        }
    }

    pub(crate) fn placed(
        entity: PhysicsObjectState,
        object_registry_index: i32,
        handle: i32,
        initial_fuse_ms: i32,
        pos: (i32, i32),
    ) -> Self {
        let placement_definition =
            MinePlacementSettings::from_words([48, 0, 0x3c, initial_fuse_ms, 0, 100, 50, 0]);
        let launch = ProjectileLaunchParameters {
            x: Fix16::from_pixels(pos.0),
            y: Fix16::from_pixels(pos.1),
            ..Default::default()
        };
        Self::new(
            entity,
            object_registry_index,
            handle,
            placement_definition,
            launch,
            0,
            false,
        )
    }

    pub(super) fn words(&self) -> [i32; 38] {
        let mut words = [0; 38];
        words[..18].copy_from_slice(&[
            self.creation_frame,
            self.object_registry_index,
            i32::from(self.proximity_trigger_enabled),
            i32::from(self.legacy_dud_override),
            i32::from(self.has_entered_water),
            self.handle,
            self.target_collision_layers.cast_signed(),
            self.fuse_remaining_ms,
            self.arming_delay_remaining_ms,
            self.proximity_l1_limit_px,
            self.maximum_damage,
            i32::from(self.fuse_countdown_active),
            self.last_fuse_tick_index,
            i32::from(self.previous_legacy_water_effects_flag),
            self.unknown_word_0x134,
            i32::from(self.dud),
            i32::from(self.cannot_be_dud),
            self.water_bubble_emission_accumulator,
        ]);
        words[18..29].copy_from_slice(&self.launch.words());
        words[29..37].copy_from_slice(&self.placement_definition.words());
        words[37] = self.proximity_check_phase;
        words
    }

    /// Select frames for a mine's proximity query, based on its speed.
    pub fn should_check_proximity(&mut self, logic: i32, frame: i32) -> bool {
        let (sx, sy) = (
            self.entity.velocity_x.raw().wrapping_abs(),
            self.entity.velocity_y.raw().wrapping_abs(),
        );
        if logic < 29 {
            let every = (10 - (sx.wrapping_add(sy).wrapping_mul(4) >> 16)).max(1);
            return frame % every == 0;
        }
        let speed_margin_raw = 0x28000i32.wrapping_sub(sy).wrapping_sub(sx).wrapping_mul(4);
        let step = if speed_margin_raw >= 65536 {
            i32::try_from(0x1_0000_0000i64 / i64::from(speed_margin_raw)).unwrap() + 1
        } else {
            65536
        };
        self.proximity_check_phase = self.proximity_check_phase.wrapping_add(step);
        let checks = self.proximity_check_phase >= 65536;
        if checks {
            self.proximity_check_phase -= 65536;
        }
        if step == 6554 {
            let target = (frame % 10 * 6554) & 65535;
            let gap = target.wrapping_sub(self.proximity_check_phase) & 65535;
            let signed = if gap > 32768 { gap - 65536 } else { gap };
            if gap != 0 {
                self.proximity_check_phase = if signed.abs() > 1311 {
                    self.proximity_check_phase.wrapping_add(1311) & 65535
                } else {
                    target
                };
            }
        }
        checks
    }

    pub fn update_terrain_friction(&mut self, logic: i32, friction: Fix16) {
        if logic >= 61 && self.arming_delay_remaining_ms > 0 {
            self.entity.tangential_velocity_retention = friction;
        }
    }

    pub fn complete_weapon_arming(&mut self, friction: Fix16) {
        self.arming_delay_remaining_ms = 0;
        self.entity.tangential_velocity_retention = friction;
        self.entity.allow_wall_step = true;
    }
}

pub fn spawn_mine(
    ctx: &mut crate::GameCtx<'_>,
    placement_definition: MinePlacementSettings,
    launch: ProjectileLaunchParameters,
    cannot_be_dud: bool,
) -> Result<crate::tasks::TaskId, crate::StepError> {
    use super::Object;
    use crate::{StepError, physics, tasks::TaskData};
    use alloc::vec;
    let owner = ctx
        .tasks
        .projectile_listener()
        .ok_or(StepError::Fatal("mine without launcher"))?;
    let limit = usize::try_from(
        ctx.state
            .round_initialization
            .rules
            .extended
            .maximum_land_mines,
    )
    .unwrap();
    let mut registry = vec![None; limit];
    for id in ctx.tasks.child_task_slots(owner) {
        if let Some(TaskData::Object(Object::Mine(mine))) = ctx.tasks.get(id)
            && let Some(slot) = usize::try_from(mine.object_registry_index)
                .ok()
                .and_then(|i| registry.get_mut(i))
        {
            *slot = Some((id, mine.creation_frame, mine.handle));
        }
    }
    let (slot, retired) = if let Some(index) = registry.iter().position(Option::is_none) {
        (index, None)
    } else {
        let (index, (old, _, handle)) = registry
            .into_iter()
            .enumerate()
            .filter_map(|(i, slot)| Some((i, slot?)))
            .min_by_key(|(_, (_, time, _))| *time)
            .ok_or(StepError::Fatal("empty mine registry"))?;
        (index, Some((old, handle)))
    };
    let friction = ctx
        .state
        .round_initialization
        .rules
        .extended
        .terrain_friction;
    let mut entity = PhysicsObjectState::new(10, 2, friction);
    entity.collision_layer_mask = 2;
    let handle = ctx.state.handles.take();
    ctx.state.handles.touch(handle);
    let mine = Mine::new(
        entity,
        i32::try_from(slot).unwrap(),
        handle,
        placement_definition,
        launch,
        ctx.state.frame.0.cast_signed(),
        cannot_be_dud,
    );
    let id = ctx.spawn(owner, TaskData::Object(Object::Mine(mine)));
    ctx.tasks.register_in_physics_layer(id, 10);
    physics::relocate_to(ctx.state, ctx.tasks, id, launch.x, launch.y);
    let rules = ctx.state.participants.batty_rope_mode;
    if let Some(TaskData::Object(Object::Mine(mine))) = ctx.tasks.get_mut(id) {
        mine.entity.velocity_x = launch.velocity_x;
        mine.entity.velocity_y = launch.velocity_y;
        mine.entity.restitution_x = Fix16::from_raw(0x9999);
        mine.entity.restitution_y = Fix16::from_raw(0x9999);
        mine.entity.collision_layer_mask =
            0x421846 | if rules >= 8 { 0x10 } else { 0 } | if rules >= 2 { 0x20 } else { 0 };
        mine.entity.physics_enabled = true;
        let coords = launch.x.raw().wrapping_add(launch.y.raw()) / 256;
        mine.entity.underwater_velocity_retention = Fix16::from_raw((coords & 65535) / 20 + 0xcccc);
        mine.entity.tangential_velocity_retention =
            if placement_definition.initial_arming_delay_ms <= 0 {
                friction
            } else {
                Fix16::ZERO
            };
        mine.entity.allow_wall_step = placement_definition.initial_arming_delay_ms <= 0;
    }
    if let Some((old, handle)) = retired {
        ctx.state.handles.release(handle);
        ctx.despawn_subtree(old);
    }
    Ok(id)
}

impl Mine {
    pub(super) fn read_body(
        h: &mut crate::state::stream::Reader<'_>,
        entity: PhysicsObjectState,
        logic: i32,
    ) -> Result<Self, crate::state::ReloadError> {
        Ok(Self {
            entity,
            creation_frame: h.int()?,
            object_registry_index: h.int()?,
            proximity_trigger_enabled: h.boolean()?,
            legacy_dud_override: h.boolean()?,
            has_entered_water: h.boolean()?,
            handle: h.int()?,
            target_collision_layers: h.word()?,
            fuse_remaining_ms: h.int()?,
            arming_delay_remaining_ms: h.int()?,
            proximity_l1_limit_px: h.int()?,
            maximum_damage: h.int()?,
            fuse_countdown_active: h.boolean()?,
            last_fuse_tick_index: h.int()?,
            previous_legacy_water_effects_flag: h.boolean()?,
            unknown_word_0x134: h.int()?,
            dud: h.boolean()?,
            cannot_be_dud: h.boolean()?,
            water_bubble_emission_accumulator: h.int()?,
            launch: ProjectileLaunchParameters::from_serialized_record(h.ints()?),
            placement_definition: MinePlacementSettings::from_words(h.ints()?),
            proximity_check_phase: if logic >= 30 { h.int()? } else { 0 },
        })
    }
}
