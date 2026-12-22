// SPDX-License-Identifier: 0BSD
use super::fixed_math::{distance, divide_fixed16, mul};
use super::generator::{LandscapeGenerator, Point, lcg};
use alloc::vec::Vec;

const ONE: i32 = 65536;

pub(crate) fn prepare(g: &mut LandscapeGenerator<'_>, seed: u32) {
    g.rng_state = seed;
    let signed = seed.cast_signed();
    let first = g.roll();
    let second = g.roll();
    g.outline_complexity = [
        (signed % 101) * ONE / 50 + ONE / 2,
        (signed / 101 % 101) * ONE / 50 + ONE / 2,
        i32::try_from(first & 65535).expect("16-bit roll") + ONE,
        i32::try_from((second >> 1) & 32767).expect("15-bit roll") + ONE,
    ];
}

pub fn classic_outline_anchors(cavern: bool, land_style: i32) -> &'static [(i32, i32)] {
    match (cavern, land_style & 3) {
        (false, 0) => &[(120, 695), (240, 261), (1680, 261), (1800, 695)],
        (false, 1) => &[
            (120, 695),
            (240, 261),
            (600, 261),
            (720, 696),
            (1200, 696),
            (1320, 261),
            (1680, 261),
            (1800, 695),
        ],
        (false, 2) => &[(120, 695), (240, 522), (1680, 522), (1800, 695)],
        (false, _) => &[(120, 695), (240, 174), (960, 739), (1680, 174), (1800, 695)],
        (true, 0) => &[(120, 43), (1800, 43), (1800, 565), (120, 565)],
        (true, 1) => &[
            (-120, 43),
            (2040, 43),
            (2040, 261),
            (-120, 261),
            (-120, 478),
            (2040, 478),
            (2040, 652),
            (-120, 652),
        ],
        (true, 2) => &[(120, 43), (1800, 43), (1440, 696), (360, 696)],
        (true, _) => &[(-120, 43), (2040, 43), (2040, 652), (-120, 652)],
    }
}

pub fn trace_outline_segment(
    g: &mut LandscapeGenerator<'_>,
    from: Point,
    to: Point,
    colour: Option<u8>,
) -> i32 {
    let (mut x0, mut y0, mut x1, mut y1) = (from.x >> 8, from.y >> 8, to.x >> 8, to.y >> 8);
    let steep = (y1 - y0).abs() > (x1 - x0).abs();
    if steep {
        core::mem::swap(&mut x0, &mut y0);
        core::mem::swap(&mut x1, &mut y1);
    }
    let first = (x0 + 127) >> 8;
    let last = (x1 + 127) >> 8;
    let count = (last - first).abs();
    if count == 0 {
        return 0;
    }
    let slope = (y1 - y0).wrapping_shl(8) / (x1 - x0);
    let start = (y0 << 8).wrapping_add(((first << 8) - x0 + 128).wrapping_mul(slope));
    let end = (y1 << 8).wrapping_add(((last << 8) - x1 + 128).wrapping_mul(slope));
    let delta = end.wrapping_sub(start) / count;
    let mut cross = start.wrapping_add(32768);
    let direction = (last - first).signum();
    let mut value = 0i32;
    for index in 0..count {
        let major = first + index * direction;
        let minor = cross >> 16;
        cross = cross.wrapping_add(delta);
        let coords = |minor| {
            if steep {
                (minor, major)
            } else {
                (major, minor)
            }
        };
        let (x, y) = coords(minor);
        if let Some(colour) = colour {
            g.art.set(x, y, colour);
        } else {
            value = value.wrapping_add(i32::from(g.art.get(x, y)));
            // A probe also tests the adjoining pixel when the line crosses a row.
            if minor != cross >> 16 {
                let (x, y) = coords(cross >> 16);
                value = value.wrapping_add(i32::from(g.art.get(x, y)));
            }
        }
    }
    value
}

