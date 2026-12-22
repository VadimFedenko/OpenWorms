// SPDX-License-Identifier: 0BSD
//! A small, bounded cubic outline for a mask-based graphics recipe.
use crate::{
    Viewport,
    raster::{Color, SpriteCanvas},
};
use ow_scene::VisualObject;
use serde::Deserialize;

const MAX_CURVES: usize = 6;
const MAX_STEPS: usize = 16;
const UNITS: i64 = 256;
const MAX_OFFSET: i32 = 48;
type Point = [i64; 2];

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WormPath {
    rest: Vec<[i32; 2]>,
    landing: Option<Vec<[i32; 2]>>,
}

impl WormPath {
    pub(crate) fn validate(&self) -> Result<(), &'static str> {
        let closed = |points: &[[i32; 2]]| {
            (4..=1 + MAX_CURVES * 3).contains(&points.len())
                && (points.len() - 1).is_multiple_of(3)
                && points.first() == points.last()
                && points
                    .iter()
                    .flatten()
                    .all(|n| (-MAX_OFFSET..=MAX_OFFSET).contains(n))
        };
        if !closed(&self.rest) {
            return Err(
                "worm_path.rest must be a closed path of 1–6 cubic curves within ±48 pixels",
            );
        }
        if self
            .landing
            .as_ref()
            .is_some_and(|points| points.len() != self.rest.len() || !closed(points))
        {
            return Err(
                "worm_path.landing must be closed and have the same valid point count as rest",
            );
        }
        Ok(())
    }

    pub(crate) fn draw(
        &self,
        canvas: &mut SpriteCanvas<'_>,
        view: Viewport,
        object: &VisualObject<'_>,
        anchor: (i32, i32),
        color: Color,
    ) {
        let landing = self.landing.as_ref().zip(object.landing_progress_q16());
        let zoom = i64::from(view.zoom_256.max(1));
        let facing = if object.looking_left { -1 } else { 1 };
        let project = |index: usize| {
            let at = self.rest[index];
            let scale = |axis| {
                let upright = i64::from(at[axis]);
                if let Some((points, phase)) = landing {
                    let squashed = i64::from(points[index][axis]);
                    return (squashed * (65536 - i64::from(phase)) + upright * i64::from(phase))
                        * zoom
                        / 65536;
                }
                upright * zoom
            };
            [
                i64::from(anchor.0) * UNITS + facing * scale(0),
                i64::from(anchor.1) * UNITS + scale(1),
            ]
        };
        let steps = if zoom > 512 { MAX_STEPS } else { MAX_STEPS / 2 };
        let mut polygon = [[0; 2]; MAX_CURVES * MAX_STEPS + 1];
        polygon[0] = project(0);
        let mut count = 1;
        for start in (0..self.rest.len() - 1).step_by(3) {
            let control = [
                project(start),
                project(start + 1),
                project(start + 2),
                project(start + 3),
            ];
            for step in 1..=steps {
                polygon[count] = cubic(control, step as i64, steps as i64);
                count += 1;
            }
        }
        fill(canvas, &polygon[..count], color);
    }
}

pub(crate) fn cubic(points: [Point; 4], step: i64, steps: i64) -> Point {
    let a = steps - step;
    let weights = [a.pow(3), 3 * a * a * step, 3 * a * step * step, step.pow(3)];
    std::array::from_fn(|axis| {
        points
            .iter()
            .zip(weights)
            .map(|(p, w)| p[axis] * w)
            .sum::<i64>()
            / steps.pow(3)
    })
}

pub(crate) fn fill(canvas: &mut SpriteCanvas<'_>, points: &[Point], color: Color) {
    let first_pixel = |edge: i64| (edge + UNITS / 2 - 1).div_euclid(UNITS);
    let bounds = |axis: usize| {
        let mut values = points.iter().map(|point| point[axis]);
        let first = values.next().expect("a closed path is not empty");
        values.fold((first, first), |(min, max), value| {
            (min.min(value), max.max(value))
        })
    };
    let (left, right) = bounds(0);
    if first_pixel(right) <= 0 || first_pixel(left) >= i64::from(canvas.width) {
        return;
    }
    let (top, bottom) = bounds(1);
    let mut crossings = [0; MAX_CURVES * MAX_STEPS];
    for y in first_pixel(top).max(0)..first_pixel(bottom).min(i64::from(canvas.height)) {
        let sample = y * UNITS + UNITS / 2;
        let mut count = 0;
        for pair in points.windows(2) {
            let [mut start, mut end] = [pair[0], pair[1]];
            if start[1] > end[1] {
                std::mem::swap(&mut start, &mut end);
            }
            if (start[1]..end[1]).contains(&sample) {
                crossings[count] =
                    start[0] + (end[0] - start[0]) * (sample - start[1]) / (end[1] - start[1]);
                count += 1;
            }
        }
        let row = &mut crossings[..count];
        row.sort_unstable();
        for pair in row.as_chunks::<2>().0 {
            let left = first_pixel(pair[0]).max(0);
            let right = first_pixel(pair[1]).min(i64::from(canvas.width));
            if right > left {
                canvas.span(left as i32, y as i32, (right - left) as i32, color);
            }
        }
    }
}
