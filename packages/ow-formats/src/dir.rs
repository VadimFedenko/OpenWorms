// SPDX-License-Identifier: 0BSD
//! Directory archives and their ordered, case-insensitive lookup alternatives.

use crate::{FormatError, Reader, Result};
use std::collections::BTreeSet;

const DIR_HASH_BUCKETS: usize = 1024;
const HEAD_BYTES: usize = DIR_HASH_BUCKETS * 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirEntry<'a> {
    pub name: &'a [u8],
    pub offset: u32,
    pub size: u32,
    pub bucket: u16,
}

#[derive(Debug)]
pub struct WaDirArchive<'a> {
    file: &'a [u8],
    entries: Vec<DirEntry<'a>>,
    pub declared_byte_count: u32,
    pub table_start_offset: u32,
}

pub fn name_hash(name: &[u8]) -> u16 {
    name.iter().fold(0, |hash, &byte| {
        let rotated = (hash << 1) | (hash >> 9);
        (rotated + u16::from(byte)) & 1023
    })
}

impl<'a> WaDirArchive<'a> {
    pub fn parse(file: &'a [u8]) -> Result<Self> {
        let mut reader = Reader::new(file);
        let magic = reader.array::<4>()?;
        reader.check(&magic == b"DIR\x1a", "invalid DIR magic")?;
        let declared_byte_count = reader.u32()?;
        let table_start_offset = reader.u32()?;
        let beginning_of_table =
            (table_start_offset as usize)
                .checked_add(4)
                .ok_or(FormatError {
                    offset: 8,
                    reason: "DIR table offset overflow",
                })?;
        let table = file
            .get(beginning_of_table..declared_byte_count as usize)
            .ok_or(FormatError {
                offset: beginning_of_table,
                reason: "DIR table outside file",
            })?;
        let mut heads = Reader::new(table);
        let mut reached = BTreeSet::new();
        let mut entries = Vec::new();
        for bucket in 0..DIR_HASH_BUCKETS {
            let mut link = heads.u32()?;
            while link != 0 {
                let position = (link as usize)
                    .checked_sub(4)
                    .filter(|&value| value >= HEAD_BYTES)
                    .ok_or(FormatError {
                        offset: beginning_of_table,
                        reason: "DIR link points into bucket heads",
                    })?;
                let record = table.get(position..).ok_or(FormatError {
                    offset: beginning_of_table,
                    reason: "DIR link points outside table",
                })?;
                let offset = beginning_of_table + position;
                if !reached.insert(position) {
                    return Err(FormatError {
                        offset,
                        reason: "DIR entry reached twice",
                    });
                }
                let mut fields = Reader::new(record);
                fields.offset = offset;
                link = fields.u32()?;
                let offset_in_file = fields.u32()?;
                let size = fields.u32()?;
                let name_terminator_offset = fields
                    .rest
                    .iter()
                    .position(|&b| b == 0)
                    .ok_or_else(|| fields.error("unterminated DIR entry name"))?;
                entries.push(DirEntry {
                    name: &fields.rest[..name_terminator_offset],
                    offset: offset_in_file,
                    size,
                    bucket: u16::try_from(bucket).expect("10-bit bucket"),
                });
            }
        }
        Ok(Self {
            file,
            entries,
            declared_byte_count,
            table_start_offset,
        })
    }

    pub fn entries(&self) -> &[DirEntry<'a>] {
        &self.entries
    }

    pub fn find(&self, name_alternatives: &str) -> Result<&DirEntry<'a>> {
        let name_alternatives = name_alternatives.split('\0').next().unwrap_or_default();
        if name_alternatives.len() > 255 {
            return Err(FormatError {
                offset: 0,
                reason: "DIR lookup name exceeds 255 bytes",
            });
        }
        let mut lowercase = [0u8; 255];
        let query = &mut lowercase[..name_alternatives.len()];
        query.copy_from_slice(name_alternatives.as_bytes());
        query.make_ascii_lowercase();
        for name in query.split(|&byte| byte == b'|') {
            let bucket = name_hash(name);
            let start = self.entries.partition_point(|entry| entry.bucket < bucket);
            let mut chain = self.entries[start..]
                .iter()
                .take_while(|entry| entry.bucket == bucket);
            if let Some(entry) = chain.find(|entry| entry.name == name) {
                return Ok(entry);
            }
        }
        Err(FormatError {
            offset: 0,
            reason: "DIR record not found",
        })
    }

    pub fn record_named(&self, name_alternatives: &str) -> Result<&'a [u8]> {
        self.record(self.find(name_alternatives)?)
    }

    pub fn record(&self, entry: &DirEntry<'_>) -> Result<&'a [u8]> {
        let offset = entry.offset as usize;
        self.file
            .get(offset..)
            .and_then(|tail| tail.get(..entry.size as usize))
            .ok_or(FormatError {
                offset,
                reason: "DIR record outside file",
            })
    }
}
