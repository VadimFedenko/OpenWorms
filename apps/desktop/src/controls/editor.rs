// SPDX-License-Identifier: 0BSD
use super::*;
use ow_bindings::{Chord, Command, Command::Interpolation};

#[derive(Default)]
pub struct Editor {
    pub local: bool,
    scroll: usize,
    expanded: Option<Command>,
    pub capture: Option<(Command, usize)>,
    pub modifier: Option<Chord>,
    pub swap: Option<(Bindings, ow_bindings::SwapPreview)>,
    pub message: String,
}

enum Row<'a> {
    Heading(&'static str),
    Action(Command, &'a str, usize),
    Slot(Command, usize, String),
}

struct Layout {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    visible: usize,
    first: usize,
}

impl Layout {
    fn new(w: i32, top: i32, count: usize, scroll: usize) -> Self {
        let width = (w / 2).clamp(480, 820).min((w - 24).max(1));
        let height = if width < 440 {
            72
        } else if width < 590 {
            52
        } else {
            40
        };
        let visible = ((top - 112) / height).max(1) as usize;
        Self {
            x: (w - width) / 2,
            y: ((top - 88 - visible as i32 * height) / 2).max(0),
            width,
            height,
            visible,
            first: scroll.min(count.saturating_sub(visible)),
        }
    }
}

impl Editor {
    pub fn new(local: bool) -> Self {
        Self {
            local,
            ..Self::default()
        }
    }

    pub fn cancel(&mut self) {
        self.swap = None;
        self.capture = None;
        self.modifier = None;
        self.message.clear();
    }

    fn rows<'a>(&self, bindings: &'a Bindings, lang: &ow_scene::Language) -> Vec<Row<'a>> {
        let mut rows = Vec::new();
        let mut last = None;
        for (group, action, keys, count) in bindings.grouped(self.local) {
            if last != Some(group) {
                rows.push(Row::Heading(group));
                last = Some(group);
            }
            rows.push(Row::Action(action, keys, count));
            if self.expanded == Some(action) {
                for (i, key) in bindings
                    .indexed_hints(action, self.local, lang)
                    .into_iter()
                    .enumerate()
                {
                    rows.push(Row::Slot(action, i, key));
                }
            }
        }
        rows
    }

    pub fn scroll(
        &mut self,
        bindings: &Bindings,
        lang: &ow_scene::Language,
        size: (i32, i32),
        up: bool,
    ) {
        let count = self.rows(bindings, lang).len();
        let layout = Layout::new(size.0, size.1, count, self.scroll);
        let step = layout.visible.min(3);
        self.scroll = if up {
            layout.first.saturating_sub(step)
        } else {
            (layout.first + step).min(count.saturating_sub(layout.visible))
        };
    }

    /// A right click requests a reset of just this action.
    pub fn click(
        &mut self,
        bindings: &Bindings,
        lang: &ow_scene::Language,
        size: (i32, i32),
        point: (i32, i32),
        primary: bool,
    ) -> Option<Command> {
        let rows = self.rows(bindings, lang);
        let l = Layout::new(size.0, size.1, rows.len(), self.scroll);
        let (x, y) = (point.0 - l.x, point.1 - l.y);
        if !(0..l.width).contains(&x) {
            return None;
        }
        if (0..40).contains(&y) && primary {
            *self = Self::new(x < l.width / 2);
            return None;
        }
        if !(44..44 + l.visible as i32 * l.height).contains(&y) {
            return None;
        }
        let index = l.first + ((y - 44) / l.height) as usize;
        self.cancel();
        match rows.get(index)? {
            Row::Heading(_) => (),
            Row::Action(action, ..) | Row::Slot(action, _, _) if !primary => return Some(*action),
            Row::Slot(action, i, _) => self.capture = Some((*action, *i)),
            Row::Action(action, _, count) => {
                if *count > 1 {
                    if self.expanded == Some(*action) {
                        self.expanded = None;
                    } else {
                        self.expanded = Some(*action);
                        self.scroll = self
                            .rows(bindings, lang)
                            .iter()
                            .position(|row| matches!(row,Row::Action(a,..) if a==action))
                            .unwrap_or(0);
                        self.message = lang.text("controls.choose").into();
                    }
                } else {
                    self.capture = Some((*action, 0));
                }
            }
        }
        None
    }

    fn swap_layout((w, top): (i32, i32)) -> (Layout, i32, i32) {
        let mut layout = Layout::new(w, top, 0, 0);
        let row_height = ((top - 96) / 2).clamp(52, 80);
        let height = 96 + 2 * row_height;
        layout.y = ((top - height) / 2).max(0);
        (layout, row_height, height)
    }

    pub fn swap_hit(&self, size: (i32, i32), point: (i32, i32)) -> Option<bool> {
        let (l, _, height) = Self::swap_layout(size);
        let buttons = l.y + height - 50;
        let x = point.0 - l.x;
        if !(buttons..buttons + 36).contains(&point.1) {
            return None;
        }
        if (12..l.width / 2 - 4).contains(&x) {
            Some(false)
        } else if (l.width / 2 + 4..l.width - 12).contains(&x) {
            Some(true)
        } else {
            None
        }
    }

    fn draw_swap(
        &self,
        dc: HDC,
        ui: &ReplayControlOverlay<'_>,
        preview: &ow_bindings::SwapPreview,
    ) {
        let lang = ui.language;
        let (l, rh, height) = Self::swap_layout((ui.width, ui.top));
        let (x, w, y) = (l.x, l.width, l.y);
        let buttons = y + height - 50;
        rounded(dc, x - 1, y - 1, w + 2, height + 2, 10, 0x526581);
        rounded(dc, x, y, w, height, 9, PANEL_BACKGROUND_COLOR);
        label(dc, x, y + 5, w, lang.text("controls.swap_title"), 0x98caff);
        for i in 0..2 {
            let row = y + 40 + i as i32 * rh;
            rounded(dc, x + 10, row, w - 20, rh - 4, 6, CONTROL_SURFACE_COLOR);
            description_label(dc, x + 22, row, w - 44, rh - 36, &preview.actions[i]);
            for (j, key) in [&preview.keys[i], &preview.keys[1 - i]]
                .into_iter()
                .enumerate()
            {
                let kw = key_width(dc, key).min(w / 2 - 38);
                let left = if j == 0 {
                    x + w / 2 - kw - 16
                } else {
                    x + w / 2 + 16
                };
                keycap(dc, left, row + rh - 34, kw, key);
            }
            label(dc, x + w / 2 - 16, row + rh - 38, 32, "→", PAPER);
        }
        let hover = self.swap_hit((ui.width, ui.top), ui.mouse);
        for (confirm, left, action, key) in [
            (false, x + 12, "controls.cancel", "control_key.escape"),
            (true, x + w / 2 + 4, "controls.swap", "control_key.enter"),
        ] {
            let bw = w / 2 - 16;
            let color = match (confirm, hover == Some(confirm)) {
                (true, true) => 0x3476b5,
                (true, false) => 0x245888,
                (false, true) => 0x374155,
                (false, false) => CONTROL_SURFACE_COLOR,
            };
            rounded(dc, left, buttons, bw, 36, 6, color);
            let kw = key_width(dc, lang.text(key));
            let tw = bar::text_pixels(dc, lang.text(action)).min((bw - kw - 12).max(0));
            let start = left + (bw - kw - tw - 8) / 2;
            keycap(dc, start, buttons + 6, kw, lang.text(key));
            label(
                dc,
                start + kw + 8,
                buttons + 2,
                tw,
                lang.text(action),
                PAPER,
            );
        }
    }

    pub(super) fn draw(&self, dc: HDC, ui: &ReplayControlOverlay<'_>) {
        let lang = ui.language;
        if let Some((_, preview)) = &self.swap {
            return self.draw_swap(dc, ui, preview);
        }
        let rows = self.rows(ui.bindings, lang);
        let l = Layout::new(ui.width, ui.top, rows.len(), self.scroll);
        let (x, w) = (l.x, l.width);
        let blue = 0x8bcaff;
        let bottom = l.y + 44 + l.visible as i32 * l.height;
        rounded(dc, x - 1, l.y - 1, w + 2, bottom - l.y + 46, 10, 0x404858);
        rounded(dc, x, l.y, w, bottom - l.y + 44, 9, PANEL_BACKGROUND_COLOR);
        for (local, key, left) in [
            (true, "controls.gameplay", x),
            (false, "controls.replay", x + w / 2),
        ] {
            let active = local == self.local;
            if active {
                rounded(dc, left + 6, l.y + 6, w / 2 - 12, 32, 6, 0x254466);
            }
            label(
                dc,
                left,
                l.y + 6,
                w / 2,
                lang.text(key),
                if active { PAPER } else { DIM },
            );
        }
        for (i, row) in rows.iter().skip(l.first).take(l.visible).enumerate() {
            let y = l.y + 44 + i as i32 * l.height;
            let (action, slot, keys, multi) = match row {
                Row::Heading(key) => {
                    let title = lang.text(key);
                    let line = (w - bar::text_pixels(dc, title)) / 2 - 28;
                    rect(dc, x + 16, y + l.height / 2, line, 1, 0x323d4b);
                    rect(dc, x + w - 16 - line, y + l.height / 2, line, 1, 0x323d4b);
                    label(dc, x, y + (l.height - 32) / 2, w, title, blue);
                    continue;
                }
                Row::Action(action, keys, count) => (
                    *action,
                    None,
                    ow_bindings::display_binding(keys, lang),
                    *count > 1,
                ),
                Row::Slot(action, n, keys) => (*action, Some(*n), keys.clone(), false),
            };
            let selected = self.capture == Some((action, slot.unwrap_or(0)))
                && (slot.is_some() || self.expanded != Some(action));
            let hover = (x..x + w).contains(&ui.mouse.0) && (y..y + l.height).contains(&ui.mouse.1);
            let fill = if selected {
                0x215589
            } else if hover {
                0x343d4c
            } else if slot.is_some() {
                0x192331
            } else {
                CONTROL_SURFACE_COLOR
            };
            rounded(dc, x + 8, y + 1, w - 16, l.height - 3, 5, fill);
            let id = if action == Interpolation {
                if ui.interpolation_enabled {
                    "help.action.interpolation_on".into()
                } else {
                    "help.action.interpolation_off".into()
                }
            } else {
                action.description_key()
            };
            let description = lang.text(&id);
            let description = if let Some(n) = slot {
                format!("#{}   {}", n + 1, description)
            } else {
                description.to_owned()
            };
            let key = if selected {
                lang.text("controls.waiting")
            } else {
                &keys
            };
            let narrow = w < 440;
            let limit = if narrow { w - 60 } else { w * 2 / 5 };
            let right = x + w - if multi { 42 } else { 20 };
            let ky = y + if narrow { 42 } else { (l.height - 24) / 2 - 1 };
            let used = shortcut(dc, right, ky, limit, key);
            if multi {
                let arrow = if self.expanded == Some(action) {
                    "▴"
                } else {
                    "▾"
                };
                label(dc, x + w - 40, ky - 4, 28, arrow, blue);
            }
            let width = if narrow {
                w - 40
            } else {
                right - used - x - 32
            };
            let h = if narrow { 40 } else { l.height - 2 };
            description_label(dc, x + 20, y, width, h, &description);
        }
        if rows.len() > l.visible {
            let track = l.visible as i32 * l.height;
            let thumb = (track * l.visible as i32 / rows.len() as i32).max(8);
            rect(
                dc,
                x + w - 5,
                l.y + 44 + (track - thumb) * l.first as i32 / (rows.len() - l.visible) as i32,
                3,
                thumb,
                DIM,
            );
        }
        let hint = if !self.message.is_empty() {
            &self.message
        } else if self.capture.is_some() {
            lang.text("controls.capture")
        } else {
            lang.text("controls.edit")
        };
        wrapped_label(
            dc,
            x + 4,
            bottom + 7,
            w - 8,
            36,
            hint,
            if !self.message.is_empty() && self.capture.is_some() {
                0xffbc82
            } else if self.capture.is_some() {
                blue
            } else {
                PAPER
            },
        );
    }
}

