// SPDX-License-Identifier: 0BSD

use crate::{Reader, Result, extend_match};

enum PixelToken {
    Literal(u8),
    Copy { distance: usize, count: usize },
    End,
}

fn token(reader: &mut Reader<'_>) -> Result<PixelToken> {
    let code = reader.u8()?;
    if code < 128 {
        return Ok(PixelToken::Literal(code));
    }
    let offset = (usize::from(code & 7) << 8) | usize::from(reader.u8()?);
    Ok(match (usize::from((code >> 3) & 15), offset) {
        (0, 0) => PixelToken::End,
        (0, distance) => PixelToken::Copy {
            distance,
            count: 18 + usize::from(reader.u8()?),
        },
        (n, d) => PixelToken::Copy {
            distance: d + 1,
            count: n + 2,
        },
    })
}

pub(crate) fn decode_pixels(
    reader: &mut Reader<'_>,
    literal_codes: &[u8; 256],
    max_pixels: usize,
) -> Result<Vec<u8>> {
    let mut pixels = Vec::new();
    loop {
        match token(reader)? {
            PixelToken::End => return Ok(pixels),
            PixelToken::Literal(code) => {
                reader.check(pixels.len() < max_pixels, "literal exceeds pixel capacity")?;
                pixels.push(literal_codes[usize::from(code)]);
            }
            PixelToken::Copy { distance, count } => {
                reader.check(distance <= pixels.len(), "pixel reference precedes output")?;
                reader.check(
                    count <= max_pixels - pixels.len(),
                    "pixel reference exceeds capacity",
                )?;
                extend_match(&mut pixels, distance, count);
            }
        }
    }
}

pub(crate) fn align_to_dword(reader: &mut Reader<'_>) -> Result<()> {
    reader.take(reader.offset.wrapping_neg() & 3)?;
    Ok(())
}
