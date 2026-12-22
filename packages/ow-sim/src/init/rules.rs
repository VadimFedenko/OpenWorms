use super::{RoundSetupRequest, RoundTeamRoster, StartError, compat, power};
use ow_types::{EmulatedEngineVersion, Fix16};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VersionRules {
    /// Effective game logic after RubberWorm negotiation. See
    /// <https://worms2d.info/index.php?oldid=26603> for the header version.
    pub logic: EmulatedEngineVersion,
    /// Timestamp-selected RubberWorm compatibility profile. The exact
    /// cutoffs are absent from [WKB](https://worms2d.info/index.php?oldid=33181).
    pub emulation: u8,
    /// Build 165 compatibility controls both the extra terrain collision mask and
    /// single-precision radial force rounding.
    pub legacy_build_165_compatibility: bool,
    /// The scheme supplied an accepted logic override. The build-specific
    /// cap is absent from [WKB](https://worms2d.info/index.php?oldid=33805).
    pub from_scheme: bool,
    /// Builds 148 and 150 suppress gravity fields in early profiles.
    /// [RubberWorm](https://worms2d.info/index.php?oldid=33181) does not give
    /// the exact build numbers.
    pub legacy_rubberworm_emulation: bool,
}

impl VersionRules {
    /// External RubberWorm layouts only. Layout 35 is built into W:A.
    pub fn uses_rubberworm(self) -> bool {
        matches!(self.emulation, 1..=34)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HazardousObjectTypes {
    #[default]
    MinesOnly,
    OilDrumsOnly,
    MinesAndOilDrums,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HazardPlacement {
    pub maximum_object_count: u8,
    pub hazardous_object_types: HazardousObjectTypes,
    pub mine_delay_seconds_or_random: u8,
    pub dud_mines_enabled: u8,
}

impl HazardPlacement {
    fn new(mode: u8, seconds: u8, duds: u8, v: i32) -> Self {
        let fuse = if seconds == 4 { 255 } else { seconds };
        match mode {
            0 => Self {
                mine_delay_seconds_or_random: fuse,
                ..Self::default()
            },
            1 | 5 => Self {
                maximum_object_count: 8,
                hazardous_object_types: if mode == 1 {
                    HazardousObjectTypes::MinesOnly
                } else {
                    HazardousObjectTypes::MinesAndOilDrums
                },
                mine_delay_seconds_or_random: fuse,
                dud_mines_enabled: duds,
            },
            2 => Self {
                maximum_object_count: 8,
                hazardous_object_types: HazardousObjectTypes::OilDrumsOnly,
                mine_delay_seconds_or_random: 3,
                dud_mines_enabled: 0,
            },
            _ if v >= 58 && mode >= 8 && mode & 3 != 0 => {
                let n = u16::from(mode >> 2);
                let count = match n {
                    2..=31 => n - 2,
                    32..=45 => 5 * n - 130,
                    _ => (10 * n - 360).min(250),
                };
                let kind = match mode & 3 {
                    1 => HazardousObjectTypes::MinesOnly,
                    2 => HazardousObjectTypes::OilDrumsOnly,
                    _ => HazardousObjectTypes::MinesAndOilDrums,
                };
                Self {
                    maximum_object_count: u8::try_from(count).unwrap(),
                    hazardous_object_types: kind,
                    mine_delay_seconds_or_random: fuse,
                    dud_mines_enabled: duds,
                }
            }
            _ => Self {
                mine_delay_seconds_or_random: 3,
                ..Self::default()
            },
        }
    }
}

/// Effective settings from the WSC [basic scheme options](https://worms2d.info/index.php?oldid=33805#Options).
#[derive(Clone, Debug)]
pub struct BaseScheme {
    pub hazard_placement: HazardPlacement,
    pub worm_selection_mode: u8,
    /// Raw scheme byte; a CPU owner overrides it when the round is created.
    pub manual_worm_placement: u8,
    pub hot_seat_delay_seconds: u8,
    pub retreat_time_seconds: u8,
    pub rope_retreat_time_seconds: u8,
    pub turn_duration_seconds: i16,
    pub round_duration_seconds: u16,
    /// Raw WSC win target. Match completion interprets this byte as signed.
    pub number_of_wins: u8,
    pub fall_damage_scale: u8,
    pub checkpoint_damage_threshold: u16,
    pub checkpoint_kill_threshold: u8,
    pub effective_crate_category_weights: [u8; 4],
    pub has_explicit_no_crate_probability: bool,
    /// Hit points added by a health crate.
    pub health_crate_energy: u8,
    pub display_total_round_time: u8,
    /// Amount of health removed; a negative value reduces worms to 1 HP.
    pub sudden_death_damage_per_turn_or_one_hp: i16,
    /// Sudden Death event 1: nuclear strike with poison and water rise.
    pub sudden_death_nuclear_strike: bool,
    /// Sudden Death event 0: finish the round when round time runs out.
    pub round_ends_when_timer_expires: bool,
    pub sudden_death_water_rise_px_per_turn: u8,
    pub land_indestructibility: u8,
    pub girder_placement_radius: u16,
    pub donor_cards_enabled: u8,
    pub super_weapons_enabled: u8,
    pub blood_enabled: u8,
    /// [Aqua Sheep, Sheep Heaven and God Worms](https://worms2d.info/index.php?oldid=33805#Options), in WSC order.
    pub aqua_sheep_enabled: u8,
    pub sheep_heaven_enabled: u8,
    pub god_worms_enabled: u8,
}

impl BaseScheme {
    fn new(s: &[u8; 402], v: i32) -> Self {
        let mut drop_probabilities = [s[12], s[14], s[16], 0];
        let mut n = drop_probabilities
            .iter()
            .fold(0i16, |n, b| n + i16::from(b.cast_signed() > 0));
        if s[0x138] != 255 {
            drop_probabilities[3] = s[0x138];
            if v >= 498 && drop_probabilities[3] != 0 {
                n += 1;
                drop_probabilities[3] /= u8::try_from(n).unwrap();
            }
        }
        for chance in &mut drop_probabilities[..3] {
            *chance = (i16::from(chance.cast_signed()) / n.max(1)).to_le_bytes()[0];
        }
        // Negative scheme values count seconds, nonnegative values count minutes.
        let encoded_duration = s[23].cast_signed();
        let duration_magnitude = u16::from(encoded_duration.unsigned_abs());
        Self {
            hazard_placement: HazardPlacement::new(s[17], s[18], s[19], v),
            worm_selection_mode: if v >= 77 { s[9] } else { u8::from(s[9] != 0) },
            manual_worm_placement: s[20],
            hot_seat_delay_seconds: s[0],
            retreat_time_seconds: s[1],
            rope_retreat_time_seconds: s[2],
            turn_duration_seconds: s[22].cast_signed().into(),
            round_duration_seconds: if encoded_duration < 0 {
                duration_magnitude
            } else {
                duration_magnitude * 60
            },
            number_of_wins: s[24],
            fall_damage_scale: s[5].wrapping_mul(50),
            checkpoint_damage_threshold: if s[4] != 0 { 350 } else { 25000 },
            checkpoint_kill_threshold: if s[4] != 0 { 3 } else { 20 },
            effective_crate_category_weights: drop_probabilities,
            has_explicit_no_crate_probability: s[0x138] != 255,
            health_crate_energy: s[15],
            display_total_round_time: s[3],
            sudden_death_damage_per_turn_or_one_hp: match s[10] {
                1 => s[0x13c].into(),
                2 => -1,
                _ => 0,
            },
            sudden_death_nuclear_strike: s[10] == 1,
            round_ends_when_timer_expires: !matches!(s[10], 1..=3),
            sudden_death_water_rise_px_per_turn: s[11].wrapping_mul(s[11]).wrapping_mul(5),
            land_indestructibility: s[29],
            girder_placement_radius: (200 * (i16::from(s[0x81].cast_signed()) + 1)).cast_unsigned(),
            donor_cards_enabled: s[13],
            super_weapons_enabled: s[35],
            blood_enabled: s[25],
            aqua_sheep_enabled: s[26],
            sheep_heaven_enabled: s[27],
            god_worms_enabled: s[28],
        }
    }
}

/// W:A 3.8 [Extended Scheme Options](https://worms2d.info/index.php?oldid=33805#Extended_options).
/// RubberWorm option names follow the [RubberWorm reference](https://worms2d.info/index.php?oldid=33181#Features).
#[derive(Clone, Debug)]
pub struct ExtendedOptions {
    pub constant_wind_enabled: u8,
    pub maximum_or_fixed_wind_strength: u16,
    pub wind_bias_setting: u8,
    pub gravity: Fix16,
    pub terrain_friction: Fix16,
    pub terrain_retention_percent: u8,
    pub terrain_retention_has_exact_percent: bool,
    pub rope_knocking_force: u8,
    pub blood_level: u8,
    pub auto_place_worms_by_ally: u8,
    pub maximum_crates_on_map: u16,
    pub sudden_death_disables_worm_select: u8,
    pub allied_worm_phasing: u8,
    pub enemy_worm_phasing: u8,
    pub circular_aim: u8,
    pub anti_lock_aim_mode: i8,
    pub anti_lock_power_enabled: u8,
    pub worm_select_preserves_hot_seat: u8,
    pub worm_selection_never_cancelled: u8,
    pub batty_rope_mode: u8,
    pub rope_roll_drop_permissions: u8,
    pub x_impact_loss_of_control_mode: i8,
    pub keep_control_after_bumping_head: u8,
    pub keep_control_after_skimming: u8,
    pub explosions_trigger_fall_damage: u8,
    pub explosions_push_all_objects: u8,
    pub undetermined_crates: u8,
    pub undetermined_mine_fuses: u8,
    /// Pause while the active worm is executing a weapon action, not merely holding Fire.
    pub pause_timer_while_firing: u8,
    pub loss_of_control_keeps_turn: u8,
    pub weapon_use_keeps_turn: u8,
    pub unblock_special_weapons_under_sdet: u8,
    pub pneumatic_drill_imparts_velocity: u8,
    pub girder_radius_assist: u8,
    pub petrol_turn_decay: u32,
    pub petrol_touch_decay: u8,
    pub maximum_flamelet_count: u32,
    pub maximum_land_mines: u32,
    /// WSC Maximum Projectile Speed caps each velocity axis independently for projectile physics.
    /// Zero disables the limit. <https://worms2d.info/index.php?oldid=33805>
    pub maximum_projectile_speed: Fix16,
    pub maximum_rope_speed: Fix16,
    pub maximum_jetpack_speed: Fix16,
    pub game_engine_speed: Fix16,
    pub indian_rope_glitch: u8,
    pub herd_doubling_glitch: u8,
    pub jetpack_bungee_glitch: u8,
    pub angle_cheat_glitch: u8,
    pub glide_glitch: u8,
    pub skipwalking_mode: i8,
    pub block_roofing_mode: u8,
    pub floating_weapon_glitch: u8,
    pub rubberworm_bounciness: Fix16,
    pub rubberworm_air_viscosity: Fix16,
    pub air_viscosity_affects_worms: u8,
    pub rubberworm_wind_influence: Fix16,
    pub wind_influence_affects_worms: u8,
    pub rubberworm_gravity_type: u8,
    pub rubberworm_gravity_strength: Fix16,
    /// Legacy RubberWorm sign bit used for the zero-distance Black Hole classification.
    /// Emulation modes before 3 historically use the low bit instead.
    /// See [RubberWorm](https://worms2d.info/index.php?oldid=33181).
    pub legacy_black_hole_repels_at_center: bool,
    pub rubberworm_crate_rate: u8,
    pub rubberworm_crate_shower: u8,
    pub rubberworm_anti_sink: u8,
    pub rubberworm_remember_weapons: u8,
    pub extended_fuses_and_herds: u8,
    pub rubberworm_anti_lock_aim: u8,
    pub terrain_overlap_phasing_glitch: u8,
    pub fractional_round_timer: u8,
    pub automatic_end_of_turn_retreat: u8,
    pub health_crates_cure_poison_mode: u8,
    pub rubberworm_kaos_mod_preset: u8,
    pub sheep_heavens_gate_flags: u8,
    pub conserve_instant_utilities: u8,
    pub expedite_instant_utilities: u8,
    pub double_time_stack_limit: u8,
}

impl ExtendedOptions {
    fn new(req: &RoundSetupRequest, v: i32) -> Self {
        let s = &req.scheme;
        let word = |i: usize| u16::from_le_bytes([s[i], s[i + 1]]);
        let fixed = |i: usize| Fix16::from_raw(i32::from_le_bytes(s[i..i + 4].try_into().unwrap()));
        let option = |i: usize, default: bool| if s[i] == 128 { u8::from(default) } else { s[i] };
        let friction = fixed(0x130);
        let percent = friction
            .raw()
            .cast_unsigned()
            .wrapping_mul(100)
            .wrapping_add(99)
            .to_le_bytes()[2];
        Self {
            constant_wind_enabled: s[0x128],
            maximum_or_fixed_wind_strength: word(0x129),
            wind_bias_setting: s[0x12b],
            gravity: fixed(0x12c),
            terrain_friction: friction,
            terrain_retention_percent: percent,
            terrain_retention_has_exact_percent: (i32::from(percent) << 16) / 100 == friction.raw(),
            rope_knocking_force: if s[0x134] == 255 {
                req.default_rope_knocking_setting.wrapping_mul(20)
            } else {
                s[0x134]
            },
            blood_level: if s[0x135] == 255 {
                req.default_blood_level.wrapping_mul(25)
            } else {
                s[0x135]
            },
            auto_place_worms_by_ally: s[0x137],
            maximum_crates_on_map: word(0x139),
            sudden_death_disables_worm_select: s[0x13b],
            allied_worm_phasing: s[0x13d],
            enemy_worm_phasing: s[0x13e],
            circular_aim: s[0x13f],
            anti_lock_aim_mode: s[0x140].cast_signed(),
            anti_lock_power_enabled: s[0x141],
            worm_select_preserves_hot_seat: s[0x142],
            worm_selection_never_cancelled: s[0x143],
            batty_rope_mode: if s[0x144] == 0 {
                0
            } else if v >= 484 {
                10
            } else {
                9
            },
            rope_roll_drop_permissions: s[0x145],
            x_impact_loss_of_control_mode: s[0x146].cast_signed(),
            keep_control_after_bumping_head: s[0x147],
            keep_control_after_skimming: s[0x148],
            explosions_trigger_fall_damage: s[0x149],
            explosions_push_all_objects: option(0x14a, v == 78),
            undetermined_crates: option(0x14b, v >= 80),
            undetermined_mine_fuses: option(0x14c, v >= 80),
            pause_timer_while_firing: s[0x14d],
            loss_of_control_keeps_turn: s[0x14e],
            weapon_use_keeps_turn: s[0x14f],
            unblock_special_weapons_under_sdet: s[0x150],
            pneumatic_drill_imparts_velocity: option(0x151, v == 93),
            girder_radius_assist: s[0x152],
            petrol_turn_decay: u32::from(word(0x153)) >> u32::from(v < 92),
            petrol_touch_decay: s[0x155],
            maximum_flamelet_count: word(0x156).into(),
            maximum_land_mines: if v >= 58 { 250 } else { 24 },
            maximum_projectile_speed: fixed(0x158),
            maximum_rope_speed: fixed(0x15c),
            maximum_jetpack_speed: fixed(0x160),
            game_engine_speed: fixed(0x164),
            indian_rope_glitch: option(0x168, v < -2),
            herd_doubling_glitch: option(0x169, v < -1),
            jetpack_bungee_glitch: s[0x16a],
            angle_cheat_glitch: s[0x16b],
            glide_glitch: s[0x16c],
            skipwalking_mode: s[0x16d].cast_signed(),
            block_roofing_mode: s[0x16e],
            floating_weapon_glitch: s[0x16f],
            rubberworm_bounciness: fixed(0x170),
            rubberworm_air_viscosity: fixed(0x174),
            air_viscosity_affects_worms: s[0x178],
            rubberworm_wind_influence: fixed(0x179),
            wind_influence_affects_worms: s[0x17d],
            rubberworm_gravity_type: s[0x17e],
            rubberworm_gravity_strength: fixed(0x17f),
            legacy_black_hole_repels_at_center: false,
            rubberworm_crate_rate: s[0x183],
            rubberworm_crate_shower: s[0x184],
            rubberworm_anti_sink: s[0x185],
            rubberworm_remember_weapons: s[0x186],
            extended_fuses_and_herds: s[0x187],
            rubberworm_anti_lock_aim: s[0x188],
            terrain_overlap_phasing_glitch: option(0x189, v < 484),
            fractional_round_timer: s[0x18a],
            automatic_end_of_turn_retreat: s[0x18b],
            health_crates_cure_poison_mode: s[0x18c],
            rubberworm_kaos_mod_preset: s[0x18d],
            sheep_heavens_gate_flags: s[0x18e],
            conserve_instant_utilities: s[0x18f],
            expedite_instant_utilities: s[0x190],
            double_time_stack_limit: s[0x191],
        }
    }
}

#[derive(Clone, Debug)]
pub struct RoundRuleSet {
    pub version: VersionRules,
    pub base: BaseScheme,
    pub extended: ExtendedOptions,
    pub expanded_weapon_parameter_bytes: [u8; 408],
}
impl RoundRuleSet {
    pub(super) fn expand(
        req: &RoundSetupRequest,
        teams: &RoundTeamRoster,
        s: &mut [u8; 402],
    ) -> Result<Self, StartError> {
        let version = compat::profile(req, teams);
        let logic = version.logic.0;
        if s[0x22] != 0 {
            for (slot, delay) in [1, 2, 1, 4, 1, 1, 7, 0].into_iter().enumerate() {
                let at = 0xa0 + 4 * slot;
                s[at..at + 4].copy_from_slice(&[0, if slot == 7 { 3 } else { 2 }, delay, 1]);
            }
            if logic < -2 {
                s[0xb6] = 2;
                s[0xb2] = 2;
                s[0xa6] = 0;
                s[0xbd] = 2
            }
        }
        let mut rules = Self {
            version,
            base: BaseScheme::new(s, logic),
            extended: ExtendedOptions::new(req, logic),
            expanded_weapon_parameter_bytes: power::expand_weapon_parameters(s, logic)?,
        };
        compat::apply(&mut rules, s);
        Ok(rules)
    }
}
