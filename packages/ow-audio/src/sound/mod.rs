// SPDX-License-Identifier: 0BSD
//! Presentation-only sources for match audio.

mod names;

use std::sync::Arc;

use ow_formats::wav::{Mode, decode_wave_audio, signed_pcm16_samples};

pub trait PackSource {
    fn read(&self, path: &str) -> std::io::Result<Vec<u8>>;
}
pub use names::default_voice_soundbank;
pub use names::{effect_name, music_name, speech_names};

/// Interleaved signed 16-bit PCM with the source file's sample rate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sample {
    pub rate: u32,
    pub channels: u16,
    pub pcm: Vec<i16>,
}

impl Sample {
    pub fn is_valid(&self) -> bool {
        self.rate != 0
            && matches!(self.channels, 1 | 2)
            && !self.pcm.is_empty()
            && self.pcm.len().is_multiple_of(usize::from(self.channels))
    }

    /// Validates and decodes PCM. Stream mode omits the classic 256-byte tail.
    pub fn from_wav(bytes: &[u8], mode: Mode) -> Option<Self> {
        Self::decode(decode_wave_audio(bytes, mode).ok()?, mode)
    }
    fn decode(mut wav: ow_formats::wav::Wav<'_>, mode: Mode) -> Option<Self> {
        let format = wav.format;
        if !format.is_supported_pcm()
            || wav.samples.is_empty()
            || wav.samples.len() != wav.payload_byte_count
            || !wav
                .payload_byte_count
                .is_multiple_of(usize::from(format.block_align))
        {
            return None;
        }
        if mode == Mode::Stream {
            let end = wav.samples.len().checked_sub(256)?;
            if end == 0 {
                return None;
            }
            wav.samples = &wav.samples[..end];
        }
        Some(Self {
            rate: format.rate,
            channels: format.channels,
            pcm: signed_pcm16_samples(&wav),
        })
    }
}

/// An effect provider can be a single folder or custom Rust code. Returning
/// None lets a layered pack fall back to another source. Lookup is cached
/// by the client until the corresponding pack or bank is replaced.
pub trait SoundPack {
    /// An asynchronous source must not cache an outstanding request as a missing track.
    fn request_music(&self, id: i32) -> MusicLoad {
        match self.music_with_loop(id) {
            Some((sample, start)) => MusicLoad::Ready(sample, start),
            None => MusicLoad::Missing,
        }
    }

    fn effect(&self, id: i32) -> Option<Arc<Sample>>;

    fn music(&self, _track: i32) -> Option<Arc<Sample>> {
        None
    }
    /// Return PCM and the first frame to repeat. Ordinary WAVs loop from zero.
    fn music_with_loop(&self, track: i32) -> Option<(Arc<Sample>, usize)> {
        self.music(track).map(|pcm| (pcm, 0))
    }
}

impl<T: SoundPack + ?Sized> SoundPack for Box<T> {
    fn request_music(&self, id: i32) -> MusicLoad {
        (**self).request_music(id)
    }

    fn effect(&self, id: i32) -> Option<Arc<Sample>> {
        (**self).effect(id)
    }

    fn music(&self, track: i32) -> Option<Arc<Sample>> {
        (**self).music(track)
    }
    fn music_with_loop(&self, track: i32) -> Option<(Arc<Sample>, usize)> {
        (**self).music_with_loop(track)
    }
}

pub trait Soundbank {
    /// Looks up a team voice sample by its one-based classic category.
    fn line(&self, category: i32) -> Option<Arc<Sample>>;
}

impl<T: Soundbank + ?Sized> Soundbank for Box<T> {
    fn line(&self, category: i32) -> Option<Arc<Sample>> {
        (**self).line(category)
    }
}

/// Matches the installed game directory structure through a read-only source.
/// A `DataOverlay` or in-memory reader can supply the files.
pub struct LegacySoundPack<S> {
    source: S,
}

impl<S: PackSource> LegacySoundPack<S> {
    pub fn new(source: S) -> Self {
        Self { source }
    }
}

impl<S: PackSource> SoundPack for LegacySoundPack<S> {
    fn effect(&self, id: i32) -> Option<Arc<Sample>> {
        let name = effect_name(id)?;
        read_sample(
            &self.source,
            &format!("Data/Wav/Effects/{name}.wav"),
            Mode::Match,
        )
    }

