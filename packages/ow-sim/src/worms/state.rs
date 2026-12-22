// SPDX-License-Identifier: 0BSD
//! Worm activities and control states. Community movement terminology is
//! documented in the [Glossary](https://worms2d.info/index.php?oldid=36889),
//! with rope-specific behaviour in [Ninja Rope](https://worms2d.info/index.php?oldid=35848).
use super::{Worm, idle, queue};
use crate::{GameCtx, StepError};
use ow_types::{Fix16, WeaponCode};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum WormState {
    /// No named state matches; snapshots preserve the raw code separately.
    Unknown = 0,
    /// Waiting for manual worm placement; re-entered if a placement Teleport is rejected.
    ManualPlacementPending = 100,
    Idle = 101,
    Walking = 102,
    Aiming = 103,
    Charging = 104,
    Firing = 105,
    PostFireRecovery = 106,
    WeaponBurstDelay = 107,
    FirePunchStrike = 108,
    Kamikaze = 109,
    PneumaticDrill = 110,
    Teleporting = 111,
    NinjaRopeFiring = 112,
    BlowTorch = 113,
    BattleAxe = 114,
    /// Flight after detaching or losing the Ninja Rope or Bungee.
    /// See [Rope-Roll Drops](https://worms2d.info/index.php?oldid=33805#Extended_options).
    RopeRoll = 115,
    /// Waiting for the Indian Nuclear Test to finish its world effects.
    WaitingForNuclearStrike = 116,
    SuicideBomber = 117,
    LandingRecovery = 118,
    JumpPreparation = 119,
    JetPack = 120,
    Jumping = 121,
    Landing = 122,
    NinjaRope = 123,
    Bungee = 124,
    Parachute = 125,
    Falling = 126,
    Sliding = 127,
    /// Ballistic motion after strong impacts or falls, including when LDET preserves the turn.
    UncontrolledFlight = 128,
    UncontrolledRoll = 129,
    CollapsedOnTerrain = 130,
    /// Legacy death state with drowning animation and special downward movement. Entry trigger is unverified.
    DeathState131 = 131,
    /// Requested by collapse kind 2 when the worm has settled. The original sender is unverified.
    AlternateDeathCollapse = 132,
    Drowning = 133,
    /// Worm encased in ice by the Freeze super weapon.
    /// See [Freeze](https://worms2d.info/index.php?oldid=36838).
    Frozen = 134,
    Dead = 135,
    EmbeddedInTerrain = 136,
    /// Rolling after skimming water with loss of control in newer engine versions.
    UncontrolledSkimmingRoll = 137,
    WeaponBurstContinuation = 138,
    /// Placement completed, waiting for the worm to start its turn.
    PlacedAwaitingTurn = 139,
}

impl WormState {
    pub const fn uses_transport_controls(self) -> bool {
        matches!(
            self,
            Self::JetPack | Self::NinjaRope | Self::Bungee | Self::Parachute
        )
    }

    pub fn from_code(value: i32) -> Self {
        match value {
            100 => Self::ManualPlacementPending,
            101 => Self::Idle,
            102 => Self::Walking,
            103 => Self::Aiming,
            104 => Self::Charging,
            105 => Self::Firing,
            106 => Self::PostFireRecovery,
            107 => Self::WeaponBurstDelay,
            108 => Self::FirePunchStrike,
            109 => Self::Kamikaze,
            110 => Self::PneumaticDrill,
            111 => Self::Teleporting,
            112 => Self::NinjaRopeFiring,
            113 => Self::BlowTorch,
            114 => Self::BattleAxe,
            115 => Self::RopeRoll,
            116 => Self::WaitingForNuclearStrike,
            117 => Self::SuicideBomber,
            118 => Self::LandingRecovery,
            119 => Self::JumpPreparation,
            120 => Self::JetPack,
            121 => Self::Jumping,
            122 => Self::Landing,
            123 => Self::NinjaRope,
            124 => Self::Bungee,
            125 => Self::Parachute,
            126 => Self::Falling,
            127 => Self::Sliding,
            128 => Self::UncontrolledFlight,
            129 => Self::UncontrolledRoll,
            130 => Self::CollapsedOnTerrain,
            131 => Self::DeathState131,
            132 => Self::AlternateDeathCollapse,
            133 => Self::Drowning,
            134 => Self::Frozen,
            135 => Self::Dead,
            136 => Self::EmbeddedInTerrain,
            137 => Self::UncontrolledSkimmingRoll,
            138 => Self::WeaponBurstContinuation,
            139 => Self::PlacedAwaitingTurn,
            _ => Self::Unknown,
        }
    }

