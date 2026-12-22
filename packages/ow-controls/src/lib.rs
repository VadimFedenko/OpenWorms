// SPDX-License-Identifier: 0BSD
//! Translate logical buttons and world coordinates into ordered simulation events.
//! Sample once per simulation tick, including turns controlled by another player.
//! The caller owns the clock, world, transport, and authority checks.
//!
//! A client keeps one controller for the lifetime of a match. It translates
//! platform key codes into [GameKey] and screen coordinates into world pixels.
//!
//! ```
//! use ow_controls::{ControlScope, GameKey, PlayerInput};
//! use ow_types::{GameInputEvent, TeamNumber};
//! # fn example(world: &ow_sim::RoundWorld, tick: u32) {
//! let mut player = PlayerInput::new(ControlScope::Team(TeamNumber(1)));
//! // When the user presses the configured fire button
//! player.key(world.state(), GameKey::Fire, true);
//! // Once per tick, including ticks without new device events
//! let packet: (u32, Vec<GameInputEvent>) = (tick, player.sample_in_world(world));
//! # }
//! ```
//!
//! Keep the batch for retries. A host must check sender ownership, tick and
//! allowed commands before applying remote events. Use [ControlScope::AllTeams]
//! for hot-seat play and [local_step] to apply a batch to a local round.
#![no_std]
extern crate alloc;
use alloc::vec::Vec;
use ow_sim::{RoundSimulationState, StepInput, WeaponBehaviourFlags, worms::WormState};
use ow_types::{
    GameInputEvent as Event, TeamNumber, WeaponParameterChange as Setting, WormAddress,
    WormControl as Control, WormNumber,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GameKey {
    Left,
    Right,
    Up,
    Down,
    LockFacing,
    Jump,
    VerticalJump,
    Fire,
    NextWorm,
    WeaponGroup(u8),
    Number(u8),
    Bounce(bool),
    Thought,
}

/// Which turns this producer may supply. Network authority stays with the host.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ControlScope {
    AllTeams,
    Team(TeamNumber),
}

/// One instance per input source. Create a fresh instance when replacing the world.
pub struct PlayerInput {
    scope: ControlScope,
    turn: Option<(i32, WormAddress)>,
    held: Vec<GameKey>,
    pending: Vec<Event>,
    cursor: Option<(i32, i32)>,
    sent_cursor: Option<(i32, i32)>,
    used_rope: bool,
    bridge_started: bool,
    walk_pause: bool,
    detonate: bool,
    charging_key: Option<GameKey>,
}

/// Timing for a local player. The caller chooses when to advance the tick.
pub fn local_context() -> ow_sim::FrameContext {
    let mut context = ow_sim::FrameContext::default();
    context.prepare.poll_local_controls = true;
    context
}

/// Prepare a standalone simulation step with no buffering.
pub fn local_step(actions: &[Event]) -> StepInput<'_> {
    StepInput {
        actions,
        context: local_context(),
    }
}

impl PlayerInput {
    pub fn new(scope: ControlScope) -> Self {
        Self {
            scope,
            turn: None,
            held: Vec::new(),
            pending: Vec::new(),
            cursor: None,
            sent_cursor: None,
            used_rope: false,
            bridge_started: false,
            walk_pause: false,
            detonate: false,
            charging_key: None,
        }
    }

    /// Discard queued and held inputs on discontinuities such as rollback.
    pub fn reset(&mut self) {
        *self = Self::new(self.scope);
    }

    pub fn target(&self, state: &RoundSimulationState) -> Option<WormAddress> {
        let n = state.turn.active_team_number;
        if let ControlScope::Team(team) = self.scope
            && team.0 != n
        {
            return None;
        }
        let team = state.team(n)?;
        state.worm(n, team.selected_worm_slot)?;
        (team.controls_current_turn != 0 && team.selected_worm_slot > 0).then_some(WormAddress {
            team: TeamNumber(n),
            worm: WormNumber(team.selected_worm_slot),
        })
    }

    fn sync(&mut self, state: &RoundSimulationState) -> Option<WormAddress> {
        let target = self.target(state);
        let turn = target.map(|t| (state.turn.current_turn_index, t));
        if self.turn != turn {
            self.reset();
            self.turn = turn;
        }
        target
    }

