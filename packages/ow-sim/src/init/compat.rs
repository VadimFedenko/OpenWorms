use super::{
    ExtendedOptions, LegacyRubberWormPolicy, RoundRuleSet, RoundSetupRequest, RoundTeamRoster,
    VersionRules,
};
use ow_types::{EmulatedEngineVersion, Fix16};

use super::rubberworm::{BuildProfile, resolve_build_profile};

pub(super) fn profile(req: &RoundSetupRequest, teams: &RoundTeamRoster) -> VersionRules {
    let mut logic = req.session.logic.0;
    let build = if !req.session.playback {
        0
    } else if !teams.participants.is_empty() {
        teams.local_machine_player().map_or(0, |p| p.build)
    } else if req.session.build != -1 {
        req.session.build
    } else {
        match logic {
            72..=76 => 29,
            82 => 57,
            _ => 0,
        }
    };
    let build_profile = match req.host.legacy_rubberworm {
        LegacyRubberWormPolicy::Off => BuildProfile::default(),
        LegacyRubberWormPolicy::FromReplay => {
            let timestamp = req
                .replay_timestamp_history
                .first()
                .map_or(1, |&(stamp, _)| u64::from(stamp));
            resolve_build_profile(build, logic, timestamp)
        }
        LegacyRubberWormPolicy::AtTimestamp(stamp) => resolve_build_profile(build, logic, stamp),
    };
    let mut emulation = build_profile.layout_id;
    let mut from_scheme = false;
    if emulation != 0 && emulation != 3 {
        let mut requested_logic = i32::from(req.scheme[0x103]);
        if matches!(build, 446 | 447) {
            requested_logic |= i32::from(req.scheme[0xdb]) << 8;
            if requested_logic > build_profile.max_logic {
                requested_logic = 0
            }
        }
        if requested_logic > 0 {
            logic = requested_logic.min(build_profile.max_logic);
            from_scheme = true
        }
    }
    if emulation == 0 && logic >= 486 {
        emulation = 35
    }
    VersionRules {
        logic: EmulatedEngineVersion(logic),
        emulation,
        legacy_rubberworm_emulation: build_profile.legacy_emulation,
        from_scheme,
        legacy_build_165_compatibility: req.host.legacy_build_165_compatibility && build == 165,
    }
}

fn engine_version_mode(v: i32, e: &mut ExtendedOptions) {
    let (rope, mode) = match v {
        11 | 12 => {
            e.batty_rope_mode = u8::try_from(v - 10).unwrap();
            return;
        }
        15 => (3, 0),
        25 | 27 => (0, 1),
        36 => (5, 0),
        39 => (0, 2),
        40 => (5, 2),
        46 | 65 => (5, 5),
        69 => (5, 6),
        63..=64 => (5, v - 63),
        73..=75 => (5, v - 73),
        86..=88 => (6, v - 86),
        96..=99 => (6, v - 96),
        102..=105 => (6, v - 102),
        108..=128 => (7, (v - 108) % 7),
        138..=151 => (8, (v - 138) % 7),
        154..=158 => (8, v - 154),
        162..=166 => (8, v - 162),
        183..=231 => (8, (v - 183) % 7),
        232..=483 => (9, (v - 232) % 7),
        _ => return,
    };
    match mode {
        0 => {
            e.rope_knocking_force = 100;
            e.batty_rope_mode = rope;
        }
        1 => e.game_engine_speed = Fix16::from_raw(0x18000),
        3 | 4 => {
            e.enemy_worm_phasing = if mode == 4 {
                3
            } else if v == 99 {
                2
            } else {
                1
            };
            if mode == 3 {
                e.allied_worm_phasing = e.enemy_worm_phasing
            }
            e.worm_select_preserves_hot_seat = 1;
        }
        2 | 5 | 6 if v < 108 || mode == 2 => {
            let faster = mode == 6 || (mode == 2 && v >= 75);
            if faster || mode == 5 {
                e.maximum_projectile_speed += Fix16::from_pixels(if mode == 6 { 32 } else { -32 });
                e.maximum_rope_speed += Fix16::from_pixels(if faster { 16 } else { -16 });
            }
            if faster {
                e.maximum_jetpack_speed += Fix16::from_pixels(5);
                e.circular_aim = 1;
                e.anti_lock_power_enabled = 1
            }
            if !faster || rope >= 6 {
                e.girder_radius_assist = e.girder_radius_assist.wrapping_add(1)
            }
            e.rope_roll_drop_permissions = e
                .rope_roll_drop_permissions
                .wrapping_add(if rope == 0 { 1 } else { 2 });
            if rope != 0 {
                e.batty_rope_mode = rope;
                e.x_impact_loss_of_control_mode = -1
            }
            e.rope_knocking_force = 100;
            e.keep_control_after_bumping_head = 1;
            e.keep_control_after_skimming = 1;
            e.explosions_trigger_fall_damage = 1;
            e.skipwalking_mode = 1;
            e.indian_rope_glitch = 1;
            e.worm_select_preserves_hot_seat = 1;
        }
        _ => {}
    }
}

fn field(e: &mut ExtendedOptions, code: u8, b: u8) {
    if code & 128 != 0 && b != 9 {
        let units = i32::from((code << 2).cast_signed() >> 2);
        let uses_coarse_gravity_units = code & 64 != 0;
        e.rubberworm_gravity_type = if uses_coarse_gravity_units { 3 } else { 2 };
        e.rubberworm_gravity_strength = Fix16::from_raw(
            units
                * if uses_coarse_gravity_units {
                    0xc0000
                } else {
                    0x2000
                },
        );
        e.legacy_black_hole_repels_at_center = code & if b >= 3 { 32 } else { 1 } != 0;
    } else {
        let units = if code & 64 != 0 {
            (code | 128).wrapping_add(1).cast_signed()
        } else {
            (code & 63).cast_signed()
        };
        let raw = i32::from(units) * 0x4000;
        e.rubberworm_gravity_type = 1;
        e.rubberworm_gravity_strength = Fix16::from_raw((raw + raw.signum()) / 3);
    }
}

