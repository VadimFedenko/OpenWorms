// SPDX-License-Identifier: 0BSD
//! WSC versions and weapon settings from the
//! [game scheme file reference](https://worms2d.info/index.php?oldid=33805#File_format).
use crate::{Reader, Result};
use ow_types::Fix16;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SchemeWeaponSettings {
    pub ammo: i8,
    pub power: i8,
    pub delay: i8,
    pub crate_drop_probability: u8,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Scheme {
    pub version: u8,
    pub builtin: Option<i8>,
    pub options: [u8; 36],
    pub weapons: Vec<SchemeWeaponSettings>,
    pub extended: Vec<u8>,
}

impl Scheme {
    pub fn extended_options(&self) -> [u8; 110] {
        let mut bytes = extended_scheme_defaults();
        let length = self.extended.len().min(bytes.len());
        bytes[..length].copy_from_slice(&self.extended[..length]);
        bytes
    }

    pub fn gravity(&self) -> Fix16 {
        let bytes = self.extended_options();
        Fix16::from_raw(i32::from_le_bytes([
            bytes[8], bytes[9], bytes[10], bytes[11],
        ]))
    }
}

fn extended_scheme_defaults() -> [u8; 110] {
    let mut defaults = [0; 110];
    for (offset, value) in [
        (5, 100),
        (7, 15),
        (8, 0x70),
        (9, 0x3d),
        (12, 0xc2),
        (13, 0xf5),
        (16, 255),
        (17, 255),
        (20, 255),
        (21, 5),
        (23, 1),
        (24, 5),
        (38, 128),
        (39, 128),
        (40, 128),
        (41, 1),
        (45, 128),
        (47, 50),
        (48, 51),
        (49, 30),
        (50, 200),
        (54, 32),
        (58, 16),
        (62, 5),
        (66, 1),
        (68, 128),
        (69, 128),
        (70, 1),
        (71, 1),
        (72, 1),
        (75, 1),
        (93, 1),
        (101, 128),
        (104, 1),
        (106, 7),
        (109, 1),
    ] {
        defaults[offset] = value;
    }
    defaults
}

fn invalid_option(options: &[u8; 110]) -> Option<usize> {
    for &offset in &[
        18, 19, 23, 27, 28, 29, 30, 31, 32, 35, 37, 41, 42, 43, 44, 46, 70, 71, 72, 75, 84, 89, 96,
        97, 98, 99, 100, 102, 103, 107, 108,
    ] {
        if options[offset] > 1 {
            return Some(offset);
        }
    }
    for &offset in &[38, 39, 40, 45, 68, 69, 101] {
        if !matches!(options[offset], 0 | 1 | 128) {
            return Some(offset);
        }
    }
    for (offset, low, high) in [
        (25, 0, 3),
        (26, 0, 3),
        (33, 0, 2),
        (36, 0, 2),
        (49, 1, 255),
        (74, 0, 2),
        (90, 0, 3),
        (105, 0, 5),
        (106, 1, 7),
    ] {
        if !(low..=high).contains(&options[offset]) {
            return Some(offset);
        }
    }
    for (offset, low, high) in [(73, -1, 1), (104, -1, 2)] {
        if !(low..=high).contains(&(options[offset] as i8)) {
            return Some(offset);
        }
    }
    for (offset, low, high) in [
        (0, 0, 0),
        (8, 1, 0xc80000),
        (12, 0, 0x28ccc),
        (52, 0, i32::MAX),
        (56, 0, i32::MAX),
        (60, 0, i32::MAX),
        (64, 0x1000, 0x800000),
        (76, 0, 65536),
        (80, 0, 16384),
        (85, 0, 65536),
        (91, -0x40000000, 0x40000000),
    ] {
        let value = i32::from_le_bytes([
            options[offset],
            options[offset + 1],
            options[offset + 2],
            options[offset + 3],
        ]);
        if !(low..=high).contains(&value) {
            return Some(offset);
        }
    }
    if !matches!(options[34], 0 | 255) {
        return Some(34);
    }
    if options[50] == 0 && options[51] == 0 {
        return Some(50);
    }
    None
}

pub fn parse_scheme(bytes: &[u8]) -> Result<Scheme> {
    parse_scheme_with_options(bytes, true).map(|(scheme, _)| scheme)
}

pub fn parse_scheme_with_options(
    bytes: &[u8],
    apply_rubberworm_compatibility: bool,
) -> Result<(Scheme, bool)> {
    let mut scheme = decode_scheme_settings(&mut Reader::new(bytes), None, None, true)?;
    let imported = apply_rubberworm_compatibility && crate::rubberworm::import(&mut scheme);
    Ok((scheme, imported))
}

pub(crate) fn decode_scheme_settings(
    input: &mut Reader<'_>,
    builtin: Option<i8>,
    length: Option<usize>,
    standalone: bool,
) -> Result<Scheme> {
    let start = *input;
    let magic = input.take(4)?;
    start.check(magic == b"SCHM", "invalid scheme signature")?;
    let version = input.u8()?;
    let base_length = match version {
        1 => 216,
        2 | 3 => 292,
        _ => return Err(input.error("unknown scheme version")),
    };
    let extended_options_length = if version == 3 {
        let total = if standalone {
            input.rest.len() + 5
        } else {
            length.ok_or_else(|| input.error("extended scheme requires header format 20"))?
        };
        let minimum = base_length + 5 + usize::from(!standalone);
        input.check(
            (minimum..=407).contains(&total),
            "invalid extended scheme length",
        )?;
        total - base_length - 5
    } else {
        if let Some(total) = length {
            input.check(total == base_length + 5, "invalid scheme length")?;
        }
        0
    };
    let options = input.array()?;
    let encoded_weapon_data = input.take(base_length - 36)?;
    let weapons = encoded_weapon_data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|row| SchemeWeaponSettings {
            ammo: row[0] as i8,
            power: row[1] as i8,
            delay: row[2] as i8,
            crate_drop_probability: row[3],
        })
        .collect();
    let extended_options_offset = input.offset;
    let extended = input.take(extended_options_length)?.to_vec();
    if standalone {
        input.check(
            input.rest.is_empty() || (version == 1 && start.rest.len() == 297),
            "trailing scheme bytes",
        )?;
    }
    let scheme = Scheme {
        version,
        builtin,
        options,
        weapons,
        extended,
    };
    if version == 3
        && let Some(offset) = invalid_option(&scheme.extended_options())
    {
        return Err(crate::FormatError {
            offset: extended_options_offset + offset,
            reason: "invalid extended scheme option",
        });
    }
    Ok(scheme)
}
