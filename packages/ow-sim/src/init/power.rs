//! A weapon's power selects one of four curves. Out-of-range signed
//! indices can reach an adjacent curve in the game's packed tables.
use super::StartError;
const NORMAL_WEAPON_POWER: [u16; 5] = [80, 90, 100, 110, 120];
// Distinct packed rows can share values. Signed indices can cross row boundaries.
#[derive(Clone, Copy)]
enum PowerCurve {
    Base,
    Standard,
    Amplified,
    Progressive,
}
impl PowerCurve {
    const fn row(self) -> usize {
        match self {
            Self::Base => 0,
            Self::Standard => 1,
            Self::Amplified => 2,
            Self::Progressive => 3,
        }
    }

    fn factor_percent(self, logic: i32, signed_power: i8) -> Result<u16, StartError> {
        let row = self.row();
        let packed = logic != 29;
        let stride = if packed { 5 } else { 8 };
        let base = if packed { row } else { row.saturating_sub(1) };
        let Some(pos) = (stride * base).checked_add_signed(isize::from(signed_power)) else {
            return Ok(0);
        };
        let curve = pos / stride + usize::from(!packed);
        match CURVES.get(curve).and_then(|c| c.get(pos % stride)) {
            Some(&f) => Ok(f),
            None if matches!(logic, 29 | 34 | 41 | 42) => Err(StartError::InvalidStrength),
            None => Ok(0),
        }
    }
}

const CURVES: [[u16; 5]; 4] = [
    NORMAL_WEAPON_POWER,
    NORMAL_WEAPON_POWER,
    [50, 70, 100, 150, 200],
    [50, 70, 100, 130, 150],
];

