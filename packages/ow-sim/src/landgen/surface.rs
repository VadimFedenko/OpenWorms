// SPDX-License-Identifier: 0BSD
use super::{GrassEdgeAlignment, generator::LandscapeGenerator};

pub fn texture(g: &mut LandscapeGenerator<'_>) -> bool {
    let Some(source) = g.theme.texture.as_ref().filter(|p| p.pixels.len() >= 65536) else {
        return false;
    };
    for y in 0..g.art.height {
        for x in 0..g.art.width / 8 * 8 {
            if g.art.get(i32::from(x), i32::from(y)) != 0 {
                let index = usize::from(y & 255) * 256 + usize::from(x & 255);
                g.art.set(i32::from(x), i32::from(y), source.pixels[index]);
            }
        }
    }
    true
}

pub fn grass(
    g: &mut LandscapeGenerator<'_>,
    alignment: GrassEdgeAlignment,
    top_clip_row: i32,
) -> bool {
    let Some(grass) = g.theme.grass.as_ref() else {
        return false;
    };
    let height = i32::from(grass.height);
    let mut spans = [(0, 0); 128];
    for (column, span) in (0..128).zip(&mut spans) {
        let mut pixels = (0..height).filter(|&y| grass.get(column, y) != 0);
        *span = pixels
            .next()
            .map_or((height, -1), |top| (top, pixels.next_back().unwrap_or(top)));
    }
    let (top, base, lower) = match alignment {
        GrassEdgeAlignment::ImageBounds => (0, height - 1, -1),
        GrassEdgeAlignment::OccupiedRows => {
            let top = spans[..64].iter().map(|p| p.0).min().unwrap_or(height);
            let base = spans[64..].iter().map(|p| p.1).max().unwrap_or(-1);
            (top, base, height - base - 1)
        }
    };
    let landscape_height_pixels = g.height();
    // Visit each solid vertical run once, as in RopeReplay's terrain renderer.
    // The top edge owns the midpoint of an odd-length run; at row zero the
    // clipped edge has one extra pixel of priority.
    for x in 0..g.art.width {
        let column = x & 63;
        let (a, b) = spans[usize::from(column)];
        let (c, d) = spans[usize::from(column) + 64];
        let x = i32::from(x);
        let mut y = 0;
        while y < landscape_height_pixels {
            if g.art.get(x, y) == 0 {
                y += 1;
                continue;
            }
            let begin = y;
            while y < landscape_height_pixels && g.art.get(x, y) != 0 {
                y += 1;
            }
            let end = y;
            let length = end - begin;
            if begin > top_clip_row {
                for depth in 0..height.min((length + 1) / 2) {
                    if depth < a - top {
                        g.art.set(x, begin + depth, 0);
                    } else if depth < b - top {
                        g.art
                            .set(x, begin + depth, grass.get(i32::from(column), top + depth));
                    }
                }
            }
            if end < landscape_height_pixels {
                let bottom = end - 1;
                let lower_depth = (length - i32::from(begin == 0)) / 2;
                for depth in 0..height.min(lower_depth) {
                    let row = height - 1 - depth;
                    if row > d + lower {
                        g.art.set(x, bottom - depth, 0);
                    } else if row > c + lower {
                        g.art.set(
                            x,
                            bottom - depth,
                            grass.get(i32::from(column) + 64, base - depth),
                        );
                    }
                }
            }
        }
    }
    true
}
