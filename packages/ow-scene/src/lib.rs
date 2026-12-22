// SPDX-License-Identifier: 0BSD
//! Read-only scene data for clients presenting a live or replayed match.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod display;
pub use display::{
    Board, DisplayMode, DisplayOptions, FuseLabel, ReviewExit, clock, inventory_tab, seconds,
};
mod effects;
mod particles;
pub use particles::{ParticleField, ParticleKind};
mod labels;
mod motion;
mod object;
pub use motion::{DisplayHistory, MotionSample};
mod worm;

use alloc::{string::String, vec::Vec};
use ow_sim::{
    GameEvent, RoundSimulationState, RoundWorld,
    state::CameraViewportBounds,
    tasks::{TaskData, TaskId},
};
use ow_types::Fix16;

pub use effects::{EffectKind, VisualEffect};
pub use labels::{
    InvalidLanguage, Language, decode_label_bytes, display_weapon_label, encode_legacy_label,
    legacy_character, try_encode_legacy_label,
};
pub use object::{Hitbox, SpritePose, VisualObject, VisualObjectKind};
pub use ow_sim::landgen::SolidPixelMask;
pub use ow_sim::landgen::{Picture as TerrainPicture, TerrainMaterial};
pub use ow_sim::state::{TerrainChanges, TerrainInk, TerrainStamp, TerrainStampKind};
pub use ow_sim::worms::WormState;
pub use worm::{AimMode, AimView, RopeView};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WormInfo {
    #[default]
    Full,
    HealthAndName,
    Health,
    Hidden,
}

impl WormInfo {
    /// Visible rows, with health nearest the worm and the team name furthest away.
    pub fn rows<'a>(
        self,
        health: &'a [u8],
        worm: &'a [u8],
        team: &'a [u8],
    ) -> impl Iterator<Item = (i32, &'a [u8])> {
        let count = match self {
            Self::Hidden => 0,
            Self::Health => 1,
            Self::HealthAndName => 2,
            Self::Full => 3,
        };
        (0..)
            .zip([health, worm, team])
            .take(count)
            .filter(|(_, row)| !row.is_empty())
    }
}

impl TeamView<'_> {
    pub fn worm_label_offset(&self) -> i32 {
        if self.passive && !self.eliminated {
            40
        } else {
            25
        }
    }

    pub fn visible_rows(&self, mode: WormInfo) -> WormInfo {
        if (self.passive || self.eliminated) && mode != WormInfo::Hidden {
            WormInfo::Health
        } else {
            mode
        }
    }
}

