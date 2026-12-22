// SPDX-License-Identifier: 0BSD
use crate::Viewport;
use ow_scene::{Scene, TerrainChanges};
use std::{ops::Range, sync::Arc};

const SIDE: usize = TerrainChanges::SIDE;
type PaintSource<'a> = (&'a Arc<()>, &'a dyn Fn(i32, i32, &mut [u8]));

pub(crate) enum TerrainPlane {
    CollisionBits,
    PaletteIndices,
}

#[derive(Default)]
pub(super) struct Terrain {
    landscape_identity: Arc<()>,
    paint_source: Option<Arc<()>>,
    layout: [usize; 5],
    upload_generation: Arc<()>,
    revision: u64,
    base_revision: u64,
    data: Vec<u8>,
    dirty: Vec<Range<usize>>,
}

impl super::Canvas {
    /// Buffer generation, base revision, current revision and dirty byte ranges.
    /// A renderer that missed the base revision must refresh the whole buffer.
    pub fn terrain_updates(&self) -> (&Arc<()>, u64, u64, &[Range<usize>]) {
        let t = &self.terrain;
        (&t.upload_generation, t.base_revision, t.revision, &t.dirty)
    }

    pub fn terrain(&self) -> &[u8] {
        &self.terrain.data
    }

    pub(crate) fn cache_terrain(
        &mut self,
        scene: &Scene<'_>,
        view: Viewport,
        plane: TerrainPlane,
        paint: Option<PaintSource<'_>>,
    ) {
        let ((src, stride), row_bytes) = match plane {
            TerrainPlane::CollisionBits => (scene.landscape_bits(), SIDE / 8),
            TerrainPlane::PaletteIndices => (scene.landscape_art(), SIDE),
        };
        let tile_bytes = SIDE * row_bytes;
        let width = scene.width as usize;
        let height = scene.height as usize;
        let columns = width.div_ceil(SIDE);
        let rows = height.div_ceil(SIDE);
        let changes = scene.terrain_changes;
        // Very large maps may exceed the device's storage binding limit.
        // Keep the crop aligned to groups of tiles as the camera moves.
        let [left, top, right, bottom] =
            if changes.tile_revisions().len() * tile_bytes > 64 * 1024 * 1024 {
                let (x0, y0) = view.world(0, 0);
                let (x1, y1) = view.world(view.width as i32 - 1, view.height as i32 - 1);
                let start = |v: i32, limit: usize| (v.max(0) as usize / SIDE / 4 * 4).min(limit);
                let end = |v: i32, limit: usize| {
                    (v.max(0) as usize / SIDE + 1)
                        .next_multiple_of(4)
                        .min(limit)
                };
                [
                    start(x0, columns),
                    start(y0, rows),
                    end(x1, columns),
                    end(y1, rows),
                ]
            } else {
                [0, 0, columns, rows]
            };
        let tile_columns = right - left;
        self.land_info = [
            tile_columns as i32,
            (top * tile_columns + left) as i32,
            scene.width,
            scene.height.min(scene.water_surface_y_px),
        ];

        let t = &mut self.terrain;
        let layout = [left, top, right, bottom, row_bytes];
        let current_paint = paint.map(|(source, _)| source);
        let same_paint = match (t.paint_source.as_ref(), current_paint) {
            (None, None) => true,
            (Some(before), Some(after)) => Arc::ptr_eq(before, after),
            _ => false,
        };
        let reset = t.layout != layout
            || !Arc::ptr_eq(&t.landscape_identity, changes.landscape_identity())
            || !same_paint;
        if reset {
            t.landscape_identity = changes.landscape_identity().clone();
            t.paint_source = current_paint.cloned();
            t.upload_generation = Arc::default();
            t.layout = layout;
            t.data.resize(tile_columns * (bottom - top) * tile_bytes, 0);
        } else if t.revision == changes.edit_revision() {
            return;
        }

        // Tile-major storage turns 64 small row writes into one GPU upload.
        t.base_revision = t.revision;
        t.revision = changes.edit_revision();
        t.dirty.clear();
        for ty in top..bottom {
            for tx in left..right {
                if !reset && changes.tile_revisions()[ty * columns + tx] <= t.base_revision {
                    continue;
                }
                let start = ((ty - top) * tile_columns + tx - left) * tile_bytes;
                let end = start + tile_bytes;
                let x = tx * row_bytes;
                let y = ty * SIDE;
                let dest = &mut t.data[start..end];
                if let Some((_, paint_row)) = paint {
                    dest.fill(0);
                    for (dy, row) in dest
                        .chunks_exact_mut(row_bytes)
                        .take(height - y)
                        .enumerate()
                    {
                        let count = row.len().min(width - x);
                        paint_row(x as i32, (y + dy) as i32, &mut row[..count]);
                    }
                } else {
                    let count = row_bytes.min(stride - x);
                    let source = &src[y * stride..(y + SIDE).min(height) * stride];
                    for (dst, row) in dest
                        .chunks_exact_mut(row_bytes)
                        .zip(source.chunks_exact(stride))
                    {
                        dst[..count].copy_from_slice(&row[x..x + count]);
                    }
                }
                if let Some(last) = t.dirty.last_mut()
                    && last.end == start
                {
                    last.end = end;
                } else {
                    t.dirty.push(start..end);
                }
            }
        }
    }
}
