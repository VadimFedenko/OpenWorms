// SPDX-License-Identifier: 0BSD
//! Weapon configuration prepared once when the match starts.

pub(crate) mod air_strike;
pub(crate) mod arrow;
mod launch;
pub(crate) mod melee;
pub(crate) mod projectile;
mod registry;
mod walking;
use alloc::{boxed::Box, vec::Vec};
pub use launch::ProjectileLaunchParameters;
pub(crate) use launch::{execute_weapon_activation, trigger_nuclear_blast};

use crate::init::{AlliedColourGroup, ParticipantRules, RoundInitialization, StartError};
use crate::sync::ByteSink;
use ow_types::{TimerMs, WeaponCode};

const RECORD_WORDS: usize = 116;
const SHOT_WORDS: usize = 42;
const LAUNCH_WORDS: usize = 94;
pub const WEAPON_PARAMETER_BYTE_COUNT: usize = 408;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(i32)]
/// Weapon activation modes match [Project X's weapon block](https://worms2d.info/index.php?oldid=35144#General_Settings).
pub enum WeaponActivationType {
    #[default]
    None = 0,
    Crosshair = 1,
    Throw = 2,
    AirStrike = 3,
    Spacebar = 4,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(i32)]
pub enum WeaponRuleEligibility {
    BlockedByIndestructibleBorder = -2,
    SuperWeaponsDisabled = -1,
    #[default]
    Unavailable = 0,
    Available = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WeaponDefinition {
    pub id: WeaponCode,
    words: [i32; RECORD_WORDS],
}

impl WeaponDefinition {
    pub fn short_name_id(&self) -> i32 {
        self.words[1]
    }
    pub fn keyboard_weapon_group(&self) -> i32 {
        self.words[2]
    }
    /// Whether this weapon is remembered for automatic reselection after use.
    pub fn remember_selection(&self) -> bool {
        self.words[3] != 0
    }
    /// Whether this weapon can be used with indestructible map borders.
    pub fn usable_in_cavern(&self) -> bool {
        self.words[4] != 0
    }
    pub fn shots_per_use(&self) -> i32 {
        self.words[5]
    }
    pub fn starts_retreat_time(&self) -> bool {
        self.words[6] != 0
    }
    pub fn retreat_duration(&self) -> TimerMs {
        TimerMs(self.words[7])
    }
    pub fn normally_ends_turn(&self) -> bool {
        self.words[8] != 0
    }
    pub fn crate_probability_weight(&self) -> i32 {
        self.words[9]
    }
    pub fn crate_ammo(&self) -> i32 {
        self.words[10]
    }

    pub fn activation_type(&self) -> WeaponActivationType {
        match self.words[12] {
            1 => WeaponActivationType::Crosshair,
            2 => WeaponActivationType::Throw,
            3 => WeaponActivationType::AirStrike,
            4 => WeaponActivationType::Spacebar,
            _ => WeaponActivationType::None,
        }
    }

    pub fn subtype(&self) -> i32 {
        self.words[13]
    }
    pub fn activation_options_word(&self) -> i32 {
        self.words[14]
    }
    pub(crate) fn activation_parameter_word(&self) -> i32 {
        self.words[15]
    }
    pub fn has_directional_strike_aimer(&self) -> bool {
        self.activation_type() == WeaponActivationType::AirStrike && self.effect_words()[3] != 0
    }

    pub(crate) fn effect_words(&self) -> &[i32] {
        &self.words[14..114]
    }

    pub(crate) fn launch(&self) -> Option<Launch<'_>> {
        let start = match (
            self.activation_type(),
            self.activation_options_word(),
            self.id.0,
        ) {
            (WeaponActivationType::Crosshair, 3 | 4, _) | (WeaponActivationType::Throw, 2, _) => 15,
            (WeaponActivationType::AirStrike, _, _) if self.words[19] == 2 => 20,
            (WeaponActivationType::Spacebar, _, _) if self.subtype() == 24 => 14,
            _ => return None,
        };
        Some(Launch(&self.words[start..start + LAUNCH_WORDS]))
    }

    pub(crate) fn gun(&self) -> Option<Gun> {
        (self.activation_type() == WeaponActivationType::Crosshair
            && self.activation_options_word() == 2)
            .then(|| Gun {
                reload_time: TimerMs(self.words[16]),
                bullet_count: self.words[18],
                spread: self.words[19],
                layers: self.words[20].cast_unsigned(),
                knockback: self.words[22],
                damage: self.words[23],
                variation: self.words[24],
                kind: self.words[25],
                range: self.words[26],
            })
    }

