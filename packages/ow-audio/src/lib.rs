// SPDX-License-Identifier: 0BSD
//! Feed one successful step to [MatchAudio::step], then pull interleaved stereo
//! PCM with [MatchAudio::render]. No device, wall clock or game RNG is required.
mod cues;
pub mod mixer;
pub mod sound;
mod space;
use crate::mixer::{Mixer, Play, RegisteredObjectHandle, UNITY};
pub use crate::sound::*;
use ow_sim::{
    AudioAction as Action, AudioClip as SoundClip, AudioCue as Cue, GameEvent, ObjectSoundSlot,
    RoundWorld, SoundOrigin as Source, tasks::TaskId,
};
use ow_types::Fix16;
pub use space::Listener;
use space::{AmbientAudio, resolve_followed_sound_origin};
use std::{collections::BTreeMap, sync::Arc};

const QUEUE_LIMIT: usize = 16;

struct Voice {
    handle: RegisteredObjectHandle,
    cue: Cue,
}

/// All caches, playback cursors and object handles are local to this listener.
pub struct MatchAudio {
    overrides: BTreeMap<i32, Arc<Sample>>,
    pack: Box<dyn SoundPack>,
    team_soundbanks: BTreeMap<i32, Box<dyn Soundbank>>,
    cache: BTreeMap<SoundClip, Option<Arc<Sample>>>,
    mixer: Mixer,
    voices: Vec<Voice>,
    pending_cues_by_slot: BTreeMap<ObjectSoundSlot, Cue>,
    ambient_audio: AmbientAudio,
    listener: Listener,
    master: u32,
    music_volume_percentage: u32,
    music_playlist: Vec<i32>,
    next_playlist_index: usize,
    pending_track: Option<i32>,
    looping_track_id: Option<i32>,
    /// Mute output and suppress new cues; rendering still advances the mixer.
    pub silent: bool,
    pub muted_until_frame: u32,
    /// Enable cues marked as the optional boing effect.
    pub boing: bool,
}

impl MatchAudio {
    pub fn new(rate: u32, pack: impl SoundPack + 'static) -> Self {
        Self {
            overrides: Default::default(),
            pack: Box::new(pack),
            team_soundbanks: BTreeMap::new(),
            cache: BTreeMap::new(),
            mixer: Mixer::new(rate),
            voices: Vec::with_capacity(64),
            pending_cues_by_slot: BTreeMap::new(),
            ambient_audio: Default::default(),
            listener: Default::default(),
            master: UNITY,
            music_volume_percentage: 50,
            music_playlist: (1..=11).collect(),
            next_playlist_index: 0,
            pending_track: None,
            looping_track_id: None,
            silent: false,
            muted_until_frame: 0,
            boing: true,
        }
    }

    /// Roster order determines speech, independent of alliance and colour.
    pub fn legacy(
        rate: u32,
        files: impl PackSource + Clone + 'static,
        replay: &ow_formats::Replay,
    ) -> Self {
        let mut audio = Self::new(rate, LegacySoundPack::new(files.clone()));
        let mut seed = replay.header.setup.seed;
        // Local playlist shuffle. Never advance any stream owned by World.
        for i in (1..audio.music_playlist.len()).rev() {
            seed = seed.wrapping_mul(214013).wrapping_add(2531011);
            audio
                .music_playlist
                .swap(i, (seed >> 16) as usize % (i + 1));
        }
        for (i, bank) in roster_banks(files, replay).enumerate() {
            audio.set_soundbank(i as i32 + 1, bank);
        }
        audio
    }

    pub fn active_voices(&self) -> usize {
        self.mixer.active_voices()
    }
    pub fn output_sample_rate(&self) -> u32 {
        self.mixer.output_sample_rate()
    }