    fn music(&self, track: i32) -> Option<Arc<Sample>> {
        self.music_with_loop(track).map(|(pcm, _)| pcm)
    }
    fn music_with_loop(&self, track: i32) -> Option<(Arc<Sample>, usize)> {
        let name = music_name(track)?;
        let bytes = self.source.read(&format!("Data/Streams/{name}.wav")).ok()?;
        let wav = decode_wave_audio(&bytes, Mode::Stream).ok()?;
        // W:A skips four source bytes on a repeat, before conversion to PCM16.
        let stride = usize::from(wav.format.block_align);
        let sample = Sample::decode(wav, Mode::Stream)?;
        Some((Arc::new(sample), 4 / stride))
    }
}

/// Looks in `User/Speech/<bank>` and `Data/User/Speech/<bank>` in that order,
/// then uses the specified retail default bank (English unless configured).
pub struct LegacySoundbank<S> {
    source: S,
    bank: String,
    default_soundbank: String,
    from_data: Option<bool>,
}

impl<S: PackSource> LegacySoundbank<S> {
    pub fn new(source: S, bank: impl Into<String>) -> Self {
        Self {
            source,
            bank: bank.into(),
            default_soundbank: "English".into(),
            from_data: None,
        }
    }

    /// Use the source recorded with the team when its speech directory is known.
    pub fn from_data(mut self, from_data: bool) -> Self {
        self.from_data = Some(from_data);
        self
    }

    pub fn with_default_bank(mut self, bank: impl Into<String>) -> Self {
        self.default_soundbank = bank.into();
        self
    }

    fn find_line(&self, root: &str, bank: &str, names: &[&str]) -> Option<Arc<Sample>> {
        if bank.is_empty() || bank.contains(['/', '\\', ':', '\0']) || bank.ends_with([' ', '.']) {
            return None;
        }
        names.iter().find_map(|name| {
            let path = format!("{root}/{bank}/{name}.wav");
            read_sample(&self.source, &path, Mode::Match)
        })
    }
}

impl<S: PackSource> Soundbank for LegacySoundbank<S> {
    fn line(&self, category: i32) -> Option<Arc<Sample>> {
        let names = speech_names(category)?;
        if self.from_data != Some(true)
            && let Some(sample) = self.find_line("User/Speech", &self.bank, names)
        {
            return Some(sample);
        }
        if self.from_data != Some(false) {
            if let Some(sample) = self.find_line("Data/User/Speech", &self.bank, names) {
                return Some(sample);
            }
            if self.bank.eq_ignore_ascii_case(&self.default_soundbank) {
                return None;
            }
        }
        self.find_line("Data/User/Speech", &self.default_soundbank, names)
    }
}

fn read_sample(source: &impl PackSource, path: &str, mode: Mode) -> Option<Arc<Sample>> {
    Sample::from_wav(&source.read(path).ok()?, mode).map(Arc::new)
}

pub enum MusicLoad {
    Pending,
    Missing,
    Ready(Arc<Sample>, usize),
}

/// Only the selected roster's voice lines are decoded during preparation.
pub struct PreparedBank(Vec<Option<Arc<Sample>>>);
impl PreparedBank {
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(Option::is_none)
    }

    pub fn load(bank: &impl Soundbank) -> Self {
        Self(
            (0..names::SPEECH_SOUND_NAMES.len() as i32)
                .map(|id| bank.line(id))
                .collect(),
        )
    }
}
impl Soundbank for PreparedBank {
    fn line(&self, id: i32) -> Option<Arc<Sample>> {
        self.0.get(usize::try_from(id).ok()?)?.clone()
    }
}

pub struct PreparedEffects(Vec<Option<Arc<Sample>>>);
impl PreparedEffects {
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(Option::is_none)
    }

    pub fn load(pack: &impl SoundPack) -> Self {
        Self(
            (1..=names::SOUND_EFFECT_NAMES.len() as i32)
                .map(|id| pack.effect(id))
                .collect(),
        )
    }
}
impl SoundPack for PreparedEffects {
    fn effect(&self, id: i32) -> Option<Arc<Sample>> {
        self.0
            .get(usize::try_from(id).ok()?.checked_sub(1)?)?
            .clone()
    }
}