    pub fn write_words(&self, sink: &mut impl ByteSink) {
        for word in self.words {
            sink.dword(word.cast_unsigned());
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Launch<'a>(&'a [i32]);

impl Launch<'_> {
    pub fn collision_shape_id(&self) -> i32 {
        self.0[0]
    }
    /// Fixed speed from the [launcher block](https://worms2d.info/index.php?oldid=35144#Launcher).
    /// A zero value selects the player's power input.
    pub fn fixed_launch_speed_percent(&self) -> i32 {
        self.0[1]
    }
    /// The historical Run away! flag in the launcher block.
    pub fn warn_worms_to_run(&self) -> i32 {
        self.0[2]
    }
    pub fn primary_projectile(&self) -> WeaponShotRecord {
        WeaponShotRecord(self.0[3..3 + SHOT_WORDS].try_into().unwrap())
    }
    pub(crate) fn secondary_effect(&self) -> SecondaryEffect {
        SecondaryEffect(self.0[45..52].try_into().unwrap())
    }
    pub fn cluster_projectile(&self) -> WeaponShotRecord {
        WeaponShotRecord(self.0[52..].try_into().unwrap())
    }
}

mod secondary;
mod shot;
pub(crate) use secondary::FireSpread;
use secondary::{EffectKind, SecondaryEffect};
pub use shot::{ProjectileBehaviour, WeaponShotRecord};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Gun {
    pub(crate) reload_time: TimerMs,
    bullet_count: i32,
    spread: i32,
    layers: u32,
    knockback: i32,
    damage: i32,
    variation: i32,
    kind: i32,
    range: i32,
}

#[derive(Clone, Debug)]
pub struct WeaponInventoryTable {
    weapon_definitions: Box<[WeaponDefinition; WeaponCode::COUNT]>,
    weapon_rule_eligibility: [WeaponRuleEligibility; WeaponCode::COUNT],
    pub alliances: [AlliedColourGroup; 6],
    pub expanded_weapon_parameter_bytes: [u8; WEAPON_PARAMETER_BYTE_COUNT],
    pub bad_divisor_fault: bool,
    crate_sheep: [i32; LAUNCH_WORDS],
}

impl WeaponInventoryTable {
    pub fn extend_sheep_fuses_for_sheep_heaven(&mut self) {
        const ENDLESS_FUSE: i32 = 100_000_000;
        for (id, slot) in [(5, 15 + 52 + 17), (24, 15 + 3 + 17), (25, 15 + 3 + 17)] {
            self.weapon_definitions[id].words[slot] = ENDLESS_FUSE;
        }
    }
    pub fn build(
        pre: &RoundInitialization,
        landscape_width_pixels: i32,
        has_cavern_ceiling_or_indestructible_border: bool,
    ) -> Result<Self, StartError> {
        Self::build_with_round_end(
            pre,
            landscape_width_pixels,
            has_cavern_ceiling_or_indestructible_border,
            false,
        )
    }

