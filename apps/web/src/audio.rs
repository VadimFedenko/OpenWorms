// SPDX-License-Identifier: 0BSD
//! Preparing the bank uses the desktop resolver. Once installed, the mixer only sees PCM.
use super::Viewer;
use ow_audio::{
    LegacySoundPack, MatchAudio, PackSource, PreparedBank, PreparedEffects, roster_banks,
};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, ErrorKind};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
#[derive(Default)]
pub struct SoundFiles {
    files: BTreeMap<String, Vec<u8>>,
    bytes: usize,
}

#[wasm_bindgen]
impl SoundFiles {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn supply(&mut self, path: String, data: Vec<u8>) -> Result<(), String> {
        let bytes = self.bytes.saturating_add(data.len());
        // Match WAVs only. Do not retain an installation or long music streams.
        if self.files.len() >= 512 || data.len() > 2 << 20 || bytes > 24 << 20 {
            return Err(crate::input::language().text("web.audio_size").to_owned());
        }
        self.files.insert(path, data);
        self.bytes = bytes;
        Ok(())
    }
}

impl PackSource for &SoundFiles {
    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        self.files
            .get(path)
            .cloned()
            .ok_or(ErrorKind::NotFound.into())
    }
}

#[derive(Default)]
struct Paths(RefCell<BTreeSet<String>>);

impl PackSource for &Paths {
    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        self.0.borrow_mut().insert(path.to_owned());
        Err(ErrorKind::NotFound.into())
    }
}

fn prepare(
    replay: &ow_formats::Replay,
    source: impl PackSource + Clone,
    hz: u32,
) -> Option<MatchAudio> {
    let effects = PreparedEffects::load(&LegacySoundPack::new(source.clone()));
    let mut any = !effects.is_empty();
    let mut audio = MatchAudio::new(hz, effects);
    audio.set_playlist(&[]);
    for (i, bank) in roster_banks(source, replay).enumerate() {
        let bank = PreparedBank::load(&bank);
        any |= !bank.is_empty();
        audio.set_soundbank(i as i32 + 1, bank);
    }
    any.then_some(audio)
}

#[wasm_bindgen]
impl Viewer {
    /// Enumerate the same effect and roster-specific voice candidates as native.
    /// Missing candidates cost no disk reads: the host already indexed its folder.
    pub fn sound_paths(&self) -> Vec<String> {
        let paths = Paths::default();
        prepare(self.playback.recording(), &paths, 48_000);
        paths.0.into_inner().into_iter().collect()
    }
    pub fn enable_sound(&mut self, files: SoundFiles, hz: u32) -> Result<(), String> {
        if !(8_000..=192_000).contains(&hz) {
            return Err(crate::input::language().text("web.audio_rate").to_owned());
        }
        let audio = prepare(self.playback.recording(), &files, hz)
            .ok_or_else(|| crate::input::language().text("web.audio_folder").to_owned())?;
        self.playback.replace_audio(Some(audio));
        self.output = Output::default();
        Ok(())
    }
    pub fn take_sound(&mut self) -> Vec<i16> {
        std::mem::take(&mut self.output.pcm)
    }
    pub fn mute_sound(&mut self, muted: bool) {
        if let Some(audio) = self.playback.audio_mut() {
            audio.reset();
            audio.silent = muted;
        }
        self.output = Output::default();
    }
    pub fn disable_sound(&mut self) {
        self.playback.replace_audio(None);
        self.output = Output::default();
    }
}

#[derive(Default)]
pub(super) struct Output {
    pub pcm: Vec<i16>,
    remainder: u32,
    speed: (u32, u32),
}
impl Output {
    pub fn render_step(&mut self, audio: &mut MatchAudio, speed: (u32, u32)) {
        if audio.silent {
            return;
        }
        if speed != self.speed {
            self.speed = speed;
            self.remainder = 0;
            audio.update_playback_speed(speed.0, speed.1);
        }
        let hz = audio.output_sample_rate();
        let denominator = 50 * speed.0;
        let samples = hz * speed.1 + self.remainder;
        let frames = samples / denominator;
        self.remainder = samples % denominator;
        // A delayed animation frame may catch up many ticks. Never queue a large backlog.
        if self.pcm.len() + frames as usize * 2 > hz as usize / 2 {
            self.pcm.clear();
        }
        let start = self.pcm.len();
        self.pcm.resize(start + frames as usize * 2, 0);
        audio.render(&mut self.pcm[start..]);
    }
}