/// A frame measured in world pixels, with the terrain origin at the top left.
/// The mask and names are borrowed from the simulation.
pub struct Scene<'a> {
    pub flight_bounds: (i32, i32, i32),
    pub width: i32,
    pub height: i32,
    pub frame: u32,
    /// Presentation delay from this tick towards the preceding one, Q16.
    pub lag: u32,
    pub focus: Option<(i32, i32)>,
    pub water_surface_y_px: i32,
    /// Signed 16.16 wind.
    pub wind: i32,
    /// Smoothed display wind from the landscape task, also restored on seek.
    pub display_wind: i32,
    pub gravity: i32,
    /// Visible tasks ordered from back to front.
    pub objects: Vec<VisualObject<'a>>,
    pub teams: Vec<TeamView<'a>>,
    pub hud: Hud,
    pub rope: Option<RopeView>,
    pub aim: Option<AimView>,
    /// Exact geometry of the currently aimed girder, with its placement status.
    pub placement: Option<PlacementView<'a>>,
    pub effects: Vec<VisualEffect>,
    pub particles: ParticleField,
    /// Display-ready chat lines from commands accepted by the replay feed.
    pub chat: Vec<HudChatLine>,
    pub menu: Option<MenuFrame>,
    pub wins_required: u8,
    pub chat_players: Vec<ChatPlayer>,
    pub chat_prompt: String,
    pub hud_bindings: Option<&'a HudBindings>,
    pub chat_caret: bool,
    pub chat_overlay_visible: bool,
    pub chat_rows_adjustment: i32,
    pub show_inventory: bool,
    /// Pointer in logical HUD pixels, independent of world zoom.
    pub inventory_pointer: Option<(i32, i32)>,
    pub worm_info: WormInfo,
    pub worm_info_opaque: bool,
    pub team_status_autohide: bool,
    pub display: DisplayOptions,
    pub board: Option<Board>,
    pub standing_rows: Vec<(u8, i32)>,
    pub stock_alliance: Option<u8>,
    pub super_weapons: Vec<i32>,
    pub delays: Vec<(i32, i32)>,
    pub extra_info: bool,
    pub crate_contents_visible: bool,
    pub inventory: Vec<(i32, i32)>,
    pub delayed_weapon_ids: Vec<i32>,
    delayed_counts: Vec<(i32, i32)>,
    landscape: &'a ow_sim::state::Landscape,
    pub terrain_changes: &'a TerrainChanges,
    /// Bounds of the destructible terrain inside the striped map border.
    pub terrain_clip: [i32; 4],
    /// Use closed-map scenery for a cavern ceiling or a full indestructible border.
    pub use_closed_map_scenery: bool,
    language: &'a Language,
}

