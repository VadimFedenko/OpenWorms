// SPDX-License-Identifier: 0BSD
//! Readers for Worms Armageddon replay, level and resource files.
//!
//! This crate decodes bytes into records and reports errors at file offsets.
//! Decoding does not decide which game modes can run, resolve installed assets,
//! or execute recorded commands.
mod commands;
pub mod dir;
pub mod img;
pub mod land;
pub mod land_write;
pub mod ltri;
pub mod lzss;
pub mod maps;
pub mod mapshot;
mod pixel_rle;
mod replay;
mod rubberworm;
mod scheme;
pub mod spr;
pub mod sprite_registry;
pub mod team;
pub mod terrain_sync;

pub use commands::*;
pub use replay::*;
pub use scheme::*;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FormatError {
    pub offset: usize,
    pub reason: &'static str,
}

impl std::fmt::Display for FormatError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "{} at byte {}", self.reason, self.offset)
    }
}

impl std::error::Error for FormatError {}

pub type Result<T> = std::result::Result<T, FormatError>;

#[derive(Clone, Copy)]
struct Reader<'a> {
    rest: &'a [u8],
    offset: usize,
}

impl<'a> Reader<'a> {
    fn new(rest: &'a [u8]) -> Self {
        Self { rest, offset: 0 }
    }
    fn error(self, reason: &'static str) -> FormatError {
        FormatError {
            offset: self.offset,
            reason,
        }
    }
    fn check(self, condition: bool, reason: &'static str) -> Result<()> {
        if condition {
            Ok(())
        } else {
            Err(self.error(reason))
        }
    }
    fn take(&mut self, length: usize) -> Result<&'a [u8]> {
        let bytes = self
            .rest
            .get(..length)
            .ok_or_else(|| self.error("truncated field"))?;
        self.rest = &self.rest[length..];
        self.offset += length;
        Ok(bytes)
    }
    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut bytes = [0; N];
        bytes.copy_from_slice(self.take(N)?);
        Ok(bytes)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.array::<1>()?[0])
    }
    fn i8(&mut self) -> Result<i8> {
        Ok(self.u8()? as i8)
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.array()?))
    }
    fn i16(&mut self) -> Result<i16> {
        Ok(i16::from_le_bytes(self.array()?))
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.array()?))
    }
    fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.array()?))
    }
    fn counted(&mut self, max: u8) -> Result<Vec<u8>> {
        let length = self.u8()?;
        self.check(length <= max, "counted field exceeds limit")?;
        Ok(self.take(length as usize)?.to_vec())
    }
    fn block(&mut self) -> Result<&'a [u8]> {
        let length = self.u32()? as usize;
        self.check(length != 0, "empty block")?;
        self.take(length)
    }
}

pub mod font;
pub mod language;
pub mod profile;
pub mod sprite_device_picture;
pub mod wav;

pub mod bmp;

/// Copy a validated backward reference. A run can repeat its own prefix.
fn extend_match(out: &mut Vec<u8>, distance: usize, mut remaining: usize) {
    let start = out.len() - distance;
    out.reserve(remaining);
    while remaining != 0 {
        let take = remaining.min(out.len() - start);
        out.extend_from_within(start..start + take);
        remaining -= take;
    }
}
