// SPDX-License-Identifier: 0BSD
//! Each boundary is the first recorded second using a new option layout.
#[derive(Default)]
pub(super) struct BuildProfile {
    pub(super) layout_id: u8,
    pub(super) max_logic: i32,
    pub(super) legacy_emulation: bool,
}

impl BuildProfile {
    fn new(layout_id: u8, max_logic: i32, legacy_emulation: bool) -> Self {
        Self {
            layout_id,
            max_logic,
            legacy_emulation,
        }
    }
}

struct Series {
    first_layout_id: u8,
    max_logic: i32,
    activation_timestamps: &'static [u32],
}

pub(super) fn resolve_build_profile(build: i32, logic: i32, timestamp: u64) -> BuildProfile {
    let series = match build {
        29 => return BuildProfile::new(1, 76, false),
        57 => return BuildProfile::new(2, 82, false),
        148 => return BuildProfile::new(1 + u8::from(logic == 82), 151, true),
        150 => return BuildProfile::new(1 + u8::from(logic >= 82), 152, true),
        152 => Series {
            first_layout_id: 3,
            max_logic: 159,
            activation_timestamps: &[
                0x4cd5871a, 0x4cd67227, 0x4cdc1901, 0x4cdc4a6b, 0x4cdc5c87, 0x4cdc9407, 0x4cddb6a8,
                0x4ce0604a, 0x4ce1eb37,
            ],
        },
        165 => Series {
            first_layout_id: 12,
            max_logic: 167,
            activation_timestamps: &[
                0x4ce2d6ee, 0x4ce44835, 0x4d1e334c, 0x4d1e334d, 0x4d1fa4df, 0x4d23b85b, 0x4d641ec8,
                0x4dfc6cee, 0x4dfd1c6d, 0x4e04ef75, 0x4e29ccc0, 0x4f4ba48f, 0x5079b5c9,
            ],
        },
        354 => Series {
            first_layout_id: 25,
            max_logic: 251,
            activation_timestamps: &[
                0x50ed40b8, 0x50ed650d, 0x50eeaa61, 0x50eedf6b, 0x50f2f2ec, 0x50f3f043, 0x50f41866,
                0x50f48c78, 0x50f48e26,
            ],
        },
        446 | 447 => Series {
            first_layout_id: 33,
            max_logic: 300,
            activation_timestamps: &[0x51488ee1, 0x520d2139],
        },
        _ => return BuildProfile::default(),
    };
    let active_layout_count = series
        .activation_timestamps
        .partition_point(|&start| i64::from(start) <= timestamp.cast_signed());
    match active_layout_count.checked_sub(1) {
        None => BuildProfile::default(),
        Some(index) => BuildProfile::new(
            series.first_layout_id + u8::try_from(index).expect("short version series"),
            series.max_logic,
            false,
        ),
    }
}
