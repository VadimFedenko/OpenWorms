// SPDX-License-Identifier: 0BSD
use super::*;
const GAP: i32 = 16;
const MENU: u32 = 0x21232a;

fn custom_title(file: &str) -> Option<&str> {
    let stem = Path::new(file).file_stem()?.to_str()?.trim();
    let dated = stem.as_bytes().get(..10).is_some_and(|date| {
        date.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            _ => c.is_ascii_digit(),
        })
    });
    (!dated && !stem.is_empty()).then_some(stem)
}

#[test]
fn title_uses_basename_and_only_checks_the_prefix() {
    assert_eq!(custom_title("2026-12-22 19.43.35 [Online].WAgame"), None);
    assert_eq!(custom_title("Cup/2012-01-03_test.WAgame"), None);
    assert_eq!(custom_title("Cup/Final.2.WAgame"), Some("Final.2"));
    assert_eq!(
        custom_title("Финал 2015-03-20.WAgame"),
        Some("Финал 2015-03-20")
    );
}
pub(super) struct Layout {
    pub width: i32,
    pub max: f32,
    left: i32,
    cols: i32,
    row: i32,
    height: i32,
}
pub(super) fn thumb(h: i32, max: f32) -> i32 {
    ((h as f32 * h as f32 / (max + h as f32)) as i32)
        .max(28)
        .min(h)
}
impl Layout {
    pub fn new(w: i32, h: i32, n: usize) -> Self {
        let cols = match w {
            ..=650 => 1,
            651..=1010 => 2,
            1011..=1550 => 3,
            1551..=1969 => 4,
            1970..=2419 => 5,
            _ => 6,
        };
        let width = ((w - w / 14 + GAP) / cols - GAP).clamp(160, 610);
        let left = (w - (width + GAP) * cols + GAP) / 2;
        let row = width * 9 / 16 + 50;
        let max = (((n as i32 + cols - 1) / cols) * row + TOP - h).max(0) as f32;
        Self {
            width,
            max,
            left,
            cols,
            row,
            height: h,
        }
    }
    pub(super) fn tiles(
        &self,
        scroll: f32,
        n: usize,
        extra: i32,
    ) -> impl Iterator<Item = (usize, i32, i32)> + '_ {
        let scroll = scroll.round() as i32;
        let start = (scroll / self.row - extra).max(0) * self.cols;
        let end = (((scroll + self.height - TOP) / self.row + 1 + extra) * self.cols).min(n as i32);
        (start..end).map(move |k| {
            (
                k as usize,
                self.left + k % self.cols * (self.width + GAP),
                TOP + k / self.cols * self.row - scroll,
            )
        })
    }
    pub fn update(&self, d: &mut LibraryData, ui: &mut Ui) -> (bool, bool) {
        let n = d.shown.len();
        let mut keys = Vec::new();
        let (mx, my) = ui.mouse;
        let mut hot = None;
        for (i, x, y) in self.tiles(ui.scroll, n, 0) {
            let id = d.shown[i];
            keys.push(Key(id, self.width, 0));
            if !ui.menu
                && ui.scroll == ui.target
                && my >= TOP
                && (x..x + self.width).contains(&mx)
                && (y..y + self.row - 50).contains(&my)
            {
                hot = Some(id)
            }
        }
        let changed = hot != ui.hot;
        if changed {
            ui.hot = hot;
            ui.hover_since = hot.map(|_| Instant::now());
            ui.zoom = 0;
        }
        let old = ui.zoom;
        if let (Some(id), Some(since)) = (hot, ui.hover_since) {
            ui.zoom = (since.elapsed().as_millis() / 45).min(5) as u8;
            if ui.zoom > 0 {
                keys.insert(0, Key(id, self.width, ui.zoom))
            }
        }
        for (i, _, _) in self.tiles(ui.scroll, n, 2) {
            let k = Key(d.shown[i], self.width, 0);
            if !keys.contains(&k) {
                keys.push(k)
            }
        }
        let (ready, busy) = d.cache.schedule(&keys);
        (
            ready || changed || old != ui.zoom,
            busy || hot.is_some() && ui.zoom < 5,
        )
    }
}
fn count(n: usize) -> String {
    if n >= 1000 {
        format!("{},{:03}", n / 1000, n % 1000)
    } else {
        n.to_string()
    }
}
fn blit(dc: HDC, x: i32, y: i32, w: i32, h: i32, pixels: &[u32]) {
    if pixels.len() != (w * h) as usize {
        return;
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: tightly packed immutable BGRA data, used only during the copy.
    unsafe {
        StretchDIBits(
            dc,
            x,
            y,
            w,
            h,
            0,
            0,
            w,
            h,
            pixels.as_ptr().cast(),
            &info,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
    }
}
impl Library {
    pub fn paint(&self, dc: HDC, w: i32, h: i32) {
        if !self.active() {
            return;
        }
        let ui = &self.ui;
        let hover = self.hit();
        let mut hits = ui.hits.borrow_mut();
        hits.clear();
        // SAFETY: DC is borrowed only for this paint, restore clip and origin on exit.
        let saved = unsafe { SaveDC(dc) };
        unsafe {
            SetViewportOrgEx(dc, 0, self.offset, std::ptr::null_mut());
            IntersectClipRect(dc, 0, 0, w, h);
        }
        rect(dc, 0, 0, w, h, BG);
        let n = self.data.as_ref().map_or(0, |d| d.shown.len());
        let layout = Layout::new(w, h, n);
        let left = layout.left;
        let right = w - left;
        if let Some(d) = &self.data {
            let width = layout.width;
            let height = width * 9 / 16;
            for (i, x, y) in layout.tiles(ui.scroll, n, 0) {
                let id = d.shown[i];
                let r = &d.pack.rows[id];
                let zoom = if ui.hot == Some(id) { ui.zoom } else { 0 };
                if let Some(pixels) = (0..=zoom)
                    .rev()
                    .find_map(|z| d.cache.get(Key(id, width, z)))
                {
                    blit(dc, x, y, width, height, pixels);
                } else {
                    rounded(dc, x, y, width, height, 11, 0x191c24);
                    text(
                        dc,
                        [x, y, width, height],
                        &r.family,
                        20,
                        r.accent,
                        true,
                        true,
                    );
                }
                if !r.playable() {
                    let bw = (width / 4).clamp(78, 98);
                    let bh = (height / 10).clamp(19, 24);
                    let left = x + width / 45;
                    let top = y + height - bh - height / 45;
                    rounded(dc, left, top, bw, bh, 6, 0x20232b);
                    text(
                        dc,
                        [left, top, bw, bh],
                        "Unsupported",
                        if bw < 90 { 11 } else { 12 },
                        0xc5c9d3,
                        true,
                        true,
                    );
                }
                let area = [x, y.max(TOP), width, y + height + 32 - y.max(TOP)];
                hits.push((Hit::Tile(id), area));
                let bx = x + width - 43;
                let by = y + 9;
                let star = d.stars.contains(&r.file);
                let hot = hover == Some(Hit::Save(id));
                rounded(dc, bx, by, 32, 32, 8, if hot { 0x404552 } else { 0x20232e });
                let color = if star { ACCENT } else { 0xd6d9e3 };
                for k in 0i32..13 {
                    let len = 13 + (6 - k).abs() * 2 / 3;
                    rect(dc, bx + 10 + k, by + 7, 1, len, color);
                    if !star && (2..11).contains(&k) {
                        rect(
                            dc,
                            bx + 10 + k,
                            by + 9,
                            1,
                            len - 5,
                            if hot { 0x404552 } else { 0x20232e },
                        )
                    }
                }
                if by + 32 > TOP {
                    hits.push((Hit::Save(id), [bx, by.max(TOP), 32, by + 32 - by.max(TOP)]))
                }
                let custom = custom_title(&r.file);
                let (author, line) = match custom {
                    Some(title) => ("", title),
                    None => (r.quote.0.as_str(), r.quote.1.as_str()),
                };
                let mut dx = 3;
                if !author.is_empty() {
                    dx += text(
                        dc,
                        [x + dx, y + height + 2, width / 2, 32],
                        &format!("{author}:"),
                        15,
                        ACCENT,
                        true,
                        false,
                    )
                    .min(width / 2)
                        + 5;
                }
                text(
                    dc,
                    [x + dx, y + height + 2, width - dx - 2, 32],
                    line,
                    15,
                    if author.is_empty() && custom.is_none() {
                        DIM
                    } else {
                        WHITE
                    },
                    false,
                    false,
                );
            }
            if layout.max > 0. {
                let track = h - TOP;
                let thumb = thumb(track, layout.max);
                let y = TOP + ((track - thumb) as f32 * ui.scroll / layout.max) as i32;
                rounded(
                    dc,
                    w - 10,
                    y,
                    6,
                    thumb,
                    3,
                    if ui.drag { ACCENT } else { 0x515561 },
                );
                hits.push((Hit::Scroll, [w - 15, TOP, 15, track]));
            }
            if n == 0 {
                text(
                    dc,
                    [0, TOP, w, h - TOP],
                    if ui.saved && d.stars.is_empty() {
                        "No saved replays yet"
                    } else {
                        "No matching replays"
                    },
                    20,
                    DIM,
                    true,
                    true,
                );
            }
        } else if self.loading.is_some() {
            text(
                dc,
                [0, TOP, w, h - TOP],
                "Loading replays…",
                18,
                DIM,
                false,
                true,
            );
        }
        rect(dc, 0, 0, w, TOP, BG);
        let mut button = |key: Hit, area: [i32; 4], s: &str, active: bool| {
            let [x, y, a, b] = area;
            if key == Hit::Random && self.data.as_ref().is_none_or(|d| d.random.is_empty()) {
                button_surface(dc, area, 0x1b1d23, BG);
                text(dc, area, s, 14, 0x868b97, true, true);
                return;
            }
            let hot = Some(key) == hover;
            let fill = if active {
                if hot { 0xffffff } else { ACCENT }
            } else if matches!(key, Hit::Order(_)) {
                if hot { 0x464b58 } else { MENU }
            } else if hot {
                0x333743
            } else {
                0x21232a
            };
            button_surface(
                dc,
                [x, y, a, b],
                fill,
                if matches!(key, Hit::Order(_)) {
                    MENU
                } else {
                    BG
                },
            );
            if let Hit::Arrow(dir) = key {
                for k in -6i32..=6 {
                    rect(
                        dc,
                        x + a / 2 - 1 + dir * (3 - k.abs()),
                        y + b / 2 + k,
                        3,
                        1,
                        WHITE,
                    );
                }
            } else if matches!(key, Hit::Family(_) | Hit::All)
                && let Some((name, total)) = s.rsplit_once("   ")
            {
                let tw = text(dc, [0, 0, 1, 1], total, 13, DIM, false, false);
                text(
                    dc,
                    [x + 9, y, a - tw - 25, b],
                    name,
                    14,
                    if active { BG } else { WHITE },
                    true,
                    true,
                );
                text(
                    dc,
                    [x + a - tw - 12, y, tw + 2, b],
                    total,
                    13,
                    if active { 0x484e59 } else { DIM },
                    false,
                    false,
                );
            } else {
                text(dc, area, s, 14, if active { BG } else { WHITE }, true, true);
            }
            hits.push((key, area))
        };
        let narrow = w < 740;
        let bw = if narrow { 42 } else { 88 };
        let rw = if narrow { 74 } else { 146 };
        let sw = if narrow { 44 } else { 176 };
        let sx = left + bw + 9;
        let sort = right - rw - sw - 9;
        let search = sort - sx - 9;
        button(
            Hit::Back,
            [left, 16, bw, 43],
            if narrow { "←" } else { "←  Back" },
            false,
        );
        button(
            Hit::Random,
            [right - rw, 16, rw, 43],
            if narrow { "Random" } else { "Random replay" },
            true,
        );
        button(
            Hit::Sort,
            [sort, 16, sw, 43],
            if narrow { "Sort" } else { SORTS[ui.sort] },
            false,
        );
        if !narrow {
            // Fixed pixel geometry is independent of the font's symbol baseline.
            for k in -5i32..=5 {
                rect(
                    dc,
                    sort + sw - 20 + k,
                    36 + (if ui.menu { k.abs() } else { 5 - k.abs() }),
                    2,
                    2,
                    DIM,
                )
            }
            for (i, len) in [15, 11, 7].into_iter().enumerate() {
                rect(dc, sort + 13, 32 + i as i32 * 5, len, 2, WHITE)
            }
        }
        rounded(
            dc,
            sx,
            16,
            search,
            43,
            10,
            if ui.focus { ACCENT } else { 0x373942 },
        );
        rounded(dc, sx + 1, 17, search - 2, 41, 9, 0x0d0e12);
        let progress = self
            .data
            .as_ref()
            .filter(|d| d.total > d.pack.rows.len())
            .map(|d| {
                format!(
                    "Indexing {} / {} replays…",
                    count(d.pack.rows.len()),
                    count(d.total)
                )
            });
        let placeholder = if let Some(ref status) = progress {
            status.as_str()
        } else if narrow {
            "Search…"
        } else {
            "Search replays, players, schemes, chat…"
        };
        let label = if ui.query.is_empty() && !ui.focus {
            placeholder.to_owned()
        } else {
            format!("{}{}", ui.query, if ui.focus { "│" } else { "" })
        };
        text(
            dc,
            [sx + 13, 16, search - 42, 43],
            &label,
            15,
            if ui.focus || !ui.query.is_empty() {
                WHITE
            } else {
                DIM
            },
            false,
            false,
        );
        if let Some(d) = &self.data {
            let mut x = left;
            let count_label = format!("All   {}", count(d.total));
            let all = if narrow { 86 } else { 96 };
            button(
                Hit::All,
                [x, 72, all, 35],
                &count_label,
                !ui.saved && ui.tab.is_none(),
            );
            x += all + 7;
            let saved = if narrow { 59 } else { 82 };
            button(Hit::Saved, [x, 72, saved, 35], "Saved", ui.saved);
            x += saved + 7;
            button(Hit::Arrow(-1), [x, 72, 30, 35], "‹", false);
            x += 37;
            button(Hit::Arrow(1), [right - 30, 72, 30, 35], "›", false);
            for (i, (family, n)) in d.families.iter().enumerate().skip(ui.rail) {
                let label = format!("{family}   {}", count(*n));
                let width = text(dc, [0, 0, 1, 1], &label, 14, WHITE, true, false) + 24;
                let space = right - 37 - x;
                if space < width && i > ui.rail {
                    break;
                }
                button(
                    Hit::Family(i),
                    [x, 72, width.min(space), 35],
                    &label,
                    ui.tab == Some(i),
                );
                x += width + 8;
            }
        }
        if ui.menu {
            let mw = 180;
            let x = sort.min(right - mw);
            let mh = ((h - 76) / SORTS.len() as i32).clamp(16, 36);
            rounded(dc, x - 4, 61, mw + 8, mh * SORTS.len() as i32 + 9, 10, MENU);
            for (i, s) in SORTS.iter().enumerate() {
                button(
                    Hit::Order(i),
                    [x, 65 + i as i32 * mh, mw, mh],
                    s,
                    i == ui.sort,
                )
            }
        }
        hits.push((Hit::Search, [sx, 16, search, 43]));
        if !ui.query.is_empty() {
            let area = [sx + search - 35, 16, 35, 43];
            text(dc, area, "×", 19, DIM, false, true);
            hits.push((Hit::Clear, area))
        }
        if let Some(d) = &self.data
            && d.total > d.pack.rows.len()
        {
            rect(
                dc,
                left,
                TOP - 6,
                ((right - left) as usize * d.pack.rows.len() / d.total) as i32,
                2,
                ACCENT,
            );
        }
        if let Some((message, _)) = self.notice {
            let width = (w - 2 * left).min(400);
            let x = (w - width) / 2;
            let height = if width < 355 { 62 } else { 44 };
            let y = h - height - 20;
            rounded(dc, x - 1, y - 1, width + 2, height + 2, 11, 0x646a76);
            rounded(dc, x, y, width, height, 10, 0x252832);
            if width < 355
                && let Some((a, b)) = message.split_once(" by ")
            {
                text(dc, [x, y + 6, width, 24], a, 14, WHITE, true, true);
                text(
                    dc,
                    [x, y + 29, width, 24],
                    &format!("by {b}"),
                    14,
                    WHITE,
                    true,
                    true,
                );
            } else {
                text(dc, [x, y, width, height], message, 14, WHITE, true, true);
            }
            hits.push((Hit::Dismiss, [x, y, width, height]));
        } else if !self.error.is_empty() {
            rounded(dc, left, h - 60, w - left * 2, 48, 10, 0x502332);
            text(
                dc,
                [left, h - 60, w - left * 2, 48],
                &self.error,
                15,
                WHITE,
                true,
                true,
            );
        }
        unsafe {
            RestoreDC(dc, saved);
        }
    }
}