    /// Release controls on focus loss or pause, including any active charge.
    pub fn release(&mut self, state: &RoundSimulationState) {
        self.reset();
        if let Some(target) = self.sync(state)
            && state.worm(target.team.0, target.worm.0).is_some_and(|w| {
                w.state() == WormState::Charging && w.weapon_action_in_progress != 0
            })
        {
            self.control(target, Control::SpacebarAction, false);
        }
    }

    pub fn select_weapon(
        &mut self,
        state: &RoundSimulationState,
        weapon: ow_types::WeaponCode,
    ) -> bool {
        let Some(target) = self.sync(state) else {
            return false;
        };
        if !(1..=66).contains(&weapon.0) || state.usable_weapon_ammo(target.team.0, weapon.0) == 0 {
            return false;
        }
        let team = state.team(target.team.0).unwrap();
        let worm = state.worm(target.team.0, target.worm.0).unwrap();
        if !can_choose(team, worm) {
            return false;
        }
        self.pending.push(Event::WeaponSelection {
            target,
            weapon,
            announce_selection: 1,
        });
        true
    }

    /// Consume edges and sample held controls. The returned batch can be
    /// retained for transmission or resimulation without polling a second time.
    pub fn sample(&mut self, state: &RoundSimulationState) -> Vec<Event> {
        if let Some(target) = self.sync(state) {
            let team = state.team(target.team.0).unwrap();
            if let Some((x, y)) = self.cursor.take() {
                self.sent_cursor = Some((x, y));
                self.pending.insert(
                    0,
                    Event::CursorMovement {
                        team: target.team,
                        x,
                        y,
                    },
                );
            }
            let worm = state.worm(target.team.0, target.worm.0).unwrap();
            if self
                .charging_key
                .is_some_and(|key| action_for(key, worm.state()) != Control::SpacebarAction)
            {
                self.charging_key = None;
            }
            // A key remains available until an enabled action consumes it.
            // Movement is continuous, while a turn of the strike cursor uses up
            // that arrow until it is released.
            let mut keys = core::mem::take(&mut self.held);
            keys.sort_unstable_by_key(|&key| key_priority(key, team.traits));
            keys.retain(|&key| !self.poll_key(state, target, key));
            self.held = keys;
            if core::mem::take(&mut self.detonate)
                && team.active_projectile_count != 0
                && team.registered_remote_trigger_count != 0
                && !self.pending.iter().any(|e| {
                    matches!(
                        e,
                        Event::Control {
                            control: Control::TriggerSelfManagedWeapon,
                            ..
                        }
                    )
                })
            {
                self.control(target, Control::TriggerSelfManagedWeapon, true);
            }
            self.sample_movement(state, target);

            let clicked = self
                .pending
                .iter()
                .any(|e| matches!(e, Event::ClickWeaponTarget { .. }));
            self.pending.sort_by_key(|e| input_order(e, clicked));
        }
        core::mem::take(&mut self.pending)
    }

    /// Consume automatic follow-up actions only on the local input producer.
    pub fn observe(&mut self, state: &RoundSimulationState, events: &[ow_sim::GameEvent]) {
        if let Some(target) = self.sync(state) {
            // Choosing a targeted weapon can move the cursor without mouse input.
            // Report the new position once, unless a click supersedes it.
            let team = state.team(target.team.0).unwrap();
            if cursor_active(state, team)
                && events.iter().any(|event| {
                    matches!(event,
                        ow_sim::GameEvent::Notification { kind, words, .. }
                        if *kind == ow_sim::GameMessageCode::WEAPON_SELECTION
                            && words.first() == Some(&target.team.0)
                    )
                })
            {
                let [x, y] = state.cursor.map(|p| p.floor_pixels());
                if self.sent_cursor != Some((x, y)) {
                    self.cursor = Some((x, y));
                }
            }
            self.detonate |= events.iter().any(|e| {
                matches!(e, ow_sim::GameEvent::Notification {kind,words,..}
                if *kind == ow_sim::GameMessageCode::PENDING_REMOTE_DETONATION
                    && words.first() == Some(&target.team.0))
            });
        }
    }

