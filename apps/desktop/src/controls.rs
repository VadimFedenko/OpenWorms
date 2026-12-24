// SPDX-License-Identifier: 0BSD
use super::bindings::Bindings;
use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::*};

pub const TOOLBAR_HEIGHT_PX: i32 = 92;
const PANEL_BACKGROUND_COLOR: u32 = 0x101115;
const CONTROL_SURFACE_COLOR: u32 = 0x21232a;
const PAPER: u32 = 0xf5f6fa;
pub(crate) const ACCENT: u32 = 0xe2e5eb;
const DIM: u32 = 0xa1a5b1;
const TRACK_MARGIN: i32 = 16;
mod bar;
mod editor;
pub use bar::{Popup, Track, toolbar_action_at, volume_at};
pub(crate) use bar::{button_surface, rounded};
pub use editor::Editor;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    TakeOver,
    Play,
    SeekBackward,
    SeekForward,
    Speed,
    GraphicsPackChoice,
    GraphicsMenu,
    Mapshot,
    Browse,
    Open,
    HelpOverlay,
    Settings,
    Volume,
    Mute,
    ChoosePack(usize),
    Import,
    Info,
    Hud,
    Detail,
    Smooth,
    Extrapolation,
    SetExtrapolation(u16),
    ExtrapolationSlider(u16),
    WormLabels,
    Extra,
    Inventory,
    Chat,
}

pub struct ReplayVersionBadge {
    details: [String; 3],
    rubberworm: bool,
}

impl ReplayVersionBadge {
    pub fn new(game: &ow_setup::LoadedReplay, language: &ow_scene::Language) -> Self {
        let replay = &game.replay;
        let rubberworm = game.rubberworm_detected();
        let header = &replay.header;
        let recorder_version_name = header.recorder_version_name();
        let logic = header.logic_version_name();
        let number = header.emulated_game_engine_version.to_string();
        let details = [
            recorder_version_name.map_or_else(
                || language.text("replay.version.recorder_unknown").to_owned(),
                |version| language.message("replay.version.recorder", &[("version", version)]),
            ),
            logic.map_or_else(
                || language.message("replay.version.logic_number", &[("logic", &number)]),
                |version| {
                    language.message(
                        "replay.version.logic",
                        &[("version", version), ("logic", &number)],
                    )
                },
            ),
            language.message(
                "replay.version.format",
                &[("number", &replay.replay_container_version.to_string())],
            ),
        ];
        Self {
            details,
            rubberworm,
        }
    }

    pub fn caption(game: &ow_setup::LoadedReplay, language: &ow_scene::Language) -> String {
        let header = &game.replay.header;
        let mut title = header.logic_version_name().map_or_else(
            || {
                language.message(
                    "replay.version.logic_number",
                    &[("logic", &header.emulated_game_engine_version.to_string())],
                )
            },
            |version| language.message("replay.version.logic_short", &[("version", version)]),
        );
        if game.rubberworm_detected() {
            title.push_str(" · ");
            title.push_str(language.text("replay.version.rubberworm"));
        }
        title
    }
    pub fn details(&self, language: &ow_scene::Language) -> String {
        let mut lines = self.details.join("\n");
        if self.rubberworm {
            lines.push('\n');
            lines.push_str(language.text("replay.version.rubberworm"));
        }
        lines
    }
}

pub struct ReplayControlOverlay<'a> {
    pub local_status: Option<&'a str>,
    pub can_take_over: bool,
    pub width: i32,
    pub top: i32,
    pub step: usize,
    pub timeline_steps: usize,
    pub timeline_exact: bool,
    pub target: Option<usize>,
    pub playback_paused: bool,
    pub ended: bool,
    pub speed: (u32, u32),
    pub pointer_locked: bool,
    pub inventory_cursor: Option<(i32, i32)>,
    pub graphics_name: &'a str,
    pub version: &'a ReplayVersionBadge,
    pub interpolation_enabled: bool,
    pub track: Track,
    pub volume: u32,
    pub popup: Option<&'a Popup>,
    pub sync_notice: Option<&'a str>,
    pub sync_warnings: usize,

    pub help: bool,
    pub editor: &'a Editor,
    pub bindings: &'a Bindings,
    pub viewer_notice: &'a str,
    pub language: &'a ow_scene::Language,
    pub mouse: (i32, i32),
}

pub fn time(ticks: usize) -> String {
    let seconds = ticks / 50;
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

fn speed_label((numerator, denominator): (u32, u32)) -> String {
    match (numerator, denominator) {
        (_, 1) => format!("{numerator}×"),
        (3, 2) => "1.5×".to_owned(),
        (1, 2) => "½×".to_owned(),
        (1, 4) => "¼×".to_owned(),
        _ => format!("{numerator}/{denominator}×"),
    }
}

fn color(rgb: u32) -> u32 {
    rgb.swap_bytes() >> 8
}

pub(crate) fn rect(dc: HDC, x: i32, y: i32, w: i32, h: i32, rgb: u32) {
    let area = RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    };
    unsafe {
        SetDCBrushColor(dc, color(rgb));
        FillRect(dc, &area, GetStockObject(DC_BRUSH));
    }
}
/// Blend the locked-player tint over the already rendered controls, in either
/// the GPU toolbar DIB or the software back buffer.
fn dim_toolbar(dc: HDC, width: i32, top: i32) {
    unsafe {
        let source = CreateCompatibleDC(dc);
        if source.is_null() {
            return;
        }
        let bitmap = CreateCompatibleBitmap(dc, 1, 1);
        if !bitmap.is_null() {
            let old = SelectObject(source, bitmap);
            if !old.is_null() {
                rect(source, 0, 0, 1, 1, 0x363c45);
                AlphaBlend(
                    dc,
                    0,
                    top,
                    width,
                    TOOLBAR_HEIGHT_PX,
                    source,
                    0,
                    0,
                    1,
                    1,
                    BLENDFUNCTION {
                        BlendOp: AC_SRC_OVER as u8,
                        BlendFlags: 0,
                        SourceConstantAlpha: 166,
                        AlphaFormat: 0,
                    },
                );
                SelectObject(source, old);
            }
            DeleteObject(bitmap);
        }
        DeleteDC(source);
    }
}

