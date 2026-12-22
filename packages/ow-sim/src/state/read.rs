use super::{ReloadError, RoundSimulationState, RoundWorld, stream::Reader};
use crate::{
    objects::Object,
    sync::SerializedRoundState,
    tasks::{TaskData, TaskTree},
    weapons::{arrow::ARROW_BUDGET_COST, projectile::PROJECTILE_BUDGET_COST},
    worms::Worm,
};
use alloc::{boxed::Box, vec::Vec};

struct RecordTask {
    parent: Option<usize>,
    keys: [u8; 2],
    tag: u8,
    body: Option<(TaskData, Option<[u32; 2]>)>,
}

fn read_tasks(
    state: &mut RoundSimulationState,
    checksummed: &mut Reader<'_>,
    auxiliary: &mut Reader<'_>,
    index_limit: usize,
) -> Result<TaskTree, ReloadError> {
    let logic = state.round_initialization.rules.version.logic.0;
    let maximum_flamelets = usize::try_from(
        state
            .round_initialization
            .rules
            .extended
            .maximum_flamelet_count,
    )
    .map_err(|_| ReloadError::InvalidRecord)?;
    let mut records: Vec<RecordTask> = Vec::new();
    let mut open_record_indices: Vec<usize> = Vec::new();
    loop {
        let [tag] = checksummed.bytes()?;
        if tag != 0 {
            let parent = open_record_indices.last().copied();
            if (tag == 6) != parent.is_none() {
                return Err(ReloadError::InvalidRecord);
            }
            if !matches!(tag, 6..=12 | 15 | 17..=18 | 21 | 23..=26 | 28 | 30) {
                return Err(ReloadError::UnsupportedTag(tag));
            }
            checksummed.expect(&[1, tag])?;
            let keys = checksummed.bytes()?;
            open_record_indices.push(records.len());
            records.push(RecordTask {
                parent,
                keys,
                tag,
                body: None,
            });
            continue;
        }

        let index = open_record_indices
            .pop()
            .ok_or(ReloadError::InvalidRecord)?;
        let record = &mut records[index];
        let (data, indices) = match record.tag {
            6 => {
                state.turn = super::RoundManagerState::read_body(logic, checksummed)?;
                (TaskData::RoundManagerState, None)
            }
            10 => {
                let team = record.keys[1];
                state
                    .team_mut(i32::from(team))
                    .ok_or(ReloadError::InvalidRecord)?
                    .read_body(team, logic, checksummed, auxiliary)?;
                (TaskData::Team(team), None)
            }
            18 => {
                let (worm, indices) = Worm::read_body(state, checksummed, auxiliary)?;
                (TaskData::Worm(Box::new(worm)), Some(indices))
            }
            tag => {
                let (object, indices) =
                    Object::read_body(tag, record.keys, logic, maximum_flamelets, checksummed)?;
                (TaskData::Object(object), indices)
            }
        };
        if data.task_registration_keys() != record.keys {
            return Err(ReloadError::InvalidRecord);
        }
        record.body = Some((data, indices));
        if open_record_indices.is_empty() {
            break;
        }
    }

    // Child traversal order and the two physics lists are independent.
    // Read bodies in stream order, then register tasks in ownership order.
    let mut tree = TaskTree::default();
    let mut ids = Vec::with_capacity(records.len());
    for record in records {
        let (data, indices) = record.body.ok_or(ReloadError::InvalidRecord)?;
        let id = if let Some(parent) = record.parent {
            let parent = ids[parent];
            match &data {
                TaskData::Team(_) if Some(parent) != tree.root() => {
                    return Err(ReloadError::InvalidRecord);
                }
                TaskData::Worm(w) if !matches!(tree.get(parent), Some(TaskData::Team(t)) if *t == w.team) =>
                {
                    return Err(ReloadError::InvalidRecord);
                }
                _ => {}
            }
            let [kind, key] = record.keys;
            if [kind, key] != [0, 0] && tree.registered(kind, key).is_some() {
                return Err(ReloadError::InvalidRecord);
            }
            tree.add(parent, data)
        } else {
            tree.round_manager()
        };
        ids.push(id);
        if let Some(indices) = indices {
            tree.restore_indices(id, indices, index_limit)
                .ok_or(ReloadError::InvalidRecord)?;
        }
    }
    let team_count =
        u8::try_from(state.teams.roster.len()).map_err(|_| ReloadError::InvalidRecord)?;
    let land = tree.registered(1, 0).and_then(|id| tree.get(id));
    if !matches!(land, Some(TaskData::Object(Object::Landscape(land)))
        if land.width == i32::from(state.landscape.collision_mask.width())
            && land.height == i32::from(state.landscape.collision_mask.height()))
        || (1..=team_count).any(|team| tree.registered(21, team).is_none())
    {
        return Err(ReloadError::InvalidRecord);
    }
    Ok(tree)
}