    pub fn build_with_round_end(
        pre: &RoundInitialization,
        landscape_width_pixels: i32,
        has_cavern_ceiling_or_indestructible_border: bool,
        conclude_round_after_turn: bool,
    ) -> Result<Self, StartError> {
        if pre.teams.number_of_alliances > pre.alliances.len() {
            return Err(StartError::InvalidRoster);
        }
        let logic = pre.rules.version.logic.0;
        let mut weapon_definitions = make_defaults(
            logic,
            pre.rules.extended.batty_rope_mode,
            landscape_width_pixels,
        );
        let mut crate_sheep = [0; LAUNCH_WORDS];
        if logic < -1 {
            copy_crate_sheep(&mut crate_sheep, &weapon_definitions[23]);
        }

        let mut expanded_weapon_parameter_bytes = pre.rules.expanded_weapon_parameter_bytes;
        let mut bad_divisor_fault = false;
        for offset in [242, 312] {
            if expanded_weapon_parameter_bytes[offset] == 0 {
                expanded_weapon_parameter_bytes[offset] = 1;
                bad_divisor_fault = logic < 52;
            }
        }
        assign_weapon_parameters(&mut weapon_definitions, &expanded_weapon_parameter_bytes);
        let mut alliances = pre.alliances.clone();
        let convert_super_sheep_to_aqua = pre.rules.base.aqua_sheep_enabled != 0;
        for alliance in &mut alliances[..pre.teams.number_of_alliances] {
            if convert_super_sheep_to_aqua {
                let super_sheep_ammo = alliance.ammo[24];
                alliance.ammo[25] = if logic < 10 {
                    super_sheep_ammo
                } else {
                    alliance.ammo[25].wrapping_add(super_sheep_ammo)
                };
                alliance.ammo[24] = 0;
            } else {
                alliance.ammo[25] = 0;
            }
        }
        if pre.rules.extended.weapon_use_keeps_turn != 0 && conclude_round_after_turn {
            weapon_definitions[11].words[5] = 1;
            weapon_definitions[15].words[5] = 1;
        }
        if logic >= -1 {
            copy_crate_sheep(&mut crate_sheep, &weapon_definitions[23]);
        }

        let select_worm_is_super =
            ParticipantRules::initial(pre).select_worm_counts_as_super_weapon;
        let mut weapon_rule_eligibility = [WeaponRuleEligibility::Unavailable; WeaponCode::COUNT];
        for (kind, weapon) in weapon_definitions.iter_mut().enumerate().skip(1) {
            if pre.rules.extended.rubberworm_remember_weapons != 0 {
                weapon.words[3] = 1;
            }
            let is_super_weapon = is_super(kind, select_worm_is_super);
            if is_super_weapon {
                weapon.words[9] = 1;
            }
            let allowed = initial_weapon_rule_eligibility(
                pre,
                weapon,
                has_cavern_ceiling_or_indestructible_border,
                is_super_weapon,
            );
            weapon_rule_eligibility[kind] = allowed;
            if allowed != WeaponRuleEligibility::Available {
                weapon.words[9] = 0;
            }
            for alliance in &mut alliances {
                match allowed {
                    WeaponRuleEligibility::Unavailable => {
                        alliance.ammo[kind] = 0;
                        alliance.delays[kind] = 0;
                    }
                    WeaponRuleEligibility::BlockedByIndestructibleBorder
                        if logic < 406 || alliance.delays[kind] >= 0 =>
                    {
                        alliance.delays[kind] = -1;
                    }
                    _ => {}
                }
            }
        }

        Ok(Self {
            weapon_definitions,
            weapon_rule_eligibility,
            alliances,
            expanded_weapon_parameter_bytes,
            bad_divisor_fault,
            crate_sheep,
        })
    }

    pub fn weapon_definitions(&self) -> &[WeaponDefinition; WeaponCode::COUNT] {
        &self.weapon_definitions
    }

    pub fn get(&self, id: WeaponCode) -> Option<&WeaponDefinition> {
        id.index().map(|index| &self.weapon_definitions[index])
    }

    pub fn crate_sheep_words(&self) -> &[i32] {
        &self.crate_sheep
    }

    pub(crate) fn crate_sheep(&self) -> Launch<'_> {
        Launch(&self.crate_sheep)
    }

    pub fn weapon_rule_eligibility(
        &self,
        kind: usize,
        pre: &RoundInitialization,
    ) -> WeaponRuleEligibility {
        let allowed = self
            .weapon_rule_eligibility
            .get(kind)
            .copied()
            .unwrap_or_default();
        let unselected_sheep_variant = if pre.rules.base.aqua_sheep_enabled != 0 {
            24
        } else {
            25
        };
        if allowed == WeaponRuleEligibility::Available
            && kind == unselected_sheep_variant
            && ParticipantRules::new(pre)
                .exclude_inactive_super_sheep_variant_from_weapon_eligibility
        {
            return WeaponRuleEligibility::Unavailable;
        }
        allowed
    }

    pub fn available_for_bag(&self, kind: usize, pre: &RoundInitialization) -> bool {
        let allowed = self.weapon_rule_eligibility(kind, pre);
        if pre.rules.version.logic.0 >= 77 {
            allowed == WeaponRuleEligibility::Available
        } else {
            allowed != WeaponRuleEligibility::Unavailable
        }
    }
}

fn copy_crate_sheep(output: &mut [i32; LAUNCH_WORDS], sheep: &WeaponDefinition) {
    output.copy_from_slice(&sheep.words[15..15 + LAUNCH_WORDS]);
    output[3] = 126;
    output[25] = 0;
}

