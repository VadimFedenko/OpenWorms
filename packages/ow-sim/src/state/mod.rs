mod handles;
mod landscape;
mod random;
mod read;
mod snapshot;
pub(crate) mod stream;
pub use snapshot::{ReloadError, RoundSnapshot};
mod runtime;
mod teams;
mod turn;
pub use runtime::*;

use crate::{
    init::{ParticipantPresence, ParticipantRules, RoundInitialization, StartError},
    landgen::GeneratedLandscape,
    objects::{self, WeightedChoices},
    round_game_resources::GameResources,
    tasks::{TaskData, TaskTree},
    weapons::WeaponInventoryTable,
    worms,
};
use alloc::{boxed::Box, sync::Arc};
pub use handles::ObjectHandleTable;
pub use landscape::{
    Boundaries, Landscape, TerrainChanges, TerrainInk, TerrainStamp, TerrainStampKind,
};
use ow_types::{Fix16, Frames, GameFrame, TeamNumber, TimerMs};
pub use random::RoundGlobalState;
pub use teams::{Inventory, RoundTeamRoster, Team, WormRosterEntry};
pub use turn::RoundManagerState;

/// The map has already consumed its seed. Constructing a world never rebuilds it.
pub struct RoundSpecification {
    pub round_initialization: RoundInitialization,
    pub land: GeneratedLandscape,
    pub round_game_resources: GameResources,
}

/// S2, after opening the recording and before applying the map border.
pub struct InitialWorld {
    pub round_initialization: RoundInitialization,
    pub round_game_resources: GameResources,
    pub landscape: Landscape,
    pub initial_placement_sites: WeightedChoices,
    pub participants: ParticipantRules,
    /// Cavern flag of the generated map, before applying the indestructible border option.
    pub has_cavern_ceiling: bool,
    pub local_machine_player: i32,
}

/// Frame counters and turn-wide physics modifiers shared by all tasks.
#[derive(Clone, Copy, Debug)]
pub struct RoundControlState {
    pub conclude_round_after_turn: bool,
    pub frame_in_progress: bool,
    pub round_elapsed_ms: TimerMs,
    pub total_active_turn_time_ms: TimerMs,
    /// Delay in frames before end-of-turn resolution; active objects renew it.
    pub turn_resolution_delay_frames: Frames,
    pub worm_selection_enabled_this_turn: bool,
    /// Turn-wide [Damage x2](https://worms2d.info/index.php?oldid=35774) multiplier for damage and explosion reach.
    pub damage_multiplier: u32,
    pub gravity_percentage: i32,
    pub team_taking_turn: TeamNumber,
}

impl Default for RoundControlState {
    fn default() -> Self {
        Self {
            conclude_round_after_turn: false,
            frame_in_progress: false,
            round_elapsed_ms: TimerMs(0),
            total_active_turn_time_ms: TimerMs(0),
            turn_resolution_delay_frames: Frames(0),
            worm_selection_enabled_this_turn: false,
            damage_multiplier: 1,
            gravity_percentage: 100,
            team_taking_turn: TeamNumber(0),
        }
    }
}

/// Runtime counters reset for a new match and excluded from both records.
#[derive(Clone, Default)]
pub struct RoundRuntimeState {
    /// Q16 texture cycles of the wind gauge, outside the checksum.
    pub wind_travel: u32,
    pub utility_slide: i32,
    pub previous_utilities: i32,
    pub(crate) lines: crate::round_manager::lines::StatusLineQueue,
    pub(crate) standings_board: crate::round_manager::team_standings::RoundHealthBarOrder,
    pub turn_checksum_checkpoint: TurnCheckpoint,
    pub engine_frame_count: EngineFrameAccounting,
    pub active_worm_control_counts: crate::init::ActiveTeamControl,
    pub camera_view_target: CameraViewTarget,
    /// One-shot guard for RubberWorm Reaim between turns, not a geometric crosshair test.
    pub reaim_reset_done_between_turns: bool,
    pub cached_contacts: crate::physics::ContactCache,
    pub(crate) drop_cache: crate::physics::DropMaskCache,
    pub mines: alloc::vec::Vec<Option<crate::tasks::TaskId>>,
    pub flamelets: alloc::vec::Vec<Option<crate::tasks::TaskId>>,
    /// Weighted active-projectile budget; projectiles cost 7 and Longbow arrows cost 2.
    pub projectile_budget_used: i32,
    /// Additional frame countdown before an online replay can conclude.
    pub online_settle_delay_frames: Frames,
    pub checkpoint_invalidation_hint: bool,
    pub crates_on_map: u32,
    pub registered_drowning_worm_count: u32,
    pub pending_parachute_cut: bool,
    pub pending_eliminated_team_announcement: i32,
}

