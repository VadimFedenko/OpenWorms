// SPDX-License-Identifier: 0BSD
use super::{
    Picture,
    generator::Point,
    outline::{ColumnFill, evaluate_spline_point},
};
use alloc::{vec, vec::Vec};
const ONE: i32 = 1 << 16;

// RopeReplay's rasterizer collects spline crossings by column, then fills
// between pairs of crossing rows. Two crossings at the same row cancel.
fn spline_crossings(art: &Picture, controls: &[Point], cavern: bool) -> Vec<Vec<i32>> {
    let mut events = vec![Vec::new(); usize::from(art.width)];
    let mut initial = None;
    let mut last = None;
    for segment in controls[..controls.len() - 1].windows(4) {
        for t in (0..ONE).step_by(0x3333) {
            let point = evaluate_spline_point(segment, t);
            if let Some(previous) = last {
                add_crossings(&mut events, i32::from(art.height), previous, point);
            }
            initial.get_or_insert(point);
            last = Some(point);
        }
    }
    if cavern && let (Some(last), Some(initial)) = (last, initial) {
        add_crossings(&mut events, i32::from(art.height), last, initial);
    }
    events
}

fn add_crossings(events: &mut [Vec<i32>], height: i32, mut from: Point, mut to: Point) {
    if from.x > to.x {
        core::mem::swap(&mut from, &mut to);
    }
    let (x0, y0, x1, y1) = (from.x >> 8, from.y >> 8, to.x >> 8, to.y >> 8);
    let first = (x0 + 127) >> 8;
    let last = (x1 + 127) >> 8;
    if first >= last {
        return;
    }
    let slope = (y1 - y0).wrapping_shl(8) / (x1 - x0);
    let start = (y0 << 8)
        .wrapping_add(((first << 8) - x0 + 128).wrapping_mul(slope))
        .wrapping_add(32768);
    let end = (y1 << 8).wrapping_add(((last << 8) - x1 + 128).wrapping_mul(slope));
    let step = end.wrapping_sub(start) / (last - first);
    let width = i32::try_from(events.len()).expect("picture width");
    for x in first.max(0)..last.min(width) {
        let y = (start.wrapping_add((x - first).wrapping_mul(step)) >> 16).max(0);
        if y < height {
            events[usize::try_from(x).expect("map column")].push(y);
        }
    }
}

pub(super) fn rasterize(art: &mut Picture, controls: &[Point], cavern: bool, fill: ColumnFill) {
    let events = spline_crossings(art, controls, cavern);
    art.pixels.fill(0);
    let height = i32::from(art.height) / 8 * 8;
    for (x, mut crossings) in (0..i32::from(art.width)).zip(events) {
        if fill == ColumnFill::EverySixteenth && x % 16 != 0 {
            for y in crossings {
                art.set(x, y, art.get(x, y) ^ 1);
            }
            continue;
        }
        crossings.sort_unstable();
        let bottom = crossings.partition_point(|&row| row < height);
        for &y in &crossings[bottom..] {
            art.set(x, y, art.get(x, y) ^ 1);
        }
        crossings.truncate(bottom);
        if cavern {
            for y in 0..height {
                art.set(x, y, 1);
            }
        }
        if !crossings.len().is_multiple_of(2) {
            crossings.push(height);
        }
        for &[start, end] in crossings.as_chunks::<2>().0 {
            for y in start..end {
                art.set(x, y, u8::from(!cavern));
            }
        }
    }
}
