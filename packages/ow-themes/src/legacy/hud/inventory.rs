// SPDX-License-Identifier: 0BSD
use ow_scene::Scene;
// Function key order is independent of the order of weapon IDs.
const WEAPON_ROWS: [&[i32]; 13] = [
    &[62, 63, 64, 65, 66],
    &[1, 2, 3, 4, 5],
    &[6, 7, 8, 9, 10],
    &[11, 12, 13, 14, 15],
    &[16, 17, 18, 19, 20],
    &[21, 22, 23, 24, 25, 26],
    &[27, 28, 29, 30, 31],
    &[32, 33, 34, 35, 36],
    &[37, 38, 39, 40, 41],
    &[42, 43, 44, 45, 46],
    &[47, 48, 49, 50, 51],
    &[52, 53, 54, 55, 56],
    &[57, 58, 59, 60, 61],
];

#[derive(Default)]
pub(super) struct Inventory {
    pub(super) key: Option<(i32, i32, u128)>,
    pub(super) rows: Vec<InventoryRow>,
    pub(super) cells: Vec<InventoryCell>,
    pub(super) delayed: u128,
    pub(super) tabs: bool,
    pub(super) columns: i32,
    pub(super) width: i32,
    pub(super) x: i32,
    pub(super) top: i32,
    pub(super) bottom: i32,
}

pub(super) struct InventoryRow {
    pub(super) key: usize,
    pub(super) y: i32,
    pub(super) cells: std::ops::Range<usize>,
}

pub(super) struct InventoryCell {
    pub(super) id: i32,
    pub(super) left: i32,
    pub(super) icon: Option<([i32; 4], [i32; 2])>,
}

pub(super) fn weapon_bit(id: i32) -> u128 {
    1u128.checked_shl(id as u32).unwrap_or(0)
}

impl Inventory {
    pub(super) fn refresh(
        &mut self,
        scene: &Scene<'_>,
        width: i32,
        height: i32,
        icon_size: impl Fn(usize) -> Option<(i32, i32)>,
    ) {
        self.delayed = scene
            .delayed_weapon_ids
            .iter()
            .fold(0, |bits, &id| bits | weapon_bit(id));
        let available = scene
            .inventory
            .iter()
            .fold(self.delayed, |bits, &(id, _)| bits | weapon_bit(id));
        let key = (width, height, available);
        let tabs = scene.tabs().len() > 1;
        if self.key == Some(key) && self.tabs == tabs {
            return;
        }
        self.tabs = tabs;
        self.key = Some(key);
        self.rows.clear();
        self.cells.clear();

        // Geometry depends only on the visible weapon IDs and logical HUD size.
        // Selection, ammunition and delay tint can change without rebuilding it.
        let has = |id: i32| available & weapon_bit(id) != 0;
        let counts = WEAPON_ROWS.map(|row| row.iter().filter(|&&id| has(id)).count());
        self.columns = if counts.iter().any(|&count| count > 5) {
            7
        } else {
            6
        };
        self.width = 29 * self.columns + 3;
        self.x = width - 11 - self.width;
        self.bottom = height - 23;
        self.top = self.bottom
            - if tabs { 43 } else { 22 }
            - 29 * counts.iter().filter(|&&count| count != 0).count() as i32;
        for (key, ids) in WEAPON_ROWS.into_iter().enumerate() {
            if counts[key] == 0 {
                continue;
            }
            let y = self.top + 1 + self.rows.len() as i32 * 29;
            let start = self.cells.len();
            for (col, &id) in ids.iter().filter(|&&id| has(id)).enumerate() {
                let left = self.x + 2 + (col as i32 + 1) * 29;
                let icon = icon_size(id as usize).map(|(w, h)| {
                    let ox = left + 14 - w / 2;
                    let oy = y + 15 - h / 2;
                    let sx = (left - ox).max(0);
                    let sy = (y + 1 - oy).max(0);
                    (
                        [
                            ox + sx,
                            oy + sy,
                            (left + 28 - ox).min(32) - sx,
                            (y + 29 - oy).min(32) - sy,
                        ],
                        [sx, sy],
                    )
                });
                self.cells.push(InventoryCell { id, left, icon });
            }
            self.rows.push(InventoryRow {
                key,
                y,
                cells: start..self.cells.len(),
            });
        }
    }
}

pub(super) fn team_rows(scene: &Scene, rows: &mut Vec<usize>) {
    rows.clear();
    rows.extend(
        scene
            .standing_rows
            .iter()
            .filter_map(|&(id, _)| scene.teams.iter().position(|t| t.id == id)),
    );
}
