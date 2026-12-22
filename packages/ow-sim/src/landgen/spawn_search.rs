// SPDX-License-Identifier: 0BSD
use super::generator::LandscapeGenerator;
use super::picture_ops::{PixelPlacement, rasterize_filled_circle};
use super::placement::{below, reserve};
use super::{BuildError, Picture};
use alloc::vec::Vec;

type PlacementHolePosition = (i32, i32);

fn water_surface_y(g: &LandscapeGenerator<'_>) -> i32 {
    100i32.wrapping_sub(g.water).wrapping_mul(g.height()) / 100
}

fn find_spawn_y_in_column(
    g: &LandscapeGenerator<'_>,
    x: i32,
    top: i32,
    bottom: i32,
) -> Result<Option<i32>, BuildError> {
    let stride = i64::try_from(g.collision.stride()).unwrap_or_default();
    for y in (top..bottom).chain((21..=top).rev()) {
        let pos = (i64::from(y) + 60) * stride + i64::from((x + 20) >> 3);
        let byte = usize::try_from(pos)
            .ok()
            .and_then(|i| g.collision.bytes().get(i))
            .ok_or(BuildError::PlacementSearchOutsideCollisionMask)?;
        if byte & (1 << ((x + 20) & 7)) != 0
            && (y / 8..(y + 47) / 8).all(|row| {
                (x / 8..(x + 47) / 8).all(|col| g.placement_grid_cells.get(col, row) == 0)
            })
        {
            return Ok(Some(y));
        }
    }
    Ok(None)
}

fn surface(
    g: &LandscapeGenerator<'_>,
    x: &mut i32,
) -> Result<Option<PlacementHolePosition>, BuildError> {
    if g.width() == 80 {
        return Err(BuildError::PlacementSearchOutsideCollisionMask);
    }
    let line = water_surface_y(g);
    let top = (line / 2).min(g.height() - 1);
    let bottom = (line - 60).min(g.height() - 1);
    let step = g.width() / 70;
    for _ in 0..500 {
        *x = (*x + step - 20) % (g.width() - 80) + 20;
        if let Some(y) = find_spawn_y_in_column(g, *x, top, bottom)? {
            return Ok(Some((*x, y)));
        }
    }
    Ok(None)
}

fn cut_spawn_site(
    g: &mut LandscapeGenerator<'_>,
    void_mask: &Picture,
    rim_recolor_mask: &Picture,
    x: i32,
    y: i32,
    colour: u8,
) {
    for row in 0..111 {
        for col in 0..111 {
            let (px, py) = (x + col - 55, y + row - 55);
            if void_mask.get(col, row) != 0 {
                if g.collision.get(px, py) {
                    g.art.set(px, py, 0);
                }
                g.collision.set(px, py, false);
                g.display.set(px, py, false);
            } else if rim_recolor_mask.get(col, row) != 0 && g.collision.get(px, py) {
                g.art.set(px, py, colour);
            }
        }
    }
}

fn place_fallback_girders(
    g: &mut LandscapeGenerator<'_>,
    points: &mut Vec<PlacementHolePosition>,
    placement_hole_quota: usize,
    rim_colour_source: Option<&Picture>,
    spawn_platform: Option<&Picture>,
) -> Result<(), BuildError> {
    let w = g.width() - 130;
    let h = water_surface_y(g) - 130;
    if w <= 0 || h <= 0 {
        return Ok(());
    }
    let mut void_mask = Picture::new(111, 111);
    let mut rim_recolor_mask = Picture::new(111, 111);
    rasterize_filled_circle(&mut void_mask, 1, 55, 55, 50);
    rasterize_filled_circle(&mut rim_recolor_mask, 1, 55, 55, 55);
    while points.len() < placement_hole_quota {
        let Some((x, y)) = (0..32768).find_map(|_| {
            let x = below(g, w) + 65;
            let y = below(g, h) + 65;
            points
                .iter()
                .all(|&(px, py)| {
                    let dx = x.wrapping_sub(px);
                    let dy = y.wrapping_sub(py);
                    dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy)) >= 0x4204
                })
                .then_some((x, y))
        }) else {
            break;
        };
        let rim_colour_source =
            rim_colour_source.ok_or(BuildError::TerrainThemeReadFailure("grass.img"))?;
        cut_spawn_site(
            g,
            &void_mask,
            &rim_recolor_mask,
            x,
            y,
            rim_colour_source.get(128, 0),
        );
        let spawn_platform =
            spawn_platform.ok_or(BuildError::TerrainThemeReadFailure("bridge.img"))?;
        let left = x - i32::from(spawn_platform.width) / 2;
        let upper = y - i32::from(spawn_platform.height) / 2 + 24;
        g.collision.stamp(left, upper, spawn_platform);
        g.art
            .stamp_nonzero(spawn_platform, [left, upper], PixelPlacement::Overlay);
        points.push((x, y));
    }
    Ok(())
}

pub fn place(
    g: &mut LandscapeGenerator<'_>,
    placement_hole_quota: u16,
    limit: u16,
    grass: Option<&Picture>,
    girder: Option<&Picture>,
) -> Result<Vec<PlacementHolePosition>, BuildError> {
    let mut x = i32::try_from(g.roll() >> 16).unwrap_or_default();
    let mut points = Vec::new();
    while points.len() < usize::from(limit) {
        let Some((sx, sy)) = surface(g, &mut x)? else {
            break;
        };
        let (left, top) = ((sx - 30) / 8, (sy - 30) / 8);
        reserve(g, left, top, (sx + 77) / 8 - left, (sy + 77) / 8 - top);
        points.push((sx + 20, sy + 20));
    }
    // A zero quota never needs a rim colour or fallback platform.
    if points.len() < usize::from(limit) && points.len() < usize::from(placement_hole_quota) {
        place_fallback_girders(
            g,
            &mut points,
            usize::from(placement_hole_quota),
            grass,
            girder,
        )?;
    }
    for _ in 0..points.len() {
        for i in 1..points.len() {
            if points[i - 1].0 >= points[i].0 {
                points.swap(i - 1, i);
            }
        }
    }
    Ok(points)
}
