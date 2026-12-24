// SPDX-License-Identifier: 0BSD
use super::*;
use Action::*;
use ow_viewer::timeline::Timeline;
use windows_sys::w;

const BORDER: u32 = 0x383b46;
const ROW: i32 = 30;

pub struct Popup {
    items: Vec<(Action, String)>,
    first: usize,
    anchor: Action,
}
impl Popup {
    pub fn graphics(
        lang: &ow_scene::Language,
        packs: &[openworms_desktop::style::Entry],
        active: Option<usize>,
    ) -> Self {
        let mut items: Vec<_> = packs
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let mark = if active == Some(i) { "✓  " } else { "" };
                (ChoosePack(i), format!("{mark}{}", p.name))
            })
            .collect();
        items.push((Import, lang.text("toolbar.graphics_open").into()));
        Self {
            items,
            first: 0,
            anchor: GraphicsPackChoice,
        }
    }
    fn bounds(&self, w: i32) -> (i32, i32) {
        let width = 274.min(w - 16);
        let right = buttons(w, false)
            .into_iter()
            .find(|b| b.0 == self.anchor)
            .map_or(w - 8, |(_, x, b)| x + b)
            .clamp(width + 8, w - 8);
        (right - width, right)
    }

    pub fn settings(lang: &ow_scene::Language, smooth: bool, ms: u16, chat: bool) -> Self {
        let mut items: Vec<_> = [
            (Open, "toolbar.open"),
            (Mapshot, "toolbar.mapshot"),
            (Info, "toolbar.info"),
            (HelpOverlay, "toolbar.controls"),
            (Hud, "help.action.hud"),
            (
                Chat,
                if chat {
                    "help.action.chat_hide"
                } else {
                    "help.action.chat_show"
                },
            ),
            (Inventory, "help.action.weapon_panel"),
            (Detail, "help.action.background"),
            (WormLabels, "help.action.worm_info"),
            (Extra, "help.action.extra_info"),
            (
                Smooth,
                if smooth {
                    "help.action.interpolation_on"
                } else {
                    "help.action.interpolation_off"
                },
            ),
        ]
        .into_iter()
        .map(|(a, k)| (a, lang.text(k).to_owned()))
        .collect();
        items.push((
            Extrapolation,
            format!("{}   {ms} ms  \u{203a}", lang.text("toolbar.extrapolation")),
        ));
        Self {
            items,
            first: 0,
            anchor: Settings,
        }
    }
    pub fn extrapolation(current: u16) -> Self {
        let mut items: Vec<_> = (0..=ow_viewer::MAX_EXTRAPOLATION_MS)
            .step_by(10)
            .map(|ms| {
                let mark = if ms == current { "\u{2713}  " } else { "" };
                (SetExtrapolation(ms), format!("{mark}{ms} ms"))
            })
            .collect();
        items.insert(0, (ExtrapolationSlider(current), format!("{current} ms")));
        Self {
            items,
            first: 0,
            anchor: Settings,
        }
    }
    pub fn opens_with(&self, action: Action) -> bool {
        menu_for(self.anchor).unwrap_or(self.anchor) == action
    }
    fn rows(&self, top: i32) -> usize {
        (((top + 34) / ROW).max(1) as usize).min(self.items.len())
    }
    fn start(&self, top: i32) -> usize {
        self.first.min(self.items.len() - self.rows(top))
    }
    pub fn scroll(&mut self, up: bool, top: i32) {
        self.first = if up {
            self.start(top).saturating_sub(1)
        } else {
            (self.start(top) + 1).min(self.items.len() - self.rows(top))
        };
    }
    fn hit_index(&self, w: i32, t: i32, x: i32, y: i32) -> Option<usize> {
        let bottom = t + 42;
        let start = bottom - self.rows(t) as i32 * ROW;
        let (left, right) = self.bounds(w);
        if !(left..right).contains(&x) || !(start..bottom).contains(&y) {
            return None;
        }
        Some(self.start(t) + ((y - start) / ROW) as usize)
    }
    fn track(&self, w: i32) -> (i32, i32) {
        let (left, right) = self.bounds(w);
        (left + 12, (right - left - 74).max(1))
    }
    pub fn slider_ms(&self, w: i32, x: i32) -> u16 {
        let (start, width) = self.track(w);
        (((x - start).clamp(0, width) * i32::from(ow_viewer::MAX_EXTRAPOLATION_MS) + width / 2)
            / width) as u16
    }
    pub fn hit(&self, w: i32, t: i32, x: i32, y: i32) -> Option<Action> {
        let action = self.items[self.hit_index(w, t, x, y)?].0;
        if let ExtrapolationSlider(current) = action {
            let (start, width) = self.track(w);
            let ms = if x > start + width + 5 {
                current
            } else {
                self.slider_ms(w, x)
            };
            return Some(ExtrapolationSlider(ms));
        }
        Some(action)
    }
    pub(super) fn draw(&self, dc: HDC, w: i32, t: i32, (x, y): (i32, i32)) {
        let (left, right) = self.bounds(w);
        let width = right - left;
        let height = self.rows(t) as i32 * ROW;
        let top = t + 42 - height;
        let hover = self.hit_index(w, t, x, y);
        rounded(dc, left, top - 5, width, height + 10, 8, BORDER);
        rounded(
            dc,
            left + 1,
            top - 4,
            width - 2,
            height + 8,
            8,
            CONTROL_SURFACE_COLOR,
        );
        let first = self.start(t);
        for (i, (action, caption)) in self.items.iter().enumerate().skip(first).take(self.rows(t)) {
            let row = top + (i - first) as i32 * ROW;
            if hover == Some(i) {
                rounded(dc, left + 5, row, width - 10, ROW, 6, 0x293e5d);
            }
            if let ExtrapolationSlider(ms) = action {
                let (start, len) = self.track(w);
                let at = len * i32::from(*ms) / i32::from(ow_viewer::MAX_EXTRAPOLATION_MS);
                rect(dc, start, row + 14, len, 2, DIM);
                rect(dc, start, row + 14, at, 2, PAPER);
                rounded(dc, start + at - 4, row + 9, 8, 12, 4, PAPER);
                label(dc, right - 60, row - 1, 54, caption, PAPER);
            } else {
                label(dc, left + 8, row - 1, width - 16, caption, PAPER);
            }
        }
        let count = self.items.len() as i32;
        if self.rows(t) < self.items.len() {
            rect(
                dc,
                right - 5,
                top + height * first as i32 / count,
                3,
                height * self.rows(t) as i32 / count,
                DIM,
            );
        }
    }
}