pub(super) fn apply(rules: &mut RoundRuleSet, s: &[u8; 402]) {
    let e = &mut rules.extended;
    engine_version_mode(rules.version.logic.0, e);
    let b = rules.version.emulation;
    let p = &mut rules.expanded_weapon_parameter_bytes;
    if (1..=34).contains(&b) {
        let flags = s[0x10b];
        let obj = s[0xeb];
        let rank = if b <= 2 { 9 } else { b };
        let rubberworm_byte_fraction = |x: u8| {
            Fix16::from_raw((i32::from(x) * 0x10101 + i32::from(!(3..14).contains(&b))) >> 8)
        };
        let mut has_scheme_override = rules.version.from_scheme;
        macro_rules! assign {
            ($condition:expr,$target:expr,$value:expr) => {
                if $condition {
                    $target = $value;
                    has_scheme_override = true;
                }
            };
        }
        assign!(b >= 24 && s[0xdf] != 0, e.rope_knocking_force, s[0xdf]);
        assign!(
            b >= 23 && s[0x10f] & 1 != 0,
            e.worm_selection_never_cancelled,
            1
        );
        assign!(
            b >= 22 && !matches!(b, 25 | 26) && flags & 128 != 0,
            e.extended_fuses_and_herds,
            1
        );
        if b >= 19 {
            assign!(
                s[0xe3] != 0,
                e.maximum_rope_speed,
                Fix16::from_pixels(i32::from(s[0xe3] % 255))
            );
            assign!(obj & 8 != 0, e.unblock_special_weapons_under_sdet, 1);
            assign!(obj & 4 != 0, e.anti_lock_power_enabled, 1);
            assign!(obj & 2 != 0, e.circular_aim, 1);
            assign!(obj & 1 != 0, e.rubberworm_anti_lock_aim, 1);
        }
        assign!(b >= 17 && flags & 64 != 0, e.rubberworm_remember_weapons, 1);
        assign!(b >= 15 && flags & 32 != 0, e.explosions_push_all_objects, 1);
        if b >= 13 {
            assign!(
                s[0xef] != 0,
                e.maximum_flamelet_count,
                100 * u32::from(s[0xef])
            );
            let selector = match b {
                13..=15 => 0,
                16 | 17 => (obj >> 5) & 1,
                18..=20 => ((obj >> 5) & 3) % 3,
                _ => obj >> 5,
            };
            assign!(obj & 16 != 0, e.rubberworm_kaos_mod_preset, selector + 1);
        }
        if rank >= 9 && s[0x11f] != 0 {
            field(e, s[0x11f], b);
            has_scheme_override = true
        }
        assign!(rank >= 8 && flags & 16 != 0, e.rubberworm_crate_shower, 1);
        assign!(
            rank >= 7 && s[0x123] != 0,
            e.rubberworm_bounciness,
            rubberworm_byte_fraction(s[0x123])
        );
        if rank >= 6 {
            if s[0x113] != 0 {
                e.rubberworm_air_viscosity = Fix16::from_raw((i32::from(s[0x113]) << 16) / 1530);
                e.air_viscosity_affects_worms = s[0x113] & 1;
                has_scheme_override = true
            }
            if s[0x117] != 0 {
                e.rubberworm_wind_influence = rubberworm_byte_fraction(s[0x117]);
                e.wind_influence_affects_worms = s[0x117] & 1;
                has_scheme_override = true
            }
            assign!(s[0x11b] != 0, e.rubberworm_anti_sink, 1);
        }
        if rank >= 4 {
            assign!(s[0xfb] != 0, e.maximum_crates_on_map, u16::from(s[0xfb]));
            if s[0x107] != 0 {
                e.terrain_retention_percent = s[0x107];
                e.terrain_retention_has_exact_percent = true;
                e.terrain_friction = Fix16::from_raw((i32::from(s[0x107]) << 16) / 100);
                has_scheme_override = true;
            }
            assign!(s[0xff] != 0, e.rubberworm_crate_rate, s[0xff]);
        }
        assign!(flags & 1 != 0, e.weapon_use_keeps_turn, 1);
        assign!(flags & 2 != 0, e.loss_of_control_keeps_turn, 1);
        assign!(flags & 4 != 0, e.pause_timer_while_firing, 0);
        assign!(flags & 8 != 0, p[0x118], 0);
        if rules.version.legacy_rubberworm_emulation {
            e.rubberworm_gravity_type = 0
        } else if matches!(b, 9 | 25) {
            e.rubberworm_bounciness = Fix16::ZERO
        }
        if !has_scheme_override {
            rules.version.emulation = 0;
            rules.version.legacy_rubberworm_emulation = false
        }
    }
    match e.rubberworm_kaos_mod_preset {
        0 => {}
        2 => {
            p[0x14c] = 15;
            p[0x150] = 10;
            p[0x165] = 10;
            p[0x169] = 0
        }
        3..=5 => {
            let table = [
                [25, 15, 5, 0, 20, 20, 10],
                [25, 25, 0, 5, 20, 10, 10],
                [25, 15, 5, 5, 25, 10, 10],
            ];
            for (i, &chance) in table[usize::from(e.rubberworm_kaos_mod_preset - 3)]
                .iter()
                .enumerate()
            {
                p[0x148 + i * 4] = chance
            }
            p[0x165] = 5;
            p[0x169] = 0;
        }
        _ => {
            p[0x150] = 10;
            p[0x165] = 12
        }
    }
}
