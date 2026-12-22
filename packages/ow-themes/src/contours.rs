// SPDX-License-Identifier: 0BSD
//! Validated, renderer-only contours for one accepted frame.
use crate::{
    Viewport,
    raster::{Color, SpriteCanvas},
    worm_path::{cubic, fill},
};
use ow_scene::{Scene, VisualObject, VisualObjectKind};
use std::cell::RefCell;

const WORDS: usize = 26;
const MAX_BODIES: usize = 64;
type Contour = [i32; WORDS];
thread_local! {
    static FRAME: RefCell<Option<FrameContours>> = const { RefCell::new(None) };
}

fn visible<'s, 'w>(s: &'s Scene<'w>, v: Viewport) -> impl Iterator<Item = &'s VisualObject<'w>> {
    s.objects
        .iter()
        .filter(move |o| {
            if o.kind != VisualObjectKind::Worm {
                return false;
            }
            let (x, y) = v.screen(o.position.0, o.position.1);
            let (x, y) = (i64::from(x), i64::from(y));
            let margin = 72 * i64::from(v.zoom_256.max(1)) / 256;
            x + margin >= 0
                && x - margin < v.width as i64
                && y + margin >= 0
                && y - margin < v.height as i64
        })
        .take(MAX_BODIES)
}
pub fn poses(s: &Scene<'_>, v: Viewport) -> Vec<i32> {
    visible(s, v)
        .flat_map(|o| {
            let phase = o.landing_progress_q16();
            [
                i32::from(phase.is_some()),
                phase.unwrap_or(0),
                i32::from(o.looking_left),
            ]
        })
        .collect()
}
pub struct FrameContours(Vec<(usize, Contour)>);

impl FrameContours {
    pub fn prepare(s: &Scene<'_>, v: Viewport, words: &[i32]) -> Result<Self, &'static str> {
        let (lines, remainder) = words.as_chunks::<WORDS>();
        if !remainder.is_empty() || lines.len() != visible(s, v).count() {
            return Err("Invalid frame shape count");
        }
        if lines
            .iter()
            .any(|line| line[..2] != line[24..] || line.iter().any(|a| !(-72..=72).contains(a)))
        {
            return Err("Invalid contour");
        }
        let frame = visible(s, v)
            .zip(lines)
            .map(|(o, points)| (o.id.slot_index(), *points))
            .collect();
        Ok(Self(frame))
    }

    /// The replacement exists only within an individual draw call.
    pub fn render<T>(self, draw: impl FnOnce() -> T) -> T {
        struct Reset(Option<FrameContours>);
        impl Drop for Reset {
            fn drop(&mut self) {
                FRAME.set(self.0.take());
            }
        }
        let _scope = Reset(FRAME.replace(Some(self)));
        draw()
    }
}
pub(crate) fn draw(
    c: &mut SpriteCanvas<'_>,
    v: Viewport,
    o: &VisualObject<'_>,
    at: (i32, i32),
    ink: Color,
) -> bool {
    if o.kind != VisualObjectKind::Worm {
        return false;
    }
    FRAME.with_borrow(|frame| {
        let Some((_, points)) = frame
            .as_ref()
            .and_then(|f| f.0.iter().find(|(slot, _)| *slot == o.id.slot_index()))
        else {
            return false;
        };
        let zoom = i64::from(v.zoom_256.max(1));
        let project = |i: usize| {
            [
                i64::from(at.0) * 256 + i64::from(points[i * 2]) * zoom,
                i64::from(at.1) * 256 + i64::from(points[i * 2 + 1]) * zoom,
            ]
        };
        let steps = if zoom > 512 { 16 } else { 8 };
        let mut path = [[0; 2]; 65];
        path[0] = project(0);
        let mut n = 1;
        for start in [0, 3, 6, 9] {
            let curve = std::array::from_fn(|p| project(start + p));
            for step in 1..=steps {
                path[n] = cubic(curve, step, steps);
                n += 1;
            }
        }
        fill(c, &path[..n], ink);
        true
    })
}
