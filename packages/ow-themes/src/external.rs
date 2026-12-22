// SPDX-License-Identifier: 0BSD
//! Versioned graphics manifests and bounded pack archives.
use crate::{IndexedRecipe, mask_recipe::MaskRecipe};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    io::{Cursor, Read},
};

pub const MAX_MANIFEST_BYTES: usize = 64 << 10;
pub const MAX_BYTES: usize = 32 << 20;
pub const MAX_FILES: usize = 128;

#[derive(Default)]
pub struct Bundle {
    files: BTreeMap<String, Vec<u8>>,
    size: usize,
}
fn normalized(path: &str) -> Result<String, String> {
    if path.len() > 240
        || !path.is_ascii()
        || path.split('/').any(|p| {
            p.is_empty()
                || p.ends_with(['.', ' '])
                || p.contains(['\\', ':'])
                || p.chars().any(char::is_control)
        })
    {
        return Err(format!("Invalid resource path {path:?}"));
    }
    Ok(path.to_ascii_lowercase())
}

impl Bundle {
    pub fn add(&mut self, path: &str, data: Vec<u8>) -> Result<(), String> {
        let key = normalized(path)?;
        if self.files.len() >= MAX_FILES || data.len() > MAX_BYTES - self.size {
            return Err("Pack exceeds its file budget".into());
        }
        if self.files.contains_key(&key) {
            return Err(format!("Duplicate resource {path}"));
        }
        self.size += data.len();
        self.files.insert(key, data);
        Ok(())
    }
    pub fn unzip(data: &[u8]) -> Result<Self, String> {
        if data.len() > MAX_BYTES {
            return Err("Oversized ZIP".into());
        }
        // Only single-disk, non-ZIP64 archives. Check the directory count before
        // the archive library allocates, including names collapsed by its index.
        let eocd = data
            .windows(4)
            .rposition(|w| w == b"PK\x05\x06")
            .ok_or("Missing ZIP directory")?;
        let dir = data.get(eocd..eocd + 22).ok_or("Truncated ZIP directory")?;
        let count = u16::from_le_bytes([dir[10], dir[11]]) as usize;
        if count > MAX_FILES
            || dir[4..8] != [0; 4]
            || dir[8..10] != dir[10..12]
            || eocd + 22 + usize::from(u16::from_le_bytes([dir[20], dir[21]])) != data.len()
        {
            return Err("Unsupported ZIP directory".into());
        }
        if eocd >= 20 && &data[eocd - 20..eocd - 16] == b"PK\x06\x07" {
            return Err("ZIP64 not supported".into());
        }
        let mut zip = zip::ZipArchive::new(Cursor::new(data)).map_err(|e| e.to_string())?;
        if zip.len() != count || zip.has_overlapping_files().map_err(|e| e.to_string())? {
            return Err("Ambiguous ZIP directory".into());
        }
        let mut bundle = Self::default();
        for index in 0..zip.len() {
            let file = zip.by_index(index).map_err(|e| e.to_string())?;
            if file.is_symlink() || file.enclosed_name().is_none() {
                return Err("Unsafe ZIP entry".into());
            }
            if file.is_dir() {
                normalized(file.name().trim_end_matches('/'))?;
                continue;
            }
            let path = normalized(file.name())?;
            let size = file.size();
            if size > (MAX_BYTES - bundle.size) as u64 {
                return Err("Expanded ZIP exceeds budget".into());
            }
            let mut data = Vec::new();
            file.take(size + 1)
                .read_to_end(&mut data)
                .map_err(|e| e.to_string())?;
            if data.len() as u64 != size {
                return Err("Invalid ZIP size".into());
            }
            bundle.add(&path, data)?;
        }
        Ok(bundle)
    }
    fn get(&self, path: &str) -> Result<&[u8], String> {
        self.files
            .get(&normalized(path)?)
            .map(Vec::as_slice)
            .ok_or_else(|| format!("Missing {path}"))
    }
    pub fn manifest(&self) -> Result<GraphicsManifest, String> {
        GraphicsManifest::parse(self.manifest_text()?)
    }

    pub fn program(&self) -> Result<Vec<u8>, String> {
        let bytes = self.get("draw.wasm")?;
        if bytes.len() > MAX_PROGRAM_BYTES {
            return Err("draw.wasm is larger than 64 KiB".into());
        }
        validate_program_file(bytes.to_vec())
    }

    fn manifest_text(&self) -> Result<&str, String> {
        let bytes = self.get("pack.toml")?;
        if bytes.len() > MAX_MANIFEST_BYTES {
            return Err("pack.toml exceeds the graphics manifest size limit".into());
        }
        std::str::from_utf8(bytes).map_err(|error| format!("pack.toml: {error}"))
    }
}

#[derive(Deserialize)]
struct Identity {
    id: String,
    name: String,
}

/// A pack's data recipe and the declaration of its optional, pack-local module.
pub struct GraphicsManifest {
    pub recipe: GraphicsRecipe,
    pub has_program: bool,
}

impl GraphicsManifest {
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.len() > MAX_MANIFEST_BYTES {
            return Err("Graphics manifest too large".into());
        }
        let mut table = toml::from_str::<toml::Table>(text).map_err(|e| e.to_string())?;
        let has_program = match table.remove("program") {
            None => false,
            Some(value) => {
                let program = value.as_table().ok_or("Expected a [program] table")?;
                if program.len() != 1
                    || program.get("module").and_then(toml::Value::as_str) != Some("draw.wasm")
                {
                    return Err(r#"Expected [program] module = "draw.wasm""#.into());
                }
                true
            }
        };
        let identity: Identity = toml::Value::Table(table.clone())
            .try_into()
            .map_err(|e| e.to_string())?;
        let kind = if table.contains_key("artwork") {
            GraphicsKind::Indexed(Box::new(
                IndexedRecipe::from_table(table).map_err(|e| e.to_string())?,
            ))
        } else {
            GraphicsKind::Mask(Box::new(
                MaskRecipe::from_table(table).map_err(|e| e.to_string())?,
            ))
        };
        Ok(Self {
            recipe: GraphicsRecipe {
                id: identity.id,
                name: identity.name,
                kind,
            },
            has_program,
        })
    }

    /// The catalog never activates a programmable pack.
    pub fn data_only(self) -> Result<GraphicsRecipe, String> {
        if self.has_program {
            return Err("Select programmable graphics packs explicitly".into());
        }
        Ok(self.recipe)
    }
}

/// A validated recipe, independent of the platform and any installed artwork.
pub struct GraphicsRecipe {
    pub id: String,
    pub name: String,
    pub kind: GraphicsKind,
}

pub enum GraphicsKind {
    Mask(Box<MaskRecipe>),
    Indexed(Box<IndexedRecipe>),
}

pub const MAX_PROGRAM_BYTES: usize = 64 << 10;
pub fn validate_program_file(bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    if !(8..=MAX_PROGRAM_BYTES).contains(&bytes.len()) {
        return Err("draw.wasm must contain 8 bytes to 64 KiB".into());
    }
    Ok(bytes)
}
