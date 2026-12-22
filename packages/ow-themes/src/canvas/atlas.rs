// SPDX-License-Identifier: 0BSD
use std::{
    cell::RefCell,
    collections::BTreeMap,
    sync::{Arc, Weak},
};

// A decoded resource is immutable. Its last offset is valid only in the
// atlas that assigned it. Weak keeps the identity alive, not the pixels.
#[derive(Default)]
pub(crate) struct Cached(RefCell<Option<(Weak<()>, i32)>>);

impl Cached {
    pub(crate) fn get(
        &self,
        canvas: &mut super::Canvas,
        insert: impl FnOnce(&mut super::Canvas) -> i32,
    ) -> i32 {
        if let Some((generation, offset)) = &*self.0.borrow()
            && generation.as_ptr() == Arc::as_ptr(&canvas.atlas.generation)
        {
            return *offset;
        }
        let offset = insert(canvas);
        self.0
            .replace(Some((Arc::downgrade(&canvas.atlas.generation), offset)));
        offset
    }
}

// Append-only during a frame. Commands use offsets, so growing the buffer
// never invalidates an earlier draw. Reclaim old matches at a frame boundary.
#[derive(Default)]
pub(super) struct Atlas {
    generation: Arc<()>,
    resources: Arc<()>,
    data: Vec<u8>,
    images: BTreeMap<usize, (usize, usize)>,
    palettes: BTreeMap<Vec<u32>, i32>,
    scratch: Vec<u32>,
}

impl Atlas {
    pub(super) fn begin_frame(&mut self) {
        if self.data.len() >= 32 * 1024 * 1024 {
            *self = Self::default();
        }
    }

    pub(super) fn bytes(&mut self, pixels: &[u8]) -> i32 {
        // The address is just a hint. Allocators may reuse it after a pack
        // switch and team graphics can change in place after a seek.
        let key = pixels.as_ptr() as usize;
        if let Some(&(start, len)) = self.images.get(&key)
            && self.data[start..start + len] == *pixels
        {
            return start as i32;
        }
        let start = self.data.len();
        self.images.insert(key, (start, pixels.len()));
        self.data.extend_from_slice(pixels);
        self.data.resize(self.data.len().next_multiple_of(4), 0);
        start as i32
    }

    pub(super) fn palette(&mut self, colors: impl IntoIterator<Item = u32>) -> i32 {
        self.scratch.clear();
        self.scratch.extend(colors);
        if let Some(&offset) = self.palettes.get(self.scratch.as_slice()) {
            return offset;
        }
        let offset = (self.data.len() / 4) as i32;
        self.data
            .extend(self.scratch.iter().flat_map(|c| c.to_le_bytes()));
        self.palettes.insert(self.scratch.clone(), offset);
        offset
    }
}

impl super::Canvas {
    // A window can play many matches. Keep the allocated GPU buffer,
    // but retire offsets from the previous pack instead of accumulating them.
    pub(crate) fn use_resources(&mut self, resources: &Arc<()>) {
        if !Arc::ptr_eq(resources, &self.atlas.resources) {
            self.atlas = Atlas {
                resources: resources.clone(),
                ..Default::default()
            };
        }
    }

    /// Each renderer tracks its own uploaded prefix, even when canvases alternate.
    pub fn atlas(&self) -> (&Arc<()>, &[u8]) {
        (&self.atlas.generation, &self.atlas.data)
    }
}
