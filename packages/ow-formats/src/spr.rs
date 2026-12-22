// SPDX-License-Identifier: 0BSD

use crate::pixel_rle::{align_to_dword, decode_pixels};
use crate::{FormatError, Reader, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Frame {
    address: u32,
    left: i16,
    top: i16,
    right: i16,
    bottom: i16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Slot {
    start: u32,
    capacity: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpriteFrameImage {
    /// Signed placement of this cropped image in its sprite canvas.
    pub left: i16,
    pub top: i16,
    pub width: u16,
    pub height: u16,
    pub pixels: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpriteFrameRounding {
    Truncate,
    Round,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpriteFrameSelection {
    pub frame: usize,
    pub blend: i32,
}

const INDEX_TABLE_START: usize = 10;

#[derive(Debug)]
struct PackedFrames {
    slots: Vec<Slot>,
    indices: [u8; 256],
}

#[derive(Clone, Copy, Debug)]
pub struct SpriteAnimation {
    pub rate: u32,
    pub playback: u16,
    frame_count: u16,
    blend: Option<(i32, i32)>,
}

#[derive(Debug)]
pub struct Sprite {
    pub palette: Vec<[u8; 3]>,
    pub width: u16,
    pub height: u16,
    pub animation: SpriteAnimation,
    frames: Vec<Frame>,
    frame_table: std::ops::Range<usize>,
    pixels: Vec<u8>,
    packed: Option<Box<PackedFrames>>,
}

// In the legacy loader the index table occupies bytes 10..266 of the record.
// A short palette leaves bytes from the input in the unused table entries.
fn initial_indices(input: &[u8]) -> [u8; 256] {
    let mut indices = [0; 256];
    for (slot, &byte) in indices[1..].iter_mut().zip(&input[INDEX_TABLE_START + 1..]) {
        *slot = byte;
    }
    indices
}

fn remap_pixels(pixels: &mut [u8], start: usize, indices: &mut [u8; 256]) {
    // When the pixel section overlaps the lookup table, an earlier remapped
    // pixel supplies the index for a later one. Keep that feedback in order.
    let first = start - INDEX_TABLE_START;
    let shared = indices.len().saturating_sub(first).min(pixels.len());
    let (overlap, rest) = pixels.split_at_mut(shared);
    for (i, byte) in overlap.iter_mut().enumerate() {
        *byte = indices[usize::from(*byte)];
        indices[first + i] = *byte;
    }
    for byte in rest {
        *byte = indices[usize::from(*byte)];
    }
}

pub fn decode_sprite_record(
    input: &[u8],
    mut palette_index: impl FnMut([u8; 3]) -> u8,
) -> Result<Sprite> {
    let mut reader = Reader::new(input);
    reader.take(4)?; // The loader ignores this field.
    let encoded_size_field = reader.u32()?;
    let flags = reader.u16()?;
    let number_of_palette_colours = usize::from(reader.u16()?);
    let colours = reader.take(number_of_palette_colours * 3)?;

    let mut indices = initial_indices(input);
    let palette = colours.as_chunks::<3>().0.to_vec();
    for (n, &rgb) in palette.iter().enumerate() {
        let index = palette_index(rgb);
        if let Some(slot) = indices.get_mut(n + 1) {
            *slot = index;
        }
    }

    let packed = if flags & 0x4000 != 0 {
        let count = reader.u16()?;
        align_to_dword(&mut reader)?;
        let mut slots = Vec::new();
        for _ in 0..count {
            let start = reader.u32()?;
            reader.take(4)?;
            slots.push(Slot {
                start,
                capacity: reader.u32()?,
            });
        }
        Some(Box::new(PackedFrames { slots, indices }))
    } else {
        None
    };
    let animation_playback_rate = reader.u32()?;
    let playback = reader.u16()?;
    let width = reader.u16()?;
    let height = reader.u16()?;
    let encoded_frame_count = reader.u16()?;
    let blend = if encoded_frame_count & 0x8000 != 0 {
        Some((
            i32::from((encoded_frame_count >> 8) & 127) * 2048,
            i32::from(encoded_frame_count & 127) * 2048,
        ))
    } else {
        None
    };
    let number_of_frames = if blend.is_some() {
        1
    } else {
        encoded_frame_count
    };
    align_to_dword(&mut reader)?;
    let frames_at = reader.offset;
    let mut frames = Vec::new();
    for _ in 0..number_of_frames {
        frames.push(Frame {
            address: reader.u32()?,
            left: reader.i16()?,
            top: reader.i16()?,
            right: reader.i16()?,
            bottom: reader.i16()?,
        });
    }

    let frame_table = frames_at..reader.offset;
    let mut pixels = reader.rest.to_vec();
    if packed.is_none() {
        let area = (encoded_size_field as usize)
            .checked_sub(frame_table.end)
            .map(|length| length & !3)
            .filter(|&length| length >= 4 && length <= pixels.len())
            .ok_or_else(|| reader.error("invalid SPR remapped pixel area"))?;
        remap_pixels(&mut pixels[..area], frame_table.end, &mut indices);
    }

    Ok(Sprite {
        palette,
        width,
        height,
        animation: SpriteAnimation {
            rate: animation_playback_rate,
            playback,
            frame_count: number_of_frames,
            blend,
        },
        frames,
        frame_table,
        pixels,
        packed,
    })
}

impl Sprite {
    /// Decodes all stored images, independent of the animation playback limit.
    pub fn images(&self) -> impl ExactSizeIterator<Item = Result<SpriteFrameImage>> + '_ {
        self.frames.iter().map(|frame| self.decode_image(frame))
    }

    pub fn frame(&self, index: usize) -> Result<SpriteFrameImage> {
        let frame = self.frames.get(index).ok_or(FormatError {
            offset: self.frame_table.start,
            reason: "SPR frame is out of range",
        })?;
        self.decode_image(frame)
    }

    fn decode_image(&self, entry: &Frame) -> Result<SpriteFrameImage> {
        let error = |reason| FormatError {
            offset: self.frame_table.start,
            reason,
        };
        let width = u16::try_from(i32::from(entry.right) - i32::from(entry.left))
            .map_err(|_| error("negative SPR frame width"))?;
        let height = u16::try_from(i32::from(entry.bottom) - i32::from(entry.top))
            .map_err(|_| error("negative SPR frame height"))?;
        let count = usize::from(width) * usize::from(height);
        let outside = || error("SPR frame lies outside pixel data");

        let pixels = if let Some(packed) = &self.packed {
            let [_, _, _, slot_index] = entry.address.to_le_bytes();
            let slot = packed
                .slots
                .get(usize::from(slot_index))
                .filter(|_| slot_index < 128)
                .ok_or_else(|| error("invalid SPR frame slot"))?;
            let start = slot.start as usize;
            let source = self
                .pixels
                .get(start..)
                .ok_or_else(|| error("SPR slot lies outside record"))?;
            let mut reader = Reader::new(source);
            reader.offset = self.frame_table.end + start;
            let decoded = decode_pixels(&mut reader, &packed.indices, slot.capacity as usize)?;
            decoded
                .get((entry.address & 0xff_ffff) as usize..)
                .and_then(|tail| tail.get(..count))
                .ok_or_else(outside)?
                .to_vec()
        } else {
            self.pixels
                .get(entry.address as usize..)
                .and_then(|tail| tail.get(..count))
                .ok_or_else(outside)?
                .to_vec()
        };
        Ok(SpriteFrameImage {
            left: entry.left,
            top: entry.top,
            width,
            height,
            pixels,
        })
    }
}

impl SpriteAnimation {
    pub fn frame_count(self) -> u16 {
        self.frame_count
    }

    pub fn with_frame_limit(mut self, limit: u16) -> Self {
        if limit != 0 {
            self.frame_count = self.frame_count.min(limit);
        }
        self
    }

    pub fn select(self, phase: i32, rounding: SpriteFrameRounding) -> SpriteFrameSelection {
        if let Some((start, end)) = self.blend {
            let phase = normalized_phase(phase, self.playback);
            let delta = (i64::from(end - start) * i64::from(phase)) >> 16;
            return SpriteFrameSelection {
                frame: 0,
                blend: start + i32::try_from(delta).expect("bounded blend delta"),
            };
        }
        SpriteFrameSelection {
            frame: animation_frame_index(phase, self.playback, self.frame_count, rounding),
            blend: 0,
        }
    }
}

fn normalized_phase(phase: i32, playback: u16) -> i32 {
    let mut phase = if playback & 1 != 0 {
        phase & 65_535
    } else {
        phase.clamp(0, 65_535)
    };
    if playback & 2 != 0 {
        phase = (2 * phase).min(131_070 - 2 * phase);
    }
    phase
}

/// Selects an ordinary frame using the SPR playback flags and effective frame count.
pub fn animation_frame_index(
    phase: i32,
    playback: u16,
    frame_count: u16,
    rounding: SpriteFrameRounding,
) -> usize {
    let count = u32::from(frame_count);
    let phase = normalized_phase(phase, playback) as u32;
    let bias = if rounding == SpriteFrameRounding::Round {
        32768
    } else {
        0
    };
    let frame = (count * phase + bias) >> 16;
    if frame == count { 0 } else { frame as usize }
}
