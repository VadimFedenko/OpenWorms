// SPDX-License-Identifier: 0BSD
use super::{PhysicsObjectState, entity::write_words};
use crate::sync::ByteSink;
use crate::weapons::WeaponInventoryTable;
use ow_types::{Fix16, WeaponCode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CrateDropMode {
    DelayedParachute,
    OpenParachute,
    FreeFall,
}

/// Numeric tags in the simulation stream and the crate draw bag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CrateKind {
    #[default]
    NoCrate,
    Weapon,
    Health,
    Utility,
    DonorCard,
}
impl CrateKind {
    pub const fn from_code(code: i32) -> Option<Self> {
        Some(match code {
            0 => Self::NoCrate,
            1 => Self::Weapon,
            2 => Self::Health,
            4 => Self::Utility,
            5 => Self::DonorCard,
            _ => return None,
        })
    }
    pub const fn code(self) -> i32 {
        match self {
            Self::NoCrate => 0,
            Self::Weapon => 1,
            Self::Health => 2,
            Self::Utility => 4,
            Self::DonorCard => 5,
        }
    }
}

#[derive(Clone, Debug)]
pub struct CrateContents {
    pub donor_team: i32,
    pub requested_spawn_x: Fix16,
    pub requested_spawn_y: Fix16,
    pub bonus_points: i32,
    pub bonus_turn_time_seconds: i32,
    pub kind: CrateKind,
    pub weapon_ammo: i32,
    pub weapon_id: i32,
    pub donor_card_ammo: [i32; 71],
    /// Hit points awarded on pickup of this crate, stored in the native task record.
    pub health_crate_energy: i32,
    pub mission_counted: i32,
    /// Undetermined Crates: 0 = determined, 1 = weighted choices, 2 = shuffle bag.
    pub undetermined_reward_mode: i32,
    pub candidate_count: i32,
    pub weighted_crate_weapon_choices: [(i32, i32); 71],
}

impl Default for CrateContents {
    fn default() -> Self {
        Self {
            donor_team: 0,
            requested_spawn_x: Fix16::ZERO,
            requested_spawn_y: Fix16::ZERO,
            bonus_points: 0,
            bonus_turn_time_seconds: 0,
            kind: CrateKind::NoCrate,
            weapon_ammo: 0,
            weapon_id: 0,
            donor_card_ammo: [0; 71],
            health_crate_energy: 0,
            mission_counted: 0,
            undetermined_reward_mode: 0,
            candidate_count: 0,
            weighted_crate_weapon_choices: [(0, 0); 71],
        }
    }
}

impl CrateContents {
    pub(crate) fn set_fixed_weapon(&mut self, weapon: WeaponCode, table: &WeaponInventoryTable) {
        self.weapon_id = weapon.0;
        self.weapon_ammo = table
            .get(weapon)
            .map_or(0, |definition| definition.crate_ammo());
    }

    pub(super) fn weighted_candidates(&self) -> Option<&[(i32, i32)]> {
        self.weighted_crate_weapon_choices
            .get(..usize::try_from(self.candidate_count).ok()?)
    }

    pub(super) fn words(&self) -> [i32; 229] {
        let mut words = [0; 229];
        words[..8].copy_from_slice(&[
            self.donor_team,
            self.requested_spawn_x.raw(),
            self.requested_spawn_y.raw(),
            self.bonus_points,
            self.bonus_turn_time_seconds,
            self.kind.code(),
            self.weapon_ammo,
            self.weapon_id,
        ]);
        words[8..79].copy_from_slice(&self.donor_card_ammo);
        words[79] = self.health_crate_energy;
        words[84] = self.mission_counted;
        words[85] = self.undetermined_reward_mode;
        words[86] = self.candidate_count;
        for (pair, &(weapon, weight)) in words[87..]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(&self.weighted_crate_weapon_choices)
        {
            *pair = [weapon, weight];
        }
        words
    }
}

#[derive(Clone, Debug)]
pub struct SupplyCrate {
    pub entity: PhysicsObjectState,
    pub crate_destruction_started: bool,
    pub handle: i32,
    pub water_bubble_emission_accumulator: i32,
    /// Normalized initial wait progress, incremented by 1310 per simulation frame.
    pub parachute_deployment_progress_fixed: i32,
    pub contents: CrateContents,
    pub destroyed_by_team: i32,
}

impl SupplyCrate {
    pub(super) fn write_body(&self, logic: i32, indices: [u32; 2], out: &mut impl ByteSink) {
        self.entity.write(indices, out);
        out.write(&[15]);
        write_words(
            out,
            &[
                i32::from(self.crate_destruction_started),
                self.handle,
                self.water_bubble_emission_accumulator,
                self.parachute_deployment_progress_fixed,
                0,
            ],
        );
        let words = self.contents.words();
        write_words(out, &words[..if logic >= 80 { 229 } else { 85 }]);
        if logic >= 41 {
            write_words(out, &[self.destroyed_by_team]);
        }
    }
}