// Use separate faces for modifiers. Long alternative lists expand on click.
fn shortcut(dc: HDC, right: i32, y: i32, limit: i32, keys: &str) -> i32 {
    let parts: Vec<_> = keys
        .split(" + ")
        .map(|part| (part, key_width(dc, part)))
        .collect();
    let width = parts.iter().map(|(_, w)| *w + 16).sum::<i32>() - 16;
    if width > limit || keys.contains(" | ") {
        let w = key_width(dc, keys).min(limit);
        keycap(dc, right - w, y, w, keys);
        return w;
    }
    let mut x = right - width;
    for (i, (part, w)) in parts.into_iter().enumerate() {
        if i > 0 {
            label(dc, x, y - 4, 16, "+", DIM);
            x += 16;
        }
        keycap(dc, x, y, w, part);
        x += w;
    }
    width
}

fn description_label(dc: HDC, x: i32, y: i32, w: i32, h: i32, text: &str) {
    let mut bounds = RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    };
    let text: Vec<_> = text.encode_utf16().collect();
    let flags = DT_LEFT | DT_WORDBREAK | DT_NOPREFIX | DT_END_ELLIPSIS;
    unsafe {
        let mut measure = bounds;
        let height = DrawTextW(
            dc,
            text.as_ptr(),
            text.len() as i32,
            &mut measure,
            flags | DT_CALCRECT,
        );
        bounds.top += ((h - height) / 2).max(0);
        SetTextColor(dc, color(PAPER));
        DrawTextW(dc, text.as_ptr(), text.len() as i32, &mut bounds, flags);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Command::{MoveLeft, WeaponGroup};
    use ow_scene::Language;

    #[test]
    fn each_active_action_is_listed_once() {
        let bindings = Bindings::from_source(None).unwrap();
        for local in [false, true] {
            let editor = Editor::new(local);
            let rows = editor.rows(&bindings, Language::english());
            let mut shown = rows
                .iter()
                .filter_map(|row| match row {
                    Row::Action(a, ..) => Some(a.key()),
                    _ => None,
                })
                .collect::<Vec<_>>();
            let mut expected = bindings.help(local).map(|(key, _)| key).collect::<Vec<_>>();
            shown.sort();
            expected.sort();
            assert_eq!(shown, expected);
        }
    }

    #[test]
    fn swap_buttons_use_the_preview_bounds() {
        let e = Editor::default();
        for size in [(320, 115), (900, 600), (1920, 960)] {
            let (l, _, h) = Editor::swap_layout(size);
            let y = l.y + h - 32;
            assert!(y < size.1 + TOOLBAR_HEIGHT_PX);
            assert_eq!(e.swap_hit(size, (l.x + l.width / 4, y)), Some(false));
            assert_eq!(e.swap_hit(size, (l.x + 3 * l.width / 4, y)), Some(true));
            assert_eq!(e.swap_hit(size, (l.x + l.width / 2, y)), None);
        }
    }

    #[test]
    fn switch_tabs_click_cancel_and_reset() {
        let bindings = Bindings::from_source(None).unwrap();
        let lang = Language::english();
        let mut editor = Editor::new(false);
        let size = (1280, 720);
        let l = Layout::new(size.0, size.1, 100, 0);
        assert_eq!(l.width, 640);
        let at = |i| (l.x + 80, l.y + 44 + i * l.height + 12);
        editor.click(&bindings, lang, size, (l.x + 80, l.y + 20), true);
        editor.click(&bindings, lang, size, at(1), true);
        assert_eq!(editor.capture, Some((MoveLeft, 0)));
        editor.cancel();
        assert!(editor.capture.is_none());
        assert_eq!(
            editor.click(&bindings, lang, size, at(1), false),
            Some(MoveLeft)
        );
        editor.click(&bindings, lang, size, at(10), true);
        assert_eq!(editor.expanded, Some(WeaponGroup));
        editor.click(&bindings, lang, size, at(2), true);
        assert_eq!(editor.capture, Some((WeaponGroup, 1)));
    }
}
