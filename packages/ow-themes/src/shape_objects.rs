// SPDX-License-Identifier: 0BSD

use crate::Viewport;
use crate::raster::{Color, SpriteCanvas};
use ow_scene::{AimView, Hitbox, PlacementView, RopeView};

const WHITE: Color = 0xffffff;

pub(crate) fn rope(canvas: &mut SpriteCanvas<'_>, view: Viewport, rope: &RopeView) {
    for pair in rope.points.windows(2) {
        canvas.line(
            view.screen(pair[0].0, pair[0].1),
            view.screen(pair[1].0, pair[1].1),
            WHITE,
        );
    }
}

pub(crate) fn aim(canvas: &mut SpriteCanvas<'_>, view: Viewport, aim: &AimView) {
    let (x, y) = view.screen(aim.target.0, aim.target.1);
    for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
        canvas.line((x + dx * 3, y + dy * 3), (x + dx * 8, y + dy * 8), WHITE);
    }
    canvas.set(x, y, WHITE);
    if aim.direction != 0 {
        let tip = x - aim.direction * 11;
        canvas.line((tip - aim.direction * 7, y), (tip, y), WHITE);
        canvas.line((tip - aim.direction * 3, y - 3), (tip, y), WHITE);
        canvas.line((tip - aim.direction * 3, y + 3), (tip, y), WHITE);
    }
    if aim.charge > 0 {
        let filled = aim.charge.clamp(0, 65536) * 30 / 65536;
        canvas.rect(x - 16, y + 11, 32, 5, 0);
        canvas.rect(x - 15, y + 12, filled, 3, WHITE);
    }
}

pub(crate) fn paint_mask(
    canvas: &mut SpriteCanvas<'_>,
    view: Viewport,
    hitbox: Hitbox<'_>,
    color: Color,
    outline: bool,
) {
    let (left, top) = view.screen(hitbox.left, hitbox.top);
    let (right, bottom) = view.screen(hitbox.right + 1, hitbox.bottom + 1);
    if let Some(commands) = &mut canvas.commands {
        return commands.mask(
            [left, top, right - left + 1, bottom - top + 1],
            hitbox,
            color,
            outline,
        );
    }
    for y in top.max(0)..=bottom.min(canvas.height - 1) {
        for x in left.max(0)..=right.min(canvas.width - 1) {
            let (wx, wy) = view.world(x, y);
            if !hitbox.solid(wx, wy) {
                continue;
            }
            if outline {
                let edge = !hitbox.solid(wx - 1, wy)
                    || !hitbox.solid(wx + 1, wy)
                    || !hitbox.solid(wx, wy - 1)
                    || !hitbox.solid(wx, wy + 1);
                canvas.glow(x, y, color, if edge { 222 } else { 69 });
            } else {
                canvas.set(x, y, color);
            }
        }
    }
}

pub(crate) fn placement(
    canvas: &mut SpriteCanvas<'_>,
    view: Viewport,
    placement: &PlacementView<'_>,
) {
    paint_mask(
        canvas,
        view,
        placement.hitbox,
        if placement.valid { 0xa2f8e7 } else { 0xff857d },
        true,
    );
}

pub(crate) fn target(
    canvas: &mut SpriteCanvas<'_>,
    view: Viewport,
    target: (i32, i32),
    color: Color,
) {
    let (x, y) = view.screen(target.0, target.1);
    let points = [(x, y - 5), (x + 5, y), (x, y + 5), (x - 5, y)];
    for (a, b) in points.into_iter().zip(points.into_iter().cycle().skip(1)) {
        canvas.line(a, b, color);
    }
}
