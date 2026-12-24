// SPDX-License-Identifier: 0BSD
//! The openworms.view.v1 storage layout belongs to the web client.
//! Keep the original prefix readable when appending optional fields.
use ow_scene::WormInfo;
use ow_viewer::{HudPreferences, ViewPreferences};

pub(super) fn encode(p: ViewPreferences) -> Vec<i32> {
    let (n, d) = p.rate;
    vec![
        p.hud_visible.into(),
        match p.hud.worm_info {
            WormInfo::Full => 0,
            WormInfo::HealthAndName => 1,
            WormInfo::Health => 2,
            WormInfo::Hidden => 3,
        },
        p.hud.worm_info_opaque.into(),
        p.hud.team_status_autohide.into(),
        p.hud.extra_info.into(),
        p.inventory.map_or(-1, i32::from),
        p.inventory_pinned.into(),
        p.chat_visible.into(),
        p.chat_locked.into(),
        p.chat_rows[0],
        p.chat_rows[1],
        n as i32,
        d as i32,
    ]
}

pub(super) fn decode(values: &[i32]) -> Option<ViewPreferences> {
    let &[
        visible,
        mode,
        opaque,
        autohide,
        extra,
        inventory,
        pinned,
        chat,
        locked,
        rows,
        locked_rows,
        n,
        d,
        ..,
    ] = values
    else {
        return None;
    };
    Some(ViewPreferences {
        hud_visible: visible == 1,
        hud: HudPreferences {
            worm_info: match mode {
                0 => WormInfo::Full,
                1 => WormInfo::HealthAndName,
                2 => WormInfo::Health,
                3 => WormInfo::Hidden,
                _ => return None,
            },
            worm_info_opaque: opaque == 1,
            team_status_autohide: autohide == 1,
            extra_info: extra == 1,
        },
        inventory: match inventory {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        },
        inventory_pinned: pinned == 1,
        chat_visible: chat == 1,
        chat_locked: locked == 1,
        chat_rows: [rows, locked_rows],
        rate: (n as u32, d as u32),
    })
}

#[test]
fn legacy_preferences_round_trip() {
    let mut values = vec![1, 2, 0, 1, 0, -1, 1, 1, 0, -3, 5, 1, 2];
    let prefs = decode(&values).unwrap();
    assert_eq!(prefs.hud.worm_info, WormInfo::Health);
    assert_eq!(prefs.inventory, None);
    assert_eq!(prefs.chat_rows, [-3, 5]);
    assert_eq!(prefs.rate, (1, 2));
    assert_eq!(encode(prefs), values);
    assert!(decode(&values[..12]).is_none());
    values.push(42);
    assert_eq!(decode(&values), Some(prefs));
    values[1] = -1;
    assert!(decode(&values).is_none());
}
