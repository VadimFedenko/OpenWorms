// SPDX-License-Identifier: 0BSD

pub(crate) type Color = u32;

pub(crate) const fn rgb(r: u32, g: u32, b: u32) -> Color {
    (r << 16) | (g << 8) | b
}

pub(crate) const fn mix(from: Color, to: Color, amount: u32) -> Color {
    let inverse = 256 - amount;
    let rb = (((from & 0x00ff00ff) * inverse + (to & 0x00ff00ff) * amount) >> 8) & 0x00ff00ff;
    let g = (((from & 0x0000ff00) * inverse + (to & 0x0000ff00) * amount) >> 8) & 0x0000ff00;
    rb | g
}

pub(crate) struct SpriteCanvas<'a> {
    pub width: i32,
    pub height: i32,
    pub(crate) pixels: &'a mut [Color],
    pub(crate) commands: Option<&'a mut crate::Canvas>,
}

impl<'a> SpriteCanvas<'a> {
    pub fn new(width: i32, height: i32, pixels: &'a mut [Color]) -> Self {
        Self {
            width,
            height,
            pixels,
            commands: None,
        }
    }

    pub fn recording(view: crate::Viewport, commands: &'a mut crate::Canvas) -> Self {
        Self {
            width: view.width as i32,
            height: view.height as i32,
            pixels: &mut [],
            commands: Some(commands),
        }
    }

    pub fn rows_mut(&mut self) -> impl Iterator<Item = &mut [Color]> {
        self.pixels.chunks_exact_mut(self.width as usize)
    }

    pub fn set(&mut self, x: i32, y: i32, color: Color) {
        if let Some(canvas) = &mut self.commands {
            return canvas.rect([x, y, 1, 1], color);
        }
        if (0..self.width).contains(&x) && (0..self.height).contains(&y) {
            self.pixels[(y * self.width + x) as usize] = color;
        }
    }

    /// Blend in the world pass, before HUD compositing, on either backend.
    pub fn tint(&mut self, [x, y, w, h]: [i32; 4], colour: u32, amount: u32) {
        let amount = amount.min(256);
        if amount == 0 {
            return;
        }
        if let Some(c) = &mut self.commands {
            return c.layer(
                [x, y, w, h],
                crate::canvas::Layer::Tint,
                [colour as i32, amount as i32, 0],
                [0; 4],
            );
        }
        let stride = self.width as usize;
        let l = x.clamp(0, self.width) as usize;
        let r = (x + w).clamp(0, self.width) as usize;
        for row in y.max(0)..(y + h).min(self.height) {
            let start = row as usize * stride;
            for pixel in &mut self.pixels[start + l..start + r] {
                *pixel = mix(*pixel, colour, amount);
            }
        }
    }
    /// Composite each covered pixel once, including the text and border.
    /// The scaled HUD keeps coverage in the high byte until the world is sampled.
    pub fn translucent_label(
        &mut self,
        [x, y, w, h]: [i32; 4],
        draw: impl FnOnce(&mut SpriteCanvas<'_>),
    ) {
        if w <= 0 || h <= 0 || x >= self.width || y >= self.height || x + w <= 0 || y + h <= 0 {
            return;
        }
        let mut pixels = vec![u32::MAX; w as usize * h as usize];
        draw(&mut SpriteCanvas::new(w, h, &mut pixels));
        for (dy, row) in pixels.chunks_exact(w as usize).enumerate() {
            let py = y + dy as i32;
            if !(0..self.height).contains(&py) {
                continue;
            }
            let mut start = 0;
            while start < row.len() {
                let colour = row[start];
                let mut end = start + 1;
                while end < row.len() && row[end] == colour {
                    end += 1;
                }
                if colour != u32::MAX {
                    let alpha = if colour == 0 { 80 } else { 184 };
                    let left = (x + start as i32).max(0);
                    let right = (x + end as i32).min(self.width);
                    if self.commands.is_some() {
                        if right > left {
                            self.tint([left, py, right - left, 1], colour, alpha);
                        }
                    } else {
                        for px in left..right {
                            let dest = &mut self.pixels[(py * self.width + px) as usize];
                            *dest = if *dest == u32::MAX {
                                (alpha << 24) | colour
                            } else if *dest >> 24 != 0 {
                                let previous = *dest >> 24;
                                let total = alpha + previous * (256 - alpha) / 256;
                                (total << 24) | mix(*dest, colour, alpha * 256 / total)
                            } else {
                                mix(*dest, colour, alpha)
                            };
                        }
                    }
                }
                start = end;
            }
        }
    }

    pub fn glow(&mut self, x: i32, y: i32, color: Color, amount: u32) {
        if (0..self.width).contains(&x) && (0..self.height).contains(&y) {
            let pixel = &mut self.pixels[(y * self.width + x) as usize];
            *pixel = mix(*pixel, color, amount);
        }
    }

    pub fn span(&mut self, x: i32, y: i32, width: i32, color: Color) {
        if let Some(c) = &mut self.commands {
            return c.rect([x, y, width, 1], color);
        }
        if !(0..self.height).contains(&y) {
            return;
        }
        let left = x.max(0).min(self.width);
        let right = (x + width).max(left).min(self.width);
        let start = (y * self.width + left) as usize;
        self.pixels[start..start + (right - left) as usize].fill(color);
    }

    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: Color) {
        if let Some(canvas) = &mut self.commands {
            return canvas.rect([x, y, w, h], color);
        }
        for row in y.max(0)..(y + h).min(self.height) {
            self.span(x, row, w, color);
        }
    }