    /// Replace effects and music. Active speech continues in its original voice.
    pub fn set_pack(&mut self, pack: impl SoundPack + 'static) {
        let loops: Vec<_> = self
            .voices
            .iter()
            .filter(|v| v.cue.looping && matches!(v.cue.clip, SoundClip::Effect(_)))
            .map(|v| v.cue)
            .collect();
        self.pack = Box::new(pack);
        self.invalidate(|clip| matches!(clip, SoundClip::Effect(_)));
        let playing = self.mixer.music_is_playing() || self.pending_track.take().is_some();
        self.mixer.halt_music_playback();
        if playing {
            if self.looping_track_id.is_none() && !self.music_playlist.is_empty() {
                self.next_playlist_index = (self.next_playlist_index + self.music_playlist.len()
                    - 1)
                    % self.music_playlist.len();
            }
            self.music(self.looping_track_id)
        }
        for cue in loops {
            self.start_cue(cue)
        }
    }
    /// Team numbers start at one.
    pub fn set_soundbank(&mut self, team: i32, bank: impl Soundbank + 'static) {
        self.team_soundbanks.insert(team, Box::new(bank));
        self.invalidate(|clip| matches!(clip,SoundClip::Speech{team:id,..} if id==team));
    }
    fn invalidate(&mut self, matches_changed_clip: impl Fn(SoundClip) -> bool) {
        self.cache.retain(|&clip, _| !matches_changed_clip(clip));
        self.voices.retain(|voice| {
            if matches_changed_clip(voice.cue.clip) {
                self.mixer.stop(voice.handle);
                false
            } else {
                true
            }
        });
    }
    /// Use up to 32 tracks, advancing as turns start.
    pub fn set_playlist(&mut self, tracks: &[i32]) {
        self.music_playlist = tracks.iter().copied().take(32).collect();
        self.next_playlist_index = 0;
        self.pending_track = None;
        self.looping_track_id = None;
        self.mixer.halt_music_playback();
    }
    pub fn set_levels(&mut self, master_percent: u32, music_volume_percentage: u32) {
        self.master = master_percent.min(100) * UNITY / 100;
        self.music_volume_percentage = music_volume_percentage.min(100);
        self.mixer.set_master(self.master);
        self.mixer.adjust_music_volume(self.music_volume_level());
    }
    fn music_volume_level(&self) -> u32 {
        self.master * self.music_volume_percentage / 100
    }
    pub fn update_playback_speed(&mut self, multiplier: u32, divisor: u32) {
        self.mixer.update_playback_speed(multiplier, divisor)
    }
    /// File seek or a new recording. Cached samples are immutable.
    pub fn reset(&mut self) {
        self.mixer.reset();
        self.voices.clear();
        self.pending_cues_by_slot.clear();
        self.ambient_audio = Default::default();
        self.next_playlist_index = 0;
        self.pending_track = None;
        self.looping_track_id = None;
    }
    /// Host interface sounds use the same priorities as match effects.
    pub fn play_effect(&mut self, id: i32, priority: i32, volume: Fix16) {
        if !self.silent {
            self.start_cue(Cue {
                volume,
                ..Cue::effect(id, priority, Source::Screen)
            });
        }
    }

    pub fn loading_progress_tick(&mut self, percent: u32, volume: Fix16) {
        if !self.silent {
            let pitch = Fix16::from_raw(65536 + ((percent.min(100) << 16) / 100) as i32);
            self.start_cue(Cue {
                volume,
                pitch,
                ..Cue::effect(121, 8, Source::Screen)
            });
        }
    }

    pub fn render(&mut self, stereo: &mut [i16]) {
        self.poll_music();
        self.mixer.render(stereo);
        if self.silent {
            stereo.fill(0)
        }
    }

    fn music(&mut self, requested_loop_track: Option<i32>) {
        if let Some(track) = requested_loop_track {
            self.looping_track_id = Some(track)
        } else if self.mixer.music_is_playing() || self.pending_track.is_some() {
            return;
        }
        self.mixer.halt_music_playback();
        self.pending_track = None;
        if self.music_volume_level() == 0 {
            return;
        }
        let id = if let Some(id) = self.looping_track_id {
            id
        } else {
            let Some(&id) = self.music_playlist.get(self.next_playlist_index) else {
                return;
            };
            self.next_playlist_index = (self.next_playlist_index + 1) % self.music_playlist.len();
            id
        };
        self.pending_track = Some(id);
        self.poll_music();
    }
    fn poll_music(&mut self) {
        let Some(id) = self.pending_track else {
            return;
        };
        let load = self.pack.request_music(id);
        if matches!(load, MusicLoad::Pending) {
            return;
        }
        self.pending_track = None;
        if let MusicLoad::Ready(sample, start) = load {
            self.mixer.music(
                sample,
                self.music_volume_level(),
                self.looping_track_id.map(|_| start),
            );
        }
    }

