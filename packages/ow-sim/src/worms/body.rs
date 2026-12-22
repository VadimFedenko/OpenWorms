// SPDX-License-Identifier: 0BSD
//! Byte positions of mutable worm state in the replay checksum record.
use super::Worm;

pub(super) trait BodyField {
    fn write(self, bytes: &mut [u8]);
    fn read(bytes: &[u8]) -> Self;
}

impl BodyField for i32 {
    fn read(bytes: &[u8]) -> Self {
        Self::from_le_bytes(bytes[..4].try_into().unwrap())
    }
    fn write(self, bytes: &mut [u8]) {
        bytes[..4].copy_from_slice(&self.to_le_bytes());
    }
}

impl BodyField for u16 {
    fn read(bytes: &[u8]) -> Self {
        Self::from_le_bytes(bytes[..2].try_into().unwrap())
    }
    fn write(self, bytes: &mut [u8]) {
        bytes[..2].copy_from_slice(&self.to_le_bytes());
    }
}

impl BodyField for u8 {
    fn read(bytes: &[u8]) -> Self {
        bytes[0]
    }
    fn write(self, bytes: &mut [u8]) {
        bytes[0] = self;
    }
}

impl<const N: usize> BodyField for [u8; N] {
    fn read(bytes: &[u8]) -> Self {
        bytes[..N].try_into().unwrap()
    }
    fn write(self, bytes: &mut [u8]) {
        bytes[..N].copy_from_slice(&self);
    }
}

macro_rules! worm_fields {
    ($($offset:literal => $name:ident : $type:ty),+ $(,)?) => {
        #[derive(Clone, Debug, Default)]
        pub struct WormBody {
            $(pub $name: $type,)+
        }
        impl WormBody {
            pub(super) fn from_bytes(bytes: &[u8; 584]) -> Self {
                Self { $($name: <$type>::read(&bytes[$offset..]),)+ }
            }
            fn write_into(&self, bytes: &mut [u8; 584]) {
                $(self.$name.write(&mut bytes[$offset..]);)+
            }
        }
    };
}

