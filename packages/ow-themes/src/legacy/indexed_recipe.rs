// SPDX-License-Identifier: 0BSD
//! Ordered drawing ingredients and resource bindings prepared once at activation.
use super::ArtworkBindings;
use ow_formats::sprite_registry::SpriteBank;
use serde::Deserialize;
use std::io;

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum IndexedLayer {
    IndexedTerrain,
    Effects,
    Ropes,
    Bodies,
    Markers,
    FrontWater,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Bank {
    Graphics,
    Water,
    Bungee,
}
impl From<Bank> for SpriteBank {
    fn from(bank: Bank) -> Self {
        match bank {
            Bank::Graphics => Self::Graphics,
            Bank::Water => Self::Water,
            Bank::Bungee => Self::Bungee,
        }
    }
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Binding {
    id: usize,
    pub names: String,
    pub bank: Bank,
    #[serde(default)]
    pub limit: u16,
    #[serde(default)]
    pub round: bool,
}

#[derive(Clone)]
pub(super) struct SpriteBindings {
    records: Vec<Option<Binding>>,
    pub shapes: crate::mask_recipe::Shapes,
    pub effects: crate::mask_recipe::Effects,
}
impl SpriteBindings {
    pub fn get(&self, id: usize) -> Option<&Binding> {
        self.records.get(id)?.as_ref()
    }
}
#[derive(Clone)]
pub(super) struct IconBindings(Vec<Option<String>>);
impl IconBindings {
    pub fn get(&self, id: usize) -> Option<&str> {
        self.0.get(id)?.as_deref()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Icon {
    id: usize,
    stem: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    id: String,
    name: String,
    interpolation: bool,
    inventory: bool,
    layers: Vec<IndexedLayer>,
    artwork: ArtworkBindings,
    hud: super::hud::HudStyle,
    fallback_palette: crate::mask_terrain::MaskColours,
    sprites: Vec<Binding>,
    fallback_shapes: crate::mask_recipe::Shapes,
    fallback_effects: crate::mask_recipe::Effects,
    icons: Vec<Icon>,
}

#[derive(Clone)]
pub struct IndexedRecipe {
    pub(super) artwork: ArtworkBindings,
    pub(super) hud: super::hud::HudStyle,
    pub(super) fallback_palette: crate::mask_terrain::MaskColours,
    pub(super) bindings: SpriteBindings,
    pub(super) icons: IconBindings,
    pub(super) layers: Vec<IndexedLayer>,
    pub(super) name: String,
    pub(super) interpolation: bool,
    pub(super) inventory: bool,
}

impl IndexedRecipe {
    pub fn from_toml(text: &str) -> io::Result<Self> {
        if text.len() > 64 * 1024 {
            return Err(io::Error::other("Graphics manifest too large"));
        }
        Self::from_manifest(toml::from_str(text).map_err(io::Error::other)?)
    }

    pub(crate) fn from_table(table: toml::Table) -> io::Result<Self> {
        Self::from_manifest(
            toml::Value::Table(table)
                .try_into()
                .map_err(io::Error::other)?,
        )
    }

    fn from_manifest(m: Manifest) -> io::Result<Self> {
        if m.version != 2
            || !(1..=48).contains(&m.id.len())
            || !(1..=80).contains(&m.name.trim().len())
            || !m
                .id
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
            || m.layers.first() != Some(&IndexedLayer::IndexedTerrain)
            || m.layers
                .iter()
                .enumerate()
                .any(|(i, l)| m.layers[..i].contains(l))
            || !m.hud.valid()
            || !m.fallback_shapes.valid()
            || !m.fallback_effects.valid()
            || m.sprites.is_empty()
            || m.sprites.len() > 1024
            || m.icons.len() > 71
        {
            return Err(io::Error::other("Invalid scene recipe"));
        }
        m.artwork.validate()?;
        let mut bindings: Vec<Option<Binding>> = (0..1024).map(|_| None).collect();
        for entry in m.sprites {
            let slot = bindings
                .get_mut(entry.id)
                .ok_or_else(|| io::Error::other("Sprite ID out of range"))?;
            if slot.is_some()
                || !entry.names.split('|').all(|name| {
                    (1..=128).contains(&name.len())
                        && !name.contains([':', '/', '\\'])
                        && name
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
                })
            {
                return Err(io::Error::other("Invalid sprite binding"));
            }
            *slot = Some(entry);
        }
        let mut icons = vec![None; 71];
        for entry in m.icons {
            let slot = icons
                .get_mut(entry.id)
                .ok_or_else(|| io::Error::other("Icon ID out of range"))?;
            if slot.is_some()
                || !(1..=32).contains(&entry.stem.len())
                || !entry
                    .stem
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                return Err(io::Error::other("Invalid inventory icon"));
            }
            *slot = Some(entry.stem);
        }
        Ok(Self {
            artwork: m.artwork,
            hud: m.hud,
            fallback_palette: m.fallback_palette,
            bindings: SpriteBindings {
                records: bindings,
                shapes: m.fallback_shapes,
                effects: m.fallback_effects,
            },
            icons: IconBindings(icons),
            layers: m.layers,
            name: m.name,
            interpolation: m.interpolation,
            inventory: m.inventory,
        })
    }
}
