// SPDX-License-Identifier: 0BSD
use crate::PixelBounds;
use alloc::{sync::Arc, vec, vec::Vec};

/// Edits shared by the drop-point cache and renderers. Each tile records its
/// last revision so independent readers can skip updates without losing changes.
pub struct TerrainChanges {
    landscape_identity: Arc<()>,
    edit_revision: u64,
    tile_columns: usize,
    tile_revisions: Vec<u64>,
}

impl TerrainChanges {
    pub const SIDE: usize = 64;

    pub(super) fn new(width: u16, height: u16) -> Self {
        let tile_columns = usize::from(width).div_ceil(Self::SIDE);
        let rows = usize::from(height).div_ceil(Self::SIDE);
        Self {
            landscape_identity: Arc::default(),
            edit_revision: 0,
            tile_columns,
            tile_revisions: vec![0; tile_columns * rows],
        }
    }

    pub fn landscape_identity(&self) -> &Arc<()> {
        &self.landscape_identity
    }
    pub fn edit_revision(&self) -> u64 {
        self.edit_revision
    }
    pub fn tile_revisions(&self) -> &[u64] {
        &self.tile_revisions
    }

    // Call once per clipped edit, never inside the per-pixel loops.
    pub(super) fn mark(&mut self, bounds: PixelBounds) {
        let tile = |v: i32| usize::try_from(v).expect("clipped terrain coordinate") / Self::SIDE;
        let left = tile(bounds.x);
        let right = tile(bounds.x + bounds.width - 1);
        self.edit_revision += 1;
        for y in tile(bounds.y)..=tile(bounds.y + bounds.height - 1) {
            let start = y * self.tile_columns;
            self.tile_revisions[start + left..=start + right].fill(self.edit_revision);
        }
    }
}

impl Clone for TerrainChanges {
    fn clone(&self) -> Self {
        // A restored snapshot can reach the same revision via a different edit.
        // Give every branch its own identity without copying the edit history.
        Self {
            landscape_identity: Arc::default(),
            edit_revision: 0,
            tile_columns: self.tile_columns,
            tile_revisions: vec![0; self.tile_revisions.len()],
        }
    }
}