#[derive(Clone, Copy, Debug)]
pub struct MenuFrame {
    pub can_issue_commands: bool,
    pub progress: u16,
    pub volume: u32,
    pub pointer: (i32, i32),
    pub hide_other_hud: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectionStatus {
    Waiting,
    Latency(u32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatPlayer {
    pub name: Vec<u8>,
    pub colours: u8,
    pub connection: Option<ConnectionStatus>,
    pub excluded: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatMessageLine {
    pub text: Vec<u8>,
    pub colour: ChatColour,
}

/// Recorded message bytes stay separate from application-generated Unicode.
pub enum HudChatLine {
    Recorded(ChatMessageLine),
    Caption(String, ChatColour),
}

/// Resolved shortcuts, attached by the host for display only.
#[derive(Clone, Debug, Default)]
pub struct HudBindings {
    pub chat_show: String,
    pub chat_toggle_players: Vec<String>,
    pub weapon_groups: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatColour {
    Anonymous,
    Dim,
    Plain,
    Team(u8),
    Warning,
}

#[derive(Clone, Debug, Default)]
pub struct Hud {
    /// Presentation time for UI animation. Interactive clients supply elapsed real time.
    pub animation_millis: u64,
    pub timer_slide: i32,
    pub timer_pinned: bool,
    pub ending: bool,
    pub transition: u32,
    pub wind_phase: i32,
    pub speed: i32,
    pub laser: bool,
    pub utilities: i32,
    pub strip: (i32, i32),
    pub shake: i32,
    pub flash: i32,
    pub water_flash: u32,
    pub turn_millis: i32,
    pub hot_seat_remaining_ms: i32,
    pub chat_age: Option<u32>,
    /// Displayed countdown, elapsed unlimited turn time, or retreat countdown.
    pub display_turn_millis: i32,
    pub turn_counts_up: bool,
    pub turn_timer_running: bool,
    /// The replay clock is displaying a retreat countdown in its own box.
    pub display_retreat: bool,
    /// Team whose turn timer remains visible during transitions.
    pub timer_team: Option<u8>,
    /// Fraction of the standings panel currently shown, in signed 16.16.
    pub standings_slide: i32,
    pub team_health_bar_peak_energy: i32,
    pub round_elapsed_ms: i32,
    pub round_countdown_ms: i32,
    pub active_team_number: Option<u8>,
    pub worm_in_control: Option<TaskId>,
    pub weapon: Option<i32>,
    pub display_weapon_label: Option<&'static str>,
    /// Negative ammo represents an unlimited supply.
    pub ammo: Option<i32>,
    pub retreating: bool,
    pub placing: bool,
    pub worm_selection_enabled: bool,
    pub sudden_death: bool,
    pub round_finished: bool,
}

#[derive(Clone, Debug)]
pub struct TeamView<'a> {
    pub passive: bool,
    pub eliminated: bool,
    pub wins: u8,
    pub id: u8,
    pub utilities: i32,
    pub flame: i8,
    pub alliance: u8,
    /// Archive colour number, before the match groups nonempty alliances.
    pub colour: u8,
    pub team_flag_pixels: &'a [u8],
    pub team_flag_palette: &'a [u8],
    pub gravestone_sprite_index: i32,
    pub gravestone_pixels: &'a [u8],
    pub gravestone_palette: &'a [u8],
    /// Original null-terminated name field, with the terminator removed.
    pub name: &'a [u8],
    pub health: i32,
    /// Animated health bar length relative to the peak energy recorded for the round, in signed 16.16.
    pub health_bar_fraction: i32,
    pub worms_alive: u8,
    pub active: bool,
    /// A target committed by the team, such as a homing missile destination.
    pub target: Option<(i32, i32)>,
}

#[derive(Clone, Copy, Debug)]
pub struct PlacementView<'a> {
    pub handle: i32,
    pub hitbox: Hitbox<'a>,
    pub valid: bool,
}

/// Convert the scheme's unsigned count-up sentinel only for the regular turn.
fn turn_readout(state: &RoundSimulationState, retreat: bool) -> (i32, bool) {
    if retreat {
        return (state.turn.retreat_time_remaining_ms.cast_signed(), false);
    }
    let duration = state.round_initialization.rules.base.turn_duration_seconds;
    let ms = state.turn.smoothed_turn_timer_ms.cast_signed();
    if duration < 0 && ms >= 32_768_000 {
        (
            (i32::from(duration.cast_unsigned()) * 1000 - ms).max(0),
            true,
        )
    } else {
        (ms, false)
    }
}

impl<'a> Scene<'a> {
    /// Select presentation text without altering simulation or replay data.
    pub fn set_language(&mut self, language: &'a Language) {
        self.language = language;
    }

    pub fn language(&self) -> &'a Language {
        self.language
    }

    pub fn from_world(world: &'a RoundWorld) -> Self {
        let state = world.state();
        let tasks = world.tasks();
        let controls = &state.turn;
        let active = worm_in_control(world);
        let active_team_number = active.map(|(_, w)| w.team).or_else(|| {
            u8::try_from(controls.active_team_number)
                .ok()
                .filter(|id| *id != 0)
        });
        let selected = selected_weapon(state, active);
        let retreating = controls.retreat_time_active != 0;
        let display_retreat = retreating
            || (controls.active_team_number != 0
                && controls.end_of_turn_phase == 0
                && controls.retreat_time_remaining_ms != 0);
        let (display_turn_millis, turn_counts_up) = turn_readout(state, display_retreat);
        let aim = active.and_then(|(_, w)| worm::project_weapon_aim(state, w, selected));
        let hud = Hud {
            timer_pinned: controls.turn_timer_visibility_target != 0
                || retreating
                || controls.retreat_time_remaining_ms != 0,
            timer_slide: controls.turn_timer_visibility.min(65536) as i32,
            ending: controls.end_of_turn_phase != 0 || controls.round_finished != 0,
            strip: (
                state.transient.previous_utilities,
                state.transient.utility_slide,
            ),
            transition: 0,
            speed: state.game_engine_speed_multiplier.raw(),
            wind_phase: ((state.transient.wind_travel >> 13) & 7) as i32,
            shake: if controls.screen_flash_intensity > 0 {
                controls.screen_flash_intensity
            } else {
                controls.earthquake_strength.raw()
            },
            // The simulation already advanced the flash clock. The leading
            // white flash starts at full strength on the triggering frame.
            flash: if controls.flash_target_value > 0
                && controls.screen_flash_phase_fixed_or_inactive >= 0
                && controls.flash_duration_seconds > 0
            {
                let elapsed = controls.screen_flash_phase_fixed_or_inactive
                    - 65536 / controls.flash_duration_seconds / 50;
                65536 - elapsed.clamp(0, 65536) * 3
            } else {
                0
            },
            water_flash: (controls
                .flash_target_value
                .saturating_sub(13107)
                .clamp(0, 65536) as u32)
                >> 8,
            utilities: active_team_number
                .and_then(|id| state.team(i32::from(id)))
                .map_or(0, |t| t.active_utility_flags),
            laser: aim.is_some_and(|a| a.laser),
            animation_millis: u64::from(state.frame.0) * 20,
            hot_seat_remaining_ms: active_team_number
                .and_then(|id| state.team(i32::from(id)))
                .map_or(0, |t| t.hot_seat_timer_ms),
            chat_age: None,
            team_health_bar_peak_energy: state.team_health_bar_peak_energy,
            display_turn_millis,
            turn_counts_up,
            turn_timer_running: state.turn_timer_running(),
            display_retreat,
            timer_team: u8::try_from(controls.turn_statistics_team_number)
                .ok()
                .filter(|&team| team != 0),
            standings_slide: controls.standings_slide,
            turn_millis: if retreating {
                i32::try_from(controls.retreat_time_remaining_ms).unwrap_or(i32::MAX)
            } else {
                controls.remaining_turn_time_ms
            },
            round_elapsed_ms: state.turn_control.round_elapsed_ms.0,
            round_countdown_ms: controls.round_time_remaining_ms.0,
            active_team_number,
            worm_in_control: active.map(|(id, _)| id),
            weapon: selected,
            display_weapon_label: selected.and_then(display_weapon_label),
            ammo: active_team_number
                .zip(selected)
                .map(|(team, weapon)| state.usable_weapon_ammo(i32::from(team), weapon)),
            retreating,
            placing: controls.placing || state.teams.manual_worm_placement_phase_pending,
            worm_selection_enabled: state.turn_control.worm_selection_enabled_this_turn,
            sudden_death: controls.sudden_death != 0,
            round_finished: controls.round_finished != 0,
        };
        let teams = state
            .teams
            .roster
            .iter()
            .enumerate()
            .map(|(index, team)| {
                let id = u8::try_from(index + 1).expect("team ID");
                let original = &state.round_initialization.teams.roster[index];
                TeamView {
                    passive: team.non_playing_team_flag != 0,
                    eliminated: team.eliminated,
                    utilities: team.active_utility_flags,
                    flame: original.wormnet_health_bar_flame_style,
                    wins: original.wins,
                    id,
                    colour: original.team_colour_index,
                    team_flag_pixels: &original.team_flag_pixels,
                    team_flag_palette: &original.team_flag_palette,
                    gravestone_sprite_index: original.gravestone_sprite_index,
                    gravestone_pixels: &original.gravestone_pixels,
                    gravestone_palette: &original.gravestone_palette,
                    alliance: u8::try_from(team.alliance_index).expect("alliance ID"),
                    name: label_bytes(&team.name),
                    health: team.worms.iter().map(|w| w.health.max(0)).sum(),
                    health_bar_fraction: state.random.team_health_bar_fractions[index],
                    worms_alive: u8::try_from(team.worms.iter().filter(|w| w.health > 0).count())
                        .expect("team roster size"),
                    active: active_team_number == Some(id),
                    target: (team.weapon_target_marked != 0)
                        .then_some((team.weapon_target_x >> 16, team.weapon_target_y >> 16)),
                }
            })
            .collect();
        let mut objects: Vec<_> = tasks
            .iter()
            .filter_map(|(id, task)| {
                object::project(state, id, task, hud.worm_in_control == Some(id))
            })
            .collect();
        objects.sort_by_key(|object| object.depth);

        let landscape = &state.landscape.collision_mask;
        let focus = focus(state)
            .or_else(|| active.map(|(_, w)| floor_world_to_pixels(w.entity.x, w.entity.y)));
        let placement = active
            .zip(aim)
            .filter(|_| matches!(selected, Some(34 | 36)))
            .and_then(|((id, worm), aim)| {
                let team = state.team(i32::from(worm.team))?;
                let handle = team.placement_cursor_mask_index;
                let shape = state
                    .round_game_resources
                    .placement_cursor_masks
                    .get(usize::try_from(handle).ok()?)?;
                let (x, y) = aim.target;
                let left = x - i32::from(shape.width()) / 2;
                let top = y - i32::from(shape.height()) / 2;
                let hitbox = Hitbox::new(shape, left, top)?;
                let valid = ow_sim::physics::girder_placement_valid(state, tasks, id, handle, x, y)
                    .unwrap_or(false);
                Some(PlacementView {
                    handle,
                    hitbox,
                    valid,
                })
            });
        Self {
            flight_bounds: (
                state.bounds.left.floor_pixels(),
                state.bounds.top.floor_pixels(),
                state.bounds.right.floor_pixels(),
            ),
            width: i32::from(landscape.width()),
            height: i32::from(landscape.height()),
            frame: state.frame.0,
            lag: 0,
            focus,
            water_surface_y_px: state.water_surface_y_px,
            wind: state.wind.raw(),
            display_wind: match tasks.registered(1, 0).and_then(|id| tasks.get(id)) {
                Some(TaskData::Object(ow_sim::objects::Object::Landscape(land))) => {
                    land.visual_wind_smoothed
                }
                _ => state.wind.raw(),
            },
            gravity: state.gravity.raw(),
            objects,
            teams,
            hud,
            rope: active.and_then(|(_, w)| worm::rope(state, w)),
            aim,
            placement,
            effects: Vec::new(),
            particles: ParticleField::new(
                state.round_initialization.game_logic_seed,
                world.frame().0,
            ),
            chat: Vec::new(),
            menu: None,
            wins_required: state.round_initialization.rules.base.number_of_wins,
            chat_players: Vec::new(),
            chat_prompt: String::new(),
            hud_bindings: None,
            chat_caret: false,
            chat_overlay_visible: false,
            chat_rows_adjustment: 0,
            show_inventory: false,
            inventory_pointer: None,
            worm_info: WormInfo::Full,
            worm_info_opaque: true,
            team_status_autohide: false,
            display: DisplayOptions::default(),
            board: None,
            standing_rows: state.standing_rows(),
            super_weapons: Vec::new(),
            delays: Vec::new(),
            stock_alliance: None,
            extra_info: true,
            crate_contents_visible: false,
            inventory: Vec::new(),
            delayed_weapon_ids: Vec::new(),
            delayed_counts: Vec::new(),
            landscape: &state.landscape,
            terrain_changes: &state.landscape.changes,
            terrain_clip: state.landscape.destructible_bounds,
            use_closed_map_scenery: state.has_cavern_ceiling_or_indestructible_border,
            language: Language::english(),
        }
    }

    pub fn hide_replay_extra_info(&mut self) {
        self.extra_info = false;
        self.crate_contents_visible = false;
        for object in &mut self.objects {
            if object.kind == VisualObjectKind::Projectile {
                object.timer_millis = object.projectile_timer(false);
            }
            if object.kind == VisualObjectKind::Mine {
                object.phase = 0;
                object.timer_millis = None;
            }
            if object.kind == VisualObjectKind::SupplyCrate {
                object.weapon = None;
                object.super_weapon_crate = false;
            }
        }
    }

    pub fn reveal_crate_contents(&mut self, world: &RoundWorld) {
        self.crate_contents_visible = true;
        for object in &mut self.objects {
            if object.kind != VisualObjectKind::SupplyCrate {
                continue;
            }
            if let Some(TaskData::Object(ow_sim::objects::Object::SupplyCrate(krate))) =
                world.tasks().get(object.id)
            {
                object.weapon = some_weapon(krate.contents.weapon_id);
                object.super_weapon_crate = krate.contents.kind
                    == ow_sim::objects::CrateKind::Weapon
                    && object.weapon.is_some_and(|id| {
                        ow_sim::weapons::is_super(
                            id as usize,
                            world
                                .state()
                                .participants
                                .select_worm_counts_as_super_weapon,
                        )
                    });
            }
        }
    }

    /// Keep showing the outgoing team's stock until the next turn starts.
    pub fn show_inventory(&mut self, world: &RoundWorld) {
        self.inventory.clear();
        self.delays.clear();
        self.super_weapons.clear();
        self.delayed_weapon_ids.clear();
        self.delayed_counts.clear();
        self.show_inventory = true;
        let state = world.state();
        // The round manager keeps the reaction team across the gap, including
        // in snapshots. Do not mark that team active in the rest of the HUD.
        let team = self
            .hud
            .active_team_number
            .map(i32::from)
            .unwrap_or(state.turn.turn_reaction_team_number.cast_signed());
        let team = self
            .stock_alliance
            .or(self
                .display
                .alliance
                .filter(|_| self.display.mode != DisplayMode::Replay))
            .and_then(|a| {
                self.teams
                    .iter()
                    .find(|t| t.alliance == a && self.can_inspect(t))
            })
            .map_or(team, |t| i32::from(t.id));
        if let Some(t) = state.team(team) {
            if !self
                .teams
                .iter()
                .any(|v| i32::from(v.id) == team && self.can_inspect(v))
            {
                return;
            }
            self.stock_alliance = Some(t.alliance_index as u8);
            let stock = &state.teams.inventories[t.alliance_index];
            for id in 1..=66 {
                if ow_sim::weapons::is_super(
                    id as usize,
                    state.participants.select_worm_counts_as_super_weapon,
                ) {
                    self.super_weapons.push(id);
                }
                let count = state.usable_weapon_ammo(team, id);
                if count != 0 {
                    self.inventory.push((id, count));
                } else if stock.weapon_ammo_counts[id as usize] != 0 {
                    self.delays
                        .push((id, stock.weapon_delay_turns_or_lock[id as usize]));
                    self.delayed_weapon_ids.push(id);
                    self.delayed_counts
                        .push((id, stock.weapon_ammo_counts[id as usize]));
                }
            }
        }
    }

    /// Project the events emitted by the step that produced this frame.
    /// A client retaining effects across frames can project each event at its own frame.
    pub fn with_event_sink(world: &'a RoundWorld, events: &[GameEvent]) -> Self {
        let mut scene = Self::from_world(world);
        scene.effects = events
            .iter()
            .filter_map(|event| VisualEffect::from_event(event, scene.frame))
            .collect();
        scene.particles.update(world, &scene.effects);
        scene
    }

    pub fn solid(&self, x: i32, y: i32) -> bool {
        self.landscape.solid(x, y)
    }

    /// The LSB-first packed mask and its row stride in bytes.
    pub fn landscape_bits(&self) -> (&'a [u8], usize) {
        (
            self.landscape.collision_mask.bytes(),
            self.landscape.collision_mask.stride(),
        )
    }

    /// The current indexed terrain picture and its row stride in bytes.
    /// Zero is transparent. The visible art can differ from the collision mask.
    pub fn landscape_art(&self) -> (&'a [u8], usize) {
        (&self.landscape.art.pixels, self.landscape.art.stride)
    }

    pub fn terrain_stamps(&self) -> &[TerrainStamp] {
        self.landscape.terrain_stamps()
    }

    pub fn has_paint_edits(&self) -> bool {
        self.landscape.has_paint_edits()
    }

    pub fn terrain_ink(&self, x: i32, y: i32) -> TerrainInk {
        self.landscape.ink(x, y)
    }

    pub fn art_index(&self, x: i32, y: i32) -> u8 {
        self.landscape.art.get(x, y)
    }
}

fn selected_weapon(
    state: &RoundSimulationState,
    active: Option<(TaskId, &ow_sim::worms::Worm)>,
) -> Option<i32> {
    active
        .and_then(|(_, w)| some_weapon(w.body.selected_weapon_id))
        .or_else(|| {
            let team = active.map_or(state.turn.active_team_number, |(_, w)| i32::from(w.team));
            state
                .team(team)
                .and_then(|t| some_weapon(t.selected_weapon_id))
        })
}

fn worm_in_control(world: &RoundWorld) -> Option<(TaskId, &ow_sim::worms::Worm)> {
    let state = world.state();
    let tasks = world.tasks();
    let turn = &state.turn;
    let selected = state.team(turn.active_team_number).and_then(|team| {
        let slot = if team.worm_in_control != 0 {
            team.worm_in_control
        } else {
            turn.active_worm_slot
        };
        if slot <= 0 {
            return None;
        }
        let key = u8::try_from(16 * turn.active_team_number + slot).ok()?;
        let id = tasks.registered(2, key)?;
        let TaskData::Worm(worm) = tasks.get(id)? else {
            return None;
        };
        Some((id, worm.as_ref()))
    });
    selected.or_else(|| {
        tasks.iter().find_map(|(id, task)| match task {
            TaskData::Worm(worm) if worm.body.controls_current_turn != 0 => {
                Some((id, worm.as_ref()))
            }
            _ => None,
        })
    })
}

/// Home follows only the current player, never a projectile or a stale turn slot.
pub fn home_position(world: &RoundWorld, pressed: bool) -> Option<(i32, i32)> {
    let (_, worm) = worm_in_control(world)?;
    let team = world.state().team(i32::from(worm.team))?;
    if team.controls_current_turn == 0 || worm.state() == WormState::ManualPlacementPending {
        return None;
    }
    let targeting = team.worm_action_finished == 0
        && (team.traits.uses_mouse_aiming
            || (team.traits.needs_mouse_target && team.weapon_target_marked == 0));
    if !pressed && (team.active_roaming_flight_count != 0 || targeting) {
        return None;
    }
    Some(floor_world_to_pixels(worm.entity.x, worm.entity.y))
}

pub fn active_worm_position(world: &RoundWorld) -> Option<(i32, i32)> {
    worm_in_control(world)
        .filter(|(_, worm)| worm.state() != WormState::ManualPlacementPending)
        .map(|(_, worm)| floor_world_to_pixels(worm.entity.x, worm.entity.y))
        .or_else(|| focus(world.state()))
}

fn focus(state: &RoundSimulationState) -> Option<(i32, i32)> {
    let focus = &state.transient.camera_view_target;
    let CameraViewportBounds {
        left,
        right,
        top,
        bottom,
    } = focus
        .explicit_bounds
        .or_else(|| focus.grouped_by_reason.iter().flatten().copied().next())?;
    let center = |a: Fix16, b: Fix16| {
        i32::try_from((i64::from(a.raw()) + i64::from(b.raw())) >> 17)
            .expect("fixed-point midpoint")
    };
    Some((center(left, right), center(top, bottom)))
}

use ow_types::bytes_before_nul as label_bytes;

fn some_weapon(weapon: i32) -> Option<i32> {
    (weapon > 0).then_some(weapon)
}

fn floor_world_to_pixels(world_x: Fix16, world_y: Fix16) -> (i32, i32) {
    (world_x.floor_pixels(), world_y.floor_pixels())
}