    /// Record a physical key transition. A key released before the next
    /// tick is no longer down when the game polls it.
    pub fn key(&mut self, state: &RoundSimulationState, key: GameKey, pressed: bool) {
        let Some(target) = self.sync(state) else {
            return;
        };
        if pressed {
            if !self.held.contains(&key) {
                self.held.push(key);
            }
        } else {
            self.held.retain(|&k| k != key);
            if self.charging_key == Some(key) {
                self.charging_key = None;
                if state.worm(target.team.0, target.worm.0).is_some_and(|w| {
                    w.state() == WormState::Charging && w.weapon_action_in_progress != 0
                }) {
                    self.control(target, Control::SpacebarAction, false);
                }
            }
        }
    }

    /// The physical worm also tracks rope use and how many bridge pieces were placed.
    pub fn key_in_world(&mut self, world: &ow_sim::RoundWorld, key: GameKey, pressed: bool) {
        self.refresh_body(world);
        self.key(world.state(), key, pressed);
    }

    /// Poll the current body when a key may have waited through a state change.
    pub fn sample_in_world(&mut self, world: &ow_sim::RoundWorld) -> Vec<Event> {
        if !self.held.is_empty() {
            self.refresh_body(world);
        }
        self.sample(world.state())
    }

    fn refresh_body(&mut self, world: &ow_sim::RoundWorld) {
        if let Some(target) = self.sync(world.state())
            && let Some(w) = controlled_worm(world, target)
        {
            self.used_rope = w.body.rope_use_registered != 0;
            self.bridge_started = w.body.weapon_use_shot_limit > 0 && w.body.shots_used > 0;
        }
    }

    fn poll_key(
        &mut self,
        state: &RoundSimulationState,
        target: WormAddress,
        key: GameKey,
    ) -> bool {
        use GameKey::*;
        let n = target.team.0;
        let team = state.team(n).unwrap();
        let (selected, traits) = (team.selected_weapon_id, team.traits);
        let worm = state.worm(n, target.worm.0).unwrap();
        let activity = worm.state();
        let steering = team.active_roaming_flight_count > 0;
        let version = state.round_initialization.rules.version.logic.0;
        let aiming = cursor_active(state, team);
        if matches!(key, Fire | Jump)
            && team.active_projectile_count != 0
            && team.registered_remote_trigger_count > 0
            && (key == Jump) == (activity.uses_transport_controls() || self.used_rope)
        {
            self.control(target, Control::TriggerSelfManagedWeapon, true);
            return true;
        }
        if team.worm_action_finished != 0 {
            return false;
        }
        if matches!(key, WeaponGroup(_) | Number(_) | Bounce(_))
            && (!can_choose(team, worm) || steering)
        {
            return false;
        }
        if matches!(key, Left | Right) && aiming && !steering && worm.weapon_action_in_progress == 0
        {
            let delta = if key == Left { -1 } else { 1 };
            if traits.supports_directional_aimer {
                if self
                    .pending
                    .iter()
                    .any(|e| matches!(e, Event::ChangeStrikeAimerDirection(..)))
                {
                    return false;
                }
                self.pending
                    .push(Event::ChangeStrikeAimerDirection(target.team, delta));
            } else if matches!(selected, 34 | 36) {
                let first = i32::from(!self.bridge_started);
                let shape = self.shape(team);
                let next = match shape + delta {
                    i if i < first => 18,
                    i if i > 18 => first,
                    i => i,
                };
                self.pending
                    .push(Event::ChangeGirderOrientation(target.team, next));
            }
            return traits.supports_directional_aimer || matches!(selected, 34 | 36);
        }
        if activity == WormState::ManualPlacementPending {
            return false;
        }
        match key {
            Left | Right | Up | Down | LockFacing => return false,
            Thought if !steering || version >= 487 => {
                self.control(target, Control::ShowThoughtBubble, true)
            }
            NextWorm
                if state.turn_control.worm_selection_enabled_this_turn
                    && worm.weapon_action_in_progress == 0
                    && (!aiming || version >= 483)
                    && (!steering || version >= 487) =>
            {
                self.pending.push(Event::SelectNextWorm(target))
            }
            Thought | NextWorm => return false,
            VerticalJump | Fire | Jump if aiming || steering => return false,
            VerticalJump => self.control(target, Control::UpwardJumpOrBackflip, true),
            Fire | Jump => {
                let action = action_for(key, activity);
                if action == Control::SpacebarAction {
                    if selected == 0 && activity != WormState::RopeRoll {
                        return false;
                    }
                    self.charging_key = Some(key);
                }
                self.control(target, action, true);
            }
            WeaponGroup(group) => {
                let mut available = state.weapons.weapon_definitions()[1..=66]
                    .iter()
                    .filter(|w| {
                        w.keyboard_weapon_group() == i32::from(group)
                            && state.usable_weapon_ammo(n, w.id.0) != 0
                    });
                let Some(first) = available.next() else {
                    return true;
                };
                let weapon = core::iter::once(first)
                    .chain(available)
                    .skip_while(|w| w.id.0 != selected)
                    .nth(1)
                    .unwrap_or(first)
                    .id;
                self.pending.push(Event::WeaponSelection {
                    target,
                    weapon,
                    announce_selection: 1,
                });
            }
            Number(value) => {
                let extended = state
                    .round_initialization
                    .rules
                    .extended
                    .extended_fuses_and_herds
                    != 0;
                if value > 9
                    || (!extended && !(1..=5).contains(&value))
                    || (value == 0 && state.round_initialization.rules.version.emulation < 27)
                {
                    return false;
                }
                let setting = if traits.display_weapon_fuse {
                    Setting::FuseSecondsMinusOne(i32::from(value) - 1)
                } else if traits.displays_herd_size {
                    Setting::HerdSize(if value == 0 { 10 } else { value.into() })
                } else {
                    return false;
                };
                self.pending
                    .push(Event::SetWeaponSetting { target, setting });
            }
            Bounce(high) if traits.display_grenade_bounce => {
                if self.pending.iter().any(|e| {
                    matches!(
                        e,
                        Event::SetWeaponSetting {
                            setting: Setting::BounceHeight(_),
                            ..
                        }
                    )
                }) {
                    return false;
                }
                self.pending.push(Event::SetWeaponSetting {
                    target,
                    setting: Setting::BounceHeight(high.into()),
                })
            }
            Bounce(_) => return false,
        }
        true
    }