worm_fields! {
    0x008 => controls_current_turn: i32,
    0x00c => worm_action_finished: i32,
    // The 40-byte roster record is copied verbatim at spawn. Keep it separate from live health and position.
    0x014 => starting_health: u16,
    0x016 => unknown_byte_0x112: u8,
    0x017 => starting_name: [u8; 17],
    0x028 => unknown_bytes_0x124: [u8; 6],
    0x02e => artillery_mode: u8,
    0x02f => unknown_byte_0x12b: u8,
    0x030 => starting_poison_strength: u16,
    0x032 => use_starting_position: u8,
    0x033 => unknown_byte_0x12f: u8,
    0x034 => starting_x_px: i32,
    0x038 => starting_y_px: i32,
    0x040 => drowning_registered: i32,
    // Set on death/collapse or victory celebration; the original Class18 field semantics remain unverified.
    0x044 => legacy_death_or_victory_control_flag: i32,
    0x048 => poison_kind_mask_this_turn: i32,
    0x04c => accumulated_poison_strength_hp: i32,
    0x050 => celebrating: i32,
    0x054 => rope_roll_collision_knock_flag: i32,
    0x058 => crate_pickup_scan_pending: i32,
    0x060 => fall_damage_scale: i32,
    // Set on handling APPLY_KNOCKBACK, even if the worm is immune or no HP is lost.
    0x064 => knockback_message_handled_this_frame: i32,
    0x068 => idle_frame_count: i32,
    0x06c => turn_start_active_clock_ms: i32,
    0x070 => turn_end_active_clock_ms: i32,
    0x074 => selected_weapon_id: i32,
    0x078 => selected_weapon_usable_ammo: i32,
    0x07c => displayed_health_fixed: i32,
    0x080 => target_health_display_fixed: i32,
    0x084 => damage_number_animation: i32,
    0x088 => damage_number_visible: i32,
    0x08c => pending_damage_popup_total: i32,
    0x090 => teleport_animation_progress: i32,
    0x094 => collision_probe_layers: i32,
    // Unknown native Class18 word +0x194 (the body block begins at +0xFC).
    0x098 => unknown_word_0x194: i32,
    0x09c => sampled_terrain_slope_fixed: i32,
    0x0a0 => terrain_slope_sample_pending: i32,
    0x0a4 => impact_speech_cooldown_frames: i32,
    0x0a8 => facing_animation_frame: i32,
    0x0b0 => facing_relative_slope_class: i32,
    0x0b4 => interpolated_facing_direction: i32,
    0x0b8 => aim_up_repeat_delay_frames: i32,
    0x0bc => aim_down_repeat_delay_frames: i32,
    0x0c0 => turn_count_recorded_on_input: i32,
    // Set by retreat-start and cleared by retreat-expiry messages. Jet Pack fuel is ignored during retreat.
    // See [Jet Pack](https://worms2d.info/index.php?oldid=35816).
    0x0c4 => retreat_time_active: i32,
    0x0c8 => thought_bubble_state: i32,
    0x0cc => thought_bubble_animation: i32,
    0x0d0 => thought_bubble_anchor_x: i32,
    0x0d4 => thought_bubble_anchor_y: i32,
    0x0d8 => up_arrow_pressed: i32,
    0x0dc => down_arrow_pressed: i32,
    0x0e0 => left_arrow_pressed: i32,
    0x0e4 => right_arrow_pressed: i32,
    // Rest length and length velocity of the [Bungee](https://worms2d.info/index.php?oldid=35956).
    0x0e8 => bungee_unstretched_length: i32,
    0x0ec => bungee_length_velocity: i32,
    0x0f0 => walking_animation_cycle: i32,
    0x0f4 => walking_animation_phase: i32,
    0x0f8 => walk_cycle_origin_x: i32,
    0x0fc => walking_step_rate_fixed: i32,
    0x100 => walking_step_accumulator: i32,
    0x104 => death_voice_played: i32,
    0x108 => idle_reaction_damage_total: i32,
    0x10c => pending_manual_placement: i32,
    0x110 => impact_dust_accumulator: i32,
    0x114 => impact_dust_emission_rate: i32,
    0x118 => fire_hit_dust_accumulator: i32,
    0x11c => fire_hit_dust_emission_rate: i32,
    0x120 => water_bubble_emission_accumulator: i32,
    // Finite Jet Pack fuel counts down; unlimited fuel counts consumption up.
    0x124 => jetpack_fuel_counter: i32,
    0x128 => jetpack_tilt: i32,
    0x12c => jetpack_target_tilt: i32,
    0x130 => jetpack_horizontal_throttle: i32,
    0x134 => jetpack_vertical_throttle: i32,
    // Native words +0x234/+0x238 are both reset when Jet Pack starts. Their purpose is unknown.
    0x138 => jetpack_unknown_word_0x234: i32,
    0x13c => jetpack_unknown_word_0x238: i32,
    0x140 => high_impact_landing: i32,
    0x144 => maximum_impact_speed_x: i32,
    0x148 => maximum_impact_speed_y: i32,
    // Launch power relative to full power, in 16.16 units.
    0x14c => shot_power: i32,
    0x150 => crosshair_angle: i32,
    // Records the first use in a chain of rope swings to avoid charging ammunition again.
    0x154 => rope_use_registered: i32,
    // Decremented on a successful attachment, including the first swing.
    // See [Ninja Rope repeat swings](https://worms2d.info/index.php?oldid=35848).
    0x158 => remaining_rope_swings: i32,
    0x15c => ninja_rope_projectile_flying: i32,
    // Reach of the fired tip before attachment. The attached length is Entity::rope_length.
    0x160 => rope_tip_travel_px: i32,
    0x164 => maximum_ninja_rope_length_px: i32,
    0x168 => ninja_rope_angle: i32,
    0x16c => crosshair_visible: i32,
    0x170 => crosshair_motion_ramp: i32,
    0x174 => displayed_crosshair_angle: i32,
    0x178 => saved_collision_layer_mask: i32,
    0x17c => kamikaze_time_remaining_ms: i32,
    0x180 => tunneling_time_remaining_ms: i32,
    0x184 => pending_collapse_kind: i32,
    0x188 => shots_used: i32,
    0x18c => weapon_use_shot_limit: i32,
    0x190 => worm_actions_enabled: i32,
    0x194 => burst_shot_index: i32,
    0x198 => burst_shot_count: i32,
    0x19c => burst_interval_ms: i32,
    0x1a0 => jump_style_code: i32,
    0x1a4 => backflip_requested: i32,
    0x1a8 => attack_delay_frames: i32,
    0x1ac => beyond_horizontal_bounds: i32,
    0x1b0 => last_strike_voice_frame: i32,
    0x1b4 => burst_hit_count: i32,
    0x1b8 => idle_fidget_cooldown_frames: i32,
    0x1bc => weapon_reload_sound_pending: i32,
    // 0..4 encode 1..5 seconds; historical modes also handle the special value -1.
    // See https://worms2d.info/index.php?oldid=26603.
    0x1c0 => selected_fuse_seconds_minus_one: i32,
    0x1c4 => grenade_bounce_setting: i32,
    0x1c8 => herd_size_setting: i32,
    0x1cc => next_herd_member_index: i32,
    0x1d0 => planned_herd_size: i32,
    0x1d4 => time_until_next_herd_release_ms: i32,
    0x1d8 => recorded_herd_weapon_id: i32,
    0x1dc => rope_horizontal_swing_input_active: i32,
    0x1e0 => hit_by_baseball_bat: i32,
    0x1e4 => target_pos_x: i32,
    0x1e8 => target_pos_y: i32,
    // Zero for an unset target; the signed direction is used by air strikes.
    0x1ec => target_direction_or_unset: i32,
    0x1f0 => placement_cursor_mask_index: i32,
    0x216 => energy_label: [u8; 18],
    0x228 => rope_tip_travel_fixed: i32,
    0x22c => accumulated_walk_displacement_x_fixed: i32,
    0x230 => walking_start_frame: i32,
    0x234 => facing_direction_locked: i32,
    0x238 => walking_direction: i32,
    0x23c => circular_aim_input_reversed: u8,
    // Falling power phase of the Anti-Lock Power option.
    0x23d => shot_power_decreasing: u8,
    0x23e => anti_lock_aim_mode: u8,
    // Unknown native Class18 byte +0x33B. Retained in the replay state.
    0x23f => unknown_byte_0x33b: u8,
    0x240 => drill_last_cut_frame_or_pending: i32,
    0x244 => poison_strength_already_applied_this_turn: i32,
}

