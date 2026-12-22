// SPDX-License-Identifier: 0BSD
use std::{fmt, io::Write};

/// Exports the current collision mask as a W:A colour map.
pub struct Mapshot;

#[derive(Debug)]
pub enum MapshotError {
    ExportMapDimensions { width: usize, height: usize },
    Png(png::EncodingError),
}

impl fmt::Display for MapshotError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ExportMapDimensions { width, height } => {
                write!(out, "unsupported W:A map dimensions {width}x{height}")
            }
            Self::Png(error) => write!(out, "could not encode map PNG: {error}"),
        }
    }
}

impl std::error::Error for MapshotError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Png(error) => Some(error),
            Self::ExportMapDimensions { .. } => None,
        }
    }
}

impl From<png::EncodingError> for MapshotError {
    fn from(error: png::EncodingError) -> Self {
        Self::Png(error)
    }
}

impl Mapshot {
    /// The callback receives zero-based coordinates, with rows ordered from top to bottom.
    pub fn encode(
        width: usize,
        height: usize,
        solid: impl Fn(i32, i32) -> bool,
    ) -> Result<Vec<u8>, MapshotError> {
        Self::indexed(width, height, &[], |x, y| u8::from(solid(x, y)))
    }

    /// Opaque palette entries start at index 1. Reserve zero for empty terrain,
    /// even when the display bitmap has different transparency from the mask.
    pub fn indexed(
        width: usize,
        height: usize,
        colours: &[[u8; 3]],
        index: impl Fn(i32, i32) -> u8,
    ) -> Result<Vec<u8>, MapshotError> {
        // Match ow-formats' dimensions and decoded indexed-image size limit.
        if !(640..0x7f00).contains(&width)
            || !(32..0x7f60).contains(&height)
            || !width.is_multiple_of(8)
            || !height.is_multiple_of(8)
            || width * height > 128 * 1024 * 1024
        {
            return Err(MapshotError::ExportMapDimensions { width, height });
        }

        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, width as u32, height as u32);
        encoder.set_color(png::ColorType::Indexed);
        encoder.set_depth(png::BitDepth::Eight);
        // Index zero is transparent black, so the geometry works with both palette conventions.
        let mut palette = vec![[0, 0, 0]];
        for &entry in colours.iter().take(112) {
            palette.push(if entry == [0; 3] { [1; 3] } else { entry });
        }
        if palette.len() == 1 {
            palette.push([176, 138, 82]);
        }
        encoder.set_palette(palette.as_flattened());
        encoder.set_trns([0, 255].as_slice());
        let mut writer = encoder.write_header()?;

        // Use the cavern flag only for sizes outside the island range.
        let mut metadata = [0; 42];
        metadata[8] = u8::from(width >= 0x6f00 || height >= 0x7760);
        metadata[16] = 1; // No extra indestructible border.
        metadata[40] = 18; // Standard placement quota.
        writer.write_chunk(png::chunk::ChunkType(*b"waLV"), &metadata)?;

        let mut row = vec![0; width];
        let mut stream = writer.stream_writer()?;
        for y in 0..height as i32 {
            for (x, pixel) in row.iter_mut().enumerate() {
                let value = index(x as i32, y);
                *pixel = if usize::from(value) < palette.len() {
                    value
                } else {
                    1
                };
            }
            stream.write_all(&row).map_err(png::EncodingError::from)?;
        }
        stream.finish()?;
        writer.finish()?;
        Ok(bytes)
    }
}