    pub fn set_effect_overrides(&mut self, clips: BTreeMap<i32, Arc<Sample>>) {
        if clips.is_empty() && self.overrides.is_empty() {
            return;
        }
        self.invalidate(|clip| matches!(clip, SoundClip::Effect(_)));
        self.overrides = clips;
    }

    fn sample(&mut self, clip: SoundClip) -> Option<Arc<Sample>> {
        if let SoundClip::Effect(id) = clip
            && let Some(sample) = self.overrides.get(&id)
        {
            return Some(sample.clone());
        }

        self.cache
            .entry(clip)
            .or_insert_with(|| match clip {
                SoundClip::Effect(id) => self.pack.effect(id),
                SoundClip::Speech { team, category } => {
                    self.team_soundbanks.get(&team)?.line(category)
                }
                _ => None,
            })
            .clone()
    }

    fn held(&self, slot: ObjectSoundSlot) -> bool {
        self.pending_cues_by_slot.contains_key(&slot)
            || self.voices.iter().any(|v| v.cue.slot == Some(slot))
    }

    fn start_cue(&mut self, cue: Cue) {
        let Some(sample) = self.sample(cue.clip) else {
            return;
        };
        let screen = cue.source == Source::Screen;
        let (volume, pan) = spatial_sound_levels(self.listener, &cue);
        let options = Play {
            priority: cue.priority,
            pitch: if screen {
                cue.pitch.raw().max(0) as u32
            } else {
                UNITY
            },
            volume,
            pan,
            looped: cue.looping,
            maximum_volume: cue.maximum_volume,
        };
        if screen && cue.slot.is_none() {
            self.mixer.play_one_shot_sound(sample, options);
        } else if let Some(handle) = self.mixer.play(sample, options) {
            self.voices.push(Voice { handle, cue });
        }
    }

    fn apply(&mut self, cue: Cue, muted: bool) {
        if (cue.boing && !self.boing) || cue.unless_held_in_frame.is_some_and(|s| self.held(s)) {
            return;
        }
        let Some(slot) = cue.slot else {
            if !muted {
                self.start_cue(cue)
            }
            return;
        };
        if cue.unless_frame_held && self.held(slot) {
            return;
        }
        if let Some(&pending) = self.pending_cues_by_slot.get(&slot) {
            if matches!(cue.action, Action::Release | Action::Level)
                || (cue.continue_waiting
                    && pending.looping
                    && matches!(pending.clip, SoundClip::Effect(1..=126)))
            {
                return;
            }
            self.pending_cues_by_slot.remove(&slot);
        }
        if let Some(i) = self.voices.iter().position(|v| v.cue.slot == Some(slot)) {
            let v = &mut self.voices[i];
            if cue.action == Action::Release && !self.mixer.finished(v.handle) {
                return;
            }
            if cue.action == Action::Level
                || (cue.action == Action::Hold && cue.volume != Fix16::ZERO)
            {
                v.cue.volume = cue.volume;
                self.mixer
                    .adjust_sample_volume(v.handle, spatial_sound_levels(self.listener, &v.cue).0);
                return;
            }
            self.mixer.stop(v.handle);
            self.voices.remove(i);
        }
        if matches!(cue.action, Action::Level | Action::Stop | Action::Release)
            || (cue.action == Action::Hold && cue.volume == Fix16::ZERO)
        {
            return;
        }
        if muted {
            if cue.retry_when_audio_idle {
                self.pending_cues_by_slot.insert(slot, cue);
            }
        } else {
            self.start_cue(cue)
        }
    }

