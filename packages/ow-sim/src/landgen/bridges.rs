// SPDX-License-Identifier: 0BSD
use super::{
    generator::LandscapeGenerator,
    picture_ops::PixelPlacement,
    placement::{below, reserve},
};

fn bridge_length(g: &LandscapeGenerator<'_>, x: i32, y: i32) -> Option<i32> {
    let ledge = |col| (3..=5).all(|d| g.placement_grid_cells.get(col, y + d) == 2);
    if !ledge(x) {
        return None;
    }
    for pieces in 1.. {
        let start = x + pieces * 8;
        if !(start..start + 8)
            .all(|col| (-3..=3).all(|d| g.placement_grid_cells.get(col, y + d) == 0))
        {
            return None;
        }
        if ledge(start + 15) {
            let length = pieces * 8;
            return (pieces >= 4
                && (0..length).all(|i| {
                    (0..i.min(length - i))
                        .all(|d| g.placement_grid_cells.get(x + 8 + i, y + d) == 0)
                }))
            .then_some(pieces);
        }
        if start >= g.width() / 8 {
            return None;
        }
    }
    None
}

pub fn place_map_bridges(g: &mut LandscapeGenerator<'_>, count: i32) -> bool {
    g.classify_occupancy(0, 0, g.width() / 8, g.height() / 8);
    if count <= 0 {
        return true;
    }
    let (Some(left), Some(mid), Some(right)) = (
        &g.theme.left_bridge_sprite,
        &g.theme.bridge,
        &g.theme.right_bridge_sprite,
    ) else {
        return false;
    };
    for _ in 0..count {
        for _ in 0..16 {
            let x = below(g, (g.width() - 192) / 8);
            let y = below(g, (g.height() - 64) / 8);
            let result = (0..=x)
                .rev()
                .chain(x..g.width() / 8)
                .find_map(|col| bridge_length(g, col, y).map(|pieces| (col, pieces)));
            if let Some((col, pieces)) = result {
                let segments = core::iter::once(left)
                    .chain((0..pieces).map(|_| mid))
                    .chain(core::iter::once(right));
                for (i, picture) in (0..).zip(segments) {
                    let px = col * 8 + i * 64;
                    g.art
                        .stamp_nonzero(picture, [px, y * 8], PixelPlacement::OnlyEmpty);
                    g.collision.stamp(px, y * 8, picture);
                }
                reserve(g, col, y, pieces * 8 + 16, 6);
                break;
            }
        }
    }
    true
}
