// SPDX-License-Identifier: 0BSD
//! Replaceable graphics, HUD for presenting a match.
//!
//! A pack draws from the game's read-only scene. The host resolves presentation
//! files independently of match setup. Replacing a pack does not change the
//! simulation's terrain, timing or checksums.
#![forbid(unsafe_code)]

const CHAT_WARNING: u32 = 0xd98080;

mod canvas;
mod chat;
mod match_hud;
pub mod menu;
pub use chat::chat_height;
pub mod contours;
pub mod external;
mod font;
mod hud_scale;
mod legacy;
pub mod mask_recipe;
mod mask_terrain;
mod raster;
mod shape_objects;
mod source;
mod text_hud;
mod worm_path;

pub use canvas::Canvas;
pub use legacy::{IndexedRecipe, IndexedScene, LandscapeStyle, PaintedForeground};
pub use ow_formats::mapshot::*;
pub use source::*;
use text_hud::TextHud;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewport {
    pub width: usize,
    pub height: usize,
    pub center: (i32, i32),
    pub zoom_256: i32,
    pub hud: bool,
    /// Explicit overlay scale. Zero keeps the pack's native layout policy.
    pub hud_percent: u16,
}

impl Viewport {
    pub fn screen(self, x: i32, y: i32) -> (i32, i32) {
        let project = |value: i32, center: i32, size: usize| {
            let offset = (i64::from(value) - i64::from(center)) * i64::from(self.zoom_256.max(1));
            (offset.div_euclid(256) + (size / 2) as i64) as i32
        };
        (
            project(x, self.center.0, self.width),
            project(y, self.center.1, self.height),
        )
    }

    pub fn world(self, x: i32, y: i32) -> (i32, i32) {
        let unproject = |value: i32, center: i32, size: usize| {
            let delta = (i64::from(value) - (size / 2) as i64) * 256;
            (i64::from(center) + delta.div_euclid(i64::from(self.zoom_256.max(1)))) as i32
        };
        (
            unproject(x, self.center.0, self.width),
            unproject(y, self.center.1, self.height),
        )
    }
}

/// Last rendered panel positions for hit testing and idle frame scheduling.
/// An absent progress value means the host can use the requested state directly.
#[derive(Default, Clone, Copy)]
pub struct HudFeedback {
    pub repaint: bool,
    pub inventory_dx: i32,
    /// Last rendered panel, in logical HUD pixels, right and bottom exclusive.
    pub inventory_bounds: Option<[i32; 4]>,
    pub chat_progress: Option<u16>,
    /// Sample the panel before drawing the world for the same frame.
    pub chat_motion: Option<chat::ChatMotion>,
    pub menu_layout: Option<menu::Layout>,
    pub menu_progress: Option<u16>,
}

/// Team labels, timers and other overlays, independent of world drawing.
pub trait UiPack {
    /// Weapon under the pointer in the last rendered HUD, in logical HUD pixels.
    fn weapon_at(&self, _x: i32, _y: i32) -> Option<i32> {
        None
    }
    fn hud_feedback(&self) -> HudFeedback {
        HudFeedback::default()
    }
    fn hud_size(&self, view: Viewport) -> (usize, usize) {
        (view.width, view.height)
    }
    fn record_hud(
        &mut self,
        _scene: &ow_scene::Scene<'_>,
        _view: Viewport,
        _canvas: &mut Canvas,
    ) -> bool {
        false
    }
    fn draw_hud(&mut self, scene: &ow_scene::Scene<'_>, view: Viewport, pixels: &mut [u32]);
    fn reset(&mut self) {}
}

/// Receives only a completed scene. Pixel format is 0x00RRGGBB, top row first.
pub trait GraphicsPack {
    /// Weapon under the pointer in the last rendered HUD, in logical HUD pixels.
    fn weapon_at(&self, _x: i32, _y: i32) -> Option<i32> {
        None
    }
    fn hud_feedback(&self) -> HudFeedback {
        HudFeedback::default()
    }
    fn hud_size(&self, view: Viewport) -> (usize, usize) {
        (view.width, view.height)
    }
    /// Packs can progressively replace their software image with ordered primitives.
    fn record(&mut self, scene: &ow_scene::Scene<'_>, view: Viewport, canvas: &mut Canvas) {
        self.draw(scene, view, canvas.image(view));
    }
    /// User-facing name owned by the pack, not by the active language.
    fn name(&self) -> &str;