impl Worm {
    pub(super) fn object_state_bytes(&self) -> [u8; 584] {
        let mut bytes = [0; 584];
        self.body.write_into(&mut bytes);
        i32::from(self.team).write(&mut bytes[0x000..]);
        i32::from(self.slot).write(&mut bytes[0x004..]);
        i32::from(self.team_colour_index).write(&mut bytes[0x010..]);
        i32::from(self.negative_owner_code_flag).write(&mut bytes[0x03c..]);
        self.handle.write(&mut bytes[0x05c..]);
        self.facing.write(&mut bytes[0x0ac..]);
        self.name.write(&mut bytes[0x1f4..]);
        self.roster_team_name.write(&mut bytes[0x205..]);
        bytes
    }
}

#[derive(Clone, Debug)]
pub(super) struct AntiSinkCheckpoint {
    pub x: i32,
    pub y: i32,
    /// -1: initial state; 0: a restore may be attempted; 1: the checkpoint was used.
    pub restore_state: i8,
}

impl Default for AntiSinkCheckpoint {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            restore_state: -1,
        }
    }
}

impl AntiSinkCheckpoint {
    pub(super) fn bytes(&self) -> [u8; 12] {
        let mut bytes = [0; 12];
        self.x.write(&mut bytes);
        self.y.write(&mut bytes[4..]);
        bytes[8] = self.restore_state.cast_unsigned();
        bytes
    }
}
