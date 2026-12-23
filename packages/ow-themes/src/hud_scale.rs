// SPDX-License-Identifier: 0BSD
use crate::Viewport;

pub(crate) const TRANSPARENT: u32 = u32::MAX;

impl Viewport {
    pub(crate) fn scaled_hud(self) -> (usize, usize) {
        if self.hud_percent == 0 || self.width == 0 || self.height == 0 {
            return (self.width, self.height);
        }
        // Keep room for the inventory on narrow stages. Both axes use one ratio.
        // A 75% HUD over UHD needs 5120 logical columns. Bound the scratch
        // buffer uniformly so an ultrawide view never stretches the glyphs.
        let longest = self.width.max(self.height);
        let percent = usize::from(self.hud_percent.clamp(25, 250));
        let scale = |size: usize| {
            (size * 100)
                .div_ceil(percent)
                .max((size * 480).div_ceil(self.width))
                .max((size * 270).div_ceil(self.height))
                .min((size * 6144).div_ceil(longest))
        };
        (scale(self.width), scale(self.height))
    }
}

pub(crate) fn composite(
    source: &[u32],
    (logical_width, logical_height): (usize, usize),
    dest: &mut [u32],
    view: Viewport,
    x_samples: &mut Vec<usize>,
) {
    let sample = |i, src, dest| (i as u64 * src as u64 / dest as u64) as usize;
    x_samples.clear();
    x_samples.extend((0..view.width).map(|x| sample(x, logical_width, view.width)));
    for (y, row) in dest.chunks_exact_mut(view.width).enumerate() {
        let start = sample(y, logical_height, view.height) * logical_width;
        let source = &source[start..start + logical_width];
        for (pixel, &x) in row.iter_mut().zip(x_samples.iter()) {
            let src = source[x];
            if src != TRANSPARENT {
                *pixel = if src >> 24 == 0 {
                    src
                } else {
                    crate::raster::mix(*pixel, src, src >> 24)
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_size_does_not_change_camera_projection() {
        let view = Viewport {
            width: 1440,
            height: 900,
            center: (77, 89),
            zoom_256: 320,
            hud: true,
            hud_percent: 100,
        };
        let larger = Viewport {
            hud_percent: 150,
            ..view
        };
        assert_eq!(view.scaled_hud(), (1440, 900));
        assert_eq!(larger.scaled_hud(), (960, 600));
        let uhd = Viewport {
            width: 3840,
            height: 2160,
            hud_percent: 75,
            ..view
        };
        assert_eq!(uhd.scaled_hud(), (5120, 2880));
        assert_eq!(view.screen(800, 200), larger.screen(800, 200));
        assert_eq!(
            Viewport {
                width: 640,
                height: 360,
                hud_percent: 200,
                ..view
            }
            .scaled_hud(),
            (480, 270)
        );
    }
}
