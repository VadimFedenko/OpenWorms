// SPDX-License-Identifier: 0BSD
use crate::{FormatError, Reader, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Match,
    Frontend,
    Stream,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaveAudioFormat {
    pub file_format_tag: u16,
    pub channels: u16,
    pub rate: u32,
    pub average_bytes: u32,
    pub block_align: u16,
    pub bits: u16,
    pub extra: u16,
}

impl WaveAudioFormat {
    pub fn is_supported_pcm(&self) -> bool {
        self.file_format_tag == 1
            && matches!(self.channels, 1 | 2)
            && matches!(self.bits, 8 | 16)
            && (100..=200000).contains(&self.rate)
            && self.block_align == self.channels * self.bits / 8
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wav<'a> {
    pub format: WaveAudioFormat,
    pub payload_offset: usize,
    pub payload_byte_count: usize,
    pub samples: &'a [u8],
}

#[derive(Clone, Copy)]
struct Chunk {
    tag: [u8; 4],
    body: usize,
    size: usize,
    form_type: Option<[u8; 4]>,
}
impl Chunk {
    fn read(file: &[u8], offset: usize, read_form: bool) -> Option<Self> {
        let mut reader = Reader::new(file.get(offset..)?);
        let tag = reader.array::<4>().ok()?;
        let size = usize::try_from(reader.u32().ok()?).ok()?;
        let form_type = if read_form && matches!(&tag, b"RIFF" | b"LIST") {
            Some(reader.array::<4>().ok()?)
        } else {
            None
        };
        Some(Self {
            tag,
            body: offset + 8,
            size,
            form_type,
        })
    }
    fn next(self) -> usize {
        self.body
            .saturating_add(self.size)
            .saturating_add(self.size & 1)
    }
    fn end(self) -> usize {
        self.body.saturating_add(self.size)
    }
    fn payload(self, file: &[u8]) -> &[u8] {
        &file[self.body..self.end().min(file.len())]
    }
}

fn fail(offset: usize, reason: &'static str) -> FormatError {
    FormatError { offset, reason }
}

fn find_chunk(
    file: &[u8],
    mut at: usize,
    end: usize,
    matches_chunk: impl Fn(Chunk) -> bool,
) -> Option<Chunk> {
    while at < end {
        let chunk = Chunk::read(file, at, true)?;
        if matches_chunk(chunk) {
            return Some(chunk);
        }
        at = chunk.next();
    }
    None
}

fn read_format(bytes: &[u8]) -> WaveAudioFormat {
    let mut buffer = [0; 18];
    let len = buffer.len().min(bytes.len());
    buffer[..len].copy_from_slice(&bytes[..len]);
    let mut r = Reader::new(&buffer);
    WaveAudioFormat {
        file_format_tag: r.u16().unwrap(),
        channels: r.u16().unwrap(),
        rate: r.u32().unwrap(),
        average_bytes: r.u32().unwrap(),
        block_align: r.u16().unwrap(),
        bits: r.u16().unwrap(),
        extra: r.u16().unwrap(),
    }
}

fn validate(format: WaveAudioFormat, chunk: Chunk) -> Result<()> {
    if !(4..=0x0fffffff).contains(&chunk.size) {
        return Err(fail(chunk.body, "invalid WAV buffer size"));
    }
    if !format.is_supported_pcm() {
        return Err(fail(chunk.body, "unsupported WAV PCM format"));
    }
    Ok(())
}

pub fn decode_wave_audio(file: &[u8], mode: Mode) -> Result<Wav<'_>> {
    let is_wave = |c: Chunk| c.tag == *b"RIFF" && c.form_type == Some(*b"WAVE");
    let riff = if mode == Mode::Frontend {
        find_chunk(file, 0, file.len(), is_wave)
    } else {
        Chunk::read(file, 0, true).filter(|&c| is_wave(c))
    }
    .ok_or_else(|| fail(0, "missing RIFF WAVE header"))?;
    let start = riff.body + 4;
    let end = riff.end();
    let mut format = None;
    let mut data = None;
    if mode == Mode::Match {
        let signed_end = u32::try_from(riff.size)
            .unwrap()
            .wrapping_add(8)
            .cast_signed();
        let mut at = start;
        while i32::try_from(at).is_ok_and(|at| at < signed_end) {
            let chunk =
                Chunk::read(file, at, false).ok_or_else(|| fail(at, "truncated WAV chunk"))?;
            if chunk.next() > end {
                return Err(fail(at, "WAV chunk exceeds RIFF size"));
            }
            match &chunk.tag {
                b"fmt " => {
                    if chunk.size > 18 {
                        return Err(fail(at, "WAV format chunk exceeds 18 bytes"));
                    }
                    format = Some(read_format(chunk.payload(file)));
                }
                b"data" => {
                    data = Some(chunk);
                    break;
                }
                _ => {}
            }
            at = chunk.next();
        }
    } else {
        let chunk = find_chunk(file, start, end, |c| c.tag == *b"fmt ")
            .ok_or_else(|| fail(start, "missing WAV format"))?;
        let bytes = chunk.payload(file);
        let limit = if mode == Mode::Stream { 65535 } else { 1024 };
        let capacity = if mode == Mode::Stream {
            chunk.size & limit
        } else {
            limit
        };
        if chunk.size > limit && bytes.len() > capacity {
            return Err(fail(chunk.body, "WAV format chunk too large"));
        }
        if bytes.len() != chunk.size {
            return Err(fail(chunk.body, "truncated WAV format"));
        }
        if mode == Mode::Frontend && chunk.size < 16 {
            return Err(fail(chunk.body, "short WAV format"));
        }
        let mut parsed = read_format(bytes);
        if mode == Mode::Frontend && chunk.size < 18 {
            parsed.extra = 0;
        }
        if parsed.file_format_tag != 1 {
            return Err(fail(chunk.body, "WAV is not PCM"));
        }
        format = Some(parsed);
        let start = if mode == Mode::Frontend {
            chunk.next()
        } else {
            start
        };
        data = find_chunk(file, start, end, |c| c.tag == *b"data");
    }
    let data = data.ok_or_else(|| fail(start, "missing WAV samples"))?;
    let format = format.ok_or_else(|| fail(data.body, "WAV samples precede format"))?;
    let samples = data.payload(file);
    if mode == Mode::Stream {
        if data.size < 256 {
            return Err(fail(data.body, "WAV stream too short"));
        }
    } else {
        validate(format, data)?;
        if mode == Mode::Frontend && samples.len() != data.size {
            return Err(fail(data.body, "truncated WAV samples"));
        }
    }
    Ok(Wav {
        format,
        payload_offset: data.body,
        payload_byte_count: data.size,
        samples,
    })
}
pub fn signed_pcm16_samples(wav: &Wav<'_>) -> Vec<i16> {
    if wav.format.bits == 8 {
        wav.samples
            .iter()
            .map(|&b| (i16::from(b) - 128) * 256)
            .collect()
    } else {
        wav.samples
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(i16::from_le_bytes)
            .collect()
    }
}