// A LIFO traversal keeps the original left-to-right drawing order. The
// second half must see the pixels already written by the first half.
fn subdivide_outline_segment(
    g: &mut LandscapeGenerator<'_>,
    pending: &mut Vec<(Point, Point, u32)>,
    limit: usize,
) -> bool {
    while let Some((start, end, seed)) = pending.pop() {
        let dx = end.x.wrapping_sub(start.x);
        let dy = end.y.wrapping_sub(start.y);
        let length = distance(dx, dy);
        if length >> 16 < 64 {
            g.outline.push(start);
            if g.outline.len() > limit {
                return false;
            }
            continue;
        }
        trace_outline_segment(g, start, end, Some(0));
        let middle = Point {
            x: start.x.wrapping_add(end.x) / 2,
            y: start.y.wrapping_add(end.y) / 2,
        };
        let mut cut = middle;
        let (width, height) = (g.width(), g.height());
        let inside = |p: Point| {
            (16..width - 16).contains(&(p.x >> 16)) && (16..height - 16).contains(&(p.y >> 16))
        };
        if inside(middle) {
            let [minimum, maximum, scale_x, scale_y] = g.outline_complexity;
            let range = mul(
                maximum.wrapping_sub(minimum),
                (length / width).clamp(0, ONE),
            )
            .wrapping_add(minimum);
            let push = mul(
                i32::try_from(seed & 65535).unwrap_or_default() - 32768,
                mul(range, length),
            );
            cut.x = middle
                .x
                .wrapping_sub(mul(mul(divide_fixed16(dy, length), push), scale_x));
            cut.y = middle
                .y
                .wrapping_add(mul(mul(divide_fixed16(dx, length), push), scale_y));
            if !inside(cut)
                || trace_outline_segment(g, start, cut, None) != 0
                || trace_outline_segment(g, cut, end, None) != 0
            {
                cut = middle;
            }
        }
        trace_outline_segment(g, start, cut, Some(1));
        trace_outline_segment(g, cut, end, Some(1));
        let right_seed = seed.wrapping_mul(0x11c4ed).wrapping_add(0xb3a4875f);
        pending.push((cut, end, right_seed));
        pending.push((start, cut, lcg(seed)));
    }
    true
}

pub fn evaluate_spline_point(points: &[Point], t: i32) -> Point {
    let t2 = mul(t, t);
    let t3 = mul(t2, t);
    let weights = [
        3 * (t2 - t) - t3 + ONE,
        3 * (t3 - 2 * t2) + 4 * ONE,
        3 * (t2 - t3 + t) + ONE,
        t3,
    ];
    let coordinate = |component: fn(&Point) -> i32| {
        points
            .iter()
            .zip(weights)
            .fold(0i32, |sum, (point, weight)| {
                sum.wrapping_add(mul(component(point), weight))
            })
            / 6
    };
    Point {
        x: coordinate(|p| p.x),
        y: coordinate(|p| p.y),
    }
}

fn generate_controls(g: &mut LandscapeGenerator<'_>, land_style: i32, limit: usize) -> bool {
    let controls = classic_outline_anchors(g.cavern, land_style);
    let at = |i: usize| {
        let (x, y) = controls[i];
        Point {
            x: x << 16,
            y: y << 16,
        }
    };
    let start = usize::from(!g.cavern);
    g.outline.clear();
    if !g.cavern {
        g.outline.resize(3, at(0));
    }
    for i in start..controls.len() {
        trace_outline_segment(
            g,
            at((i + controls.len() - 1) % controls.len()),
            at(i),
            Some(1),
        );
    }
    let mut pending = Vec::new();
    for i in start..controls.len() {
        let seed = g.roll();
        pending.push((at((i + controls.len() - 1) % controls.len()), at(i), seed));
        if !subdivide_outline_segment(g, &mut pending, limit) {
            return false;
        }
    }
    if g.cavern {
        g.outline.extend_from_within(..4);
    } else {
        g.outline
            .resize(g.outline.len() + 4, at(controls.len() - 1));
    }
    g.outline.len() <= limit
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ColumnFill {
    All,
    EverySixteenth,
}

/// Build an outline honoring the generator's numeric input mode.
pub fn build(g: &mut LandscapeGenerator<'_>, land_style: i32, limit: usize) -> bool {
    let fill = if g.map_input_mode == 3 {
        ColumnFill::EverySixteenth
    } else {
        ColumnFill::All
    };
    build_with_fill(g, land_style, limit, fill)
}

pub(super) fn build_with_fill(
    g: &mut LandscapeGenerator<'_>,
    land_style: i32,
    limit: usize,
    fill: ColumnFill,
) -> bool {
    if !generate_controls(g, land_style, limit) {
        return false;
    }
    super::raster::rasterize(&mut g.art, &g.outline, g.cavern, fill);
    true
}