    #[expect(
        clippy::as_conversions,
        reason = "WormState has an explicit i32 representation"
    )]
    pub const fn code(self) -> i32 {
        self as i32
    }

    pub const fn retains_equipped_weapon(self) -> bool {
        matches!(
            self,
            Self::Charging
                | Self::Firing
                | Self::PostFireRecovery
                | Self::WeaponBurstDelay
                | Self::FirePunchStrike
                | Self::Kamikaze
                | Self::PneumaticDrill
                | Self::Teleporting
                | Self::NinjaRopeFiring
                | Self::BlowTorch
                | Self::BattleAxe
                | Self::WaitingForNuclearStrike
                | Self::SuicideBomber
                | Self::WeaponBurstContinuation
        )
    }

    pub const fn retains_weapon_control(self) -> bool {
        matches!(
            self,
            Self::JetPack | Self::NinjaRope | Self::Bungee | Self::Parachute
        )
    }

    pub(super) const fn is_standing(self) -> bool {
        matches!(
            self,
            Self::Idle
                | Self::Walking
                | Self::Aiming
                | Self::EmbeddedInTerrain
                | Self::PlacedAwaitingTurn
        )
    }

    pub const fn layer(self) -> u8 {
        match self {
            Self::RopeRoll | Self::NinjaRope | Self::Bungee => 5,
            Self::JetPack | Self::Jumping => 4,
            Self::Frozen => 6,
            Self::LandingRecovery
            | Self::Falling
            | Self::Sliding
            | Self::UncontrolledFlight
            | Self::UncontrolledRoll
            | Self::CollapsedOnTerrain
            | Self::DeathState131
            | Self::Drowning
            | Self::UncontrolledSkimmingRoll => 3,
            _ if self.retains_equipped_weapon() => 3,
            _ => 2,
        }
    }
}

impl Worm {
    pub fn state(&self) -> WormState {
        WormState::from_code(self.entity.object_state_code)
    }

