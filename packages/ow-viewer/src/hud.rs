// SPDX-License-Identifier: 0BSD
use super::{WormInfo, chat::ChatUi};
use ow_sim::init::RoundTeamRoster;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ViewPreferences {
    pub hud_visible: bool,
    pub hud: HudPreferences,
    pub inventory: Option<bool>,
    pub inventory_pinned: bool,
    pub chat_visible: bool,
    pub chat_locked: bool,
    /// Row adjustments for unlocked and locked chat, respectively.
    pub chat_rows: [i32; 2],
    pub rate: (u32, u32),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HudPreferences {
    pub worm_info: WormInfo,
    pub worm_info_opaque: bool,
    pub team_status_autohide: bool,
    pub extra_info: bool,
}

impl Default for HudPreferences {
    fn default() -> Self {
        Self {
            worm_info: WormInfo::Full,
            worm_info_opaque: true,
            team_status_autohide: false,
            extra_info: true,
        }
    }
}

impl HudPreferences {
    pub(super) fn cycle_worm_info(&mut self) {
        self.worm_info = match self.worm_info {
            WormInfo::Full => WormInfo::HealthAndName,
            WormInfo::HealthAndName => WormInfo::Health,
            WormInfo::Health => WormInfo::Hidden,
            WormInfo::Hidden => WormInfo::Full,
        };
    }
}

#[derive(Default)]
pub(super) struct InventoryState {
    pub visible: Option<bool>,
    pub pinned: bool,
    pub pointer: Option<(i32, i32)>,
    pub stock_alliance: Option<u8>,
    pub stock_tabs: Vec<(u8, u8)>,
}

impl InventoryState {
    pub fn set_visible(&mut self, visible: Option<bool>) {
        if self.visible != visible {
            self.pointer = None;
        }
        if visible != Some(true) {
            self.stock_alliance = None;
        }
        self.visible = visible;
    }

    pub fn toggle_pin(&mut self) {
        self.pinned = !self.pinned;
        self.set_visible(Some(false));
    }
}

pub(super) struct ChatPanel {
    pub ui: ChatUi,
    pub visible: bool,
    pub locked: bool,
    pub rows: [i32; 2],
}

impl ChatPanel {
    pub fn new(teams: &RoundTeamRoster) -> Self {
        Self {
            ui: ChatUi::new(teams),
            visible: false,
            locked: false,
            rows: [0; 2],
        }
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        if !visible {
            self.locked = false;
            self.ui.cancel();
        }
    }

    pub fn lock(&mut self, locked: bool) {
        self.locked = locked;
        if locked {
            self.visible = true;
        }
    }

    pub fn adjustment(&self) -> i32 {
        self.rows[usize::from(self.locked)]
    }

    pub fn resize(&mut self, units: i32, delta: i32) {
        let max = ((units - 150) / 16).clamp(0, 24);
        let rows = &mut self.rows[usize::from(self.locked)];
        *rows = (*rows).min(max).saturating_add(delta).clamp(-6, max);
    }
}
