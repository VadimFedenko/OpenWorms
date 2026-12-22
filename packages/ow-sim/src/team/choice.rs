use super::*;
use crate::weapons::ProjectileBehaviour;
use crate::weapons::{WeaponActivationType, WeaponDefinition, WeaponShotRecord};

#[derive(Clone, Copy, Debug, Default)]
pub struct WeaponBehaviourFlags {
    pub display_weapon_fuse: bool,
    pub display_grenade_bounce: bool,
    pub needs_mouse_target: bool,
    pub supports_directional_aimer: bool,
    pub uses_power_bar: bool,
    pub displays_herd_size: bool,
    pub uses_mouse_aiming: bool,
    pub has_remote_detonation: bool,
}
impl WeaponBehaviourFlags {
    fn read(&mut self, shot: WeaponShotRecord) {
        self.display_weapon_fuse |= shot.fuse().0 == 0;
        self.has_remote_detonation |= shot.remote_trigger_mode() != 0;
        self.needs_mouse_target |= shot.behaviour() == ProjectileBehaviour::Homing;
        self.display_grenade_bounce |= shot.behaviour().bounces() && shot.bounciness_percent() == 0
    }
    pub fn new(weapon: &WeaponDefinition) -> Self {
        let mut traits = Self::default();
        let style = weapon.activation_type();
        if matches!(
            (style, weapon.activation_options_word()),
            (WeaponActivationType::Crosshair, 3)
                | (WeaponActivationType::Throw, 2)
                | (WeaponActivationType::AirStrike, _)
        ) && let Some(launch) = weapon.launch()
        {
            traits.uses_power_bar = launch.fixed_launch_speed_percent() == 0;
            traits.read(launch.primary_projectile());
            if launch.secondary_effect().has_fragments() {
                traits.read(launch.cluster_projectile())
            }
        }
        match style {
            WeaponActivationType::Throw => traits.displays_herd_size = weapon.subtype() != 0,
            WeaponActivationType::AirStrike => {
                traits.uses_mouse_aiming = true;
                if weapon.has_directional_strike_aimer() {
                    traits.supports_directional_aimer = true
                } else {
                    traits.needs_mouse_target = true
                }
            }
            WeaponActivationType::Spacebar if matches!(weapon.subtype(), 10 | 17) => {
                traits.uses_mouse_aiming = true;
                traits.needs_mouse_target = true
            }
            _ => {}
        }
        traits
    }
}
impl Control {
    fn pick(self, s: &RoundSimulationState) -> i32 {
        let team = self.get(s);
        let control = s
            .worm(self.team, team.selected_worm_slot)
            .is_some_and(|w| w.state().uses_transport_controls());
        let mut best = (4, 0);
        for w in &s.weapons.weapon_definitions()[1..] {
            if s.usable_weapon_ammo(self.team, w.id.0) == 0 {
                continue;
            }
            let traits = WeaponBehaviourFlags::new(w);
            let needs_no_target_or_directional_aimer =
                !traits.needs_mouse_target && !traits.supports_directional_aimer;
            let priority = if control
                && w.activation_type() == WeaponActivationType::Throw
                && needs_no_target_or_directional_aimer
            {
                i32::from(!w.remember_selection())
            } else if team.active_utility_flags & crate::state::Team::UTILITY_LASER_SIGHT != 0
                && w.activation_type() == WeaponActivationType::Crosshair
                && matches!(w.activation_options_word(), 2 | 4)
                && w.remember_selection()
            {
                2
            } else if w.remember_selection() && needs_no_target_or_directional_aimer {
                3
            } else {
                continue;
            };
            if priority < best.0 {
                best = (priority, w.id.0)
            }
        }
        best.1
    }
    pub(super) fn give(self, ctx: &mut GameCtx<'_>) -> Result {
        let s = &mut *ctx.state;
        let t = self.get(s);
        let slot = t.selected_worm_slot;
        let Some(w) = s.worm(self.team, slot) else {
            return Ok(());
        };
        let mut kind = if w.state() == WormState::ManualPlacementPending {
            let a = t.alliance_index;
            let n = &mut s.teams.inventories[a].weapon_ammo_counts[40];
            if *n >= 0 {
                *n = n.wrapping_add(1)
            }
            40
        } else if w.remembered_weapon_id != 0
            && s.weapons
                .get(WeaponCode(w.remembered_weapon_id.cast_signed()))
                .is_some_and(WeaponDefinition::remember_selection)
        {
            w.remembered_weapon_id.cast_signed()
        } else {
            self.pick(s)
        };
        if s.usable_weapon_ammo(self.team, kind) == 0 {
            kind = self.pick(s)
        }
        s.worm_mut(self.team, slot).unwrap().remembered_weapon_id = kind.cast_unsigned();
        if kind != 0 {
            let mut m = Message::new(self.task, M::WEAPON_SELECTION, &[self.team, slot, kind, 0]);
            m.size = 1032;
            ctx.round_manager(&mut m)?
        }
        Ok(())
    }
    pub(super) fn finish_worm_control(self, ctx: &mut GameCtx<'_>) {
        let s = &mut *ctx.state;
        let t = self.get(s);
        let w = t.selected_weapon_id;
        let next = if s
            .worm(self.team, t.selected_worm_slot)
            .is_none_or(|r| r.health <= 0)
        {
            0
        } else if s
            .weapons
            .get(WeaponCode(w))
            .is_some_and(WeaponDefinition::remember_selection)
        {
            if s.usable_weapon_ammo(self.team, w) != 0 {
                w
            } else {
                0
            }
        } else {
            self.pick(s)
        };
        if t.pending_ammunition_debit != 0 {
            self.debit_ammo(s, AmmoDebit::SettlePending)
        }
        let v = s.round_initialization.rules.version.logic.0;
        let t = self.row(s);
        t.restore_selected_weapon = next;
        t.traits = Default::default();
        if t.placement_cursor_mask_index == 0 && v >= 357 {
            t.placement_cursor_mask_index = 1
        }
    }
    pub(super) fn reselect(self, ctx: &mut GameCtx<'_>) -> Result {
        let s = &*ctx.state;
        let t = self.get(s);
        let next = t.restore_selected_weapon;
        if t.controls_current_turn != 0
            && t.auto_reselection_blocked_during_retreat == 0
            && next != 0
        {
            if s.worm(self.team, t.selected_worm_slot)
                .is_some_and(|w| w.weapon_action_in_progress != 0)
            {
                return Ok(());
            }
            if s.usable_weapon_ammo(self.team, next) != 0 {
                let slot = t.selected_worm_slot;
                ctx.round_manager(&mut Message::new(
                    self.task,
                    M::WEAPON_SELECTION,
                    &[self.team, slot, next, 0],
                ))?;
            }
        }
        self.row(ctx.state).restore_selected_weapon = 0;
        Ok(())
    }
    pub(super) fn choose(self, ctx: &mut GameCtx<'_>, m: &mut Message) -> Result {
        let v = ctx.logic();
        let s = &*ctx.state;
        let t = self.get(s);
        let choice = crate::messages::WeaponChoice::read(m);
        let kind = choice.weapon;
        if t.weapon_selection_enabled == 0
            || t.controls_current_turn == 0
            || t.worm_action_finished != 0
            || v >= 484 && (67..=70).contains(&kind)
        {
            return Ok(());
        }
        let Some(w) = s.worm(self.team, t.selected_worm_slot) else {
            return Ok(());
        };
        if w.weapon_action_in_progress != 0
            || w.state() == WormState::ManualPlacementPending && kind != 40
            || s.usable_weapon_ammo(self.team, kind) == 0
        {
            return Ok(());
        }
        let spawn = w.state() == WormState::ManualPlacementPending;
        if !(26..29).contains(&v) {
            let Some(TaskData::Worm(w)) = self.worm(ctx).and_then(|id| ctx.tasks.get(id)) else {
                ctx.state.random.round_end_result_code = 6;
                return Ok(());
            };
            if w.body.ninja_rope_projectile_flying != 0
                && (v < 29 || w.body.rope_use_registered == 0)
            {
                return Ok(());
            }
        }
        if m.kind == M::TRACK_PENDING_WEAPON_SELECTION {
            self.row(ctx.state).polled_weapon_selection = kind;
            return Ok(());
        }
        let Some(weapon) = ctx.state.weapons.get(WeaponCode(kind)) else {
            return Ok(());
        };
        let traits = WeaponBehaviourFlags::new(weapon);
        if weapon.remember_selection()
            && let Some(owner) = ctx.state.worm_mut(self.team, choice.slot)
        {
            owner.remembered_weapon_id = kind.cast_unsigned()
        }
        let s = &mut *ctx.state;
        let t = self.row(s);
        t.selected_weapon_id = kind;
        t.weapon_homing_sound_requested = 0;
        let t = self.row(s);
        t.traits = traits;
        if t.active_projectile_count == 0 {
            t.weapon_target_marked = 0
        }
        let player = t.owner_participant_or_cpu_code;
        if (player == s.local_machine_player || player >= 0)
            && (traits.needs_mouse_target || traits.supports_directional_aimer)
            && !((483..487).contains(&v) && s.turn.retreat_time_active != 0)
        {
            if spawn {
                s.cursor[1] = s.cursor[1].min(Fix16::from_pixels(s.water_surface_y_px - 24));
                ctx.reset_camera_target(14);
                let [x, y] = ctx.state.cursor;
                ctx.state.set_camera_target(x, y)
            } else if let Some(e) = self
                .worm(ctx)
                .and_then(|id| ctx.tasks.get(id)?.physics_body())
            {
                ctx.state.cursor = [e.x, e.y - Fix16::from_pixels(32)]
            }
        }
        if matches!(kind, 34 | 36) {
            self.keep_girder(ctx)
        }
        ctx.emit(GameEvent::Notification {
            sender: m.sender,
            kind: m.kind,
            words: m.words.to_vec(),
        });
        ctx.deliver_task_message(self.task, m)
    }
    fn shares_local_team_colour(self, s: &RoundSimulationState) -> bool {
        let t = self.get(s);
        if t.owner_participant_or_cpu_code < 0 {
            return s.round_initialization.session.playback;
        }
        if s.round_initialization.teams.participants.is_empty()
            || s.round_initialization.session.playback
        {
            return true;
        }
        let mask = |p: i32| {
            s.teams
                .roster
                .iter()
                .filter(|row| row.owner_participant_or_cpu_code == p)
                .fold(0u32, |bits, row| {
                    bits | 1u32.wrapping_shl(row.team_colour_index.into())
                })
        };
        let mine = if s.round_initialization.rules.version.logic.0 >= 131 {
            1u32.wrapping_shl(t.team_colour_index.into())
        } else {
            mask(t.owner_participant_or_cpu_code)
        };
        mine & mask(s.local_machine_player) != 0
    }
    pub(super) fn target(self, ctx: &mut GameCtx<'_>, m: &mut Message) -> Result {
        let mut forwarded_message = m.clone();
        let crate::messages::TargetPoint { x, y } = crate::messages::TargetPoint::read(m);
        let t = self.get(ctx.state);
        let weapon = t.selected_weapon_id;
        if !matches!(weapon, 0 | 34 | 36 | 40 | 54) {
            let t = self.row(ctx.state);
            t.weapon_target_x = x << 16;
            t.weapon_target_y = y << 16;
            t.weapon_target_marked = 1;
            t.retain_weapon_target_marker = 0;
        } else if (t.active_utility_flags & crate::state::Team::UTILITY_INVISIBILITY == 0
            || self.shares_local_team_colour(ctx.state))
            && let Some(worm) = self.worm(ctx)
        {
            let mut placed = true;
            if weapon == 40 {
                let clear = crate::worms::search_free_space(ctx, worm, x, y);
                placed = clear.is_some();
                let (x, y) = clear.unwrap_or((x, y));
                crate::messages::TargetPoint { x, y }.write(&mut forwarded_message);
                ctx.state.cursor = [Fix16::from_pixels(x), Fix16::from_pixels(y)];
            } else if matches!(weapon, 34 | 36)
                && (ctx.logic() < 33
                    || crate::messages::TargetClick::read(m).placement_mask_index != 0)
            {
                placed = crate::physics::girder_placement_valid(
                    ctx.state,
                    ctx.tasks,
                    worm,
                    crate::messages::TargetClick::read(m).placement_mask_index,
                    x,
                    y,
                )?;
            }
            if placed {
                ctx.emit(GameEvent::Notification {
                    sender: m.sender,
                    kind: m.kind,
                    words: forwarded_message.words.to_vec(),
                })
            } else if ctx.logic() >= 469 {
                use crate::worms::WormState;
                let team = self.get(ctx.state);
                let retains_target_cursor = team.traits.uses_mouse_aiming
                    && ctx
                        .state
                        .worm(self.team, team.selected_worm_slot)
                        .is_some_and(|record| {
                            let state = record.state();
                            state.retains_weapon_control()
                                || matches!(
                                    state,
                                    WormState::Aiming | WormState::ManualPlacementPending
                                )
                                || (state == WormState::RopeRoll
                                    && ctx
                                        .state
                                        .round_initialization
                                        .rules
                                        .extended
                                        .rope_roll_drop_permissions
                                        != 0)
                        });
                if !retains_target_cursor {
                    let [x, y] = ctx.state.cursor;
                    ctx.emit(GameEvent::Audio(crate::AudioCue {
                        action: crate::AudioAction::Start,
                        ..crate::AudioCue::effect(120, 8, crate::SoundOrigin::Point(x, y))
                    }));
                }
            }
        }
        ctx.deliver_task_message(self.task, &mut forwarded_message)
    }
    fn keep_girder(self, ctx: &mut GameCtx<'_>) {
        let s = &*ctx.state;
        let origin = self
            .worm(ctx)
            .and_then(|id| ctx.tasks.physics_body(id))
            .map(|e| [e.x, e.y]);
        ctx.state.cursor =
            s.girder_cursor(self.get(s).placement_cursor_mask_index, s.cursor, origin);
    }
}

