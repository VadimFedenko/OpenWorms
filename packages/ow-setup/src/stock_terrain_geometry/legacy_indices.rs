// SPDX-License-Identifier: 0BSD
//! Terrain index classes used by the pre-33 terrain checksum.

use crate::{RoundSetupError, land::register};
use flate2::read::DeflateDecoder;
use ow_sim::landgen::{Anchor, Picture, TerrainDecoration, TerrainThemeGraphics};
use std::io::Read;

mod directory;
use directory::theme_range;

pub(crate) struct IndexedTheme(Vec<u8>);

impl IndexedTheme {
    pub(crate) const STOCK_DATA: &'static [u8] = include_bytes!("legacy_indices/classes.deflate");

    pub(crate) fn load(
        directory: &str,
        logic: i32,
        stock_indices: Option<&[u8]>,
    ) -> Result<Self, RoundSetupError> {
        let range =
            theme_range(directory).ok_or_else(|| RoundSetupError::IndexedTerrainRequired {
                directory: directory.into(),
                logic,
            })?;
        let bytes = stock_indices
            .ok_or(RoundSetupError::StockIndicesRequired)?
            .get(range)
            .ok_or_else(invalid_table)?;
        let mut decoded = Vec::new();
        DeflateDecoder::new(bytes)
            .read_to_end(&mut decoded)
            .map_err(|_| invalid_table())?;
        Ok(Self(decoded))
    }

    pub(crate) fn build(
        &self,
        classic: bool,
        with_bridges: bool,
        mut palette: Vec<[u8; 3]>,
    ) -> Result<TerrainThemeGraphics, RoundSetupError> {
        let mut input = IndexFields(&self.0);
        let mut index = |rgb| register(&mut palette, rgb);
        let texture = input.picture(classic.then_some(&mut index))?;
        let soil = input.picture(Some(&mut index))?;
        let grass = input.picture(Some(&mut index))?;
        let left_bridge_sprite = input.picture(with_bridges.then_some(&mut index))?;
        let bridge = input.picture(with_bridges.then_some(&mut index))?;
        let right_bridge_sprite = input.picture(with_bridges.then_some(&mut index))?;
        let count = input.byte()?;
        let mut objects = Vec::with_capacity(2 * usize::from(count));
        for _ in 0..count {
            let anchor = match input.byte()? {
                0 => Anchor::Left,
                1 => Anchor::Right,
                2 => Anchor::Up,
                3 => Anchor::Down,
                _ => return Err(invalid_table()),
            };
            let weight = i32::from_le_bytes(input.array()?);
            let flags = input.byte()?;
            if let Some(art) = input.picture(classic.then_some(&mut index))? {
                let mut decoration = TerrainDecoration::from_art(art, anchor, weight);
                decoration.behind = flags & 1 != 0;
                decoration.reserve = flags & 2 != 0;
                decoration.stamp_collision = flags & 4 != 0;
                decoration.stamp_display = flags & 8 != 0;
                let mirrored = decoration.mirrored();
                objects.extend([decoration, mirrored]);
            }
        }
        Ok(TerrainThemeGraphics {
            texture,
            soil,
            grass,
            left_bridge_sprite,
            bridge,
            right_bridge_sprite,
            objects,
            palette,
        })
    }

    pub(crate) fn soil_and_grass(
        &self,
        mut index: impl FnMut([u8; 3]) -> u8,
    ) -> Result<(Picture, Picture), RoundSetupError> {
        let mut input = IndexFields(&self.0);
        input.picture(None::<&mut fn([u8; 3]) -> u8>)?;
        Ok((
            input.picture(Some(&mut index))?.ok_or_else(invalid_table)?,
            input.picture(Some(&mut index))?.ok_or_else(invalid_table)?,
        ))
    }
}

fn invalid_table() -> RoundSetupError {
    RoundSetupError::InvalidResource("built-in legacy terrain indices".into())
}

struct IndexFields<'a>(&'a [u8]);

impl<'a> IndexFields<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], RoundSetupError> {
        let (head, rest) = self.0.split_at_checked(count).ok_or_else(invalid_table)?;
        self.0 = rest;
        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], RoundSetupError> {
        Ok(self.take(N)?.try_into().expect("fixed-length field"))
    }

    fn byte(&mut self) -> Result<u8, RoundSetupError> {
        Ok(self.array::<1>()?[0])
    }

    fn picture(
        &mut self,
        index: Option<&mut impl FnMut([u8; 3]) -> u8>,
    ) -> Result<Option<Picture>, RoundSetupError> {
        let width = u16::from_le_bytes(self.array()?);
        if width == 0 {
            return Ok(None);
        }
        let height = u16::from_le_bytes(self.array()?);
        let count = usize::from(self.byte()?);
        let keys = self.take(count * 3)?.as_chunks::<3>().0;
        let classes = self.take(usize::from(width) * usize::from(height))?;
        let Some(index) = index else {
            return Ok(None);
        };

        // Index zero stays transparent. Assign each local class in original
        // registration order, including palette entries the image never uses.
        let mut remap = [0; 256];
        for (slot, &key) in remap[1..].iter_mut().zip(keys) {
            *slot = index(key);
        }
        let mut result = Picture::new(width, height);
        for (source, row) in classes
            .chunks_exact(usize::from(width))
            .zip(result.pixels.chunks_exact_mut(result.stride))
        {
            for (&class, dest) in source.iter().zip(row) {
                *dest = remap[usize::from(class)];
            }
        }
        Ok(Some(result))
    }
}
