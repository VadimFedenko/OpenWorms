// SPDX-License-Identifier: 0BSD
use crate::{Reader, Result, extend_match};

pub const MAXIMUM_DECODED_PAYLOAD: usize = 1024;

struct LzssControlBits<'a> {
    input: Reader<'a>,
    control: u8,
    left: u8,
}

impl LzssControlBits<'_> {
    fn read_control_bits(&mut self, bit_count: u8) -> Result<usize> {
        let mut value = 0;
        for _ in 0..bit_count {
            self.left -= 1;
            value = (value << 1) | usize::from((self.control >> self.left) & 1);
            if self.left == 0 {
                self.control = self.input.u8()?;
                self.left = 8;
            }
        }
        Ok(value)
    }
}

pub fn decompress_lzss(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut input = Reader::new(bytes);
    let control = input.u8()?;
    let mut bits = LzssControlBits {
        input,
        control,
        left: 8,
    };
    let mut out = Vec::new();
    loop {
        if bits.read_control_bits(1)? == 0 {
            let length = bits.read_control_bits(8)? + 1;
            bits.input.check(
                length + out.len() <= MAXIMUM_DECODED_PAYLOAD,
                "LZSS output limit exceeded",
            )?;
            bits.input.check(
                length < bits.input.rest.len(),
                "LZSS literal run overruns input",
            )?;
            out.extend(bits.input.take(length)?);
        } else {
            let code = bits.read_control_bits(4)?;
            let distance = bits.read_control_bits(8)?;
            let (distance, length) = if code != 0 {
                (distance + 1, code + 2)
            } else if distance == 0 {
                return Ok(out);
            } else {
                (distance, bits.read_control_bits(8)? + 18)
            };
            bits.input
                .check(distance <= out.len(), "LZSS match begins before output")?;
            bits.input.check(
                length + out.len() <= MAXIMUM_DECODED_PAYLOAD,
                "LZSS output limit exceeded",
            )?;
            extend_match(&mut out, distance, length);
        }
    }
}

struct LzssBitWriter {
    data: Vec<u8>,
    control: usize,
    used: u8,
}

impl LzssBitWriter {
    fn write(&mut self, count: u8, value: usize) {
        for shift in (0..count).rev() {
            self.data[self.control] |= (((value >> shift) & 1) as u8) << (7 - self.used);
            self.used += 1;
            if self.used == 8 {
                self.control = self.data.len();
                self.data.push(0);
                self.used = 0;
            }
        }
    }

    fn literal(&mut self, literal: &[u8]) {
        if !literal.is_empty() {
            self.write(1, 0);
            self.write(8, literal.len() - 1);
            self.data.extend(literal);
        }
    }
}

// Keep a FIFO chain per prefix hash. The extra slot lets us evict an old
// position before its link is reused. Only three-byte matches are encodable.
struct Dictionary {
    first: [usize; 256],
    last: [usize; 256],
    next: [usize; 256],
    indexed: usize,
}

impl Dictionary {
    const END: usize = usize::MAX;

    fn new() -> Self {
        Self {
            first: [Self::END; 256],
            last: [Self::END; 256],
            next: [Self::END; 256],
            indexed: 0,
        }
    }

    fn bucket(bytes: &[u8]) -> usize {
        usize::from(bytes[0].rotate_left(5) ^ bytes[1].rotate_left(2) ^ bytes[2])
    }

    fn insert(&mut self, data: &[u8], pos: usize) {
        if pos >= 255 {
            let old = pos - 255;
            self.first[Self::bucket(&data[old..])] = self.next[old & 255];
        }
        let bucket = Self::bucket(&data[pos..]);
        if self.first[bucket] == Self::END {
            self.first[bucket] = pos;
        } else {
            self.next[self.last[bucket] & 255] = pos;
        }
        self.last[bucket] = pos;
        self.next[pos & 255] = Self::END;
    }

    fn longest(&mut self, data: &[u8], at: usize) -> (usize, usize) {
        let limit = (data.len() - at).min(273);
        if limit < 3 {
            return (0, 0);
        }
        // Long runs often match the entire oldest window prefix. It wins
        // every tie, so dictionary maintenance can wait until the next miss.
        let oldest = at.saturating_sub(255);
        if at != 0 && data[oldest..oldest + limit] == data[at..at + limit] {
            return (at - oldest, limit);
        }
        for pos in self.indexed..at {
            self.insert(data, pos);
        }
        self.indexed = at;
        let mut source = self.first[Self::bucket(&data[at..])];
        let mut best = (0, 0);
        while source != Self::END {
            if data[source..source + 3] == data[at..at + 3] {
                let mut len = 3;
                while len < limit && data[source + len] == data[at + len] {
                    len += 1;
                }
                if len == limit {
                    return (at - source, len);
                }
                if len > best.1 {
                    best = (at - source, len);
                }
            }
            source = self.next[source & 255];
        }
        best
    }
}

pub fn compress_lzss(data: &[u8]) -> Vec<u8> {
    let mut writer = LzssBitWriter {
        data: vec![0],
        control: 0,
        used: 0,
    };
    let mut dictionary = Dictionary::new();
    let mut position: usize = 0;
    let mut literal_start = 0;
    while position < data.len() {
        let (distance, length) = dictionary.longest(data, position);
        if length == 0 {
            position += 1;
            if position - literal_start == 256 {
                writer.literal(&data[literal_start..position]);
                literal_start = position;
            }
            continue;
        }
        writer.literal(&data[literal_start..position]);
        writer.write(1, 1);
        if length < 18 {
            writer.write(4, length - 2);
            writer.write(8, distance - 1);
        } else {
            writer.write(4, 0);
            writer.write(8, distance);
            writer.write(8, length - 18);
        }
        position += length;
        literal_start = position;
    }
    writer.literal(&data[literal_start..]);
    writer.write(13, 4096);
    writer.data
}