pub(super) fn expand_weapon_parameters(s: &[u8; 402], logic: i32) -> Result<[u8; 408], StartError> {
    let mut p = [0u8; 408];
    let scheme_retreat_time_seconds = s[1];
    // Output offset, WSC row offset, firing mode, turn flag, retreat time,
    // power-scaled bytes. A zero coefficient leaves room for a fixed value.
    type PowerRow<'a> = (usize, usize, u8, u8, u8, &'a [u16]);
    let rows: &[PowerRow<'_>] = &[
        (0, 0x24, 1, 1, scheme_retreat_time_seconds, &[50, 100]),
        (8, 0x28, 1, 0, scheme_retreat_time_seconds, &[50, 100, 5]),
        (
            0x14,
            0x2c,
            1,
            1,
            scheme_retreat_time_seconds,
            &[15, 0, 0, 0, 0, 0, 20, 0, 40, 15],
        ),
        (
            0x22,
            0xa4,
            1,
            0,
            scheme_retreat_time_seconds,
            &[75, 100, 25],
        ),
        (
            0x2e,
            0x30,
            3,
            1,
            scheme_retreat_time_seconds,
            &[50, 100, 10],
        ),
        (
            0x38,
            0x34,
            3,
            1,
            scheme_retreat_time_seconds,
            &[20, 0, 0, 0, 0, 0, 0, 0, 30, 0, 45, 20],
        ),
        (
            0x48,
            0x40,
            1,
            0,
            scheme_retreat_time_seconds,
            &[75, 100, 50, 0, 0, 0, 0, 0, 45, 0, 25, 75],
        ),
        (0x6a, 0x48, 1, 1, scheme_retreat_time_seconds, &[25, 100, 5]),
        (
            0x73,
            0x44,
            1,
            1,
            scheme_retreat_time_seconds,
            &[5, 50, 5, 0, 10],
        ),
        (
            0x7c,
            0x4c,
            1,
            1,
            scheme_retreat_time_seconds,
            &[5, 100, 5, 0, 15],
        ),
        (
            0x85,
            0x50,
            1,
            0,
            scheme_retreat_time_seconds,
            &[5, 100, 20, 0, 25],
        ),
        (0x8e, 0x64, 1, 1, scheme_retreat_time_seconds, &[75, 30, 30]),
        (0x96, 0x68, 1, 0, scheme_retreat_time_seconds, &[75, 60, 30]),
        (
            0xa0,
            0x6c,
            1,
            0,
            scheme_retreat_time_seconds,
            &[100, 30, 30],
        ),
        (0xac, 0x70, 1, 0, scheme_retreat_time_seconds, &[30, 45]),
        (0xb3, 0x94, 1, 0, 5, &[75, 100, 50]),
        (0xbb, 0x60, 1, 0, 5, &[50, 100, 50]),
        (
            0xc3,
            0x98,
            1,
            0,
            scheme_retreat_time_seconds,
            &[75, 100, 50],
        ),
        (
            0xcb,
            0xb8,
            1,
            1,
            scheme_retreat_time_seconds,
            &[75, 100, 50],
        ),
        (
            0xd3,
            0x58,
            1,
            0,
            scheme_retreat_time_seconds,
            &[30, 115, 50],
        ),
        (
            0xe8,
            0x5c,
            1,
            0,
            scheme_retreat_time_seconds,
            &[15, 40, 0, 0, 60],
        ),
        (0xf4, 0x78, 3, 1, scheme_retreat_time_seconds, &[30, 15, 15]),
        (0xfe, 0x7c, 1, 1, 255, &[30, 60, 15]),
        (0x108, 0x80, 3, 0, scheme_retreat_time_seconds, &[]),
        (0x10c, 0x9c, 1, 0, scheme_retreat_time_seconds, &[125, 30]),
        (0x112, 0x84, 3, 1, 0, &[]),
        (0x119, 0x8c, 1, 0, 0, &[]),
        (0x11d, 0x88, 1, 0, 0, &[]),
        (0x122, 0x90, 1, 0, 255, &[]),
        (
            0x126,
            0xac,
            1,
            0,
            scheme_retreat_time_seconds,
            &[0, 125, 75],
        ),
        (
            0x12f,
            0x3c,
            2,
            1,
            scheme_retreat_time_seconds,
            &[15, 75, 0, 40, 80, 100],
        ),
        (
            0x139,
            0xa8,
            3,
            0,
            scheme_retreat_time_seconds,
            &[75, 100, 50],
        ),
        (
            0x140,
            0xb0,
            1,
            0,
            scheme_retreat_time_seconds,
            &[75, 100, 50],
        ),
        (0x16d, 0x38, 1, 0, scheme_retreat_time_seconds, &[30, 100]),
        (0x176, 0x54, 1, 1, scheme_retreat_time_seconds, &[]),
        (0x17b, 0x74, 1, 1, scheme_retreat_time_seconds, &[]),
        (0x180, 0xa0, 1, 1, 0, &[56]),
        (0x185, 0xb4, 1, 0, scheme_retreat_time_seconds, &[75, 100]),
        (0x18d, 0xbc, 1, 1, 0, &[30, 100]),
    ];
    for &(out, slot, mode, flag, wait, coefficients) in rows {
        p[out..out + 4].copy_from_slice(&[s[slot + 3].wrapping_mul(20), mode, flag, wait]);
        if !coefficients.is_empty() {
            let f = PowerCurve::Base.factor_percent(logic, s[slot + 1].cast_signed())?;
            for (dst, m) in p[out + 4..].iter_mut().zip(coefficients) {
                *dst = (f * m / 100).to_le_bytes()[0];
            }
        }
    }
    for (out, slot, curve, scale) in [
        (0x1c, 0x2d, PowerCurve::Standard, 5),
        (0x42, 0x35, PowerCurve::Standard, 5),
        (0x52, 0x41, PowerCurve::Standard, 5),
        (0xda, 0x59, PowerCurve::Standard, 5),
        (0xef, 0x5d, PowerCurve::Standard, 5),
        (0x175, 0x39, PowerCurve::Amplified, 5),
        (0x17a, 0x55, PowerCurve::Amplified, 15),
        (0x17f, 0x75, PowerCurve::Progressive, 50),
    ] {
        p[out] =
            (curve.factor_percent(logic, s[slot].cast_signed())? * scale / 100).to_le_bytes()[0];
    }
    for (offset, value) in [
        (0x10, 500u16),
        (0x12, 3500),
        (0x2a, 505),
        (0x2c, 4540),
        (0x9e, 700),
        (0xa8, 500),
        (0xfc, 5000),
        (0x106, 5000),
    ] {
        p[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }
    for (offset, value) in [
        (7, 100),
        (0x71, 1),
        (0x7a, 6),
        (0x83, 10),
        (0x8c, 20),
        (0x95, 100),
        (0xaa, 30),
        (0xba, 5),
        (0xc2, 4),
        (0xca, 20),
        (0xd2, 20),
        (0xf1, 125),
        (0xf2, 150),
        (0x121, 100),
        (0x12d, 3),
        (0x147, 5),
        (0x174, 10),
        (0x18c, 20),
        (0x194, 10),
        (0x195, 1),
    ] {
        p[offset] = value
    }
    if logic < -2 {
        let f = PowerCurve::Base.factor_percent(logic, s[0x35].cast_signed())?;
        p[0x3c] = (f * 30 / 100).to_le_bytes()[0];
        p[0x47] = p[0x3c];
        p[0x3d] = f.to_le_bytes()[0];
        p[0x3e] = (f / 10).to_le_bytes()[0];
    }
    if s[0x1e] != 0 {
        p[0x32..0x35].copy_from_slice(&[80, 150, 30]);
        p[0x3c..0x48].copy_from_slice(&[50, 150, 30, 0, 0, 0, 8, 0, 50, 0, 30, 50]);
    }
    if s[0x20] != 0 {
        p[0x4c..0x58].copy_from_slice(&[100, 200, 50, 0, 0, 0, 8, 0, 70, 0, 10, 100])
    }
    if s[0x1f] != 0 {
        p[0x6e..0x72].copy_from_slice(&[40, 150, 15, 2])
    }
    if s[0x21] != 0 {
        p[0x17a] = 50
    }
    let mut rope = match s[0x85] {
        0 => [0, 70, 2],
        1 => [1, 80, 2],
        2 => [1, 90, 1],
        3 => [3, 100, 1],
        _ => [255, 110, 1],
    };
    if s[0x136] != 0 {
        rope[2] = 0
    }
    p[0x116..0x119].copy_from_slice(&rope);
    p[0x12a] = PowerCurve::Base
        .factor_percent(logic, s[0xad].cast_signed().min(2))?
        .to_le_bytes()[0];
    for (n, chance) in [20, 10, 15, 5, 10, 15, 10].into_iter().enumerate() {
        p[0x148 + 4 * n] = chance;
        p[0x149 + 4 * n] = 1;
    }
    p[0x164] = if logic >= 77 && s[0xc1] >= 5 {
        s[0xc1] - 5
    } else {
        30
    };
    p[0x165..0x16d].copy_from_slice(&[15, 1, 0, 0, 5, 1, 0, 0]);
    Ok(p)
}
