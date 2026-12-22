// SPDX-License-Identifier: 0BSD
use alloc::{vec, vec::Vec};
use ow_sim::{
    RoundSimulationState,
    physics::{components, plan_rope_route},
    weapons::WeaponActivationType,
    worms::{Worm, WormState},
};

use ow_types::{Fix16, WeaponCode};

use crate::floor_world_to_pixels;

#[derive(Clone, Debug)]
pub struct RopeView {
    /// Ordered from the worm to the tip when firing, and from the anchor
    /// to the worm when attached. Each point is in world pixels.
    pub points: Vec<(i32, i32)>,
    pub attached: bool,
    /// Subpixel geometry in raw 16.16 units, in the same order as points.
    pub fixed_points: Vec<(i32, i32)>,
    pub tip_sprite_orientation_phase: i32,
    pub tip_visible: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AimMode {
    Direction,
    Cursor,
}

#[derive(Clone, Copy, Debug)]
pub struct AimView {
    pub origin: (i32, i32),
    pub target: (i32, i32),
    /// Weapon charge expressed as a 16.16 fraction.
    pub charge: i32,
    pub mode: AimMode,
    /// Left (-1), right (1) or no labeled cursor direction (0).
    pub direction: i32,
    /// Animation phase in 16.16.
    pub phase: i32,
    pub looking_left: bool,
    /// Center of the cursor sprite, offset from its hot spot at `target`.
    pub pointer: Option<(i32, i32)>,
    /// Ray start and coordinates relative to it, in 16.16 world units.
    pub ray: Option<[(i32, i32); 2]>,
    pub laser: bool,
    pub teleport: bool,
}

pub(super) fn rope(state: &RoundSimulationState, worm: &Worm) -> Option<RopeView> {
    let entity = &worm.entity;
    let origin = (entity.x.raw(), entity.y.raw());
    let precise_rope =
        |fixed_points: Vec<(i32, i32)>, attached, tip_sprite_orientation_phase, tip_visible| {
            let points = fixed_points
                .iter()
                .map(|&(x, y)| (x >> 16, y >> 16))
                .collect();
            RopeView {
                points,
                fixed_points,
                attached,
                tip_sprite_orientation_phase,
                tip_visible,
            }
        };
    if entity.rope_attached {
        let mut points = if let Ok(route) = plan_rope_route(entity) {
            route.trace_segments[..entity.rope_trace_steps.len()]
                .iter()
                .map(|segment| (segment.start[0], segment.start[1]))
                .collect()
        } else {
            vec![(entity.rope_anchor_x.raw(), entity.rope_anchor_y.raw())]
        };
        points.push(origin);
        let turn = entity
            .rope_trace_steps
            .first()
            .map_or(0, |step| step.heading_delta);
        return Some(precise_rope(points, true, turn.wrapping_add(0x8100), true));
    }
    if worm.body.ninja_rope_projectile_flying == 0 {
        return None;
    }
    let [sine, cosine] = components(worm.body.ninja_rope_angle);
    let length = Fix16::from_raw(worm.body.rope_tip_travel_fixed);
    let [dx, dy] = [sine * length, cosine * length];
    let mut tip_was_clipped = false;
    let tip = if state.round_initialization.rules.version.logic.0 >= 287 {
        let add = |from: Fix16, offset: Fix16| {
            (i64::from(from.raw()) + i64::from(offset.raw()))
                .clamp(i64::from(i32::MIN), i64::from(i32::MAX))
        };
        let fits = |from: Fix16, offset: Fix16| from.raw().checked_add(offset.raw()).is_some();
        if fits(entity.x, dx) && fits(entity.y, dy) {
            (entity.x + dx, entity.y + dy)
        } else {
            tip_was_clipped = true;
            // Clip the line along its direction when a component would wrap.
            let limit = |from: Fix16, offset: Fix16| {
                if offset.raw() == 0 {
                    return i64::from(Fix16::FIXED16_UNIT_RAW);
                }
                let edge = add(from, offset);
                ((edge - i64::from(from.raw())) << 16) / i64::from(offset.raw())
            };
            let fraction = Fix16::from_raw(
                i32::try_from(limit(entity.x, dx).min(limit(entity.y, dy)))
                    .expect("clipped rope fraction"),
            );
            (entity.x + dx * fraction, entity.y + dy * fraction)
        }
    } else {
        (entity.x + dx, entity.y + dy)
    };
    let points = vec![origin, (tip.0.raw(), tip.1.raw())];
    Some(precise_rope(
        points,
        false,
        0x8000i32.wrapping_sub(worm.body.ninja_rope_angle),
        !tip_was_clipped,
    ))
}

pub(super) fn project_weapon_aim(
    state: &RoundSimulationState,
    worm: &Worm,
    weapon_code: Option<i32>,
) -> Option<AimView> {
    let body = &worm.body;
    let origin = floor_world_to_pixels(worm.entity.x, worm.entity.y);
    let team = state.team(i32::from(worm.team))?;
    let waiting = worm.state() == WormState::ManualPlacementPending;
    let weapon = weapon_code.and_then(|id| state.weapons.get(WeaponCode(id)));
    let uses_mouse_aiming = weapon.is_some_and(|weapon| {
        weapon.activation_type() == WeaponActivationType::AirStrike
            || (weapon.activation_type() == WeaponActivationType::Spacebar
                && matches!(weapon.subtype(), 10 | 17))
    });
    if waiting || (uses_mouse_aiming && body.worm_action_finished == 0) {
        let [x, y] = state.cursor;
        let directed = weapon.is_some_and(|weapon| weapon.has_directional_strike_aimer());
        let phase = if directed {
            team.strike_aimer_direction.wrapping_mul(8192) & 0xffff
        } else if x.floor_pixels() > state.bounds.right.floor_pixels() - 4 {
            0x6800
        } else {
            0x9ffb
        };
        let [dx, dy] = components(phase);
        let radius = Fix16::from_pixels(16);
        return Some(AimView {
            origin: if waiting {
                floor_world_to_pixels(x, y)
            } else {
                origin
            },
            target: floor_world_to_pixels(x, y),
            charge: 0,
            mode: AimMode::Cursor,
            phase,
            looking_left: false,
            pointer: Some(floor_world_to_pixels(x - radius * dx, y - radius * dy)),
            ray: None,
            laser: false,
            teleport: waiting
                && weapon_code == Some(40)
                && state.round_initialization.rules.version.logic.0 >= -2,
            direction: if directed {
                team.strike_aimer_direction.signum()
            } else {
                0
            },
        });
    }
    let weapon = weapon?;
    if body.selected_weapon_id == 0
        || worm.state() == WormState::Walking
        || body.crosshair_visible == 0
    {
        return None;
    }
    let aiming = body.worm_action_finished == 0;
    let charging = worm.state() == WormState::Charging;
    let firing = state
        .worm(i32::from(worm.team), i32::from(worm.slot))
        .is_some_and(|w| w.weapon_action_in_progress != 0);
    if (!aiming || worm.state() != WormState::Aiming || body.crosshair_motion_ramp <= 0)
        && !charging
        && !firing
    {
        return None;
    }

    let aim = if body.crosshair_motion_ramp == 0 {
        body.crosshair_angle
    } else {
        body.displayed_crosshair_angle
    };
    let facing = if worm.facing < 0 {
        0x20000_i32.wrapping_sub(aim)
    } else {
        aim
    };
    let [sine, cosine] = components(facing / 2);
    let reach = Fix16::from_raw(
        14 * Fix16::FIXED16_UNIT_RAW
            + 80 * body.crosshair_motion_ramp.clamp(0, Fix16::FIXED16_UNIT_RAW),
    );
    let tip = (worm.entity.x + reach * sine, worm.entity.y + reach * cosine);
    let rounded = |n: Fix16| (i64::from(n.raw()) + 32768).div_euclid(65536) as i32;
    let target = (rounded(tip.0), rounded(tip.1));
    let out = Fix16::from_pixels(14);
    let start = (worm.entity.x + out * sine, worm.entity.y + out * cosine);
    let mut ray = [
        (start.0.raw(), start.1.raw()),
        ((tip.0 - start.0).raw(), (tip.1 - start.1).raw()),
    ];
    let current = state.round_initialization.rules.version.logic.0 >= 484;
    let laser = team.active_utility_flags & 4 != 0
        && (current || (!firing && aiming))
        && matches!(
            (
                weapon.activation_type(),
                weapon.activation_options_word(),
                weapon.subtype()
            ),
            (WeaponActivationType::Crosshair, 2 | 4, _) | (WeaponActivationType::Spacebar, _, 4)
        );
    if laser {
        let (x, y, dx, dy) = if weapon.activation_type() == WeaponActivationType::Crosshair
            && weapon.activation_options_word() == 4
        {
            let actual = if worm.facing < 0 {
                0x20000_i32.wrapping_sub(body.crosshair_angle)
            } else {
                body.crosshair_angle
            };
            let [dx, dy] = components(actual / 2);
            let (x, y) = worm.aimed_origin(state, weapon.subtype(), dx, dy);
            (x, y, dx, dy)
        } else {
            (worm.entity.x, worm.entity.y, sine, cosine)
        };
        ray = [(x.raw(), y.raw()), (dx.raw(), dy.raw())];
    }
    let charge = if charging {
        body.shot_power.clamp(0, Fix16::FIXED16_UNIT_RAW)
    } else {
        0
    };
    (weapon.usable_in_cavern() || charging).then_some(AimView {
        origin,
        target,
        charge,
        mode: AimMode::Direction,
        phase: aim
            .wrapping_mul(2)
            .wrapping_sub(4 * body.crosshair_motion_ramp.clamp(0, Fix16::FIXED16_UNIT_RAW))
            & 0xffff,
        looking_left: worm.facing < 0,
        pointer: None,
        ray: Some(ray),
        laser,
        teleport: false,
        direction: 0,
    })
}
