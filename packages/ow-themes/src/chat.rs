// SPDX-License-Identifier: 0BSD
use crate::raster::SpriteCanvas;
use ow_scene::{ChatColour as Ink, HudChatLine, Scene, try_encode_legacy_label};

pub fn chat_height(height: i32, adjustment: i32) -> i32 {
    (150 + adjustment.clamp(-6, 24) * 16).min(height.max(0))
}

pub(crate) struct TagStyle {
    pub opaque: bool,
    pub poisoned: bool,
}

/// Text is already encoded as one byte per glyph.
pub(crate) fn board_lines(text: &[u8], limit: i32, width: impl Fn(&[u8]) -> i32) -> [&[u8]; 2] {
    let fit = |bytes: &[u8]| {
        bytes
            .iter()
            .enumerate()
            .take_while(|(i, _)| width(&bytes[..=*i]) <= limit)
            .count()
    };
    if width(text) <= limit {
        return [text, &[]];
    }
    let end = fit(text);
    let cut = text[..=end]
        .iter()
        .rposition(|&b| b == b' ')
        .filter(|&n| n > 0)
        .unwrap_or(end);
    let tail = text[cut..].trim_ascii_start();
    [&text[..cut], &tail[..fit(tail)]]
}

/// Largest UTF-8 prefix that fits. Every cut lies on a character boundary.
pub(crate) fn fit_text(text: &str, limit: i32, width: impl Fn(&str) -> i32) -> &str {
    let count = text
        .char_indices()
        .map(|(i, ch)| i + ch.len_utf8())
        .take_while(|&end| width(&text[..end]) <= limit)
        .last()
        .unwrap_or(0);
    &text[..count]
}