// One layout for painting, clicking and capturing the volume slider.
fn volume(w: i32) -> (i32, i32) {
    if w >= 740 {
        (266, 96)
    } else if w >= 590 {
        (220, 43)
    } else if w >= 460 {
        (152, 36)
    } else {
        (106, (w - 336).clamp(8, 65))
    }
}
pub fn volume_at(w: i32, x: i32) -> u32 {
    let (left, len) = volume(w);
    (((x - left).clamp(0, len) * 100 + len / 2) / len) as u32
}
fn buttons(w: i32, local: bool) -> Vec<(Action, i32, i32)> {
    let (left, len) = volume(w);
    let mut items = if local {
        vec![(Play, 12, 34), (Mute, left - 32, 28)]
    } else if w < 460 {
        vec![
            (SeekBackward, 0, 24),
            (Play, 24, 32),
            (SeekForward, 56, 24),
            (Mute, 80, 22),
        ]
    } else {
        vec![
            (SeekBackward, 12, 34),
            (Play, 49, 34),
            (SeekForward, 86, 34),
            (Mute, left - 32, 28),
        ]
    };
    let compact = w < 344;
    let speed_x = if compact {
        104
    } else {
        left + len + if w >= 740 { 20 } else { 7 }
    };
    let speed_width = if w < 460 { 32 } else { 40 };
    if !compact {
        items.push((Volume, left - 4, len + 8));
    }
    if !local {
        items.push((Speed, speed_x, speed_width));
    }
    let take = if w >= 530 { 84 } else { 34 };
    let gear = w - if w >= 460 { 44 } else { 33 };
    let open = if w >= 620 { 96 } else { 30 };
    let gap = if compact { 2 } else { 6 };
    let speed_end = speed_x + speed_width;
    let pack = (gear - speed_end - open - take - 4 * gap).clamp(60, 176);
    let graphics = gear - pack - gap;
    let play = graphics - take - gap;
    items.extend([
        (Browse, play - open - gap, open),
        (TakeOver, play, take),
        (GraphicsPackChoice, graphics, pack),
        (Settings, gear, 32),
    ]);
    items
}
fn arrow_width(width: i32) -> i32 {
    (width / 3).clamp(12, 24)
}

