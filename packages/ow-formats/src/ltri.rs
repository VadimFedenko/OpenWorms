// SPDX-License-Identifier: 0BSD
use crate::{Reader, Result};

#[derive(Clone, Debug)]
pub struct LtriDrawing {
    pub width: u16,
    pub height: u16,
    pub pixels: Vec<u8>,
    pub stream_byte_count: usize,
}

const LTRI_SENTINEL: i32 = 30000;

#[derive(Clone)]
struct LtriFrequencyModel(Vec<(u32, u32)>);

impl LtriFrequencyModel {
    fn new(symbols: u32) -> Self {
        Self((0..symbols).map(|id| (id, 1)).collect())
    }

    fn observe(&mut self, rank: usize, total: u32) {
        if total > 32766 {
            for (_, frequency) in &mut self.0 {
                *frequency = (*frequency).div_ceil(2);
            }
        }
        let frequency = self.0[rank].1;
        let destination = self.0.partition_point(|entry| entry.1 > frequency);
        self.0.swap(rank, destination);
        self.0[destination].1 += 1;
    }
}

struct Arithmetic<'a> {
    input: Reader<'a>,
    byte: u8,
    remaining: u8,
    low: u32,
    high: u32,
    value: u32,
}

impl Arithmetic<'_> {
    fn bit(&mut self) -> Result<u32> {
        if self.remaining == 0 {
            self.byte = self.input.u8()?;
            self.remaining = 8;
        }
        self.remaining -= 1;
        Ok(u32::from((self.byte >> self.remaining) & 1))
    }

    fn read(&mut self, model: &mut LtriFrequencyModel) -> Result<u32> {
        let total: u32 = model.0.iter().map(|entry| entry.1).sum();
        let range = self.high - self.low;
        let target = ((self.value - self.low + 1) * total - 1) / range;
        let mut upper = total;
        let mut decoded = None;
        for (rank, &(id, frequency)) in model.0.iter().enumerate() {
            let lower = upper - frequency;
            if target >= lower {
                decoded = Some((rank, id, lower, upper));
                break;
            }
            upper = lower;
        }
        let (rank, id, lower, upper) =
            decoded.ok_or_else(|| self.input.error("invalid LTRI arithmetic state"))?;
        self.high = self.low + range * upper / total;
        self.low += range * lower / total;
        loop {
            let shift = if self.low >= 65536 {
                65536
            } else if self.low >= 32768 && self.high <= 98304 {
                32768
            } else if self.high <= 65536 {
                0
            } else {
                break;
            };
            self.low = (self.low - shift) * 2;
            self.high = (self.high - shift) * 2;
            self.value = (self.value - shift) * 2 + self.bit()?;
        }
        model.observe(rank, total);
        Ok(id)
    }

    fn run(&mut self, model: &mut LtriFrequencyModel, width: i32) -> Result<i32> {
        let mut length = 0;
        loop {
            let symbol = self.read(model)? as i32;
            if symbol <= 63 {
                return Ok((length + symbol).min(width));
            }
            length = (length + (symbol - 63) * 64).min(width);
        }
    }
}

pub fn parse_ltri(bytes: &[u8]) -> Result<LtriDrawing> {
    let mut input = Reader::new(bytes);
    let valid = input.take(4)? == b"LTRI";
    input.check(valid, "invalid LTRI signature")?;
    input.take(6)?;
    let width = input.u16()?;
    let height = input.u16()?;
    input.take(14)?;
    let count = usize::from(width) * usize::from(height);
    input.check(
        width != 0
            && height != 0
            && i32::from(width) < LTRI_SENTINEL
            && i32::from(height) < LTRI_SENTINEL
            && count <= 128 * 1024 * 1024,
        "invalid LTRI dimensions",
    )?;
    let mut code = Arithmetic {
        input,
        byte: 0,
        remaining: 0,
        low: 0,
        high: 131072,
        value: 0,
    };
    for _ in 0..17 {
        code.value = code.value * 2 + code.bit()?;
    }
    let mut pixels = vec![0; count];
    let row_width = i32::from(width);
    let mut modes = vec![LtriFrequencyModel::new(9); 81];
    let mut runs = [LtriFrequencyModel::new(104), LtriFrequencyModel::new(104)];
    let (mut previous_mode, mut last_mode) = (4, 4);
    let mut above = vec![-LTRI_SENTINEL, LTRI_SENTINEL, LTRI_SENTINEL, LTRI_SENTINEL];
    for row in pixels.chunks_exact_mut(usize::from(width)) {
        let mut changes = vec![-LTRI_SENTINEL];
        let (mut x, mut color, mut reference) = (-1, 0, 1);
        while x < row_width {
            code.input
                .check(changes.len() + 3 <= 32768, "LTRI row exceeds change limit")?;
            let mode = code.read(&mut modes[previous_mode * 9 + last_mode])? as usize;
            previous_mode = last_mode;
            last_mode = mode;
            if mode == 0 {
                x = x.max(0);
                for run_color in [color, 1 - color] {
                    let end = x + code.run(&mut runs[run_color], row_width - x)?;
                    if run_color != 0 {
                        black_span(&mut changes, x, end);
                    }
                    x = end;
                }
            } else {
                while reference > 1 && above[reference - 1] > x {
                    reference -= 1;
                }
                while above.get(reference).is_some_and(|&point| point <= x) {
                    reference += 1;
                }
                if (!reference & 1) != color {
                    reference += 1;
                }
                if mode == 8 {
                    reference += 1;
                }
                let base = above
                    .get(reference)
                    .copied()
                    .ok_or_else(|| code.input.error("invalid LTRI row reference"))?;
                let end = base.min(row_width) + if mode == 8 { 0 } else { 4 - mode as i32 };
                if color != 0 {
                    black_span(&mut changes, x.max(0), end);
                }
                if mode != 8 {
                    color ^= 1;
                }
                x = end;
            }
        }
        rasterize(row, &changes[1..]);
        changes.extend([LTRI_SENTINEL; 3]);
        above = changes;
    }
    Ok(LtriDrawing {
        width,
        height,
        pixels,
        stream_byte_count: code.input.offset - 28,
    })
}

fn black_span(changes: &mut Vec<i32>, from: i32, to: i32) {
    if let Some(last) = changes.last_mut().filter(|last| **last == from) {
        *last = to;
    } else {
        changes.extend([from, to]);
    }
}

// The codec emits unsigned 16-bit lengths, including when a transition
// moves backwards. Clip the run, but keep the original edges for prediction
// on the next row.
fn rasterize(row: &mut [u8], transition_columns: &[i32]) {
    let width = row.len() as i32;
    let mut x = 0;
    let mut previous = 0;
    for (index, &edge) in transition_columns.iter().enumerate() {
        let length = (edge.min(width) - previous) as u16;
        let end = (x + usize::from(length)).min(row.len());
        if index % 2 == 1 {
            row[x..end].fill(1);
        }
        if end == row.len() {
            break;
        }
        x = end;
        previous = edge;
    }
}
