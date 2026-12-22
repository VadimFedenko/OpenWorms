// SPDX-License-Identifier: 0BSD
//! Optional module records at the end of a WAgame settings block.
use crate::{FormatError, Result, dir::WaDirArchive};
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::{Decompress, FlushDecompress, Status};
// The JSON parser is only used for wkTerrainSync, which writes a JSON
// extension at the end of the .WAgame settings block.
use serde_json::Value;

const TERRAIN_SYNC_FOOTER_MARKER: u32 = 0x3721_8814;
const MAX_FILE: usize = 16 * 1024 * 1024;
const MAX_EXTENSION: usize = 2 * MAX_FILE;

#[derive(Clone, Debug)]
pub struct EmbeddedTerrain {
    pub name: String,
    pub level_dir: Vec<u8>,
    /// Map editor thumbnail. The generator uses text.img inside Level.dir.
    pub map_editor_thumbnail: Option<Vec<u8>>,
    pub water_dir: Option<Vec<u8>>,
}

/// Offsets refer to Header::trailing. The length includes the two footer words.
pub fn read_terrain_sync(trailing: &[u8]) -> Result<Option<EmbeddedTerrain>> {
    let Some((body, footer)) = trailing.split_last_chunk::<8>() else {
        return Ok(None);
    };
    let mut footer = crate::Reader::new(footer);
    let size = footer.u32()? as usize;
    if footer.u32()? != TERRAIN_SYNC_FOOTER_MARKER {
        return Ok(None);
    }
    if !(8..=MAX_EXTENSION.min(trailing.len())).contains(&size) {
        return Err(FormatError {
            offset: body.len(),
            reason: "invalid module extension size",
        });
    }
    let offset = trailing.len() - size;
    let error = |reason| FormatError { offset, reason };
    let records: Vec<Value> = serde_json::from_slice(&body[offset..])
        .map_err(|_| error("invalid module extension JSON"))?;
    for record in records {
        if record["module"] != "wkTerrainSync" {
            continue;
        }
        // Some replays only record map scaling, without supplying a theme.
        let Some(files) = record.get("TerrainFiles") else {
            continue;
        };
        let name = record["name"]
            .as_str()
            .filter(|s| {
                !s.trim().is_empty()
                    && *s != "."
                    && *s != ".."
                    && s.len() <= 240
                    && !s.contains(['/', '\\', ':'])
                    && !s.chars().any(char::is_control)
            })
            .ok_or_else(|| error("invalid TerrainSync theme name"))?;
        let unpack = |value: &Value| {
            let text = value
                .as_str()
                .ok_or_else(|| error("invalid TerrainSync file"))?;
            let packed = STANDARD
                .decode(text)
                .map_err(|_| error("invalid TerrainSync base64"))?;
            inflate_terrain_archive(&packed, MAX_FILE)
                .ok_or_else(|| error("invalid or oversized TerrainSync zlib stream"))
        };
        let level_dir = unpack(&files["Level.dir"])?;
        WaDirArchive::parse(&level_dir).map_err(|_| error("invalid TerrainSync Level.dir"))?;
        let map_editor_thumbnail = files.get("Text.img").map(unpack).transpose()?;
        let water_dir = files.get("Water.dir").map(unpack).transpose()?;
        if let Some(bytes) = &water_dir {
            WaDirArchive::parse(bytes).map_err(|_| error("invalid TerrainSync Water.dir"))?;
        }
        return Ok(Some(EmbeddedTerrain {
            name: name.into(),
            level_dir,
            map_editor_thumbnail,
            water_dir,
        }));
    }
    Ok(None)
}

// Require exactly one complete zlib stream, including its checksum.
fn inflate_terrain_archive(input: &[u8], limit: usize) -> Option<Vec<u8>> {
    let mut decoder = Decompress::new(true);
    let mut output = Vec::new();
    let mut chunk = [0; 16384];
    loop {
        let start = decoder.total_in() as usize;
        let status = decoder
            .decompress(&input[start..], &mut chunk, FlushDecompress::None)
            .ok()?;
        let total = decoder.total_out() as usize;
        if total > limit {
            return None;
        }
        output.extend_from_slice(&chunk[..total - output.len()]);
        if status == Status::StreamEnd {
            return (decoder.total_in() as usize == input.len()).then_some(output);
        }
        if status == Status::BufError {
            return None;
        }
    }
}