    pub fn panel(&mut self, x: i32, y: i32, w: i32, h: i32, color: Color, edge: Color) {
        if h < 6 || w < 6 {
            self.rect(x, y, w, h, color);
            return;
        }
        self.span(x + 2, y + 2, w - 2, 0x101825);
        self.rect(x + 2, y + 3, w, h - 4, 0x101825);
        self.span(x + 3, y + h, w - 2, 0x101825);
        self.rect(x + 1, y + 1, w - 2, h - 2, color);
        self.span(x + 2, y, w - 4, edge);
        self.span(x + 2, y + h - 1, w - 4, edge);
        self.rect(x, y + 2, 1, h - 4, edge);
        self.rect(x + w - 1, y + 2, 1, h - 4, edge);
    }

    pub fn disc(&mut self, x: i32, y: i32, rx: i32, ry: i32, color: Color) {
        if rx < 1 || ry < 1 {
            self.set(x, y, color);
            return;
        }
        if x + rx < 0 || x - rx >= self.width {
            return;
        }
        for row in (y - ry).max(0)..=(y + ry).min(self.height - 1) {
            let dy = i64::from(row - y);
            let ry2 = i64::from(ry).pow(2);
            let extent = ((ry2 - dy * dy) * i64::from(rx).pow(2) / ry2).isqrt() as i32;
            self.span(x - extent, row, 2 * extent + 1, color);
        }
    }

    pub fn ring(&mut self, x: i32, y: i32, radius: i32, color: Color, amount: u32) {
        if let Some(canvas) = &mut self.commands {
            return canvas.ring(x, y, radius, color, amount);
        }
        let mut a = radius;
        let mut b = 0;
        let mut error = 1 - radius;
        while a >= b {
            for (dx, dy) in [
                (a, b),
                (a, -b),
                (-a, b),
                (-a, -b),
                (b, a),
                (-b, a),
                (b, -a),
                (-b, -a),
            ] {
                self.glow(x + dx, y + dy, color, amount);
            }
            b += 1;
            if error < 0 {
                error += 2 * b + 1;
            } else {
                a -= 1;
                error += 2 * (b - a) + 1;
            }
        }
    }

    pub fn line(&mut self, from: (i32, i32), to: (i32, i32), color: Color) {
        let Some(((mut x, mut y), (endpoint_x, endpoint_y))) = self.clip_line(from, to) else {
            return;
        };
        if let Some(canvas) = &mut self.commands {
            return canvas.line((x, y), (endpoint_x, endpoint_y), color);
        }
        let dx = (endpoint_x - x).abs();
        let dy = -(endpoint_y - y).abs();
        let sx = (endpoint_x - x).signum();
        let sy = (endpoint_y - y).signum();
        let mut error = dx + dy;
        loop {
            self.set(x, y, color);
            if (x, y) == (endpoint_x, endpoint_y) {
                return;
            }
            let twice = 2 * i64::from(error);
            if twice >= i64::from(dy) {
                error += dy;
                x += sx;
            }
            if twice <= i64::from(dx) {
                error += dx;
                y += sy;
            }
        }
    }

    fn clip_line(
        &self,
        mut from: (i32, i32),
        mut to: (i32, i32),
    ) -> Option<((i32, i32), (i32, i32))> {
        let outcode = |(x, y): (i32, i32)| {
            u8::from(x < 0)
                | (u8::from(x >= self.width) << 1)
                | (u8::from(y < 0) << 2)
                | (u8::from(y >= self.height) << 3)
        };
        let intersect = |start: i32, end: i32, axis: i32, opposite: i32, boundary: i32| {
            (i128::from(start)
                + (i128::from(end) - i128::from(start)) * (i128::from(boundary) - i128::from(axis))
                    / (i128::from(opposite) - i128::from(axis))) as i32
        };
        loop {
            let a = outcode(from);
            let b = outcode(to);
            if a | b == 0 {
                return Some((from, to));
            }
            if a & b != 0 {
                return None;
            }
            let (start, end, outside) = if a != 0 { (from, to, a) } else { (to, from, b) };
            let clipped = if outside & 0b0011 != 0 {
                let edge = if outside & 1 != 0 { 0 } else { self.width - 1 };
                (edge, intersect(start.1, end.1, start.0, end.0, edge))
            } else {
                let edge = if outside & 4 != 0 { 0 } else { self.height - 1 };
                (intersect(start.0, end.0, start.1, end.1, edge), edge)
            };
            if a != 0 {
                from = clipped;
            } else {
                to = clipped;
            }
        }
    }
}

pub(crate) fn noise(x: i32, y: i32, seed: u32) -> u32 {
    let n = (x as u32).wrapping_mul(0x9e37_79b9) ^ (y as u32).wrapping_mul(0x85eb_ca6b) ^ seed;
    let n = (n ^ (n >> 15)).wrapping_mul(0x2c1b_3c6d);
    n ^ (n >> 12)
}

pub(crate) fn wave_sample(position: i32, cycle_length: i32) -> i32 {
    let t = position.rem_euclid(cycle_length);
    let part = cycle_length / 4;
    let ramp = if t < part {
        t * 256 / part
    } else if t < 3 * part {
        (2 * part - t) * 256 / part
    } else {
        (t - cycle_length) * 256 / part
    };
    ramp * (512 - ramp.abs()) / 256
}
