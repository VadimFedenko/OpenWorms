// SPDX-License-Identifier: 0BSD
use super::fixed_math::divide_fixed16;
use super::generator::LandscapeGenerator;
use super::picture_ops::blit;
use super::{Anchor, TerrainDecoration};
use alloc::vec::Vec;

use super::placement::{below, reserve};

pub fn decoration_fits_terrain(
    g: &LandscapeGenerator<'_>,
    object: &TerrainDecoration,
    x: i32,
    y: i32,
) -> bool {
    (0..i32::from(object.fit.height)).all(|row| {
        (0..i32::from(object.fit.width)).all(|col| {
            let cell = g.placement_grid_cells.get(x + col, y + row);
            if cell == 3 || cell & 128 != 0 {
                return false;
            }
            match object.fit.get(col, row) {
                b'0' => cell == 0,
                b'2' => cell == 2,
                _ => true,
            }
        })
    })
}

pub fn composite_map_decoration(
    g: &mut LandscapeGenerator<'_>,
    object: &TerrainDecoration,
    x: i32,
    y: i32,
) {
    blit(&mut g.art, x * 8, y * 8, &object.art, object.behind);
    if object.stamp_collision {
        g.collision.stamp(x * 8, y * 8, &object.art);
    }
    if object.stamp_display {
        g.display.stamp(x * 8, y * 8, &object.art);
    }
    let (w, h) = (i32::from(object.fit.width), i32::from(object.fit.height));
    if object.reserve {
        reserve(g, x, y, w, h);
    } else {
        g.classify_occupancy(x, y, x + w, y + h);
    }
    for row in 0..h {
        for col in 0..w {
            if object.collision_coverage.get(col, row) == b'1' {
                g.placement_grid_cells.set(
                    x + col,
                    y + row,
                    g.placement_grid_cells.get(x + col, y + row) | 128,
                );
            }
        }
    }
}

fn slide_placement_position(
    g: &mut LandscapeGenerator<'_>,
    object: &TerrainDecoration,
    mut x: i32,
    mut y: i32,
    delta: (i32, i32),
) -> bool {
    while x >= 0
        && y >= 0
        && x + i32::from(object.fit.width) <= g.width() / 8
        && y + i32::from(object.fit.height) <= g.height() / 8
    {
        if decoration_fits_terrain(g, object, x, y) {
            composite_map_decoration(g, object, x, y);
            return true;
        }
        x += delta.0;
        y += delta.1;
    }
    false
}

pub fn objects(g: &mut LandscapeGenerator<'_>, count: i32) -> bool {
    let objects = &g.theme.objects;
    if count <= 0 || objects.is_empty() {
        return true;
    }
    if objects.iter().any(|o| {
        i32::from(o.fit.width) == g.width() / 8 || i32::from(o.fit.height) == g.height() / 8
    }) {
        return false;
    }
    let Some(total) = objects
        .iter()
        .try_fold(0i32, |sum, obj| {
            sum.checked_add(obj.weight).filter(|_| obj.weight >= 0)
        })
        .filter(|&n| n > 0)
    else {
        return false;
    };
    let mut cumulative = 0;
    let weights: Vec<_> = objects
        .iter()
        .map(|object| {
            cumulative += object.weight;
            divide_fixed16(cumulative, total)
        })
        .collect();
    for _ in 0..count {
        let key = below(g, 65536);
        let object = &objects[weights.partition_point(|&end| end <= key)];
        let delta = match object.anchor {
            Anchor::Left => (-1, 0),
            Anchor::Right => (1, 0),
            Anchor::Up => (0, -1),
            Anchor::Down => (0, 1),
        };
        let w = g.width() / 8 - i32::from(object.fit.width);
        let h = g.height() / 8 - i32::from(object.fit.height);
        if w == 0 || h == 0 {
            return false;
        }
        for _ in 0..16 {
            let x = below(g, w);
            let y = below(g, h);
            if slide_placement_position(g, object, x, y, delta)
                || slide_placement_position(g, object, x, y, (-delta.0, -delta.1))
            {
                break;
            }
        }
    }
    true
}