impl RoundWorld {
    /// Decode both streams against this match's fixed setup and terrain context.
    /// No serialized object or index is taken from the current task tree.
    pub(super) fn restore_record(
        &self,
        image: &SerializedRoundState,
        round_conclusion: crate::RoundConclusion,
    ) -> Result<Self, ReloadError> {
        use ow_types::{Fix16, Frames, GameFrame, TeamNumber, TimerMs};
        if self.faulted {
            return Err(ReloadError::Faulted);
        }
        let mut checksummed = Reader::new(&image.checksummed_bytes);
        let mut auxiliary = Reader::new(&image.non_checksummed_bytes);
        let original = &self.state;
        let mut state = original.clone();
        let data = &mut state.turn_control;
        let logic = state.round_initialization.rules.version.logic.0;
        if checksummed.word()? != 2048 {
            return Err(ReloadError::InvalidRecord);
        }
        state.frame = GameFrame(checksummed.word()?);
        data.frame_in_progress = checksummed.boolean()?;
        data.round_elapsed_ms = TimerMs(checksummed.int()?);
        data.total_active_turn_time_ms = TimerMs(checksummed.int()?);
        data.turn_resolution_delay_frames = Frames(checksummed.int()?);
        state.water_surface_y_px = checksummed.int()?;
        state.bounds.bottom_despawn_y = checksummed.int()?;
        state.initial_water_surface_y_px = checksummed.int()?;
        data.worm_selection_enabled_this_turn = checksummed.boolean()?;
        data.damage_multiplier = checksummed.word()?;
        data.gravity_percentage = checksummed.int()?;
        state.team_health_bar_peak_energy = checksummed.int()?;
        data.team_taking_turn = TeamNumber(checksummed.int()?);
        state.handles = super::ObjectHandleTable::read(&mut checksummed, logic)?;
        state.random = super::RoundGlobalState::read(
            &mut checksummed,
            logic,
            original.random.initial_placement_rng,
        )?;
        state.teams = super::RoundTeamRoster::read(&state.round_initialization, &mut checksummed)?;
        if logic < 301
            || state
                .round_initialization
                .omit_alliance_turn_counts_from_snapshot
        {
            // The native reader leaves the six counters alone without this tail.
            state.teams.alliance_turn_counts = original.teams.alliance_turn_counts;
        }
        checksummed.expect(b"!")?;
        if checksummed.int()? != state.water_surface_y_px {
            return Err(ReloadError::InvalidRecord);
        }
        state.gravity = checksummed.fixed()?;
        state.wind = checksummed.fixed()?;
        state.collision_stop_thresholds = auxiliary.ints::<3>()?.map(Fix16::from_raw);
        let tasks = read_tasks(
            &mut state,
            &mut checksummed,
            &mut auxiliary,
            image.checksummed_bytes.len() / 6,
        )?;
        if logic >= 497 {
            state.game_engine_speed_multiplier = checksummed.fixed()?;
        }
        if let Some(rubberworm_collision_pair_history) =
            &mut state.rubberworm_collision_pair_history
        {
            for (a, b, x) in rubberworm_collision_pair_history {
                auxiliary.align(2)?;
                *a = u16::from_le_bytes(auxiliary.bytes()?);
                *b = u16::from_le_bytes(auxiliary.bytes()?);
                *x = auxiliary.word()?;
            }
        }
        checksummed.require_end()?;
        auxiliary.require_end()?;

        let tr = &mut state.transient;
        tr.cached_contacts = Default::default();
        tr.mines.clear();
        tr.flamelets.clear();
        tr.crates_on_map = 0;
        tr.projectile_budget_used = 0;
        tr.registered_drowning_worm_count = 0;
        for (_, task) in tasks.iter() {
            match task {
                TaskData::Worm(w) if w.body.drowning_registered != 0 => {
                    tr.registered_drowning_worm_count += 1
                }
                TaskData::Object(Object::SupplyCrate(_)) => tr.crates_on_map += 1,
                TaskData::Object(Object::Projectile(_)) => {
                    tr.projectile_budget_used = tr
                        .projectile_budget_used
                        .wrapping_add(PROJECTILE_BUDGET_COST);
                }
                TaskData::Object(Object::Arrow(_)) => {
                    tr.projectile_budget_used =
                        tr.projectile_budget_used.wrapping_add(ARROW_BUDGET_COST);
                }
                _ => {}
            }
        }
        tr.camera_view_target.level = 14;
        let active = &mut tr.active_worm_control_counts;
        active.count = 0;
        active.local = 0;
        active.remote_machine = 0;
        active.controlled_by_player = 0;
        for i in 0..state.teams.roster.len() {
            let team = i32::try_from(i + 1).map_err(|_| ReloadError::InvalidRecord)?;
            let slot = core::mem::take(&mut state.teams.roster[i].worm_in_control);
            state.assign_controlled_worm(team, slot);
        }

        Ok(Self {
            origin: self.origin.clone(),
            state,
            tasks,
            faulted: false,
            round_conclusion,
        })
    }
}