impl SupplyCrate {
    pub(super) fn replace_runtime_state(&mut self, state: i32) {
        self.entity.object_state_code = state;
        self.entity.per_step_velocity_retention = match state {
            100 => {
                self.parachute_deployment_progress_fixed = 0;
                Fix16::ZERO
            }
            101 => Fix16::from_raw(0xe8f5),
            _ => Fix16::ONE,
        };
    }
}

pub fn create_supply_crate(
    ctx: &mut crate::GameCtx<'_>,
    _source: crate::tasks::TaskId,
    mut contents: CrateContents,
    entry: CrateDropMode,
) -> Result<crate::tasks::TaskId, crate::StepError> {
    use super::{Object, placement::occupancy_overlap};
    use crate::{GameEvent, StepError, tasks::TaskData};
    let owner = ctx
        .tasks
        .projectile_listener()
        .ok_or(StepError::Fatal("crate without a launcher"))?;
    if matches!(contents.kind, CrateKind::Weapon | CrateKind::Utility)
        && contents.undetermined_reward_mode == 0
        && (62..=70).contains(&contents.weapon_id)
    {
        contents.kind = CrateKind::Utility;
    }
    let weapons = contents.kind == CrateKind::DonorCard;
    let shape = if weapons { 2 } else { 5 };
    let layer = if weapons { 12 } else { 11 };
    let mut entity = PhysicsObjectState::new(
        layer,
        shape,
        ctx.state
            .round_initialization
            .rules
            .extended
            .terrain_friction,
    );
    let mut y = contents.requested_spawn_y;
    let x = contents.requested_spawn_x;
    if let Some(shape) =
        &ctx.state.round_game_resources.collision_shapes[usize::try_from(shape).unwrap()]
    {
        while occupancy_overlap(
            shape,
            (x.floor_pixels(), y.floor_pixels()),
            &ctx.state.landscape.collision_mask,
            (0, 0),
        ) {
            y = y.wrapping_sub(Fix16::from_pixels(16));
        }
    }
    entity.update_position(x, y);
    let control = ctx.state.participants.batty_rope_mode;
    entity.collision_layer_mask =
        0x40080e | if control >= 2 { 0x20 } else { 0 } | if control >= 8 { 0x10 } else { 0 };
    entity.physics_enabled = true;
    entity.restitution_y = Fix16::from_raw(0x8000);
    if weapons {
        entity.velocity_y = Fix16::from_pixels(-4);
    }
    let handle = ctx.state.handles.take();
    ctx.state.handles.touch(handle);
    let mut krate = SupplyCrate {
        entity,
        crate_destruction_started: false,
        handle,
        water_bubble_emission_accumulator: 0,
        parachute_deployment_progress_fixed: 0,
        contents,
        destroyed_by_team: 0,
    };
    let sound = if weapons {
        krate.replace_runtime_state(104);
        Some(20)
    } else {
        match entry {
            CrateDropMode::DelayedParachute => {
                krate.replace_runtime_state(100);
                Some(67)
            }
            CrateDropMode::OpenParachute => {
                krate.replace_runtime_state(101);
                Some(52)
            }
            CrateDropMode::FreeFall => None,
        }
    };
    let id = ctx.spawn(
        owner,
        TaskData::Object(Object::SupplyCrate(alloc::boxed::Box::new(krate))),
    );
    ctx.tasks.register_in_physics_layer(id, layer);
    ctx.state.transient.crates_on_map = ctx.state.transient.crates_on_map.wrapping_add(1);
    ctx.state.record_camera_target(x, y, 12);
    if let Some(sound) = sound {
        ctx.emit(GameEvent::Audio(crate::AudioCue::effect(
            sound,
            if weapons { 8 } else { 2 },
            crate::SoundOrigin::Object(id, x, y),
        )));
    }
    Ok(id)
}

fn crate_voice_cue(weapon: i32) -> Option<i32> {
    Some(match weapon {
        4 => 51,
        43 => 104,
        45 => 61,
        52 => 49,
        53 => 65,
        54 => 102,
        _ => return None,
    })
}

pub(super) fn despawn_supply_crate(
    ctx: &mut crate::GameCtx<'_>,
    id: crate::tasks::TaskId,
    handle: i32,
) {
    ctx.state.handles.release(handle);
    ctx.state.transient.crates_on_map = ctx.state.transient.crates_on_map.wrapping_sub(1);
    ctx.despawn_subtree(id);
}