    pub(super) fn replace_runtime_state(
        &mut self,
        next: WormState,
        ctx: &mut GameCtx<'_>,
        id: crate::tasks::TaskId,
    ) -> Result<(), StepError> {
        use WormState::*;
        let previous = self.state();
        let logic = ctx.logic();
        let mut state = next;
        if ctx
            .state
            .round_initialization
            .rules
            .extended
            .rubberworm_anti_sink
            != 0
            && next == Drowning
            && self.anti_sink_checkpoint.restore_state == 0
            && (!ctx
                .state
                .round_initialization
                .rules
                .version
                .legacy_rubberworm_emulation
                || logic < 130
                || self.entity.velocity_x != Fix16::ZERO
                || self.entity.x.raw() != self.anti_sink_checkpoint.x)
        {
            self.entity.update_position(
                Fix16::from_raw(self.anti_sink_checkpoint.x),
                Fix16::from_raw(self.anti_sink_checkpoint.y),
            );
            self.entity.rope_attached = false;
            self.entity.rope_trace_steps.clear();
            self.entity.velocity_x = Fix16::ZERO;
            self.entity.velocity_y = Fix16::ZERO;
            self.anti_sink_checkpoint.restore_state = 1;
            state = Idle;
        }
        self.transition_physics(ctx, id, previous, state)?;
        self.transition_animation(ctx, previous, state)?;
        self.transition_sound(ctx, id, previous, state);
        Ok(())
    }
    fn transition_physics(
        &mut self,
        ctx: &mut GameCtx<'_>,
        id: crate::tasks::TaskId,
        previous: WormState,
        state: WormState,
    ) -> Result<(), StepError> {
        use WormState::*;
        let logic = ctx.logic();
        let entity = &mut self.entity;
        let body = &mut self.body;
        if previous == JetPack {
            body.jetpack_horizontal_throttle = 0;
            body.jetpack_vertical_throttle = 0;
            if state != JetPack && logic >= 78 {
                body.terrain_slope_sample_pending = 1;
            }
        }
        if state == Frozen {
            entity.allow_wall_step = false;
            entity.restitution_y = Fix16::from_raw(39321);
        } else if previous == Frozen && (!matches!(state, Drowning) || logic < 152) {
            entity.allow_wall_step = true;
            entity.restitution_y = Fix16::ZERO;
        }
        if state == Jumping {
            entity.allow_wall_step = false;
        } else if previous == Jumping {
            entity.allow_wall_step = true;
        }
        if state == FirePunchStrike {
            entity.collision_layer_mask &= !(1 << 2);
        } else if previous == FirePunchStrike {
            entity.collision_layer_mask |= 1 << 2;
        }
        if state == Parachute {
            let options = ctx
                .state
                .weapons
                .get(WeaponCode(body.selected_weapon_id))
                .map_or(0, |weapon| weapon.activation_options_word());
            entity.wind_strength_multiplier = Fix16::from_raw(options.wrapping_mul(65536) / 100);
        } else if previous == Parachute {
            entity.wind_strength_multiplier = Fix16::ZERO;
        }
        if matches!(state, Kamikaze | SuicideBomber) {
            entity.motion_lock = 1;
            entity.physics_enabled = false;
            entity.collision_layer_mask = 1 << 22;
        } else if matches!(previous, Kamikaze | SuicideBomber) {
            entity.motion_lock = 0;
            entity.physics_enabled = true;
            entity.collision_layer_mask = body.saved_collision_layer_mask.cast_unsigned();
        }
        if matches!(state, NinjaRope | Bungee) {
            body.rope_horizontal_swing_input_active = 0;
            let rope = ctx
                .state
                .weapons
                .get(WeaponCode(37))
                .map_or(0, |weapon| (weapon.activation_options_word() >> 16) & 255);
            let short_boost = state == NinjaRope && rope != 0;
            entity.rope_damping_angle_threshold = if short_boost { 8519 } else { 15073 };
            entity.rope_velocity_retention =
                Fix16::from_raw(if short_boost { 64552 } else { 65208 });
        } else if entity.rope_attached || previous == JetPack {
            body.fall_damage_scale =
                i32::from(ctx.state.round_initialization.rules.base.fall_damage_scale);
            entity.rope_attached = false;
            entity.rope_trace_steps.clear();
        }
        entity.per_step_velocity_retention = if state == Parachute {
            Fix16::from_raw(52428)
        } else {
            Fix16::ONE
        };
        if state == Teleporting {
            entity.physics_enabled = false;
            entity.velocity_x = Fix16::ZERO;
            entity.velocity_y = Fix16::ZERO;
            entity.motion_lock = if logic >= 217 { -1 } else { 1 };
        } else if previous == Teleporting {
            entity.motion_lock = 0;
            entity.physics_enabled = true;
            body.pending_manual_placement = 0;
        }
        // Each layer transition changes collision order, even a round trip in one frame.
        let layer = state.layer();
        crate::physics::migrate_physics_layer(ctx.state, ctx.tasks, id, layer)?;
        entity.layer = layer;
        entity.object_state_code = state.code();
        if state != LandingRecovery {
            body.high_impact_landing = 0;
        }
        if matches!(state, CollapsedOnTerrain | DeathState131 | Drowning) {
            body.legacy_death_or_victory_control_flag = 1;
        }
        if !matches!(
            state,
            Teleporting | JumpPreparation | Jumping | Landing | Falling
        ) && body.controls_current_turn == 0
        {
            body.crate_pickup_scan_pending = 0;
        }

        Ok(())
    }
    fn transition_animation(
        &mut self,
        ctx: &mut GameCtx<'_>,
        previous: WormState,
        state: WormState,
    ) -> Result<(), StepError> {
        use WormState::*;
        let logic = ctx.logic();
        let body = &mut self.body;
        let entity = &mut self.entity;
        let previous_sprite_code = self.animation.current[0];
        let sprite_code = match state {
            Idle | EmbeddedInTerrain | PlacedAwaitingTurn if previous != PlacedAwaitingTurn => {
                body.high_impact_landing = 0;
                body.rope_roll_collision_knock_flag = 0;
                body.maximum_impact_speed_x = 0;
                body.maximum_impact_speed_y = 0;
                body.fall_damage_scale = 0;
                let team = &ctx.state.teams.roster[usize::from(self.team - 1)];
                let bank = i32::from(self.team_colour_index);
                let keeps_eliminated = team.eliminated && matches!(previous_sprite_code, 242 | 448);
                let keeps_passive = !team.is_playing_team()
                    && (previous_sprite_code == bank + 245 || previous_sprite_code == bank + 451);
                if !keeps_eliminated && !keeps_passive {
                    idle::play_variant(self, ctx)?;
                }
                None
            }
            Walking => Some(137),
            Charging => {
                body.shot_power_decreasing = 0;
                None
            }
            BattleAxe => Some(400),
            RopeRoll | UncontrolledFlight => {
                entity.orientation_angle_raw = 0;
                Some(148)
            }
            SuicideBomber => Some(375),
            LandingRecovery => {
                self.animation.reset();
                body.terrain_slope_sample_pending = 1;
                if body.high_impact_landing != 0 {
                    Some(292)
                } else if previous == Sliding {
                    Some(if body.maximum_impact_speed_y <= 0x80000 {
                        295
                    } else {
                        298
                    })
                } else {
                    None
                }
            }
            JumpPreparation => {
                let direction = body
                    .right_arrow_pressed
                    .wrapping_sub(body.left_arrow_pressed);
                if logic >= -1 && direction != 0 && body.facing_direction_locked == 0 {
                    self.facing = direction;
                }
                Some(269)
            }
            Jumping => Some(if body.backflip_requested != 0 {
                279
            } else {
                508
            }),
            Landing => {
                body.terrain_slope_sample_pending = 1;
                Some(if previous == Parachute {
                    289
                } else if previous_sprite_code == 384 {
                    385
                } else if entity.velocity_y.raw().wrapping_abs() >= 393216 {
                    275
                } else {
                    272
                })
            }
            Parachute => Some(287),
            Falling => Some(510),
            Sliding => Some(513),
            UncontrolledRoll | UncontrolledSkimmingRoll => Some(149),
            CollapsedOnTerrain | DeathState131 => {
                if state == CollapsedOnTerrain {
                    body.death_voice_played = 0;
                } else {
                    entity.collision_layer_mask = 2;
                }
                entity.velocity_x = Fix16::ZERO;
                entity.velocity_y = Fix16::ZERO;
                entity.angular_step_raw = 0;
                entity.motion_lock = 1;
                Some(if state == CollapsedOnTerrain {
                    506
                } else {
                    640
                })
            }
            Drowning => {
                entity.collision_layer_mask = 1 << 22;
                Some(if previous == Frozen { 627 } else { 640 })
            }
            Frozen => Some(if previous_sprite_code == 469 {
                472
            } else {
                475
            }),
            _ => None,
        };
        if let Some(sprite_code) = sprite_code {
            if state != Frozen || previous_sprite_code != 469 {
                self.animation.reset();
            }
            queue(self, ctx, sprite_code)?;
        }
        if state == Parachute {
            queue(self, ctx, 288)?;
        }
        if state == Frozen {
            queue(self, ctx, 481)?;
        }

        Ok(())
    }
    fn transition_sound(
        &mut self,
        ctx: &mut GameCtx<'_>,
        id: crate::tasks::TaskId,
        previous: WormState,
        state: WormState,
    ) {
        use WormState::*;
        let logic = ctx.logic();
        if state == Frozen {
            self.play_worm_effect(ctx, id, 24);
        } else if previous == Frozen && (state != Drowning || logic < 152) {
            self.play_worm_effect(ctx, id, 25);
        }
        match state {
            Jumping => {
                let clip = if self.body.jump_style_code > 0 {
                    self.team_speech_line(25)
                } else if self.body.backflip_requested != 0 {
                    crate::AudioClip::Effect(63)
                } else {
                    self.team_speech_line(26)
                };
                self.say(ctx, id, clip);
            }
            Landing => self.play_in_worm_voice_slot(
                ctx,
                id,
                crate::AudioClip::Effect(35),
                Fix16::from_raw(self.entity.velocity_y.raw().wrapping_abs() / 8),
                3,
            ),
            _ => {}
        }
    }
}