#[derive(Clone)]
pub struct RoundSimulationState {
    pub local_player_input: crate::FrameContext,
    pub turn_control: RoundControlState,
    /// Per-round working state. Some fields affect subsequent ticks and must survive a seek.
    pub transient: RoundRuntimeState,
    pub round_initialization: RoundInitialization,
    pub round_game_resources: Arc<GameResources>,
    pub landscape: Landscape,
    pub initial_placement_sites: WeightedChoices,
    pub participants: ParticipantRules,
    /// True for a cavern ceiling or the separately requested indestructible map border.
    pub has_cavern_ceiling_or_indestructible_border: bool,
    pub local_machine_player: i32,
    pub presence: ParticipantPresence,
    pub bounds: Boundaries,
    /// As a signed byte: positive requests manual placement, zero permits fallback,
    /// and negative requires automatic placement even when spawn sites run short.
    pub manual_worm_placement_mode: u8,
    pub water_surface_y_px: i32,
    pub initial_water_surface_y_px: i32,
    pub wind: Fix16,
    pub gravity: Fix16,
    /// Tangential threshold, preserved intermediate value, total absolute velocity threshold.
    /// The middle slot is serialized but has no separately confirmed reader.
    pub collision_stop_thresholds: [Fix16; 3],
    pub handles: ObjectHandleTable,
    pub random: RoundGlobalState,
    pub weapons: Box<WeaponInventoryTable>,
    pub teams: RoundTeamRoster,
    pub turn: RoundManagerState,
    pub frame: GameFrame,
    pub team_health_bar_peak_energy: i32,
    pub cursor: [Fix16; 2],
    /// Recent worm collision pairs used by RubberWorm collision handling.
    pub rubberworm_collision_pair_history: Option<[(u16, u16, u32); 50]>,
    /// Serialized Game Engine Speed (WSC). The replay clock does not yet consume this field.
    /// <https://worms2d.info/index.php?oldid=33805>
    pub game_engine_speed_multiplier: Fix16,
}

/// A failed simulation step invalidates all subsequent state reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Faulted;

#[derive(Clone)]
pub struct RoundWorld {
    origin: Arc<()>,
    pub(crate) faulted: bool,
    pub(crate) state: RoundSimulationState,
    pub(crate) tasks: TaskTree,
    pub(crate) round_conclusion: crate::RoundConclusion,
}

pub fn initialize_round_world(spec: RoundSpecification) -> Result<InitialWorld, StartError> {
    let RoundSpecification {
        round_initialization: pre,
        land,
        round_game_resources,
    } = spec;
    let v = pre.rules.version.logic.0;
    if v < -1 {
        return Err(StartError::UnsupportedLogic(v));
    }
    if pre.teams.roster.len() > 6
        || pre.teams.number_of_alliances > 6
        || pre
            .teams
            .roster
            .iter()
            .any(|t| t.number_of_worms > 8 || t.alliance_index >= pre.teams.number_of_alliances)
    {
        return Err(StartError::InvalidRoster);
    }
    let participants = ParticipantRules::initial(&pre);
    let local_machine_player = if pre.session.playback {
        12
    } else {
        pre.teams
            .local
            .and_then(|n| i32::try_from(n).ok())
            .unwrap_or(-1)
    };
    let has_cavern_ceiling = land.cavern_mode != 0;
    let initial_placement_sites = WeightedChoices::from_positions(&land.placement_holes);
    let landscape = Landscape::new(land, pre.rules.version.legacy_build_165_compatibility)?;
    Ok(InitialWorld {
        round_initialization: pre,
        round_game_resources,
        landscape,
        initial_placement_sites,
        participants,
        has_cavern_ceiling,
        local_machine_player,
    })
}

