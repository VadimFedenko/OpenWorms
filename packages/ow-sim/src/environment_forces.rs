// SPDX-License-Identifier: 0BSD
//! The match's linear and radial field forces.

use core::cmp::Ordering;
use ow_math::soft_float::{Binary64, div_i64_by_binary64, sqrt_i64, trunc_to_i64};
use ow_math::{divide_wind_term, gravity_with_multiplier};
use ow_types::Fix16;

const ONE: i64 = 65_536;
const LANDSCAPE_LAYER: u32 = 1 << 1;
const WATER_ENTRY_RETAINED_COLLISION_MASK: u32 = 0xbffc_4081;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(i32)]
pub enum PullKind {
    OrdinaryGravity = -1,
    #[default]
    RubberWormStandardGravity = 0,
    GravityAttracts = 1,
    GravityRepels = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GravityFieldPull {
    pub x: Fix16,
    pub y: Fix16,
    /// The stored single-precision distance, widened exactly for comparisons.
    pub distance: Binary64,
    pub kind: PullKind,
    /// False at the exact Black Hole centre, where a radial direction cannot be calculated.
    pub force_direction_defined: bool,
}

impl GravityFieldPull {
    fn new(kind: PullKind, x: Fix16, y: Fix16) -> Self {
        Self {
            x,
            y,
            kind,
            distance: Binary64::ZERO,
            force_direction_defined: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PhysicsBodyClass {
    #[default]
    Other,
    Worm,
    Gravestone,
    OilDrum,
    Mine,
    Crate,
}

/// The entity fields read or updated while applying environmental forces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FieldBody {
    pub kind: PhysicsBodyClass,
    pub position: [Fix16; 2],
    pub velocity: [Fix16; 2],
    pub restitution: [Fix16; 2],
    pub collision_layers: u32,
    pub rope_attached: bool,
    pub gravity_multiplier: Fix16,
    pub wind_strength_multiplier: Fix16,
    pub per_step_velocity_retention: Fix16,
    pub tangential_velocity_retention: Fix16,
    pub environmental_motion_active_this_step: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhysicsForceField {
    pub width: i32,
    pub height: i32,
    /// Gravity mode from [Extended Scheme Options](https://worms2d.info/index.php?oldid=33805#Extended_options).
    pub rubberworm_gravity_type: u8,
    pub engine_emulation_mode: i8,
    /// Historical Black Hole sign classification at zero distance. The regular radial force uses gravity strength.
    pub legacy_black_hole_repels_at_center: bool,
    /// Build 165 rounds radial force intermediates to single precision before truncation.
    pub legacy_build_165_compatibility: bool,
    pub gravity: Fix16,
    pub wind: Fix16,
    pub rubberworm_gravity_strength: Fix16,
    pub worm_restitution: Fix16,
    pub tangential_speed_cutoff: Fix16,
    pub total_absolute_speed_cutoff: Fix16,
}

#[derive(Clone, Copy)]
enum RadialFalloff {
    ConstantMagnitude,
    InverseDistance,
}

impl PhysicsForceField {
    fn radial_falloff(self) -> Option<RadialFalloff> {
        match self.rubberworm_gravity_type {
            0 | 1 => None,
            3 => Some(RadialFalloff::InverseDistance),
            _ => Some(RadialFalloff::ConstantMagnitude),
        }
    }

    pub fn pull(self, body: &FieldBody, apply_body_gravity_multiplier: bool) -> GravityFieldPull {
        if let Some(falloff) = self.radial_falloff() {
            return self.radial_force(body, falloff);
        }
        let gravity = self.scaled_gravity_term();
        let down = if apply_body_gravity_multiplier {
            gravity_with_multiplier(gravity, body.gravity_multiplier.raw())
        } else {
            divide_wind_term(gravity)
        };
        let kind = if self.rubberworm_gravity_type == 0 {
            PullKind::OrdinaryGravity
        } else {
            PullKind::RubberWormStandardGravity
        };
        GravityFieldPull::new(
            kind,
            scale(self.wind, body.wind_strength_multiplier),
            Fix16::from_raw(down),
        )
    }

    fn scaled_gravity_term(self) -> i64 {
        let gravity = self.rubberworm_gravity_strength.raw();
        let sign = i32::from(gravity < 0);
        let quarter = gravity.wrapping_add(3 * sign - 2) >> 2;
        let adjusted = gravity.wrapping_add(sign - 1).wrapping_sub(quarter);
        i64::from(self.gravity.raw()) * i64::from(adjusted)
    }

    fn truncate_radial_force_component(self, value: Binary64) -> i64 {
        trunc_to_i64(if self.legacy_build_165_compatibility {
            value.round_to_binary32()
        } else {
            value
        })
    }

    fn radial_force(self, body: &FieldBody, falloff: RadialFalloff) -> GravityFieldPull {
        let [x, y] = body.position;
        let dx = center_displacement(self.width, x);
        let dy = center_displacement(self.height, y);
        let squared = dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy));
        let root = sqrt_i64(squared).unwrap_or(Binary64::from_bits(0xfff8_0000_0000_0000));
        let distance = if self.engine_emulation_mode == 10 {
            root
        } else {
            root.round_to_binary32()
        };
        if distance.is_zero() {
            let kind = if self.legacy_black_hole_repels_at_center {
                PullKind::GravityRepels
            } else {
                PullKind::GravityAttracts
            };
            return GravityFieldPull {
                force_direction_defined: false,
                ..GravityFieldPull::new(kind, Fix16::ZERO, Fix16::ZERO)
            };
        }

        let gravity =
            i64::from(self.gravity.raw()) * i64::from(self.rubberworm_gravity_strength.raw());
        let force = match falloff {
            RadialFalloff::InverseDistance => {
                self.truncate_radial_force_component(div_i64_by_binary64(gravity, distance))
            }
            RadialFalloff::ConstantMagnitude => gravity / ONE,
        };
        let wind = i64::from(
            self.wind
                .raw()
                .wrapping_mul(body.wind_strength_multiplier.raw()),
        );
        let gravity_multiplier = i64::from(body.gravity_multiplier.raw());
        let component = |offset: i64| {
            let quotient = self.truncate_radial_force_component(div_i64_by_binary64(
                force.wrapping_mul(offset),
                distance,
            ));
            gravity_multiplier.wrapping_mul(quotient)
        };
        GravityFieldPull {
            x: Fix16::from_raw(low_i32(component(dx).wrapping_add(wind) / ONE)),
            y: Fix16::from_raw(low_i32(component(dy) / ONE)),
            distance: distance.round_to_binary32(),
            kind: if self.rubberworm_gravity_strength.raw() <= 0 {
                PullKind::GravityRepels
            } else {
                PullKind::GravityAttracts
            },
            force_direction_defined: true,
        }
    }

    /// The target positions supplied to the callback are evaluated downward first.
    /// A returned value replaces normal gravity for this frame.
    pub fn apply_rubberworm_forces(
        self,
        body: &mut FieldBody,
        position_blocked: impl FnMut(Fix16, Fix16) -> bool,
    ) -> Option<Fix16> {
        if let Some(falloff) = self.radial_falloff() {
            self.apply_radial_force(body, falloff, position_blocked);
            return None;
        }
        let pull = divide_wind_term(self.scaled_gravity_term());
        if pull > 0 {
            return Some(Fix16::from_raw(pull));
        }
        let above = self.height.wrapping_mul(2).max(1_000);
        if body.collision_layers & LANDSCAPE_LAYER == 0 || body.position[1].trunc_pixels() <= -above
        {
            force_body_downward_without_terrain_collision(body);
            return None;
        }
        if pull != 0 {
            return Some(Fix16::from_raw(pull));
        }

        self.apply_zero_gravity_drag(body);
        None
    }

    fn apply_radial_force(
        self,
        body: &mut FieldBody,
        falloff: RadialFalloff,
        mut position_blocked: impl FnMut(Fix16, Fix16) -> bool,
    ) {
        if body.collision_layers & LANDSCAPE_LAYER == 0 {
            force_body_downward_without_terrain_collision(body);
            return;
        }
        if body.kind == PhysicsBodyClass::Worm {
            body.restitution = [self.worm_restitution; 2];
        }
        let least = body.restitution[0].min(body.restitution[1]);
        body.restitution = [least; 2];

        let pull = self.radial_force(body, falloff);
        if pull.kind == PullKind::GravityAttracts && body.kind != PhysicsBodyClass::Other {
            body.per_step_velocity_retention = body
                .per_step_velocity_retention
                .max(Fix16::from_raw(0xff7c));
        }
        if self.outside_repulsive_black_hole_reach(pull.distance)
            || trunc_to_i64(pull.distance) < 0xf_0000
        {
            force_body_downward_without_terrain_collision(body);
            return;
        }

        let [x, y] = body.position;
        let offset = |pull: Fix16| Fix16::from_pixels(if pull > Fix16::ZERO { 1 } else { -1 });
        let blocked_y = position_blocked(x, y + offset(pull.y));
        let blocked_x = position_blocked(x + offset(pull.x), y);
        if !blocked_y {
            body.velocity[1] += pull.y;
        }
        if !blocked_x {
            body.velocity[0] += pull.x;
        }
        if blocked_y && body.velocity[1] == Fix16::ZERO {
            body.velocity[0] = self.rub(body.velocity[0], body.tangential_velocity_retention);
        }
        if blocked_x && body.velocity[0] == Fix16::ZERO {
            body.velocity[1] = self.rub(body.velocity[1], body.tangential_velocity_retention);
        }
        body.velocity = body
            .velocity
            .map(|speed| scale(speed, body.per_step_velocity_retention));
        if !blocked_y && !blocked_x {
            body.environmental_motion_active_this_step = true;
        }
    }

    pub fn outside_repulsive_black_hole_reach(self, distance: Binary64) -> bool {
        if self.rubberworm_gravity_strength >= Fix16::ZERO {
            return false;
        }
        let x = u64::from(self.width.cast_unsigned());
        let y = u64::from(self.height.cast_unsigned());
        let squared = (x * x).wrapping_add(y * y).cast_signed();
        let newer = self.engine_emulation_mode >= 10;
        let divisor = if newer { Binary64::TWO } else { Binary64::ONE };
        let scaled_map_diagonal = div_i64_by_binary64(squared, divisor).sqrt();
        let diagonal_offset = trunc_to_i64(scaled_map_diagonal) / if newer { 1 } else { 2 };
        let cutoff = Binary64::from_i64(diagonal_offset + 0x3e8_0000);
        matches!(
            cutoff.numeric_cmp(distance),
            Some(Ordering::Less | Ordering::Equal)
        )
    }

    fn rub(self, speed: Fix16, velocity_retention: Fix16) -> Fix16 {
        let damped_speed = scale(speed, velocity_retention);
        if damped_speed.raw().wrapping_abs() < self.tangential_speed_cutoff.raw() {
            Fix16::ZERO
        } else {
            damped_speed
        }
    }

    pub fn apply_zero_gravity_drag(self, body: &mut FieldBody) {
        let per_step_velocity_retention = body.per_step_velocity_retention.raw();
        let (retained_velocity, velocity_for_cutoff) = if self.engine_emulation_mode == 10 {
            let retained_velocity = body.velocity.map(|speed| {
                let product = speed
                    .raw()
                    .cast_unsigned()
                    .wrapping_mul(per_step_velocity_retention.cast_unsigned());
                i32::try_from(product >> 16).expect("high 16 bits")
            });
            (retained_velocity, retained_velocity)
        } else {
            let products = body
                .velocity
                .map(|speed| i64::from(speed.raw()) * i64::from(per_step_velocity_retention));
            let retained_velocity = products.map(|value| low_i32(value / ONE));
            let velocity_for_cutoff = if self.engine_emulation_mode < 10 {
                retained_velocity
            } else {
                products.map(|value| low_i32(value >> 16))
            };
            (retained_velocity, velocity_for_cutoff)
        };
        let magnitude = velocity_for_cutoff[0]
            .wrapping_abs()
            .wrapping_add(velocity_for_cutoff[1].wrapping_abs());
        if magnitude < self.total_absolute_speed_cutoff.raw() {
            body.velocity = [Fix16::ZERO; 2];
        } else {
            body.velocity = retained_velocity.map(Fix16::from_raw);
            body.environmental_motion_active_this_step = true;
        }
    }
}

fn force_body_downward_without_terrain_collision(body: &mut FieldBody) {
    body.collision_layers &= WATER_ENTRY_RETAINED_COLLISION_MASK;
    body.gravity_multiplier = Fix16::ZERO;
    body.wind_strength_multiplier = Fix16::ZERO;
    body.per_step_velocity_retention = Fix16::ONE;
    body.velocity = [Fix16::ZERO, Fix16::from_pixels(60)];
    if body.kind == PhysicsBodyClass::Worm {
        body.rope_attached = false;
    }
}

fn center_displacement(map_axis_length_px: i32, position: Fix16) -> i64 {
    i64::from(Fix16::from_pixels(map_axis_length_px / 2).raw()) - i64::from(position.raw())
}

use ow_types::wrapping_low_i32 as low_i32;

fn scale(value: Fix16, factor: Fix16) -> Fix16 {
    Fix16::from_raw(low_i32(
        i64::from(value.raw()) * i64::from(factor.raw()) / ONE,
    ))
}
