// SPDX-License-Identifier: 0BSD
//! Local W:A artwork. No handles into the simulation are kept between draws.
mod artwork;
mod entities;
mod hud;
mod indexed_recipe;
mod sprites;
mod terrain;

use crate::{GraphicsPack, PackSource, UiPack, Viewport, raster::SpriteCanvas};
pub use artwork::ArtworkBindings;
use hud::IndexedHud;
pub use indexed_recipe::IndexedRecipe;
use indexed_recipe::{IndexedLayer, SpriteBindings};
use ow_scene::Scene;
use std::io;
pub use terrain::{LandscapeStyle, PaintedForeground};

/// One decoded set of presentation resources for a match.
pub struct IndexedScene {
    resources: std::sync::Arc<()>,
    name: String,
    interpolate: bool,
    inventory: bool,
    layers: Vec<IndexedLayer>,
    bindings: SpriteBindings,
    sprites: sprites::Sprites,
    trajectories: entities::Trajectories,
    terrain: terrain::Terrain,
    ui: Box<IndexedHud>,
    palette: Vec<[u8; 3]>,
    foreground_palette_offset: u8,
}

impl IndexedScene {
    fn world(&mut self, canvas: &mut SpriteCanvas<'_>, view: Viewport, scene: &Scene<'_>) {
        for &layer in &self.layers {
            match layer {
                IndexedLayer::IndexedTerrain => {
                    self.terrain.draw(canvas, view, scene, &self.sprites)
                }
                IndexedLayer::FrontWater => self.terrain.draw_front(canvas, view, scene),
                layer => {
                    let part = match layer {
                        IndexedLayer::Effects => entities::Layer::Effects,
                        IndexedLayer::Ropes => entities::Layer::Ropes,
                        IndexedLayer::Bodies => entities::Layer::Bodies(1),
                        IndexedLayer::Markers => entities::Layer::Markers,
                        _ => unreachable!(),
                    };
                    if matches!(layer, IndexedLayer::Bodies) {
                        entities::draw_layer(
                            entities::Layer::Bodies(0),
                            &self.sprites,
                            &self.bindings,
                            &mut self.trajectories,
                            canvas,
                            view,
                            scene,
                        );
                        self.ui.world_labels(canvas, scene, view);
                    }
                    entities::draw_layer(
                        part,
                        &self.sprites,
                        &self.bindings,
                        &mut self.trajectories,
                        canvas,
                        view,
                        scene,
                    );
                }
            }
        }
        crate::match_hud::atmosphere(canvas, scene);
    }
    /// Select the decorated sky, distant scenery and rear water layers.
    /// The low-detail W:A replay setting keeps only the foreground.
    pub fn with_background(mut self, enabled: bool) -> Self {
        self.terrain.background = enabled;
        self
    }

    pub fn from_recipe(
        source: &dyn PackSource,
        style: &LandscapeStyle,
        recipe: IndexedRecipe,
    ) -> io::Result<Self> {
        let ui = IndexedHud::load_artwork_with_icons(
            source,
            &recipe.artwork,
            &recipe.icons,
            &recipe.hud,
        )
        .ok_or_else(|| io::Error::other("Selected indexed HUD requires a readable font archive"))?;
        // Surface layers and animated objects must use the same water archive.
        let water = style.water(source, &recipe.artwork);
        let water = water
            .as_deref()
            .and_then(|bytes| ow_formats::dir::WaDirArchive::parse(bytes).ok());
        Ok(Self {
            resources: Default::default(),
            name: recipe.name,
            interpolate: recipe.interpolation,
            inventory: recipe.inventory,
            layers: recipe.layers,
            bindings: recipe.bindings,
            sprites: sprites::Sprites::load(source, water.as_ref(), &recipe.artwork)?,
            trajectories: Default::default(),
            terrain: terrain::Terrain::load(
                source,
                style,
                water.as_ref(),
                &recipe.artwork,
                recipe.fallback_palette,
            ),
            ui: Box::new(ui),
            palette: style.palette.clone(),
            foreground_palette_offset: style.foreground_palette_offset,
        })
    }
}

impl GraphicsPack for IndexedScene {
    fn weapon_at(&self, x: i32, y: i32) -> Option<i32> {
        self.ui.weapon_at(x, y)
    }
    fn hud_feedback(&self) -> crate::HudFeedback {
        self.ui.hud_feedback()
    }
    fn hud_size(&self, view: Viewport) -> (usize, usize) {
        self.ui.hud_size(view)
    }
    fn name(&self) -> &str {
        &self.name
    }

    fn interpolates(&self) -> bool {
        self.interpolate
    }
    fn show_inventory_by_default(&self) -> bool {
        self.inventory
    }
    fn set_background(&mut self, enabled: bool) {
        self.terrain.background = enabled;
    }
    fn draw(&mut self, scene: &Scene<'_>, view: Viewport, pixels: &mut [u32]) {
        let Some(len) = view.width.checked_mul(view.height) else {
            return;
        };
        if len == 0 || len > i32::MAX as usize || pixels.len() < len || view.zoom_256 <= 0 {
            return;
        }
        let mut canvas =
            SpriteCanvas::new(view.width as i32, view.height as i32, &mut pixels[..len]);
        self.world(&mut canvas, view, scene);
        if view.hud {
            self.ui.draw_hud(scene, view, &mut pixels[..len]);
        }
        crate::match_hud::transition(
            &mut SpriteCanvas::new(view.width as i32, view.height as i32, &mut pixels[..len]),
            scene,
        );
    }

    fn record(&mut self, scene: &Scene<'_>, view: Viewport, canvas: &mut crate::Canvas) {
        canvas.clear();
        canvas.use_resources(&self.resources);
        if view.width == 0 || view.height == 0 || view.zoom_256 <= 0 {
            return;
        }
        self.world(&mut SpriteCanvas::recording(view, canvas), view, scene);
        canvas.finish_world();
        if view.hud && !self.ui.record_hud(scene, view, canvas) {
            // Third-party panels may only implement the software API.
            self.draw(scene, view, canvas.image(view));
            return;
        }
        crate::match_hud::transition(&mut SpriteCanvas::recording(view, canvas), scene);
    }

    fn replay_end(
        &self,
        view: Viewport,
        commands: Option<&mut crate::Canvas>,
        pixels: &mut [u32],
        caption: &str,
        amount: u32,
    ) {
        let amount = amount.min(256);
        if let Some(mut surface) = crate::replay_end_surface(view, commands, pixels, amount) {
            self.ui.replay_end_caption(&mut surface, caption, amount);
        }
    }

    fn reset(&mut self) {
        self.terrain.reset();
        self.trajectories.clear();
        self.ui.reset();
    }

    fn mapshot(&self, scene: &Scene<'_>) -> Result<Vec<u8>, crate::MapshotError> {
        // A mapshot has a local palette, not the match's reserved indices.
        let skip = self.foreground_palette_offset;
        let colours = self.palette.get(usize::from(skip)..).unwrap_or_default();
        crate::Mapshot::indexed(
            scene.width as usize,
            scene.height as usize,
            colours,
            |x, y| {
                if scene.solid(x, y) {
                    self.terrain
                        .foreground_palette_index_at(scene, x, y)
                        .saturating_sub(skip)
                        .max(1)
                } else {
                    0
                }
            },
        )
    }
}