    /// Accumulate deltas against the pending aim until the next simulation tick.
    pub fn move_pointer(
        &mut self,
        world: &ow_sim::RoundWorld,
        dx: i32,
        dy: i32,
        click: bool,
    ) -> bool {
        let state = world.state();
        if self.sync(state).is_none() {
            return false;
        }
        let [cx, cy] = state.cursor.map(|p| p.floor_pixels());
        let (x, y) = self.cursor.unwrap_or((cx, cy));
        let wide = state.round_initialization.rules.version.logic.0 >= 31;
        let left = state.bounds.left.floor_pixels() - if wide { 4 } else { 0 };
        let right = state.bounds.right.floor_pixels() + if wide { 3 } else { -8 };
        let top = if state.has_cavern_ceiling_or_indestructible_border {
            0
        } else {
            -256
        };
        let bottom = state.water_surface_y_px - if wide { 2 } else { 24 };
        self.pointer(
            world,
            x.saturating_add(dx).clamp(left, right.max(left)),
            y.saturating_add(dy).clamp(top, bottom.max(top)),
            click,
        )
    }

    /// Returns whether the current weapon consumes the world-space pointer.
    pub fn pointer(&mut self, world: &ow_sim::RoundWorld, x: i32, y: i32, click: bool) -> bool {
        let state = world.state();
        let Some(target) = self.sync(state) else {
            return false;
        };
        let team = state.team(target.team.0).unwrap();
        let (weapon, traits) = (team.selected_weapon_id, team.traits);
        if team.worm_action_finished != 0
            || team.active_roaming_flight_count != 0
            || state
                .worm(target.team.0, target.worm.0)
                .is_some_and(|w| w.weapon_action_in_progress != 0)
            || ((483..487).contains(&state.round_initialization.rules.version.logic.0)
                && state.turn.retreat_time_active != 0)
            || (!traits.needs_mouse_target && !traits.supports_directional_aimer)
        {
            return false;
        }
        if team.weapon_target_marked != 0
            && weapon == team.selected_weapon_id
            && !traits.uses_mouse_aiming
        {
            return click
                && team.weapon_selection_enabled != 0
                && self.select_weapon(state, ow_types::WeaponCode(weapon));
        }
        if self
            .pending
            .iter()
            .any(|e| matches!(e, Event::ClickWeaponTarget { .. }))
        {
            return true;
        }
        let shape = team.placement_cursor_mask_index;
        let (x, y) = if matches!(weapon, 34 | 36) {
            let origin = controlled_worm(world, target).map(|w| [w.entity.x, w.entity.y]);
            let [px, py] =
                state.girder_cursor(shape, [x, y].map(ow_types::Fix16::from_pixels), origin);
            (px.floor_pixels(), py.floor_pixels())
        } else {
            (x, y)
        };
        let (Ok(x), Ok(y)) = (i16::try_from(x), i16::try_from(y)) else {
            return false;
        };
        let (x, y) = if click && weapon == 40 {
            match world.teleport_spot(target, x, y) {
                Some(spot) => spot,
                None if state.round_initialization.rules.version.logic.0 < 2 => return true,
                None => (x, y),
            }
        } else {
            (x, y)
        };
        if !click {
            self.cursor = Some((x.into(), y.into()));
        } else {
            // The target already carries this tick's final coordinates.
            self.cursor = None;
            // Target parameters describe the cursor visible before this tick.
            self.pending.push(Event::ClickWeaponTarget {
                target,
                x,
                y,
                direction: team.strike_aimer_direction,
                placement_mask_index: shape,
            });
            if traits.uses_mouse_aiming {
                let activity = state.worm(target.team.0, target.worm.0).unwrap().state();
                let rules = &state.round_initialization.rules;
                if activity.uses_transport_controls()
                    || matches!(
                        activity,
                        WormState::Aiming | WormState::ManualPlacementPending
                    )
                {
                    self.control(target, Control::SpacebarAction, true);
                } else if activity == WormState::RopeRoll
                    && rules.version.logic.0 >= 385
                    && rules.base.super_weapons_enabled != 0
                {
                    self.control(target, Control::JumpOrDetach, true);
                }
            }
        }
        true
    }
}

