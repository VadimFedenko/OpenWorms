// SPDX-License-Identifier: 0BSD
//! Version boundaries for world physics.
//! The logic cutoffs below correspond to signed version checks in W:A 3.8.1.
//! They describe replay compatibility, not the dates of the original releases.

use crate::init::VersionRules;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LineWrapRule {
    Direction,
    ChangedHeading,
    /// Zero heading delta: arithmetic right shift of the signed direction by 16 bits.
    HeadingDeltaOrShiftedSign,
    HeadingDeltaOrFixedSign,
}

// All boundaries are inclusive. Derive the predicates directly from the
// round version, so snapshots never need to store a second set of flags.
macro_rules! boundaries {
    ($($(#[$doc:meta])* $name:ident: $first:expr,)+) => {
        impl VersionRules {
            $($(#[$doc])* pub(crate) const fn $name(self) -> bool { self.logic.0 >= $first })+
        }
    };
}

boundaries! {
    // Motion
    /// Clamp physics-step coordinates to the fixed-point range.
    clamp_motion_coordinates: 60,
    /// Clamp ground-slide coordinates to the fixed-point range.
    clamp_sliding_coordinates: 196,
    /// Move each entity once even if it changes layers during the physics pass.
    integrate_each_object_once: 441,

    // Contacts and water
    /// Let submerged entities with water-sensitive shapes sink.
    skip_terrain_collision_for_submerged_shapes: 8,
    /// Probe positions with the collision routines.
    use_collision_mask_for_probes: 24,
    /// Let submerged entities in layer 12 sink.
    skip_terrain_collision_for_submerged_layer_12: 35,
    /// Drown floating entities at the lowest spawn row.
    mark_submerged_at_bottom: 224,

    // Drop locations
    /// Sample crate drop positions from the placement mask.
    use_crate_spawn_mask: -1,
    /// Include layer 6 (resting frozen worms) in the occupied drop positions.
    avoid_frozen_worms_in_drops: 38,
    /// Start fallback drops above the map.
    fallback_crate_above_map: 42,
    /// Try the centre of a bordered map just above the lowest spawn row.
    try_respawn_above_bottom: 43,
    /// Clear a diamond around nearby entities in the drop mask.
    use_diamond_crate_exclusion: 44,
    /// Read drop masks with their allocated row strides.
    use_crate_mask_row_stride: 56,

    // Rope and bungee
    /// Require a collision-free line endpoint before unwrapping.
    unwrap_requires_clear_end: 31,
    /// Wake a resting entity when attaching its line.
    rope_attachment_wakes_object: 41,
    /// Retain rope thrust after a bounce even at high speed.
    keep_high_speed_rope_thrust: 45,
    /// Check the landscape's anchor and wrap points for a lost hold.
    check_rope_terrain_contacts: 107,
    /// Skip the bungee anchor check and include the first wrap in hold checks.
    skip_bungee_anchor_check: 114,
    /// Query blockers when selecting the incline for a wall slip.
    wall_slip_tests_blockers: 434,

    // Girder placement
    /// Measure girder placement reach from the picture centre.
    girder_radius_from_centre: 31,
    /// Keep the whole girder picture above the waterline.
    require_dry_girder_placement: 252,
    /// Ignore layer 13 when checking girder overlap.
    ignore_layer_13_for_girders: 484,

    // Impact effects
    /// Draw the extra velocity jitter for impact particles.
    jitter_impact_particles: -2,
    /// Keep the explosion-hit reporting flag for later receivers.
    retain_explosion_hit_flags: 78,
}

impl VersionRules {
    /// Store the wrap direction, or its heading difference with the appropriate zero-turn fallback.
    pub(super) const fn rope_corner_direction_rule(self) -> LineWrapRule {
        match self.logic.0 {
            ..107 => LineWrapRule::Direction,
            107..168 => LineWrapRule::ChangedHeading,
            168..336 => LineWrapRule::HeadingDeltaOrShiftedSign,
            _ => LineWrapRule::HeadingDeltaOrFixedSign,
        }
    }

    /// Early RubberWorm profiles settle a non-worm collision by pairing impulses.
    /// [WKB's RubberWorm reference](https://worms2d.info/index.php?oldid=33181)
    /// does not specify the compatibility bucket boundaries.
    pub(super) const fn pair_rubberworm_impulses(self) -> bool {
        matches!(self.emulation.cast_signed(), 3..=9)
    }

    /// Middle RubberWorm profiles consult the hit object's response before handling forces.
    pub(super) const fn check_response_before_forces(self) -> bool {
        matches!(self.emulation.cast_signed(), 10..=34)
    }

    /// Bucket 9 omits the wind field from hit confirmation.
    // The consulted pull includes ordinary and Black Hole gravity as well as wind.
    pub(super) const fn consult_environmental_force_on_collision(self) -> bool {
        self.emulation != 9
    }

    /// Starting at bucket 35, a hit from the right tests the horizontal bounce.
    pub(super) const fn right_hit_uses_x_restitution(self) -> bool {
        self.emulation.cast_signed() >= 35
    }
}
