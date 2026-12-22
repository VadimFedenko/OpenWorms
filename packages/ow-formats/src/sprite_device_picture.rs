// SPDX-License-Identifier: 0BSD
use crate::{Reader, Result};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpriteDeviceFrame {
    pub bounds: [i16; 4],
    pub pixels: Vec<u8>,
}
impl SpriteDeviceFrame {
    pub fn width(&self) -> i32 {
        i32::from(self.bounds[2]) - i32::from(self.bounds[0])
    }
    pub fn height(&self) -> i32 {
        i32::from(self.bounds[3]) - i32::from(self.bounds[1])
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpriteDeviceImage {
    pub header: u32,
    pub playback: u16,
    pub width: i16,
    pub height: i16,
    pub number_of_frames: i16,
    pub frames: Vec<SpriteDeviceFrame>,
}
pub fn decode_sprite_device(
    input: &[u8],
    mut register: impl FnMut([u8; 3]) -> u8,
) -> Result<SpriteDeviceImage> {
    let mut r = Reader::new(input);
    r.take(10)?;
    let count = usize::from(r.u16()?);
    r.check(count <= 242, "device sprite palette exceeds 242 colours")?;
    let mut dictionary = [0; 256];
    for (slot, &colour) in dictionary[1..]
        .iter_mut()
        .zip(r.take(3 * count)?.as_chunks::<3>().0)
    {
        if colour != [0; 3] {
            *slot = register(colour);
        }
    }
    let header = r.u32()?;
    let playback = r.u16()?;
    let width = r.i16()?;
    let height = r.i16()?;
    let number_of_frames = r.i16()?;
    r.take(r.offset.next_multiple_of(4) - r.offset)?;
    let mut frames = Vec::new();
    for _ in 0..number_of_frames {
        r.take(4)?;
        frames.push(SpriteDeviceFrame {
            bounds: [r.i16()?, r.i16()?, r.i16()?, r.i16()?],
            pixels: Vec::new(),
        });
    }
    for frame in &mut frames {
        let (w, h) = (frame.width(), frame.height());
        if w == 0 || h == 0 {
            continue;
        }
        r.check(w >= 0 && h >= 0, "negative device sprite frame geometry")?;
        let width = usize::try_from(w).unwrap();
        let size = width
            .checked_mul(usize::try_from(h).unwrap())
            .ok_or_else(|| r.error("device sprite frame size overflow"))?;
        frame.pixels = r.take(size)?.to_vec();
        for row in frame.pixels.chunks_exact_mut(width) {
            for pixel in &mut row[..width / 4 * 4] {
                *pixel = dictionary[usize::from(*pixel)];
            }
        }
    }
    Ok(SpriteDeviceImage {
        header,
        playback,
        width,
        height,
        number_of_frames,
        frames,
    })
}