impl PlayerInput {
    fn control(&mut self, target: WormAddress, control: Control, pressed: bool) {
        self.pending.push(Event::Control {
            target,
            control,
            pressed,
        });
    }

    fn shape(&self, team: &ow_sim::state::Team) -> i32 {
        self.pending
            .iter()
            .rev()
            .find_map(|e| match e {
                Event::ChangeGirderOrientation(_, shape) => Some(*shape),
                _ => None,
            })
            .unwrap_or(team.placement_cursor_mask_index)
    }

    // Sample one direction set per tick, independent of OS key event order.
    fn sample_movement(&mut self, state: &RoundSimulationState, target: WormAddress) {
        use GameKey::*;
        let team = state.team(target.team.0).unwrap();
        let worm = state.worm(target.team.0, target.worm.0).unwrap();
        let held = |key| self.held.contains(&key);
        let (left, right, up, down, lock) = (
            held(Left),
            held(Right),
            held(Up),
            held(Down),
            held(LockFacing),
        );
        let steering = team.active_roaming_flight_count > 0;
        let rules = &state.round_initialization.rules;
        if steering {
            self.walk_pause = false;
            if team.active_projectile_count == 0 {
                return;
            }
            if left {
                self.control(target, Control::SteerFlyingWeaponLeft, true);
            }
            if right {
                self.control(target, Control::SteerFlyingWeaponRight, true);
            }
            return;
        }
        if team.worm_action_finished != 0
            || worm.state() == WormState::ManualPlacementPending
            || cursor_active(state, team)
        {
            self.walk_pause = false;
            return;
        }
        let previous = self.walk_pause;
        if left == right
            || !matches!(
                worm.state(),
                WormState::Idle
                    | WormState::Walking
                    | WormState::Aiming
                    | WormState::PlacedAwaitingTurn
            )
        {
            self.walk_pause = false;
        } else if worm.state() == WormState::Walking && rules.extended.skipwalking_mode > 0 {
            self.walk_pause = up || down;
        }
        // The first step of a walk pause consumes both axes. Later steps
        // resume walking while aim is still deferred.
        if self.walk_pause && !previous {
            return;
        }
        for (send, control) in [
            (up && !self.walk_pause, Control::UpArrow),
            (down && !self.walk_pause, Control::DownArrow),
            (left, Control::Left),
            (right, Control::Right),
            (
                lock && (up || down || left || right) && rules.version.logic.0 >= 29,
                Control::KeepWormFacing,
            ),
        ] {
            if send {
                self.control(target, control, true);
            }
        }
    }
}