fn is_sheep(weapon: i32, logic: i32) -> bool {
    matches!(weapon, 23..=25 | 50) || weapon == 5 && logic >= 490
}
pub(super) fn spawn_sheep_from_crate(
    ctx: &mut crate::GameCtx<'_>,
    id: crate::tasks::TaskId,
    krate: &SupplyCrate,
) -> Result<(), crate::StepError> {
    use crate::{
        StepError,
        weapons::{
            ProjectileLaunchParameters,
            projectile::{
                ProjectileLauncherRecord, projectile_budget_exhausted, release_projectile,
            },
        },
    };
    let owner = ctx
        .tasks
        .projectile_listener()
        .ok_or(StepError::Fatal("crate sheep without launcher"))?;
    let forced = ctx.state.random.sheep_heaven_enabled != 0
        && ctx
            .state
            .round_initialization
            .rules
            .extended
            .sheep_heavens_gate_flags
            & 1
            != 0;
    let (x, y) = (krate.entity.x, krate.entity.y);
    let mut contained_weapon_ids = alloc::vec::Vec::new();
    if krate.contents.kind == CrateKind::Weapon {
        contained_weapon_ids.push(krate.contents.weapon_id);
    }
    if krate.contents.kind == CrateKind::DonorCard {
        for (i, &count) in (0..).zip(&krate.contents.donor_card_ammo) {
            if count != 0 {
                contained_weapon_ids.push(i);
            }
        }
    }
    for weapon in contained_weapon_ids {
        if !forced && !is_sheep(weapon, ctx.logic()) {
            if let Some(sample) = crate_voice_cue(weapon) {
                ctx.emit(crate::GameEvent::Audio(crate::AudioCue::effect(
                    sample,
                    2,
                    crate::SoundOrigin::Object(id, x, y),
                )));
            }
            continue;
        }
        if projectile_budget_exhausted(ctx) {
            continue;
        }
        let roll = u16::try_from((ctx.game_random() >> 8) & 65535).unwrap();
        let way = ctx
            .state
            .random
            .choose_from_shuffle_bag(1, roll)
            .ok_or(StepError::Fatal("empty sheep direction bag"))?;
        let width = i32::from(ctx.state.landscape.collision_mask.width());
        let height = i32::from(ctx.state.landscape.collision_mask.height());
        let launch = ProjectileLaunchParameters {
            x,
            y,
            velocity_x: Fix16::from_raw(if way != 0 { -0x18000 } else { 0x18000 }),
            velocity_y: Fix16::from_pixels(-8),
            target_pos_x: Fix16::from_raw(width << 15),
            target_pos_y: Fix16::from_raw(height << 15),
            ..Default::default()
        };
        let launch_definition =
            ProjectileLauncherRecord::from_launch(ctx.state.weapons.crate_sheep());
        release_projectile(ctx, owner, launch_definition, launch)?;
        ctx.emit(crate::GameEvent::Audio(crate::AudioCue::effect(
            50,
            2,
            crate::SoundOrigin::Object(id, x, y),
        )));
    }
    Ok(())
}

pub fn collect_supply_crate(
    ctx: &mut crate::GameCtx<'_>,
    id: crate::tasks::TaskId,
) -> Result<Option<CrateContents>, crate::StepError> {
    use crate::tasks::TaskData;
    let Some(TaskData::Object(super::Object::SupplyCrate(krate))) = ctx.tasks.get(id) else {
        return Ok(None);
    };
    let mut krate = krate.clone();
    if krate.crate_destruction_started {
        return Ok(None);
    }
    super::runtime::reveal_crate(ctx, &mut krate)?;
    despawn_supply_crate(ctx, id, krate.handle);
    Ok(Some(krate.contents))
}

impl SupplyCrate {
    pub(super) fn read_body(
        h: &mut crate::state::stream::Reader<'_>,
        entity: PhysicsObjectState,
        logic: i32,
    ) -> Result<Self, crate::state::ReloadError> {
        use crate::state::ReloadError;
        let crate_destruction_started = h.boolean()?;
        let handle = h.int()?;
        let water_bubble_emission_accumulator = h.int()?;
        let parachute_deployment_progress_fixed = h.int()?;
        h.int()?;
        let mut contents = CrateContents {
            donor_team: h.int()?,
            requested_spawn_x: h.fixed()?,
            requested_spawn_y: h.fixed()?,
            bonus_points: h.int()?,
            bonus_turn_time_seconds: h.int()?,
            kind: CrateKind::from_code(h.int()?).ok_or(ReloadError::InvalidRecord)?,
            weapon_ammo: h.int()?,
            weapon_id: h.int()?,
            donor_card_ammo: h.ints()?,
            health_crate_energy: h.int()?,
            ..Default::default()
        };
        let _: [i32; 4] = h.ints()?;
        contents.mission_counted = h.int()?;
        if logic >= 80 {
            contents.undetermined_reward_mode = h.int()?;
            contents.candidate_count = h.limited_count(71)?;
            for choice in &mut contents.weighted_crate_weapon_choices {
                *choice = (h.int()?, h.int()?);
            }
            if contents.undetermined_reward_mode == 1 {
                let entries = contents
                    .weighted_candidates()
                    .ok_or(ReloadError::InvalidRecord)?;
                // Check only active rows. The total must fit the signed 16.16 draw.
                let total: i64 = entries.iter().map(|&(_, weight)| i64::from(weight)).sum();
                if !(1..=i64::from(i16::MAX)).contains(&total)
                    || entries
                        .iter()
                        .any(|&(weapon, weight)| !(1..=70).contains(&weapon) || weight <= 0)
                {
                    return Err(ReloadError::InvalidRecord);
                }
            }
        }
        let destroyed_by_team = if logic >= 41 { h.int()? } else { 0 };
        Ok(Self {
            entity,
            crate_destruction_started,
            handle,
            water_bubble_emission_accumulator,
            parachute_deployment_progress_fixed,
            contents,
            destroyed_by_team,
        })
    }
}
