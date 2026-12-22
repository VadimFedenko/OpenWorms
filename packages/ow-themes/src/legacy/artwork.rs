// SPDX-License-Identifier: 0BSD
//! Explicit source slots for the original artwork decoder.
use serde::Deserialize;
use std::io;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtworkBindings {
    pub(super) graphics_archives: Vec<String>,
    pub(super) terrain_stamp_archive: Option<String>,
    pub(super) font_extension: String,
    pub(super) standard_water: String,
    pub(super) border_archive: String,
    pub(super) border_image: String,
}

fn path_valid(path: &str) -> bool {
    path.len() <= 240
        && path.split('/').all(|part| {
            !part.is_empty()
                && !part.ends_with('.')
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        })
}

impl ArtworkBindings {
    pub(super) fn validate(&self) -> io::Result<()> {
        if !(1..=16).contains(&self.graphics_archives.len())
            || !self
                .graphics_archives
                .iter()
                .chain([
                    &self.font_extension,
                    &self.standard_water,
                    &self.border_archive,
                ])
                .all(|s| {
                    s.split_once('/')
                        .is_some_and(|(first, _)| first.eq_ignore_ascii_case("Data"))
                        && path_valid(s)
                })
            || self.terrain_stamp_archive.as_ref().is_some_and(|path| {
                !self
                    .graphics_archives
                    .iter()
                    .any(|entry| entry.eq_ignore_ascii_case(path))
            })
            || self.border_image.contains('/')
            || !path_valid(&self.border_image)
        {
            return Err(io::Error::other("Invalid local W:A artwork binding"));
        }
        Ok(())
    }
}
