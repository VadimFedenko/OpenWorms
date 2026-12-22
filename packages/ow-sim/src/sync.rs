//! Canonical state serialization uses the same byte stream for hashing and snapshots.
use alloc::vec::Vec;

pub trait ByteSink {
    fn write(&mut self, data: &[u8]);
    fn position(&self) -> usize;
    fn align(&mut self, boundary: usize) {
        while !self.position().is_multiple_of(boundary) {
            self.write(&[0xff]);
        }
    }
    /// Align to four bytes, then write one little-endian word.
    fn dword(&mut self, value: u32) {
        self.align(4);
        self.write(&value.to_le_bytes());
    }
    fn block(&mut self, data: &[u8]) {
        self.align(4);
        self.write(data);
    }
}

impl ByteSink for Vec<u8> {
    fn position(&self) -> usize {
        self.len()
    }
    fn write(&mut self, data: &[u8]) {
        self.extend_from_slice(data);
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SerializedRoundState {
    pub checksummed_bytes: Vec<u8>,
    pub non_checksummed_bytes: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Checksum(pub u32);

#[derive(Default)]
pub(crate) struct HashSink {
    pub hash: Checksum,
    count: usize,
}
impl ByteSink for HashSink {
    fn position(&self) -> usize {
        self.count
    }
    fn write(&mut self, data: &[u8]) {
        self.count += data.len();
        self.hash.write(data);
    }
}
impl Checksum {
    pub fn write(&mut self, data: &[u8]) {
        for &byte in data {
            self.0 = self.0.rotate_left(3).wrapping_add(u32::from(byte));
        }
    }
}

impl Checksum {
    /// Sum separate row checksums, excluding the padding after each visible row.
    pub fn bitmap(bytes: &[u8], stride: usize, row_byte_count: usize) -> Option<Self> {
        if stride == 0 || row_byte_count > stride || !bytes.len().is_multiple_of(stride) {
            return None;
        }
        let mut sum = 0u32;
        for row in bytes.chunks_exact(stride) {
            let mut line = Self::default();
            line.write(&row[..row_byte_count]);
            sum = sum.wrapping_add(line.0);
        }
        Some(Self(sum))
    }

    pub fn with_land(self, collision: Self, legacy_art: Option<Self>) -> Self {
        Self(
            self.0
                .wrapping_add(collision.0)
                .wrapping_add(legacy_art.unwrap_or_default().0),
        )
    }
}
