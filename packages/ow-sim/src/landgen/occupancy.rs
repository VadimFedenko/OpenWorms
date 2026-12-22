// SPDX-License-Identifier: 0BSD
//! Placement uses 8x8 cells. A mixed cell can stop as soon as both types occur.
use super::generator::LandscapeGenerator;

impl LandscapeGenerator<'_> {
    pub fn classify_occupancy(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        for y in y0..y1 {
            for x in x0..x1 {
                let value = self.cell_occupancy(x * 8, y * 8);
                self.placement_grid_cells.set(x, y, value);
            }
        }
    }

    fn cell_occupancy(&self, left: i32, top: i32) -> u8 {
        let solid = self.art.get(left, top) != 0;
        for y in top..top + 8 {
            for x in left..left + 8 {
                if (self.art.get(x, y) != 0) != solid {
                    return 1;
                }
            }
        }
        if solid { 2 } else { 0 }
    }

    pub fn masks(&mut self) {
        self.build_collision_mask();
        self.display.clone_from(&self.collision);
    }

    pub(super) fn build_collision_mask(&mut self) {
        for y in 0..self.height() {
            for x in 0..self.width() / 8 * 8 {
                self.collision.set(x, y, self.art.get(x, y) != 0);
            }
        }
    }
}
