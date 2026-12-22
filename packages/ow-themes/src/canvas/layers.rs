// SPDX-License-Identifier: 0BSD
use super::Canvas;

// Layers share one 3-vec4 instance layout with the other canvas commands.
// Keep the values paired with the cases in canvas.wgsl.
#[repr(i32)]
pub(crate) enum Layer {
    Terrain = 8,
    Sky,
    Tile,
    Particle,
    Gradient,
    Solid,
    Sprite,
    Blit,
    Checker,
    Chip,
    Tint,
}

impl Canvas {
    /// Tile pitch, tile origin offset, landscape width and visible bottom.
    pub fn land_info(&self) -> [i32; 4] {
        self.land_info
    }

    pub(crate) fn begin_hud(&mut self, width: usize, height: usize) {
        self.hud = Some([self.commands.len() as i32, width as i32, height as i32]);
    }

    pub fn legacy_globals(&self) -> [i32; 4] {
        let [first, w, h] = self.hud.unwrap_or([i32::MAX, 0, 0]);
        [first, w, h, self.lookup.unwrap_or(-1)]
    }

    // Packed indices use byte offsets. Palette addresses are in u32 words.
    pub(crate) fn bytes(&mut self, data: &[u8]) -> i32 {
        self.atlas.bytes(data)
    }

    pub(crate) fn palette(&mut self, colors: impl IntoIterator<Item = u32>) -> i32 {
        self.atlas.palette(colors)
    }

    pub(crate) fn layer(
        &mut self,
        bounds: [i32; 4],
        kind: Layer,
        [a, b, c]: [i32; 3],
        data: [i32; 4],
    ) {
        self.commands.push([bounds, [kind as i32, a, b, c], data]);
    }

    // Only effects that read a previously painted colour split the render pass.
    pub fn samples(&self) -> &[(u32, [i32; 4])] {
        &self.samples
    }

    pub(crate) fn sample(&mut self, bounds: [i32; 4], lookup: Option<&[u8]>) {
        if let Some(table) = lookup
            && self.lookup.is_none()
        {
            self.lookup = Some(self.bytes(table));
        }
        // A burst of chips can share a snapshot until a draw touches the
        // next source. Bound the lookback so long particle trails stay linear.
        let [x, y, w, h] = bounds;
        if let Some((first, area)) = self.samples.last_mut() {
            let pending = &self.commands[*first as usize..];
            if pending.len() <= 64
                && pending.iter().all(|cmd| {
                    let [a, b, u, v] = cmd[0];
                    a >= x + w || b >= y + h || a.saturating_add(u) <= x || b.saturating_add(v) <= y
                })
            {
                let [a, b, u, v] = *area;
                let (left, top) = (a.min(x), b.min(y));
                *area = [
                    left,
                    top,
                    (a + u).max(x + w) - left,
                    (b + v).max(y + h) - top,
                ];
                return;
            }
        }
        self.samples.push((self.commands.len() as u32, bounds));
    }
}
