// SPDX-License-Identifier: 0BSD
use crate::Scheme;

pub(super) fn import(scheme: &mut Scheme) -> bool {
    if scheme.weapons.len() < 64 {
        return false;
    }
    let encoded_crate_byte = |slot: usize| scheme.weapons[45 + slot].crate_drop_probability;
    let mut options = scheme.extended_options();
    let mut imported = false;
    for (slot, mask, offset, value) in [
        (13, 1, 31, 1),
        (12, 128, 99, 1),
        (4, 8, 44, 1),
        (4, 4, 29, 1),
        (4, 2, 27, 1),
        (4, 1, 100, 1),
        (12, 64, 98, 1),
        (12, 32, 38, 1),
        (12, 16, 96, 1),
        (16, 255, 97, 1),
        (12, 1, 43, 1),
        (12, 2, 42, 1),
        (12, 4, 41, 0),
        (12, 8, 18, 1),
    ] {
        if encoded_crate_byte(slot) & mask != 0 {
            options[offset] = value;
            imported = true;
        }
    }
    for (slot, offset) in [(1, 16), (9, 95)] {
        let value = encoded_crate_byte(slot);
        if value != 0 {
            options[offset] = if slot == 1 { value.min(254) } else { value };
            imported = true;
        }
    }
    if encoded_crate_byte(4) & 16 != 0 {
        options[105] = (encoded_crate_byte(4) >> 5) + 1;
        imported = true;
    }
    for (slot, offset, multiplier) in [(5, 50, 100), (8, 21, 1)] {
        let value = u16::from(encoded_crate_byte(slot));
        if value != 0 {
            options[offset..offset + 2].copy_from_slice(&(value * multiplier).to_le_bytes());
            imported = true;
        }
    }
    for (slot, offset) in [(2, 56), (11, 12), (14, 80), (15, 85), (18, 76)] {
        let value = u64::from(encoded_crate_byte(slot));
        if value == 0 {
            continue;
        }
        let scaled = match slot {
            2 => {
                if value == 255 {
                    0
                } else {
                    value << 16
                }
            }
            11 => (value * 0x51eb851f) >> 21,
            14 => {
                options[84] = value as u8 & 1;
                (value * 0x2ad5802b) >> 24
            }
            15 => {
                options[89] = value as u8 & 1;
                (value * 0x10101 + 1) >> 8
            }
            _ => (value * 0x10101 + 1) >> 8,
        };
        write_word(&mut options, offset, scaled as i32);
        imported = true;
    }
    let gravity = encoded_crate_byte(17);
    if gravity != 0 {
        let (kind, strength) = if gravity < 128 {
            let step = i32::from(if gravity & 64 != 0 {
                (gravity | 128).wrapping_add(1) as i8
            } else {
                gravity as i8
            });
            (1, (step * 16384 + if step < 0 { -1 } else { 1 }) / 3)
        } else {
            let step = i32::from(((gravity & 63) << 2) as i8 >> 2);
            if gravity & 64 != 0 {
                (3, step * 0xc0000)
            } else {
                (2, step * 0x2000)
            }
        };
        options[90] = kind;
        write_word(&mut options, 91, strength);
        imported = true;
    }
    let version = u16::from_le_bytes([encoded_crate_byte(10), encoded_crate_byte(0)]);
    let has_version =
        (1..=300).contains(&version) && (legacy_mode(&mut options, version) || imported);
    scheme.weapons[58].crate_drop_probability &= !1;
    for slot in [1, 2, 4, 5, 8, 9, 11, 12, 14, 15, 16, 17, 18] {
        scheme.weapons[45 + slot].crate_drop_probability = 0;
    }
    if has_version {
        options[32] = u8::from(options[32] != 0);
        scheme.weapons[55].crate_drop_probability = 0;
        scheme.weapons[45].crate_drop_probability = 0;
    }
    if imported || has_version {
        scheme.extended = options.to_vec();
    }
    imported || has_version
}

fn write_word(options: &mut [u8], offset: usize, value: i32) {
    options[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn add_word(options: &mut [u8], offset: usize, delta: i32) {
    let old = i32::from_le_bytes([
        options[offset],
        options[offset + 1],
        options[offset + 2],
        options[offset + 3],
    ]);
    write_word(options, offset, old.wrapping_add(delta));
}

fn legacy_mode(options: &mut [u8], version: u16) -> bool {
    enum Mode {
        Batty,
        Speed,
        Rubber(u8),
        Phasing(u8, u8),
    }
    use Mode::*;
    let mode = match version {
        11 | 12 | 15 | 36 | 63 | 73 | 86 | 96 | 102 => Batty,
        25 | 27 | 64 | 74 | 87 | 97 | 103 => Speed,
        39 => Rubber(0),
        40 => Rubber(1),
        46 | 65 => Rubber(2),
        69 => Rubber(3),
        75 => Rubber(4),
        88 | 98 | 104 => Rubber(5),
        99 => Phasing(2, 2),
        105 => Phasing(1, 1),
        _ => {
            let position = if (108..=126).contains(&version) {
                (version - 108) % 7
            } else if (138..=149).contains(&version) {
                (version - 138) % 7
            } else if (154..=158).contains(&version) {
                version - 154
            } else if (162..=166).contains(&version) {
                version - 162
            } else if (183..=300).contains(&version) {
                (version - 183) % 7
            } else {
                return false;
            };
            match position {
                0 => Batty,
                1 => Speed,
                2 => Rubber(5),
                3 => Phasing(1, 1),
                4 => Phasing(0, 3),
                _ => return false,
            }
        }
    };
    match mode {
        Batty => options[32] = 1,
        Speed => write_word(options, 64, 0x18000),
        Rubber(level) => {
            if level >= 5 {
                options[46] = options[46].wrapping_add(1);
            }
            if level >= 4 {
                add_word(options, 52, -0x400000);
            }
            if level >= 3 {
                options[46] = options[46].wrapping_sub(1);
                add_word(options, 52, 0x400000);
                add_word(options, 56, 0x200000);
                add_word(options, 60, 0x50000);
                options[27] = 1;
                options[29] = 1;
            }
            if level >= 2 {
                add_word(options, 52, -0x200000);
                add_word(options, 56, -0x100000);
            }
            if level >= 1 {
                options[32] = 1;
                options[33] = options[33].wrapping_add(1);
                options[34] = 255;
            }
            options[46] = options[46].wrapping_add(1);
            options[33] = options[33].wrapping_add(1);
            for offset in [35, 36, 37, 73, 30, 68] {
                options[offset] = 1;
            }
        }
        Phasing(friends, enemies) => {
            if friends != 0 {
                options[25] = friends;
            }
            options[26] = enemies;
            options[30] = 1;
        }
    }
    true
}