pub(crate) trait Font {
    fn width_text(&self, text: &str) -> i32;
    fn draw_text(&self, c: &mut SpriteCanvas<'_>, x: i32, y: i32, text: &str, ink: Ink);

    fn board_text(&self, c: &mut SpriteCanvas<'_>, top: i32, text: &str, ink: Ink) {
        if let Some(bytes) = try_encode_legacy_label(text) {
            self.board(c, top, &bytes, ink);
            return;
        }
        let max = c.width - 10;
        let head = fit_text(text, max, |s| self.width_text(s));
        let end = if head.len() == text.len() {
            head.len()
        } else {
            head.rfind(' ').filter(|&i| i > 0).unwrap_or(head.len())
        };
        let tail = fit_text(text[end..].trim_start(), max, |s| self.width_text(s));
        for (i, line) in [&text[..end], tail].into_iter().enumerate() {
            if !line.is_empty() {
                self.draw_text(
                    c,
                    (c.width - self.width_text(line)) / 2,
                    top + i as i32 * 18,
                    line,
                    ink,
                );
            }
        }
    }

    fn flight_marker(
        &self,
        _c: &mut SpriteCanvas<'_>,
        _at: (i32, i32),
        _team: u8,
        _phase: i32,
    ) -> bool {
        false
    }
    fn board(&self, c: &mut SpriteCanvas<'_>, top: i32, text: &[u8], ink: Ink) {
        for (i, line) in board_lines(text, c.width - 10, |b| self.width(b))
            .into_iter()
            .enumerate()
        {
            if !line.is_empty() {
                self.draw(
                    c,
                    (c.width - self.width(line)) / 2,
                    top + 18 * i as i32,
                    line,
                    ink,
                );
            }
        }
    }
    fn tag(
        &self,
        c: &mut SpriteCanvas<'_>,
        x: i32,
        y: i32,
        text: &[u8],
        ink: Ink,
        style: TagStyle,
    ) {
        let w = self.width(text);
        let ink = if style.poisoned { Ink::Warning } else { ink };
        if style.opaque {
            self.draw(c, x - w / 2, y - 8, text, ink);
        } else {
            c.translucent_label([x - w / 2, y - 8, w, 16], |local| {
                self.draw(local, 0, 0, text, ink)
            });
        }
    }
    fn has_icon(&self, _id: i32) -> bool {
        true
    }
    fn overlay(&self) -> crate::match_hud::OverlayStyle;
    fn width(&self, bytes: &[u8]) -> i32;
    fn draw(&self, canvas: &mut SpriteCanvas<'_>, x: i32, y: i32, bytes: &[u8], ink: Ink);
    fn colour(&self, team: u8) -> u32;
}

/// Keep the chat's transition and notification side stable between draws.
/// Restoring a snapshot starts at the requested position.
#[derive(Default, Clone, Copy)]
pub struct ChatMotion {
    travel_ms: u64,
    start: Option<u64>,
    origin: u16,
    opening: bool,
    position: u16,
    phone_right: Option<bool>,
}

impl ChatMotion {
    pub fn update(&mut self, scene: &Scene<'_>, travel_ms: u64) {
        self.travel_ms = travel_ms;
        self.advance(scene.hud.animation_millis, scene.chat_overlay_visible);
        if self.opening || !matches!(scene.hud.chat_age, Some(0..160)) {
            self.phone_right = None;
        }
    }

    fn advance(&mut self, now: u64, open: bool) {
        let travel_ms = self.travel_ms;
        let target = if open { u16::MAX } else { 0 };
        if self.start.is_none_or(|t| now < t) || travel_ms == 0 {
            self.start = Some(now);
            self.origin = target;
            self.position = target;
        } else {
            if open != self.opening {
                self.start = Some(now);
                self.origin = self.position;
            }
            let elapsed = now.saturating_sub(self.start.unwrap_or(now));
            let remaining = travel_ms.saturating_sub(elapsed) as f64 / travel_ms as f64;
            let gap = (f64::from(self.origin.abs_diff(target)) * remaining.powi(3)).round() as u16;
            self.position = if gap < 128 {
                target
            } else {
                target.abs_diff(gap)
            };
        }
        self.opening = open;
    }
    pub fn progress_at(mut self, now: u64, open: bool) -> u16 {
        self.advance(now, open);
        self.position
    }
    pub fn feedback(&self, feedback: &mut crate::HudFeedback) {
        feedback.chat_progress = Some(self.position);
        feedback.chat_motion = Some(*self);
        feedback.repaint |= self.position != if self.opening { u16::MAX } else { 0 };
    }
    pub fn top(&self, height: i32) -> Option<i32> {
        (self.position > 0).then(|| -height * i32::from(u16::MAX - self.position) / 65535)
    }
    pub fn phone(&mut self, scene: &Scene<'_>, width: i32, center_x: i32) -> Option<(i32, i32)> {
        let age = scene.hud.chat_age?;
        if self.position > 0 || self.opening || age >= 160 {
            return None;
        }
        let right = *self.phone_right.get_or_insert_with(|| {
            // Avoid covering the action. Once the notification is moving,
            // camera motion must not make it jump to the opposite corner.
            scene
                .objects
                .iter()
                .map(|object| {
                    let dx = i64::from(center_x) - i64::from(object.position.0);
                    match object.kind {
                        ow_scene::VisualObjectKind::Projectile => dx,
                        ow_scene::VisualObjectKind::Worm => {
                            let weight = if object.active { 100 } else { 1 };
                            if dx > 0 { weight } else { -weight }
                        }
                        _ => 0,
                    }
                })
                .sum::<i64>()
                > 0
        });
        let ticks = age.min(160 - age).min(10) as i32;
        let y = 35 - 7 * (10 - ticks).pow(2) / 10;
        Some((if right { width - 35 } else { 35 }, y))
    }
}

pub(crate) fn draw_at(
    canvas: &mut SpriteCanvas<'_>,
    scene: &Scene<'_>,
    font: &impl Font,
    top: i32,
) {
    let h = chat_height(canvas.height, scene.chat_rows_adjustment);
    let w = canvas.width;
    if h < 38 || w < 144 {
        return;
    }
    let split = w - 300.min(w * 2 / 5);
    let footer = top + h - 19;
    let white = 0xffffff;
    canvas.rect(0, top, w, h, 0);
    for y in [top, top + h - 1] {
        canvas.rect(0, y, w, 1, white);
    }
    for x in [0, split, w - 1] {
        canvas.rect(x, top, 1, h, white);
    }
    canvas.rect(0, footer, split, 1, white);
    canvas.rect(split - 4, top, 1, footer - top, white);

    let fit = |bytes: &[u8], limit: i32| {
        let mut width = 0;
        bytes
            .iter()
            .take_while(|c| {
                width += font.width(std::slice::from_ref(*c));
                width <= limit
            })
            .count()
    };
    enum Row<'a> {
        Recorded(&'a [u8]),
        Caption(&'a str),
    }
    let mut rows = Vec::new();
    for line in &scene.chat {
        let mut left = 2;
        match line {
            HudChatLine::Recorded(line) => {
                let mut rest = line.text.as_slice();
                while !rest.is_empty() {
                    let n = fit(rest, split - 5 - left).max(1);
                    rows.push((left, Row::Recorded(&rest[..n]), line.colour));
                    rest = &rest[n..];
                    left = 2 + font.width(b"   ");
                }
            }
            HudChatLine::Caption(line, ink) => {
                let mut rest = line.as_str();
                while let Some(ch) = rest.chars().next() {
                    let n = fit_text(rest, split - 5 - left, |s| font.width_text(s))
                        .len()
                        .max(ch.len_utf8());
                    rows.push((left, Row::Caption(&rest[..n]), *ink));
                    rest = &rest[n..];
                    left = 2 + font.width(b"   ");
                }
            }
        }
    }
    for (i, (left, text, ink)) in rows
        .into_iter()
        .rev()
        .take(((footer - top - 2) / 16) as usize)
        .enumerate()
    {
        let y = footer - 16 - i as i32 * 16;
        match text {
            Row::Recorded(bytes) => font.draw(canvas, left, y, bytes, ink),
            Row::Caption(text) => font.draw_text(canvas, left, y, text, ink),
        }
    }
    if scene.chat_prompt.is_empty() {
        let lang = scene.language();
        let hint = if let Some(active) = scene.hud_bindings {
            if active.chat_show.is_empty() {
                lang.text("hud.chat_hint_no_key").to_owned()
            } else {
                lang.message("hud.chat_hint_key", &[("key", &active.chat_show)])
            }
        } else {
            lang.message(
                "hud.chat_hint_key",
                &[("key", lang.text("control.key.page_down"))],
            )
        };
        let width = font.width_text(&hint);
        if width <= split - 4 {
            font.draw_text(canvas, (split - width) / 2, footer + 2, &hint, Ink::Plain);
        }
    } else {
        let mut prompt = scene.chat_prompt.as_str();
        while let Some(ch) = prompt.chars().next() {
            if font.width_text(prompt) <= split - 8 {
                break;
            }
            prompt = &prompt[ch.len_utf8()..];
        }
        font.draw_text(canvas, 3, footer + 2, prompt, Ink::Plain);
        if scene.chat_caret {
            canvas.rect(4 + font.width_text(prompt), footer + 3, 1, 13, white);
        }
    }

    // Fill the roster downwards, starting another column on short panels.
    let capacity = ((h - 2) / 16) as usize;
    let columns = scene.chat_players.len().div_ceil(capacity).max(1);
    let col_width = (w - split - 1) / columns as i32;
    for (i, p) in scene.chat_players.iter().enumerate() {
        let x = split + 2 + (i / capacity) as i32 * col_width;
        let y = top + 2 + (i % capacity) as i32 * 16;
        let lang = scene.language();
        let key = if let Some(active) = scene.hud_bindings {
            active
                .chat_toggle_players
                .get(i)
                .filter(|key| !key.is_empty())
                .map(|key| lang.message("hud.chat_player_key", &[("key", key)]))
                .unwrap_or_default()
        } else {
            lang.message("hud.chat_player_key", &[("key", &format!("F{}", i + 1))])
        };
        let mut left = x;
        let mut right = x + col_width - 3;
        if let Some(status) = &p.connection {
            let label = match status {
                ow_scene::ConnectionStatus::Waiting => {
                    scene.language().text("hud.waiting").to_owned()
                }
                ow_scene::ConnectionStatus::Latency(ms) => {
                    lang.message("hud.chat_latency", &[("ms", &ms.to_string())])
                }
            };
            let width = font.width_text(&label);
            if width + 48 < col_width {
                right -= width + 3;
                font.draw_text(canvas, right + 3, y, &label, Ink::Warning);
            }
        }
        let key_width = font.width_text(&key);
        if !key.is_empty() && key_width <= col_width - 3 {
            font.draw_text(
                canvas,
                x,
                y,
                &key,
                if p.excluded { Ink::Dim } else { Ink::Plain },
            );
            left += key_width + 2;
        }
        for c in 0..6 {
            if p.colours & (1 << c) != 0 && left + 5 <= right {
                canvas.rect(left, y + 5, 5, 5, font.colour(c));
                left += 6;
            }
        }
        font.draw(
            canvas,
            left,
            y,
            &p.name[..fit(&p.name, right - left)],
            Ink::Plain,
        );
    }
}

#[cfg(test)]
mod board_tests {
    use super::*;
    #[test]
    fn splits_at_words_and_bounds_both_rows() {
        let width = |s: &[u8]| s.len() as i32;
        assert_eq!(
            board_lines(b"one two three", 6, width),
            [b"one".as_slice(), b"two th"]
        );
        assert_eq!(
            board_lines(b"abcdefgh", 4, width),
            [b"abcd".as_slice(), b"efgh"]
        );
    }
}