pub fn finalize_round_resources(initial: InitialWorld) -> Result<RoundSimulationState, StartError> {
    let InitialWorld {
        mut round_initialization,
        round_game_resources,
        mut landscape,
        initial_placement_sites,
        mut participants,
        has_cavern_ceiling,
        local_machine_player,
    } = initial;
    let v = round_initialization.rules.version.logic.0;
    let has_cavern_ceiling_or_indestructible_border =
        has_cavern_ceiling || round_initialization.map_indestructible_border;
    if has_cavern_ceiling_or_indestructible_border {
        landscape.border(round_initialization.map_indestructible_border);
        if v < crate::landgen::FIRST_MASK_ONLY_TERRAIN_LOGIC {
            landscape.paint_indexed_border();
        }
    }
    let (bounds, water_surface_y_px) =
        Boundaries::new(&landscape, has_cavern_ceiling_or_indestructible_border, v);
    let width = i32::from(landscape.collision_mask.width());
    let height = i32::from(landscape.collision_mask.height());
    let manual_worm_placement_mode = if round_initialization
        .teams
        .roster
        .iter()
        .any(|t| t.owner_participant_or_cpu_code < 0)
    {
        255
    } else {
        round_initialization.rules.base.manual_worm_placement
    };
    let weapons = Box::new(WeaponInventoryTable::build(
        &round_initialization,
        width,
        has_cavern_ceiling_or_indestructible_border,
    )?);
    round_initialization.alliances = weapons.alliances.clone();
    round_initialization.rules.expanded_weapon_parameter_bytes =
        weapons.expanded_weapon_parameter_bytes;
    let teams = RoundTeamRoster::new(&round_initialization);
    let mut random = RoundGlobalState::new(
        round_initialization.game_logic_seed,
        teams.roster.len(),
        &mut round_initialization.rules.base,
    );
    if weapons.bad_divisor_fault {
        random.round_end_result_code = 6
    }
    participants.resolve_participant_rules(&round_initialization);
    landscape.is_indestructible = round_initialization.rules.base.land_indestructibility != 0;
    let presence = ParticipantPresence::new(&round_initialization, &participants);
    for id in 1..71 {
        if weapons.available_for_bag(id, &round_initialization) {
            random.rng_selection_bags[4].add(u32::try_from(id).unwrap(), 1)
        }
    }
    let cursor = [width, height].map(|n| Fix16::from_raw(Fix16::from_pixels(n).raw() / 2));
    Ok(RoundSimulationState {
        gravity: round_initialization.rules.extended.gravity,
        local_player_input: Default::default(),
        turn_control: RoundControlState::default(),
        transient: RoundRuntimeState::default(),
        round_initialization,
        round_game_resources: Arc::new(round_game_resources),
        landscape,
        initial_placement_sites,
        participants,
        has_cavern_ceiling_or_indestructible_border,
        local_machine_player,
        presence,
        bounds,
        manual_worm_placement_mode,
        water_surface_y_px,
        initial_water_surface_y_px: water_surface_y_px,
        wind: Fix16::ZERO,
        collision_stop_thresholds: [Fix16::ZERO; 3],
        handles: ObjectHandleTable::new(v),
        random,
        weapons,
        teams,
        turn: RoundManagerState::default(),
        frame: GameFrame(0),
        team_health_bar_peak_energy: 0,
        cursor,
        rubberworm_collision_pair_history: None,
        game_engine_speed_multiplier: Fix16::ZERO,
    })
}

fn collision_settling_thresholds(pre: &RoundInitialization) -> [Fix16; 3] {
    let logic = pre.rules.version.logic.0;
    let e = &pre.rules.extended;
    if logic < 486 {
        return [Fix16::from_raw(0x6666); 3];
    }
    let wind_settling_cutoff_raw = if logic < 496 {
        i32::from(e.maximum_or_fixed_wind_strength.cast_signed())
            .abs()
            .wrapping_mul(65536)
            / 250
    } else {
        0x6666
    };
    let gravity = e.gravity.raw().wrapping_mul(5).wrapping_add(2) / 3;
    [
        wind_settling_cutoff_raw,
        gravity,
        wind_settling_cutoff_raw.max(gravity),
    ]
    .map(Fix16::from_raw)
}

