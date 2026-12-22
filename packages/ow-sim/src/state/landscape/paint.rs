// SPDX-License-Identifier: 0BSD
//! The source of a pixel's visible paint, independent of collision and CRC.

use crate::{PixelBounds, landgen::SolidPixelMask};
use alloc::{sync::Arc, vec, vec::Vec};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TerrainInk {
    #[default]
    Original,
    Soil,
    Rim,
    Live,
}

/// An indexed drawing stamped into the landscape, not a live object.
#[derive(Clone, Copy)]
pub enum TerrainStampKind {
    Girder(u8),
    Arrow(u8),
}

/// Packs choose the artwork. Only the kind and surviving footprint stay in the world.
#[derive(Clone)]
pub struct TerrainStamp {
    pub kind: TerrainStampKind,
    pub left: i32,
    pub top: i32,
    pub visible: Arc<SolidPixelMask>,
    remaining: usize,
}

impl TerrainStamp {
    fn intersects(&self, area: PixelBounds) -> bool {
        self.left < area.x + area.width
            && area.x < self.left + i32::from(self.visible.width())
            && self.top < area.y + area.height
            && area.y < self.top + i32::from(self.visible.height())
    }
}

#[derive(Clone)]
pub(super) struct TerrainPaint {
    width: usize,
    height: usize,
    bits: Option<Arc<[u8]>>,
    pub(super) track_foreground: bool,
    pub(super) stamps: Vec<TerrainStamp>,
}

impl TerrainPaint {
    pub(super) fn new(width: u16, height: u16) -> Self {
        Self {
            width: width.into(),
            height: height.into(),
            bits: None,
            track_foreground: false,
            stamps: Vec::new(),
        }
    }

    pub(super) fn has_edits(&self) -> bool {
        self.bits.is_some()
    }

    pub(super) fn ink(&self, x: i32, y: i32) -> TerrainInk {
        let Some(bits) = &self.bits else {
            return TerrainInk::Original;
        };
        let pixel = usize::try_from(y).expect("clipped y") * self.width
            + usize::try_from(x).expect("clipped x");
        match (bits[pixel / 4] >> (2 * (pixel % 4))) & 3 {
            1 => TerrainInk::Soil,
            2 => TerrainInk::Rim,
            3 => TerrainInk::Live,
            _ => TerrainInk::Original,
        }
    }

    pub(super) fn add_stamp(
        &mut self,
        kind: TerrainStampKind,
        mask: &SolidPixelMask,
        left: i32,
        top: i32,
    ) {
        let remaining = mask
            .bytes()
            .iter()
            .map(|b| usize::try_from(b.count_ones()).expect("byte bit count fits in usize"))
            .sum();
        if remaining == 0 || matches!(kind, TerrainStampKind::Girder(0)) {
            return;
        }
        self.stamps.push(TerrainStamp {
            kind,
            left,
            top,
            remaining,
            visible: Arc::new(mask.clone()),
        });
    }

    pub(super) fn writer(&mut self, area: PixelBounds) -> PaintWriter<'_> {
        self.stamps.retain(|stamp| stamp.remaining != 0);
        let stamps = self
            .stamps
            .iter_mut()
            .filter(|stamp| stamp.intersects(area))
            .collect();
        let bits = self.track_foreground.then(|| {
            Arc::make_mut(
                self.bits
                    .get_or_insert_with(|| vec![0; (self.width * self.height).div_ceil(4)].into()),
            )
        });
        PaintWriter {
            width: self.width,
            bits,
            stamps,
        }
    }
}

pub(super) struct PaintWriter<'a> {
    width: usize,
    bits: Option<&'a mut [u8]>,
    stamps: Vec<&'a mut TerrainStamp>,
}

impl PaintWriter<'_> {
    pub(super) fn is_empty(&self) -> bool {
        self.bits.is_none() && self.stamps.is_empty()
    }

    pub(super) fn set(&mut self, x: i32, y: i32, ink: TerrainInk) {
        for stamp in &mut self.stamps {
            let (gx, gy) = (x - stamp.left, y - stamp.top);
            if stamp.visible.get(gx, gy) {
                Arc::make_mut(&mut stamp.visible).set(gx, gy, false);
                stamp.remaining -= 1;
            }
        }
        let Some(bits) = self.bits.as_deref_mut() else {
            return;
        };
        let pixel = usize::try_from(y).expect("clipped y") * self.width
            + usize::try_from(x).expect("clipped x");
        let shift = 2 * (pixel % 4);
        let byte = &mut bits[pixel / 4];
        let index = match ink {
            TerrainInk::Original => 0,
            TerrainInk::Soil => 1,
            TerrainInk::Rim => 2,
            TerrainInk::Live => 3,
        };
        *byte = (*byte & !(3 << shift)) | (index << shift);
    }
}