fn initial_weapon_rule_eligibility(
    pre: &RoundInitialization,
    weapon: &WeaponDefinition,
    has_cavern_ceiling_or_indestructible_border: bool,
    is_super_weapon: bool,
) -> WeaponRuleEligibility {
    let rules = &pre.rules;
    let logic = rules.version.logic.0;
    let blocked = match weapon.id.0 {
        10 | 55 | 56 => {
            rules.extended.weapon_use_keeps_turn != 0
                && rules.extended.unblock_special_weapons_under_sdet == 0
        }
        54 => rules.base.land_indestructibility != 0,
        66 if pre.session.playback => pre.teams.participants.len() <= 1,
        66 => !pre.session.network,
        69 => logic >= 210 && rules.base.turn_duration_seconds.cast_unsigned() >= 0x8000,
        _ => false,
    };
    if blocked {
        return WeaponRuleEligibility::Unavailable;
    }
    if has_cavern_ceiling_or_indestructible_border && !weapon.usable_in_cavern() {
        return if logic >= 42 && pre.scheme[8] != 0 {
            WeaponRuleEligibility::BlockedByIndestructibleBorder
        } else {
            WeaponRuleEligibility::Unavailable
        };
    }
    if is_super_weapon && rules.base.super_weapons_enabled == 0 {
        return if logic >= 42 {
            WeaponRuleEligibility::SuperWeaponsDisabled
        } else {
            WeaponRuleEligibility::Unavailable
        };
    }
    WeaponRuleEligibility::Available
}

/// Classify a weapon using the same rules as the round's crate draw bag.
pub fn is_super(kind: usize, select_worm_is_super: bool) -> bool {
    matches!(kind, 10 | 19 | 29..=31 | 36 | 41..=42 | 45..=46 | 49..=51 | 54..=56 | 60..=61)
        || (kind == 59 && select_worm_is_super)
}

fn make_defaults(
    logic: i32,
    batty_rope_mode: u8,
    landscape_width_pixels: i32,
) -> Box<[WeaponDefinition; WeaponCode::COUNT]> {
    let mut defs: Box<[WeaponDefinition; WeaponCode::COUNT]> = (0..WeaponCode::COUNT)
        .map(|id| WeaponDefinition {
            id: WeaponCode(i32::try_from(id).expect("71 registrations")),
            words: [0; RECORD_WORDS],
        })
        .collect::<Vec<_>>()
        .into_boxed_slice()
        .try_into()
        .expect("fixed weapon count");
    for (weapon_definition, entry) in defs.iter_mut().zip(&registry::BUILTIN_WEAPON_DEFAULTS) {
        for &(slot, value) in entry.words {
            weapon_definition.words[usize::from(slot)] = value;
        }
    }
    for (apply, patches) in [
        (logic >= 31, registry::NARROW_MINE_STRIKE),
        (logic >= 33, registry::DISTINCT_LAUNCH_TYPES),
        (logic >= 496, registry::SHEEP_LAUNCH_FLIGHT),
        (batty_rope_mode < 2, registry::OLD_GRENADE_COLLISIONS),
    ] {
        if apply {
            for &(id, slot, value) in patches {
                defs[usize::from(id)].words[usize::from(slot)] = value;
            }
        }
    }
    if logic < 50 {
        for weapon_definition in &mut defs[11..15] {
            weapon_definition.words[26] = landscape_width_pixels;
        }
    }
    defs
}

#[derive(Clone, Copy)]
enum Input {
    ParameterByte(u16),
    SignedSeconds(u16),
    Seconds(u16),
    TwentiethSeconds(u16),
    Word(u16),
    PackedBytes(u16),
    Reciprocal(u16),
    IsNonzero(u16),
}

impl Input {
    fn value(self, bytes: &[u8; WEAPON_PARAMETER_BYTE_COUNT]) -> i32 {
        let byte = |index: u16| i32::from(bytes[usize::from(index)]);
        match self {
            Self::ParameterByte(at) => byte(at),
            Self::SignedSeconds(at) => i32::from(bytes[usize::from(at)].cast_signed()) * 1_000,
            Self::Seconds(at) => byte(at) * 1_000,
            Self::TwentiethSeconds(at) => byte(at) * 50,
            Self::Word(at) => byte(at) | (byte(at + 1) << 8),
            Self::PackedBytes(at) => byte(at) | (byte(at + 1) << 8) | (byte(at + 2) << 16),
            Self::Reciprocal(at) => 10_000 / byte(at).max(1),
            Self::IsNonzero(at) => i32::from(byte(at) != 0),
        }
    }
}

fn assign_weapon_parameters(
    defs: &mut [WeaponDefinition; WeaponCode::COUNT],
    bytes: &[u8; WEAPON_PARAMETER_BYTE_COUNT],
) {
    for &(id, writes) in &registry::BUILTIN_WEAPON_PARAMETERS {
        let weapon = &mut defs[usize::from(id)];
        for &(slot, input) in writes {
            weapon.words[usize::from(slot)] = input.value(bytes);
        }
    }
}
