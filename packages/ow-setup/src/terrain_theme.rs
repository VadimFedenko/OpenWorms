// SPDX-License-Identifier: 0BSD
//! Functional stock terrain footprints and their neutral presentation colours.
use ow_sim::landgen::{Anchor, Picture, TerrainDecoration, TerrainThemeGraphics};

pub(crate) struct TerrainFootprint {
    picture: Picture,
    neutral_rgb: [u8; 3],
}

impl TerrainFootprint {
    pub(crate) fn new(picture: Picture, neutral_rgb: [u8; 3]) -> Self {
        Self {
            picture,
            neutral_rgb,
        }
    }

    fn paint(mut self, palette: &mut Vec<[u8; 3]>) -> Picture {
        let colour = crate::land::register(palette, self.neutral_rgb);
        for pixel in &mut self.picture.pixels {
            if *pixel != 0 {
                *pixel = colour;
            }
        }
        self.picture
    }
}

pub struct TerrainObjectAsset {
    pub image: TerrainFootprint,
    pub anchor: Anchor,
    pub weight: i32,
    pub behind: bool,
    pub reserve: bool,
    pub stamp_collision: bool,
    pub stamp_display: bool,
}

#[derive(Default)]
pub struct TerrainThemeAssets {
    pub texture: Option<TerrainFootprint>,
    pub soil: Option<TerrainFootprint>,
    pub grass: Option<TerrainFootprint>,
    pub left_bridge: Option<TerrainFootprint>,
    pub bridge: Option<TerrainFootprint>,
    pub right_bridge: Option<TerrainFootprint>,
    pub objects: Vec<TerrainObjectAsset>,
}

impl TerrainThemeAssets {
    pub(crate) fn build(
        self,
        classic: bool,
        with_bridges: bool,
        mut palette: Vec<[u8; 3]>,
    ) -> TerrainThemeGraphics {
        // Preserve the registration order used by the archive loader.
        let mut bind = |image: Option<TerrainFootprint>| image.map(|art| art.paint(&mut palette));
        let texture = if classic { bind(self.texture) } else { None };
        let soil = bind(self.soil);
        let grass = bind(self.grass);
        let (left_bridge_sprite, bridge, right_bridge_sprite) = if with_bridges {
            (
                bind(self.left_bridge),
                bind(self.bridge),
                bind(self.right_bridge),
            )
        } else {
            (None, None, None)
        };
        let mut objects = Vec::new();
        if classic {
            for object in self.objects {
                let mut decoration = TerrainDecoration::from_art(
                    object.image.paint(&mut palette),
                    object.anchor,
                    object.weight,
                );
                decoration.behind = object.behind;
                decoration.reserve = object.reserve;
                decoration.stamp_collision = object.stamp_collision;
                decoration.stamp_display = object.stamp_display;
                let mirrored = decoration.mirrored();
                objects.extend([decoration, mirrored]);
            }
        }
        TerrainThemeGraphics {
            texture,
            soil,
            grass,
            left_bridge_sprite,
            bridge,
            right_bridge_sprite,
            objects,
            palette,
        }
    }
}