fn label(dc: HDC, x: i32, y: i32, w: i32, s: &str, rgb: u32) {
    if s.is_empty() {
        return;
    }
    let mut area = RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + 32,
    };
    let text: Vec<_> = s.encode_utf16().collect();
    unsafe {
        SetTextColor(dc, color(rgb));
        DrawTextW(
            dc,
            text.as_ptr(),
            text.len() as i32,
            &mut area,
            DT_VCENTER | DT_CENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
    }
}

/// Same 24px key face for the capture prompt and editable shortcuts.
fn key_width(dc: HDC, key: &str) -> i32 {
    (bar::text_pixels(dc, key) + 16).max(30)
}

fn keycap(dc: HDC, x: i32, y: i32, width: i32, key: &str) {
    bar::rounded(dc, x, y, width, 24, 4, 0x6b7482);
    bar::rounded(dc, x + 1, y + 1, width - 2, 22, 3, 0x19222f);
    label(dc, x, y - 4, width, key, PAPER);
}

fn wrapped_label(dc: HDC, x: i32, y: i32, w: i32, h: i32, s: &str, rgb: u32) {
    let mut area = RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    };
    let text: Vec<_> = s.encode_utf16().collect();
    unsafe {
        SetTextColor(dc, color(rgb));
        DrawTextW(
            dc,
            text.as_ptr(),
            text.len() as i32,
            &mut area,
            DT_CENTER | DT_WORDBREAK | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
    }
}

impl ReplayVersionBadge {
    pub fn timeline_right(&self, width: i32) -> i32 {
        width - TRACK_MARGIN
    }

    pub fn timeline_hit(&self, x: i32, y: i32, width: i32, top: i32) -> bool {
        (0..width).contains(&x) && (top..top + 26).contains(&y)
    }

    fn timeline_span(&self, width: i32) -> i32 {
        (self.timeline_right(width) - TRACK_MARGIN).max(1)
    }

    pub fn scrub(&self, x: i32, width: i32, timeline_steps: usize) -> usize {
        let range = self.timeline_span(width);
        ((x - TRACK_MARGIN).clamp(0, range) as u128 * timeline_steps as u128 / range as u128)
            as usize
    }
}

impl ReplayControlOverlay<'_> {
    pub fn draw(&self, dc: HDC) {
        let text = |key| self.language.text(key);
        let (w, t) = (self.width, self.top);
        let local = self.local_status.is_some();
        self.bar(dc);
        if self.pointer_locked {
            dim_toolbar(dc, w, t);
            let key = self
                .bindings
                .display_hint(
                    crate::bindings::Command::UnlockPointer,
                    local,
                    self.language,
                )
                .unwrap_or_default();
            let caption = text("toolbar.pointer_unlock");
            let gap = 8;
            let key_width = key_width(dc, &key).min((w - gap).max(1));
            let caption_width = bar::text_pixels(dc, caption).min((w - key_width - gap).max(0));
            let x = (w - key_width - gap - caption_width) / 2;
            let y = t + (TOOLBAR_HEIGHT_PX - 24) / 2;
            keycap(dc, x, y, key_width, &key);
            label(
                dc,
                x + key_width + gap,
                y - 4,
                caption_width,
                caption,
                PAPER,
            );
            if let Some((x, y)) = self.inventory_cursor {
                // A virtual cursor keeps the weapon panel usable under relative capture.
                use windows_sys::Win32::Foundation::POINT;
                let points = [
                    POINT { x, y },
                    POINT { x, y: y + 15 },
                    POINT {
                        x: x + 4,
                        y: y + 11,
                    },
                    POINT {
                        x: x + 8,
                        y: y + 17,
                    },
                    POINT {
                        x: x + 11,
                        y: y + 15,
                    },
                    POINT { x: x + 7, y: y + 9 },
                    POINT {
                        x: x + 14,
                        y: y + 9,
                    },
                ];
                unsafe {
                    let pen = SelectObject(dc, GetStockObject(BLACK_PEN));
                    let brush = SelectObject(dc, GetStockObject(WHITE_BRUSH));
                    Polygon(dc, points.as_ptr(), points.len() as i32);
                    SelectObject(dc, brush);
                    SelectObject(dc, pen);
                }
            }
        }
        if !self.viewer_notice.is_empty() {
            let size = 390.min(w - 40);
            rect(
                dc,
                (w - size) / 2,
                t - 103,
                size,
                39,
                PANEL_BACKGROUND_COLOR,
            );
            label(
                dc,
                (w - size) / 2,
                t - 100,
                size,
                self.viewer_notice,
                ACCENT,
            );
        }
        if self.help {
            self.editor.draw(dc, self);
        }
        if let Some(menu) = self.popup {
            menu.draw(dc, w, t, self.mouse);
        }
    }
}