fn menu_for(action: Action) -> Option<Action> {
    match action {
        GraphicsPackChoice => Some(GraphicsMenu),
        _ => None,
    }
}

pub fn toolbar_action_at([x, y]: [i32; 2], w: i32, t: i32, local: bool) -> Option<Action> {
    if !(t + 47..t + 84).contains(&y) {
        return None;
    }
    buttons(w, local)
        .into_iter()
        .find(|&(_, left, size)| (left..left + size).contains(&x))
        .map(|(action, left, width)| {
            if x >= left + width - arrow_width(width) {
                menu_for(action).unwrap_or(action)
            } else {
                action
            }
        })
}

pub(crate) fn rounded(dc: HDC, x: i32, y: i32, w: i32, h: i32, r: i32, rgb: u32) {
    if w <= 0 || h <= 0 {
        return;
    }
    unsafe {
        let brush = SelectObject(dc, GetStockObject(DC_BRUSH));
        let pen = SelectObject(dc, GetStockObject(NULL_PEN));
        SetDCBrushColor(dc, color(rgb));
        RoundRect(dc, x, y, x + w + 1, y + h + 1, r * 2, r * 2);
        SelectObject(dc, pen);
        SelectObject(dc, brush);
    }
}
/// A solid button on a known panel. Sample the nine-pixel corner mask once,
/// then copy two short strips. No per-pixel GDI calls or surface readbacks.
pub(crate) fn button_surface(dc: HDC, [x, y, w, h]: [i32; 4], fill: u32, bg: u32) {
    const R: i32 = 9;
    static MASK: std::sync::LazyLock<[[u32; 9]; 9]> = std::sync::LazyLock::new(|| {
        std::array::from_fn(|j| {
            std::array::from_fn(|i| {
                let mut inside = 0;
                for dy in 0..4 {
                    for dx in 0..4 {
                        let u = 8 * (R - i as i32) - 2 * dx - 1;
                        let v = 8 * (R - j as i32) - 2 * dy - 1;
                        if u * u + v * v <= 64 * R * R {
                            inside += 1
                        }
                    }
                }
                inside
            })
        })
    });
    if w < 2 * R || h < 2 * R {
        rounded(dc, x, y, w, h, R, fill);
        return;
    }
    let mut strip = vec![fill; (w * R) as usize];
    for (row, coverage) in strip.chunks_exact_mut(w as usize).zip(MASK.iter()) {
        for (i, &alpha) in coverage.iter().enumerate() {
            let blend =
                |mask: u32| (((fill & mask) * alpha + (bg & mask) * (16 - alpha)) >> 4) & mask;
            let pixel = blend(0xff00ff) | blend(0xff00);
            row[i] = pixel;
            row[w as usize - 1 - i] = pixel;
        }
    }
    rect(dc, x, y + R, w, h - 2 * R, fill);
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -R,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: the two synchronous calls borrow the same complete 32-bit strip.
    for top in [y, y + h - R] {
        unsafe {
            StretchDIBits(
                dc,
                x,
                top,
                w,
                R,
                0,
                0,
                w,
                R,
                strip.as_ptr().cast(),
                &info,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
        }
        info.bmiHeader.biHeight = R;
    }
}
fn icon(dc: HDC, x: i32, y: i32, width: i32, glyph: &str, rgb: u32) {
    unsafe {
        let font = CreateFontW(
            -16,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET.into(),
            0,
            0,
            ANTIALIASED_QUALITY.into(),
            0,
            w!("Segoe MDL2 Assets"),
        );
        let previous = SelectObject(dc, font);
        label(dc, x, y, width, glyph, rgb);
        SelectObject(dc, previous);
        DeleteObject(font);
    }
}
fn pixel(w: i32, steps: usize, at: usize) -> i32 {
    TRACK_MARGIN
        + ((w - 2 * TRACK_MARGIN).max(1) as u128 * at.min(steps) as u128 / steps.max(1) as u128)
            as i32
}
fn turn_time(start: usize) -> String {
    let seconds = start / 50;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn counter_icon(dc: HDC, x: i32, y: i32, index: usize, background: u32) {
    if index == 0 {
        rounded(dc, x + 2, y + 2, 12, 9, 3, ACCENT);
        rect(dc, x + 5, y + 10, 6, 4, ACCENT);
        for dx in [5, 9] {
            rect(dc, x + dx, y + 6, 2, 2, background);
        }
        rect(dc, x + 8, y + 11, 1, 3, background);
    } else {
        // A return arrow distinguishes self-kills without relying on colour.
        let ink = 0xdb91d9;
        rect(dc, x + 2, y + 3, 2, 7, ink);
        rect(dc, x + 2, y + 8, 7, 2, ink);
        rect(dc, x + 4, y + 5, 2, 3, ink);
        rect(dc, x + 6, y + 3, 5, 2, ink);
        rect(dc, x + 11, y + 4, 2, 3, ink);
        rect(dc, x + 12, y + 6, 2, 5, ink);
        rect(dc, x + 10, y + 10, 3, 3, ink);
        rect(dc, x + 5, y + 12, 6, 2, ink);
    }
}

struct Span {
    start: usize,
    left: i32,
    right: i32,
    color: u32,
    caption: String,

    kills: String,
    own: String,
}

pub(super) fn text_pixels(dc: HDC, value: &str) -> i32 {
    let text: Vec<_> = value.encode_utf16().collect();
    let mut size = windows_sys::Win32::Foundation::SIZE::default();
    // Measure with the same selected font used by label().
    unsafe {
        GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as i32, &mut size);
    }
    size.cx
}

impl Span {
    const COUNTER_GAP: i32 = 6;
    fn counters(&self, dc: HDC) -> impl Iterator<Item = (usize, &str, i32)> {
        [self.kills.as_str(), self.own.as_str()]
            .into_iter()
            .enumerate()
            .filter(|(_, s)| !s.is_empty())
            .map(move |(i, s)| (i, s, 21 + text_pixels(dc, s)))
    }
    fn count_width(&self, dc: HDC) -> i32 {
        self.counters(dc)
            .map(|(_, _, w)| w + Self::COUNTER_GAP)
            .sum::<i32>()
            .saturating_sub(Self::COUNTER_GAP)
            .max(0)
    }
    fn draw_counts(&self, dc: HDC, mut x: i32, y: i32, bg: u32) {
        for (i, n, w) in self.counters(dc) {
            counter_icon(dc, x, y - 8 - i as i32, i, bg);
            label(dc, x + 18, y - 16, w - 18, n, PAPER);
            x += w + Self::COUNTER_GAP;
        }
    }
}

pub struct Track {
    spans: Vec<Span>,
    icons: Vec<(i32, usize)>,
}

impl Track {
    pub fn new(data: &Timeline, w: i32, steps: usize, lang: &ow_scene::Language) -> Self {
        let px = |at| pixel(w, steps, at);
        let mut spans = Vec::new();
        for (i, t) in data.turns.iter().enumerate() {
            let left = px(t.start);
            let right = px(data.turns.get(i + 1).map_or(data.through(), |n| n.start));
            if right <= left {
                continue;
            }
            let totals = data.totals(i);
            let count = |n: usize, key: &str| {
                if n == 0 {
                    String::new()
                } else {
                    format!("{n}x {}", lang.text(key))
                }
            };
            let kills = count(totals.kills, "toolbar.kill");
            let own = count(totals.self_kills, "toolbar.self_kill");
            let caption = lang.message(
                "toolbar.turn",
                &[("name", &t.player), ("number", &(i + 1).to_string())],
            );
            spans.push(Span {
                start: t.start,
                left,
                right,
                color: t.color,
                caption,

                kills,
                own,
            });
        }
        let icons = data
            .marker_centers(w - 2 * TRACK_MARGIN, steps)
            .into_iter()
            .zip(&data.markers)
            .map(|(x, m)| {
                (
                    TRACK_MARGIN + x,
                    usize::from(m.kind == ow_viewer::timeline::Loss::SelfKill),
                )
            })
            .collect();
        Self { spans, icons }
    }
    fn span(&self, x: i32) -> Option<&Span> {
        self.spans.iter().find(|s| (s.left..s.right).contains(&x))
    }
    pub fn event_at(&self, x: i32) -> Option<usize> {
        self.span(x).map(|s| s.start)
    }
    fn draw(&self, dc: HDC, w: i32, t: i32, hover: Option<i32>) {
        rounded(dc, TRACK_MARGIN, t + 11, w - 2 * TRACK_MARGIN, 8, 2, BORDER);
        for s in &self.spans {
            let size = s.right - s.left;
            let hot = hover.is_some_and(|x| (s.left..s.right).contains(&x));
            let width = if size > 2 { size - 1 } else { size };
            let y = if hot { t + 9 } else { t + 11 };
            let height = if hot { 12 } else { 8 };
            let tint = |rgb: u32, amount: u32| {
                let channel =
                    |shift: u32| (((rgb >> shift) & 255) * (100 - amount) + 255 * amount) / 100;
                (channel(16) << 16) | (channel(8) << 8) | channel(0)
            };
            let fill = if hot { tint(s.color, 28) } else { s.color };
            if width >= 5 {
                rounded(dc, s.left, y, width, height, 2, fill);
                rect(
                    dc,
                    s.left + 2,
                    y,
                    width - 4,
                    1,
                    tint(fill, if hot { 65 } else { 20 }),
                );
            } else {
                rect(dc, s.left, y, width, height, fill);
            }
        }
        for &(x, kind) in &self.icons {
            // Separate overlapping silhouettes without changing the icon artwork.
            rect(dc, x - 7, t + 28, 1, 13, PANEL_BACKGROUND_COLOR);
            counter_icon(
                dc,
                x - 8,
                t + 26 - kind as i32,
                kind,
                PANEL_BACKGROUND_COLOR,
            );
        }
    }
}

impl ReplayControlOverlay<'_> {
    pub(super) fn bar(&self, dc: HDC) {
        let (w, t) = (self.width, self.top);
        let (mx, my) = self.mouse;
        let local = self.local_status.is_some();
        let hover = toolbar_action_at([mx, my], w, t, local);
        let text = |key| self.language.text(key);
        rect(dc, 0, t, w, TOOLBAR_HEIGHT_PX, PANEL_BACKGROUND_COLOR);
        rect(dc, 0, t, w, 1, BORDER);
        let y = t + 49;
        if let Some(status) = self.local_status {
            label(dc, 10, t + 5, w - 20, status, ACCENT);
            if w > 1200 {
                use crate::bindings::Command::*;
                let hint = |command| {
                    self.bindings
                        .display_hint(command, true, self.language)
                        .unwrap_or_default()
                };
                let local_hint = self.language.message(
                    "toolbar.local_controls_hint",
                    &[
                        ("left", &hint(MoveLeft)),
                        ("right", &hint(MoveRight)),
                        ("up", &hint(AimUp)),
                        ("down", &hint(AimDown)),
                        ("fire", &hint(Fire)),
                        ("weapons", &hint(WeaponGroup)),
                        ("help", &hint(Help)),
                    ],
                );
                label(dc, 360, y, w - 880, &local_hint, DIM);
            }
        } else {
            let highlight =
                (self.popup.is_none() && !self.help && (t..t + 46).contains(&my)).then_some(mx);
            self.track.draw(dc, w, t, highlight);
            let px = |at| pixel(w, self.timeline_steps, at);
            let head = px(self.target.unwrap_or(if self.ended {
                self.timeline_steps
            } else {
                self.step
            }));
            rounded(dc, head - 7, t + 8, 14, 14, 7, PAPER);
            if w >= 590 {
                let mut duration = time(self.timeline_steps);
                if !self.timeline_exact {
                    duration.insert(0, '≈');
                }
                let at = time(self.step);
                if w >= 740 {
                    label(dc, 124, y, 48, &at, PAPER);
                    label(dc, 170, y, 62, &format!("/ {duration}"), DIM);
                } else {
                    label(dc, 120, y, 64, &at, PAPER);
                }
            }
            if self.sync_notice.is_some() && w >= 1060 {
                let warning = self.language.message(
                    "toolbar.sync_warning",
                    &[("count", &self.sync_warnings.to_string())],
                );
                label(dc, 430, y, w - 996, &warning, ACCENT);
            }
        }
        for (a, x, b) in buttons(w, local) {
            let menu_hot = hover.is_some() && hover == menu_for(a);
            let hot = hover == Some(a) || menu_hot;
            let primary = matches!(a, Play | Browse | TakeOver);
            let fg = if primary {
                PANEL_BACKGROUND_COLOR
            } else if hot {
                ACCENT
            } else {
                PAPER
            };
            let cx = x + b / 2;
            if primary {
                button_surface(
                    dc,
                    [x, y + 1, b, 30],
                    if hot { 0xffffff } else { ACCENT },
                    PANEL_BACKGROUND_COLOR,
                );
            } else if matches!(a, GraphicsPackChoice | Speed | Settings) {
                button_surface(
                    dc,
                    [x, y + 1, b, 30],
                    if hot { 0x343741 } else { CONTROL_SURFACE_COLOR },
                    PANEL_BACKGROUND_COLOR,
                );
            }
            match a {
                Play => {
                    if self.playback_paused || self.ended {
                        label(dc, x + 1, y, b, "▶", PANEL_BACKGROUND_COLOR);
                    } else {
                        for offset in [-5, 2] {
                            rect(dc, cx + offset, y + 10, 3, 12, PANEL_BACKGROUND_COLOR);
                        }
                    }
                }
                SeekBackward | SeekForward => {
                    let dir = if a == SeekBackward { -1 } else { 1 };
                    label(dc, x, y, b, if dir < 0 { "◀" } else { "▶" }, fg);
                    rect(dc, cx + dir * 6 - 1, y + 10, 2, 12, fg);
                }
                Volume => {
                    let (left, len) = volume(w);
                    let pos = len * self.volume as i32 / 100;
                    rounded(dc, left, y + 14, len, 4, 2, BORDER);
                    rounded(dc, left, y + 14, pos, 4, 2, PAPER);
                    rounded(dc, left + pos - 6, y + 10, 12, 12, 6, fg);
                }
                Mute => icon(
                    dc,
                    x,
                    y,
                    b,
                    if self.volume == 0 {
                        "\u{e74f}"
                    } else {
                        "\u{e767}"
                    },
                    if hot { PAPER } else { DIM },
                ),
                Settings => icon(dc, x, y, b, "\u{e713}", if hot { PAPER } else { DIM }),
                Speed => label(dc, x, y, b, &speed_label(self.speed), fg),
                Browse if b < 90 => icon(dc, x, y, b, "\u{e721}", fg),
                Browse => {
                    icon(dc, x + 8, y, 20, "\u{e721}", fg);
                    label(dc, x + 29, y, b - 37, "Browse", fg);
                }
                TakeOver if b < 60 => {
                    icon(dc, x, y, b, if local { "\u{e72b}" } else { "\u{e7fc}" }, fg)
                }
                TakeOver if local => label(dc, x, y, b, text("toolbar.return_short"), fg),
                TakeOver => {
                    let col = if self.can_take_over { fg } else { 0x646974 };
                    icon(dc, x + 8, y, 20, "\u{e7fc}", col);
                    let title = text("toolbar.take_over");
                    label(
                        dc,
                        x + 29,
                        y,
                        b - 37,
                        if title == "PLAY" { "Play" } else { title },
                        col,
                    );
                }
                GraphicsPackChoice => {
                    let arrow = arrow_width(b);
                    let split = x + b - arrow;
                    let (title, value) = (text("toolbar.graphics"), self.graphics_name);
                    let body = b - arrow;
                    if body >= 126 {
                        label(dc, x + 3, y, 64, title, DIM);
                        label(dc, x + 67, y, body - 70, value, PAPER);
                    } else if body < 24 {
                        label(dc, x, y, body, "G", fg);
                    } else if body >= 54 {
                        label(dc, x + 2, y, body - 4, value, PAPER);
                    } else {
                        icon(dc, x, y, body, "\u{e91b}", fg);
                    }
                    rect(
                        dc,
                        split,
                        y + 7,
                        1,
                        18,
                        if menu_hot { ACCENT } else { BORDER },
                    );
                    // Centre the chevron on the arrow hit area, independent of font metrics.
                    let mid = split + arrow / 2;
                    for offset in -4i32..=4 {
                        rect(
                            dc,
                            mid + offset,
                            y + 17 - offset.abs(),
                            1,
                            2,
                            if menu_hot { ACCENT } else { PAPER },
                        );
                    }
                }
                _ => unreachable!(),
            }
        }
        if self.popup.is_some() || self.help || !self.viewer_notice.is_empty() {
            return;
        }
        let tip = if !local && (t..t + 46).contains(&my) {
            let at = self.version.scrub(mx, w, self.timeline_steps);
            if let Some(s) = self.track.span(mx) {
                let info = turn_time(s.start);
                let counts = s.count_width(dc);
                let text_width = text_pixels(dc, &info) + 2;
                let gap = if counts > 0 { 8 } else { 0 };
                let row = text_width + gap + counts;
                let width = (row.max(text_pixels(dc, &s.caption)) + 20).min(w - 16);
                let left = (mx - width / 2).clamp(8, w - width - 8);
                rounded(dc, left, t - 55, width, 49, 7, BORDER);
                rounded(
                    dc,
                    left + 1,
                    t - 54,
                    width - 2,
                    47,
                    6,
                    CONTROL_SURFACE_COLOR,
                );
                label(dc, left + 5, t - 57, width - 10, &s.caption, PAPER);
                let x = left + (width - row) / 2;
                label(dc, x, t - 37, text_width, &info, DIM);
                s.draw_counts(dc, x + text_width + gap, t - 21, CONTROL_SURFACE_COLOR);
                return;
            } else {
                Some(time(at))
            }
        } else {
            match hover {
                Some(Mute | Volume) => {
                    Some(format!("{}   {}%", text("toolbar.volume"), self.volume))
                }
                Some(Browse) => Some("Browse replays".into()),
                Some(Settings) => Some(text("toolbar.settings").into()),
                Some(SeekBackward) => Some(text("toolbar.previous_turn").into()),
                Some(SeekForward) => Some(text("toolbar.next_turn").into()),
                Some(GraphicsMenu) => Some(text("toolbar.graphics").into()),
                Some(GraphicsPackChoice) => Some(text("toolbar.graphics_reload_hint").into()),
                Some(TakeOver) if local => Some(text("toolbar.return").into()),
                Some(Play) => Some(
                    text(if self.ended {
                        "toolbar.restart"
                    } else if self.playback_paused {
                        "toolbar.play"
                    } else {
                        "toolbar.pause"
                    })
                    .into(),
                ),
                _ => None,
            }
        };
        if let Some(tip) = tip {
            let width = (tip.chars().count() as i32 * 8 + 22).min(w - 16);
            let left = (mx - width / 2).clamp(8, w - width - 8);
            rounded(dc, left, t - 38, width, 32, 7, CONTROL_SURFACE_COLOR);
            label(dc, left, t - 38, width, &tip, PAPER);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn turn_start_has_no_minute_padding() {
        assert_eq!(turn_time(17366), "5:47");
        assert_eq!(turn_time(1552), "0:31");
        assert_eq!(turn_time(30000), "10:00");
    }
    #[test]
    fn extrapolation_slider_covers_each_millisecond() {
        let popup = Popup::extrapolation(35);
        let (start, width) = popup.track(800);
        for ms in 0..=ow_viewer::MAX_EXTRAPOLATION_MS {
            let x = start + width * i32::from(ms) / i32::from(ow_viewer::MAX_EXTRAPOLATION_MS);
            assert_eq!(popup.slider_ms(800, x), ms);
        }
        assert_eq!(popup.slider_ms(800, start - 10), 0);
        assert_eq!(popup.slider_ms(800, start + width + 10), 50);
        assert_eq!(
            popup.hit(800, 600, start + width * 35 / 50, 440),
            Some(ExtrapolationSlider(35))
        );
    }
    #[test]
    fn layout_and_input_agree() {
        for w in 304..=1400 {
            for local in [true, false] {
                assert!(
                    buttons(w, local)
                        .windows(2)
                        .any(|pair| pair[0].0 == Browse && pair[1].0 == TakeOver)
                );
                let mut right = 0;
                for (a, x, b) in buttons(w, local) {
                    assert!(x >= right && x + b <= w, "{w} {a:?}: {x} {b} after {right}");
                    assert_eq!(toolbar_action_at([x + b / 2, 165], w, 100, local), Some(a));
                    if let Some(menu) = menu_for(a) {
                        let split = x + b - arrow_width(b);
                        assert_eq!(toolbar_action_at([split - 1, 165], w, 100, local), Some(a));
                        assert_eq!(toolbar_action_at([split, 165], w, 100, local), Some(menu));
                        assert_eq!(
                            toolbar_action_at([x + b - 1, 165], w, 100, local),
                            Some(menu)
                        );
                    }
                    right = x + b;
                }
            }
            let (x, b) = volume(w);
            assert_eq!((volume_at(w, x - 20), volume_at(w, x + b + 20)), (0, 100));
        }
    }
}