pub fn populate_map_objects(state: RoundSimulationState) -> Result<RoundWorld, StartError> {
    let mut world = RoundWorld {
        origin: Arc::new(()),
        state,
        faulted: false,
        tasks: TaskTree::default(),
        round_conclusion: crate::RoundConclusion::default(),
    };
    world.state.transient.standings_board =
        crate::round_manager::team_standings::RoundHealthBarOrder::new(&world.state.teams);
    let root = world.tasks.round_manager();
    let v = world.state.round_initialization.rules.version.logic.0;
    world.state.collision_stop_thresholds =
        collision_settling_thresholds(&world.state.round_initialization);
    objects::initial_objects(&mut world, root)?;
    for index in 0..world.state.teams.roster.len() {
        let id = u8::try_from(index + 1).unwrap();
        let parent = world.tasks.add(root, TaskData::Team(id));
        let n = world.state.round_initialization.teams.roster[index].number_of_worms;
        let bag = match v {
            ..=76 => 0,
            77..=92 => 8,
            _ => n,
        };
        world.state.teams.roster[index].worm_selection_bag_size = usize::from(bag);
        world.state.teams.roster[index].worm_selection_bag = (1..=u32::from(bag)).collect();
        for slot in 1..=n {
            worms::construct_game_object(&mut world, parent, id, slot)?;
            let needs_placement = world.state.uses_manual_worm_placement();
            let record = &mut world.state.teams.roster[index].worms[usize::from(slot - 1)];
            record.state_code = if needs_placement {
                worms::WormState::ManualPlacementPending
            } else {
                worms::WormState::Idle
            }
            .code();
            world.state.teams.manual_worm_placement_phase_pending |= needs_placement;
        }
    }
    objects::final_objects(&mut world, root);
    let s = &mut world.state;
    s.team_health_bar_peak_energy = s
        .teams
        .roster
        .iter()
        .map(|t| t.initial_team_energy_total)
        .max()
        .unwrap_or(0);
    s.turn = RoundManagerState::start(
        &s.round_initialization,
        s.water_surface_y_px,
        s.random.rng_streams.game.state(),
        s.teams.manual_worm_placement_phase_pending,
    );
    s.game_engine_speed_multiplier = s.round_initialization.rules.extended.game_engine_speed;
    if s.round_initialization.rules.extended.rubberworm_bounciness != Fix16::ZERO
        && !(2..35).contains(&s.round_initialization.rules.version.emulation)
    {
        s.rubberworm_collision_pair_history = Some([(0, 0, 0); 50]);
    }
    Ok(world)
}

impl RoundWorld {
    pub fn start(spec: RoundSpecification) -> Result<Self, StartError> {
        let state = finalize_round_resources(initialize_round_world(spec)?)?;
        populate_map_objects(state)
    }
    /// Track which terrain pixels were painted, for a replaceable visual
    /// surface. Enable before the first replay step and before taking snapshots.
    pub fn enable_terrain_paint_tracking(&mut self) {
        if self.frame().0 == 0 {
            self.state.landscape.enable_paint_tracking();
        }
    }

    /// Branch from an accepted frame without inheriting replay pacing or waiting
    /// for network peers. Keep the original rules, task tree and random streams.
    pub fn fork_local(&self) -> Self {
        let mut world = self.clone();
        world.origin = Arc::new(());
        let session = &mut world.state.round_initialization.session;
        session.playback = false;
        session.online_replay = false;
        session.network = false;
        world.state.transient.engine_frame_count = Default::default();
        world.state.transient.pending_parachute_cut = false;
        world
    }

    pub fn state(&self) -> &RoundSimulationState {
        &self.state
    }
    pub fn tasks(&self) -> &TaskTree {
        &self.tasks
    }
    pub fn frame(&self) -> GameFrame {
        self.state.frame
    }
}