    /// Opt in to fractional motion. Exact frames remain the default for
    /// hitbox inspection and packs that only present simulation ticks.
    fn interpolates(&self) -> bool {
        false
    }
    /// Initial preference only. The host can override it at any time.
    fn show_inventory_by_default(&self) -> bool {
        false
    }
    fn set_background(&mut self, _enabled: bool) {}
    fn draw(&mut self, scene: &ow_scene::Scene<'_>, view: Viewport, pixels: &mut [u32]);
    fn reset(&mut self);
    /// Composite the replay end screen over the completed frame.
    fn replay_end(
        &self,
        view: Viewport,
        commands: Option<&mut Canvas>,
        pixels: &mut [u32],
        caption: &str,
        amount: u32,
    ) {
        replay_end(view, commands, pixels, caption, amount);
    }
    fn mapshot(&self, scene: &ow_scene::Scene<'_>) -> Result<Vec<u8>, MapshotError> {
        Mapshot::encode(scene.width as usize, scene.height as usize, |x, y| {
            scene.solid(x, y)
        })
    }
}

impl GraphicsPack for Box<dyn GraphicsPack> {
    fn weapon_at(&self, x: i32, y: i32) -> Option<i32> {
        (**self).weapon_at(x, y)
    }
    fn hud_feedback(&self) -> HudFeedback {
        (**self).hud_feedback()
    }
    fn hud_size(&self, view: Viewport) -> (usize, usize) {
        (**self).hud_size(view)
    }
    fn record(&mut self, scene: &ow_scene::Scene<'_>, view: Viewport, canvas: &mut Canvas) {
        (**self).record(scene, view, canvas)
    }
    fn name(&self) -> &str {
        (**self).name()
    }

    fn interpolates(&self) -> bool {
        (**self).interpolates()
    }
    fn show_inventory_by_default(&self) -> bool {
        (**self).show_inventory_by_default()
    }
    fn set_background(&mut self, enabled: bool) {
        (**self).set_background(enabled)
    }
    fn draw(&mut self, scene: &ow_scene::Scene<'_>, view: Viewport, pixels: &mut [u32]) {
        (**self).draw(scene, view, pixels)
    }
    fn reset(&mut self) {
        (**self).reset()
    }
    fn replay_end(
        &self,
        view: Viewport,
        commands: Option<&mut Canvas>,
        pixels: &mut [u32],
        caption: &str,
        amount: u32,
    ) {
        (**self).replay_end(view, commands, pixels, caption, amount);
    }
    fn mapshot(&self, scene: &ow_scene::Scene<'_>) -> Result<Vec<u8>, MapshotError> {
        (**self).mapshot(scene)
    }
}

/// Composite the end screen after all world and HUD layers on either backend.
pub fn replay_end(
    view: Viewport,
    commands: Option<&mut Canvas>,
    pixels: &mut [u32],
    caption: &str,
    amount: u32,
) {
    let amount = amount.min(256);
    let Some(mut surface) = replay_end_surface(view, commands, pixels, amount) else {
        return;
    };
    let (w, h) = (surface.width, surface.height);
    let scale = (h / 120)
        .clamp(3, 10)
        .min((w * 9 / 10 / font::width(caption, 1).max(1)).max(1));
    let text = font::ellipsize(caption, ((w / scale + 1) / 6) as usize);
    let x = (w - font::width(&text, scale)) / 2;
    let y = (h - 7 * scale) / 2;
    font::draw_text(
        &mut surface,
        x,
        y,
        &text,
        scale,
        raster::mix(0, 0xffffff, amount),
    );
}

fn replay_end_surface<'a>(
    mut view: Viewport,
    commands: Option<&'a mut Canvas>,
    pixels: &'a mut [u32],
    amount: u32,
) -> Option<raster::SpriteCanvas<'a>> {
    if amount == 0 {
        return None;
    }
    let mut surface = if let Some(canvas) = commands {
        if let [_, w, h, _] = canvas.legacy_globals()
            && w > 0
            && h > 0
        {
            view.width = w as usize;
            view.height = h as usize;
        }
        raster::SpriteCanvas::recording(view, canvas)
    } else {
        raster::SpriteCanvas::new(view.width as i32, view.height as i32, pixels)
    };
    surface.tint([0, 0, surface.width, surface.height], 0, amount);
    Some(surface)
}