    fn update_voices(&mut self) {
        self.mixer.clear_finished();
        self.voices.retain_mut(|v| {
            if v.cue.source == Source::Screen {
                return true;
            }
            if self.mixer.finished(v.handle) {
                self.mixer.stop(v.handle);
                return false;
            }

            let (volume, pan) = spatial_sound_levels(self.listener, &v.cue);
            self.mixer.adjust_stereo_pan(v.handle, pan);
            self.mixer.adjust_sample_volume(v.handle, volume);
            true
        });
    }

    /// Call once per accepted step, including boundary-only batches. Never on draw.
    pub fn step(&mut self, world: &RoundWorld, events: &[GameEvent], listener: Listener) {
        self.listener = listener;
        let frame = world.frame().0;
        self.update_voices();
        let muted = self.silent || frame.saturating_sub(1) < self.muted_until_frame;
        if let Some(root) = world.tasks().root() {
            let spatial_sound_levels = self.ambient_audio.advance_for_step(world.state());
            for (i, (id, volume)) in [32, 2, 3, 1]
                .into_iter()
                .zip(spatial_sound_levels)
                .enumerate()
            {
                self.apply(
                    Cue {
                        action: Action::Hold,
                        slot: Some((root, 6 + i as u8)),
                        looping: true,
                        volume: Fix16::from_raw(volume),
                        ..Cue::effect(id, 9, Source::Screen)
                    },
                    muted,
                );
            }
        }
        let mut queue = [Cue::default(); QUEUE_LIMIT];
        let mut n = 0;
        for event in events {
            if let GameEvent::Removed { source, .. } = event {
                self.remove(*source);
                continue;
            }
            let Some(cue) = cues::decode(event) else {
                continue;
            };
            match cue.clip {
                SoundClip::NextTrack => self.music(None),
                SoundClip::LoopTrack(track) => self.music(Some(track)),
                _ if cue.action == Action::Queue => {
                    if n < QUEUE_LIMIT {
                        queue[n] = cue;
                        n += 1;
                    }
                }
                _ => self.apply(cue, muted),
            }
        }
        if !self.silent && frame >= self.muted_until_frame {
            if !muted && !self.pending_cues_by_slot.is_empty() {
                for (_, mut cue) in std::mem::take(&mut self.pending_cues_by_slot) {
                    cue.source = resolve_followed_sound_origin(cue.source, world);
                    self.start_cue(cue);
                }
            }
            for mut cue in queue[..n].iter().copied() {
                cue.source = resolve_followed_sound_origin(cue.source, world);
                self.start_cue(cue);
            }
        }
        // Positions from the completed tick become the starting positions of
        // the next one. Updating gains here would move the listener one tick ahead.
        for voice in &mut self.voices {
            voice.cue.source = resolve_followed_sound_origin(voice.cue.source, world);
        }
    }

    fn remove(&mut self, source: TaskId) {
        self.pending_cues_by_slot
            .retain(|&(owner, _), _| owner != source);
        self.voices.retain_mut(|v| {
            if v.cue.slot.is_some_and(|(owner, _)| owner == source) {
                self.mixer.stop(v.handle);
                return false;
            }
            if let Source::Object(task, x, y) = v.cue.source
                && task == source
            {
                v.cue.source = Source::Point(x, y);
            }
            true
        });
    }
}

fn spatial_sound_levels(listener: Listener, cue: &Cue) -> (u32, i32) {
    let (gain, pan) = listener.gain_pan(cue.source);
    let volume = cue.volume.raw().clamp(0, 65536) as u64;
    (((u64::from(gain) * volume) >> 16) as u32, pan)
}

pub fn roster_banks<S: PackSource + Clone>(
    files: S,
    replay: &ow_formats::Replay,
) -> impl Iterator<Item = LegacySoundbank<S>> {
    replay.header.teams.iter().flatten().map(move |t| {
        let name = ow_types::bytes_before_nul(&t.voice_soundbank);
        let country = replay
            .header
            .setup
            .players
            .get(t.owner_machine_or_cpu_code as usize)
            .and_then(Option::as_ref)
            .map_or(0, |p| p.voice_pack_country);

        LegacySoundbank::new(files.clone(), String::from_utf8_lossy(name).into_owned())
            .from_data(t.builtin_speech_from_game_data != 0)
            .with_default_bank(default_voice_soundbank(country))
    })
}