impl RoundSimulationState {
    /// Apply the same placement limits at weapon selection and during pointer motion.
    pub fn girder_cursor(
        &self,
        shape: i32,
        mut pos: [Fix16; 2],
        origin: Option<[Fix16; 2]>,
    ) -> [Fix16; 2] {
        let s = self;
        let Some(image) = usize::try_from(shape)
            .ok()
            .and_then(|h| s.round_game_resources.placement_cursor_masks.get(h))
        else {
            return pos;
        };
        let v = s.round_initialization.rules.version.logic.0;
        let map = [
            i32::from(s.landscape.collision_mask.width()),
            i32::from(s.landscape.collision_mask.height()),
        ];
        let dims = [i32::from(image.width()), i32::from(image.height())];
        if map[0] <= dims[0] || map[1] <= dims[1] {
            for i in 0..2 {
                pos[i] = pos[i].max(Fix16::ZERO).min(Fix16::from_pixels(map[i]))
            }
            return pos;
        }
        let girder_radius_assist_enabled =
            s.round_initialization.rules.extended.girder_radius_assist != 0;
        let mut lo = [
            0,
            if v < 42 && !s.has_cavern_ceiling_or_indestructible_border {
                16
            } else {
                0
            },
        ];
        let mut hi = map;
        if girder_radius_assist_enabled && s.has_cavern_ceiling_or_indestructible_border {
            lo[1] = 8;
            if s.round_initialization.map_indestructible_border {
                lo[0] = 8;
                hi[0] -= 8;
                hi[1] -= 8
            }
        }
        if v >= 252 {
            hi[1] = hi[1].min(s.water_surface_y_px)
        }
        let half = dims.map(|n| n / 2);
        for i in 0..2 {
            let corner = pos[i].floor_pixels() - half[i];
            pos[i] +=
                Fix16::from_pixels((lo[i] - corner).max(0) + (hi[i] - corner - dims[i]).min(0))
        }
        let reach = i32::from(s.round_initialization.rules.base.girder_placement_radius);
        if girder_radius_assist_enabled
            && reach > 0
            && let Some(origin) = origin
        {
            let mut delta = core::array::from_fn::<_, 2, _>(|i| {
                pos[i].floor_pixels() - origin[i].floor_pixels() - if v < 31 { half[i] } else { 0 }
            });
            while delta[0].abs() + delta[1].abs() > reach {
                for i in 0..2 {
                    let n = delta[i].signum();
                    pos[i] -= Fix16::from_pixels(n);
                    delta[i] -= n;
                    if delta[0].abs() + delta[1].abs() <= reach {
                        break;
                    }
                }
            }
            for i in 0..2 {
                let low = Fix16::from_pixels(lo[i] + half[i]) - pos[i];
                let high = Fix16::from_pixels(hi[i] - half[i]) - pos[i];
                let push = if low > Fix16::ZERO {
                    low
                } else {
                    high.min(Fix16::ZERO)
                };
                pos[i] += push;
                let length = Fix16::from_raw(push.raw().wrapping_abs());
                pos[1 - i] += if pos[1 - i] >= origin[1 - i] {
                    -length
                } else {
                    length
                }
            }
        }
        pos
    }
}