// Resolve conflicting controls by game priority, not the OS event sequence.
fn key_priority(key: GameKey, traits: WeaponBehaviourFlags) -> (u8, u8) {
    use GameKey::*;
    match key {
        Left => (0, 0),
        Right => (0, 1),
        WeaponGroup(g) => (1, g),
        Number(0) if traits.displays_herd_size && !traits.display_weapon_fuse => (2, 10),
        Number(n) => (2, n),
        Bounce(high) => (3, u8::from(high)),
        _ => (4, 0),
    }
}

fn input_order(event: &Event, clicked: bool) -> u8 {
    match event {
        Event::Control { control, .. } => match control {
            Control::TriggerSelfManagedWeapon => 0,
            Control::SteerFlyingWeaponLeft | Control::SteerFlyingWeaponRight => 1,
            Control::ShowThoughtBubble => 5,
            // A mouse launch belongs to the target, ahead of any hotkey selection.
            Control::SpacebarAction | Control::JumpOrDetach if clicked => 3,
            Control::SpacebarAction => 8,
            Control::UpwardJumpOrBackflip => 9,
            Control::JumpOrDetach => 10,
            _ => 7,
        },
        Event::SelectNextWorm(_) => 6,
        Event::ChangeStrikeAimerDirection(..) | Event::ChangeGirderOrientation(..) => 2,
        Event::CursorMovement { .. } | Event::ClickWeaponTarget { .. } => 3,
        _ => 4,
    }
}

fn controlled_worm(
    world: &ow_sim::RoundWorld,
    target: WormAddress,
) -> Option<&ow_sim::worms::Worm> {
    let key = u8::try_from(target.team.0 * 16 + target.worm.0).ok()?;
    match world.tasks().get(world.tasks().registered(2, key)?)? {
        ow_sim::tasks::TaskData::Worm(w) => Some(w),
        _ => None,
    }
}

fn can_choose(team: &ow_sim::state::Team, worm: &ow_sim::state::WormRosterEntry) -> bool {
    team.weapon_selection_enabled != 0
        && team.worm_action_finished == 0
        && team.pending_ammunition_debit == 0
        && team.registered_remote_trigger_count == 0
        && worm.weapon_action_in_progress == 0
}

fn cursor_active(state: &RoundSimulationState, team: &ow_sim::state::Team) -> bool {
    let traits = team.traits;
    (traits.needs_mouse_target || traits.supports_directional_aimer)
        && (traits.uses_mouse_aiming || team.weapon_target_marked == 0)
        && !((483..487).contains(&state.round_initialization.rules.version.logic.0)
            && state.turn.retreat_time_active != 0)
}

// WA command 36 doubles as a jump and a transport release. Command 38
// uses the selected weapon, including a drop while suspended and a re-shot
// in RopeRoll. Resolve the key when its action is first available.
fn action_for(key: GameKey, state: WormState) -> Control {
    if (key == GameKey::Fire) == state.uses_transport_controls() {
        Control::JumpOrDetach
    } else {
        Control::SpacebarAction
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transport_keys_switch_back_immediately_after_release() {
        use WormState::*;
        for state in [NinjaRope, JetPack, Parachute, Bungee] {
            assert_eq!(action_for(GameKey::Fire, state), Control::JumpOrDetach);
            assert_eq!(action_for(GameKey::Jump, state), Control::SpacebarAction);
        }
        for state in [
            Idle,
            Walking,
            Aiming,
            JumpPreparation,
            Jumping,
            RopeRoll,
            Falling,
            PneumaticDrill,
            BlowTorch,
        ] {
            assert_eq!(action_for(GameKey::Fire, state), Control::SpacebarAction);
            assert_eq!(action_for(GameKey::Jump, state), Control::JumpOrDetach);
        }
    }
}
