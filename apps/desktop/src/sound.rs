// SPDX-License-Identifier: 0BSD
use super::output::Output;
use openworms_desktop::overlay::DataOverlay;
use openworms_desktop::{
    config::Audio,
    folder_sound::{BufferedPack, FolderSoundPack},
};
use ow_audio::{LegacySoundPack, LegacySoundbank, MatchAudio, PreparedBank, roster_banks};
use ow_formats::Replay;
use ow_scene::Language;
use std::sync::Arc;

const AUDIO_SAMPLE_RATE: u32 = 48_000;

pub fn parse_volume_percent(
    arg: Option<std::ffi::OsString>,
    language: &Language,
) -> Result<u32, &str> {
    arg.and_then(|s| s.to_str()?.parse().ok())
        .filter(|&n| n <= 100)
        .ok_or_else(|| language.text("cli.volume"))
}

pub fn open_playback_audio(
    settings: &Audio,
    files: DataOverlay,
    replay: &Replay,
    language: Arc<Language>,
) -> Result<(PlaybackSound, MatchAudio), String> {
    let output = Output::open(AUDIO_SAMPLE_RATE, language.clone())?;
    let mut audio = MatchAudio::legacy(AUDIO_SAMPLE_RATE, files.clone(), replay);
    let base = LegacySoundPack::new(files.clone());
    let pack = if let Some(dir) = &settings.sound_pack {
        BufferedPack::load(FolderSoundPack::new(dir).with_fallback(base))
    } else {
        BufferedPack::load(base)
    }
    .map_err(|e| e.to_string())?;
    audio.set_pack(pack);
    if let Some(bank) = &settings.speech {
        let path = std::path::Path::new(bank);
        let folder = path.is_dir().then(|| FolderSoundPack::new(path));
        if folder.is_none() && bank.contains(['/', '\\', ':']) {
            return Err(language.message("notice.speech_folder", &[("path", bank)]));
        }
        for index in 0..replay.header.teams.iter().flatten().count() {
            let team = index as i32 + 1;
            if let Some(lines) = &folder {
                audio.set_soundbank(team, PreparedBank::load(lines));
            } else {
                audio.set_soundbank(
                    team,
                    PreparedBank::load(&LegacySoundbank::new(files.clone(), bank)),
                );
            }
        }
    } else {
        for (i, bank) in roster_banks(files, replay).enumerate() {
            audio.set_soundbank(i as i32 + 1, PreparedBank::load(&bank));
        }
    }
    audio.set_levels(settings.volume, settings.music_volume);
    Ok((
        PlaybackSound {
            output,
            pcm: Vec::new(),
            prime_sound_output: true,
        },
        audio,
    ))
}

/// Only rates the playback device can use are passed to the mixer and output.
#[derive(Clone, Copy)]
pub(super) struct AudiblePlaybackRate {
    numerator: u32,
    denominator: u32,
}

impl AudiblePlaybackRate {
    pub(super) fn for_clock(clock: &ow_viewer::PlaybackClock) -> Option<Self> {
        let (numerator, denominator) = clock.rate();
        (numerator * 4 >= denominator && numerator <= denominator * 16).then_some(Self {
            numerator,
            denominator,
        })
    }
}

pub struct PlaybackSound {
    output: Output,
    pcm: Vec<i16>,
    prime_sound_output: bool,
}
impl PlaybackSound {
    pub fn clear(&mut self) {
        self.output.clear();
        self.prime_sound_output = true;
    }
    pub fn tick(
        &mut self,
        audio: &mut MatchAudio,
        rate: AudiblePlaybackRate,
    ) -> Result<(), String> {
        let AudiblePlaybackRate {
            numerator,
            denominator,
        } = rate;
        // Keep one regular tick in reserve for frame scheduling jitter.
        if self.prime_sound_output {
            self.output.write(&[0; 1920])?;
            self.prime_sound_output = false;
        }
        audio.update_playback_speed(numerator, denominator);
        let frames = AUDIO_SAMPLE_RATE * denominator / 50 / numerator;
        self.pcm.resize(frames as usize * 2, 0);
        audio.render(&mut self.pcm);
        self.output.write(&self.pcm)
    }
}
