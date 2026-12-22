// SPDX-License-Identifier: 0BSD
//! Device-independent stereo PCM mixer and classic voice allocation.

use std::sync::Arc;

use crate::sound::Sample;

/// One in the classic 16.16 pitch, pan and volume controls.
pub const UNITY: u32 = 65_536;

const MIXER_VOICE_COUNT: usize = 8;
const AUDIO_HANDLE_COUNT: u8 = 64;
const CURSOR_BITS: u32 = 32;
const MIX_BITS: u32 = 15;
const SILENCE_MB: u32 = 10_000;

// For bins 1 through 64, floor(1000 * log2(64 / bin)).
const ATTENUATION_MB: [u32; 65] = [
    10000, 6000, 5000, 4415, 4000, 3678, 3415, 3192, 3000, 2830, 2678, 2540, 2415, 2299, 2192,
    2093, 2000, 1912, 1830, 1752, 1678, 1607, 1540, 1476, 1415, 1356, 1299, 1245, 1192, 1142, 1093,
    1045, 1000, 955, 912, 870, 830, 790, 752, 714, 678, 642, 607, 573, 540, 508, 476, 445, 415,
    385, 356, 327, 299, 272, 245, 218, 192, 167, 142, 117, 93, 69, 45, 22, 0,
];

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct RegisteredObjectHandle(u8);

impl RegisteredObjectHandle {
    /// The classic handle number, between 1 and 64.
    pub fn number(self) -> u8 {
        self.0
    }

    fn index(self) -> usize {
        usize::from(self.0 - 1)
    }
}

/// Parameters for a new effect or voice line. Positive pan favors the right side.
#[derive(Clone, Copy, Debug)]
pub struct Play {
    pub priority: i32,
    pub pitch: u32,
    pub volume: u32,
    pub pan: i32,
    pub looped: bool,
    pub maximum_volume: bool,
}

impl Default for Play {
    fn default() -> Self {
        Self {
            priority: 0,
            pitch: UNITY,
            volume: UNITY,
            pan: 0,
            looped: false,
            maximum_volume: false,
        }
    }
}

#[derive(Clone, Copy)]
enum Allocation {
    Free,
    MixerVoiceStolen,
    Slot(usize),
}

pub struct Mixer {
    output_sample_rate: u32,
    master: u32,
    speed: (u32, u32),
    slots: [Option<Voice>; MIXER_VOICE_COUNT],
    handles: [Allocation; AUDIO_HANDLE_COUNT as usize],
    free: Vec<RegisteredObjectHandle>,
    music: Option<MixerVoicePlayback>,
}

impl Mixer {
    pub fn new(output_sample_rate: u32) -> Self {
        Self {
            output_sample_rate: output_sample_rate.max(1),
            master: UNITY,
            speed: (1, 1),
            slots: Default::default(),
            handles: [Allocation::Free; AUDIO_HANDLE_COUNT as usize],
            free: (1..=AUDIO_HANDLE_COUNT)
                .map(RegisteredObjectHandle)
                .collect(),
            music: None,
        }
    }

    pub fn output_sample_rate(&self) -> u32 {
        self.output_sample_rate
    }

    /// The effect and speech slots currently producing frames.
    pub fn active_voices(&self) -> usize {
        self.slots
            .iter()
            .flatten()
            .filter(|v| v.clip.playing())
            .count()
    }

    /// Reserve a handle until the caller stops it, including after completion or theft.
    pub fn play(&mut self, sample: Arc<Sample>, options: Play) -> Option<RegisteredObjectHandle> {
        let handle = self.free.last().copied()?;
        let index = self.start(sample, options, Some(handle))?;
        self.free.pop();
        self.handles[handle.index()] = Allocation::Slot(index);
        Some(handle)
    }

    /// A one-shot which is eligible for cleanup by `clear_finished`.
    pub fn play_one_shot_sound(&mut self, sample: Arc<Sample>, mut options: Play) -> bool {
        options.looped = false;
        self.start(sample, options, None).is_some()
    }

    fn start(
        &mut self,
        sample: Arc<Sample>,
        options: Play,
        handle: Option<RegisteredObjectHandle>,
    ) -> Option<usize> {
        if self.master == 0 {
            return None;
        }
        let volume = options.volume.min(UNITY) * 3 / 4;
        let nominal_sample_rate = (u64::from(sample.rate) * u64::from(options.pitch)) >> 16;
        let rate =
            playback_rate(nominal_sample_rate, self.speed, sample.rate).unwrap_or(sample.rate);
        let mut clip = MixerVoicePlayback::new(
            sample,
            rate,
            self.output_sample_rate,
            options.looped.then_some(0),
        )?;
        clip.gain = gains(
            volume,
            options.pan,
            voice_master(options.maximum_volume, self.master),
        );

        let index = match self.slots.iter().position(Option::is_none) {
            Some(empty) => empty,
            None => {
                self.slots
                    .iter()
                    .enumerate()
                    .rev()
                    .filter_map(|(index, voice)| Some((index, voice.as_ref()?.priority)))
                    .min_by_key(|&(_, priority)| priority)
                    .filter(|&(_, priority)| priority <= options.priority)?
                    .0
            }
        };
        if let Some(displaced) = self.slots[index].as_ref().and_then(|voice| voice.handle) {
            self.handles[displaced.index()] = Allocation::MixerVoiceStolen;
        }
        self.slots[index] = Some(Voice {
            handle,
            priority: options.priority,
            nominal_sample_rate,
            maximum_volume: options.maximum_volume,
            volume,
            pan: options.pan,
            clip,
        });
        Some(index)
    }

    pub fn finished(&self, handle: RegisteredObjectHandle) -> bool {
        match self.handles[handle.index()] {
            Allocation::Slot(index) => self.slots[index]
                .as_ref()
                .is_none_or(|voice| !voice.clip.playing()),
            Allocation::MixerVoiceStolen | Allocation::Free => true,
        }
    }

    /// Stop the assigned voice, if any, and return its handle to the free stack.
    pub fn stop(&mut self, handle: RegisteredObjectHandle) -> bool {
        let entry = &mut self.handles[handle.index()];
        match *entry {
            Allocation::Slot(index) => self.slots[index] = None,
            Allocation::MixerVoiceStolen => {}
            Allocation::Free => return false,
        }
        *entry = Allocation::Free;
        self.free.push(handle);
        true
    }

    fn voice_mut(&mut self, handle: RegisteredObjectHandle) -> Option<&mut Voice> {
        match self.handles[handle.index()] {
            Allocation::Slot(index) => self.slots[index].as_mut(),
            Allocation::MixerVoiceStolen | Allocation::Free => None,
        }
    }

    pub fn adjust_stereo_pan(&mut self, handle: RegisteredObjectHandle, pan: i32) -> bool {
        let master = self.master;
        let Some(voice) = self.voice_mut(handle) else {
            return false;
        };
        if pan != voice.pan {
            voice.pan = pan;
            voice.update_gain(master);
        }
        true
    }

    /// An explicit volume update uses the whole requested level.
    pub fn adjust_sample_volume(&mut self, handle: RegisteredObjectHandle, volume: u32) -> bool {
        let master = self.master;
        let Some(voice) = self.voice_mut(handle) else {
            return false;
        };
        let volume = volume.min(UNITY);
        if volume != voice.volume {
            voice.volume = volume;
            voice.update_gain(master);
        }
        true
    }

    pub fn set_master(&mut self, volume: u32) {
        let volume = volume.min(UNITY);
        if volume == self.master {
            return;
        }
        self.master = volume;
        for voice in self
            .slots
            .iter_mut()
            .flatten()
            .filter(|voice| !voice.maximum_volume)
        {
            voice.update_gain(volume);
        }
    }

    /// Apply a playback-rate ratio to effects and speech. A zero divisor leaves it as is.
    pub fn update_playback_speed(&mut self, multiplier: u32, divisor: u32) {
        let speed = (multiplier, divisor);
        if divisor == 0 || speed == self.speed {
            return;
        }
        self.speed = speed;
        for voice in self
            .slots
            .iter_mut()
            .flatten()
            .filter(|voice| voice.clip.playing())
        {
            if let Some(rate) =
                playback_rate(voice.nominal_sample_rate, speed, voice.clip.sample.rate)
            {
                voice.clip.step = cursor_step(rate, self.output_sample_rate);
            }
        }
    }

    pub fn clear_finished(&mut self) {
        for slot in &mut self.slots {
            if slot
                .as_ref()
                .is_some_and(|voice| voice.handle.is_none() && !voice.clip.playing())
            {
                *slot = None;
            }
        }
    }

    /// Clear play state and retain the output and level settings.
    pub fn reset(&mut self) {
        self.slots = Default::default();
        self.handles.fill(Allocation::Free);
        self.free.clear();
        self.free
            .extend((1..=AUDIO_HANDLE_COUNT).map(RegisteredObjectHandle));
        self.halt_music_playback();
    }

    /// Replace the independent music channel. An optional loop offset is in PCM frames.
    pub fn music(
        &mut self,
        sample: Arc<Sample>,
        volume: u32,
        audio_loop_start: Option<usize>,
    ) -> bool {
        let rate = sample.rate;
        self.music =
            MixerVoicePlayback::new(sample, rate, self.output_sample_rate, audio_loop_start);
        self.adjust_music_volume(volume);
        self.music.is_some()
    }

    pub fn adjust_music_volume(&mut self, volume: u32) {
        if let Some(clip) = &mut self.music {
            clip.gain = gains(volume.min(UNITY), 0, UNITY);
        }
    }

    pub fn halt_music_playback(&mut self) {
        self.music = None;
    }

    pub fn music_is_playing(&self) -> bool {
        self.music.as_ref().is_some_and(MixerVoicePlayback::playing)
    }

    /// Overwrite an interleaved stereo buffer. An unmatched trailing value is zeroed.
    pub fn render(&mut self, pcm: &mut [i16]) {
        let (frames, tail) = pcm.as_chunks_mut::<2>();
        for frame in frames {
            let mut sum = [0; 2];
            for voice in self.slots.iter_mut().flatten() {
                voice.clip.mix(&mut sum);
            }
            if let Some(music) = &mut self.music {
                music.mix(&mut sum);
            }
            for (output, value) in frame.iter_mut().zip(sum) {
                *output = value.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
            }
        }
        tail.fill(0);
    }
}

struct Voice {
    handle: Option<RegisteredObjectHandle>,
    priority: i32,
    nominal_sample_rate: u64,
    maximum_volume: bool,
    volume: u32,
    pan: i32,
    clip: MixerVoicePlayback,
}

impl Voice {
    fn update_gain(&mut self, master: u32) {
        self.clip.gain = gains(
            self.volume,
            self.pan,
            voice_master(self.maximum_volume, master),
        );
    }
}

struct MixerVoicePlayback {
    sample: Arc<Sample>,
    cursor: u64,
    step: u64,
    end: u64,
    audio_loop_start: Option<u64>,
    gain: [i32; 2],
}

impl MixerVoicePlayback {
    fn new(
        sample: Arc<Sample>,
        rate: u32,
        output_sample_rate: u32,
        start: Option<usize>,
    ) -> Option<Self> {
        if !sample.is_valid() {
            return None;
        }
        let frames = sample.pcm.len() / usize::from(sample.channels);
        let end = u64::from(u32::try_from(frames).ok()?) << CURSOR_BITS;
        let audio_loop_start = start.map(|frame| {
            let frame = if frame < frames { frame } else { 0 };
            (frame as u64) << CURSOR_BITS
        });
        Some(Self {
            sample,
            cursor: 0,
            step: cursor_step(rate, output_sample_rate),
            end,
            audio_loop_start,
            gain: [0; 2],
        })
    }

    fn playing(&self) -> bool {
        self.cursor < self.end
    }

    fn mix(&mut self, sum: &mut [i32; 2]) {
        if !self.playing() {
            return;
        }
        let frame = (self.cursor >> CURSOR_BITS) as usize;
        let final_frame = (self.end >> CURSOR_BITS) as usize;
        let next = if frame + 1 < final_frame {
            Some(frame + 1)
        } else {
            self.audio_loop_start
                .map(|start| (start >> CURSOR_BITS) as usize)
        };
        let stride = 1u64 << CURSOR_BITS;
        let weight = ((self.cursor & (stride - 1)) >> (CURSOR_BITS - MIX_BITS)) as i32;
        let current = self.stereo_frame(frame);
        let following = next.map_or([0; 2], |index| self.stereo_frame(index));

        for (side, output) in sum.iter_mut().enumerate() {
            let sample = current[side];
            let value = sample + (((following[side] - sample) * weight) >> MIX_BITS);
            *output += (value * self.gain[side]) >> MIX_BITS;
        }
        self.advance();
    }

    fn stereo_frame(&self, frame: usize) -> [i32; 2] {
        let pcm = &self.sample.pcm;
        if self.sample.channels == 1 {
            [i32::from(pcm[frame]); 2]
        } else {
            let offset = frame * usize::from(self.sample.channels);
            [i32::from(pcm[offset]), i32::from(pcm[offset + 1])]
        }
    }

    fn advance(&mut self) {
        let remaining = self.end - self.cursor;
        if self.step < remaining {
            self.cursor += self.step;
        } else {
            self.cursor = self.audio_loop_start.map_or(self.end, |start| {
                start + (self.step - remaining) % (self.end - start)
            });
        }
    }
}

fn cursor_step(rate: u32, output_sample_rate: u32) -> u64 {
    (u64::from(rate) << CURSOR_BITS) / u64::from(output_sample_rate)
}

fn playback_rate(base: u64, (multiplier, divisor): (u32, u32), original: u32) -> Option<u32> {
    let rate = u128::from(base) * u128::from(multiplier) / u128::from(divisor);
    match rate {
        0 => Some(original),
        1..=99 => None,
        _ => Some(rate.min(200_000) as u32),
    }
}

fn voice_master(maximum_volume: bool, master: u32) -> u32 {
    if maximum_volume { UNITY } else { master }
}

fn gains(volume: u32, pan: i32, master: u32) -> [i32; 2] {
    let scaled = (u64::from(volume) * u64::from(master)) >> 16;
    let level = ATTENUATION_MB[(scaled >> 10) as usize];
    let pan_bin = (pan.unsigned_abs().min(UNITY) >> 10) as usize;
    let quiet_side = linear_gain_from_attenuation(level + ATTENUATION_MB[64 - pan_bin]);
    let loud_side = linear_gain_from_attenuation(level);
    if pan >= 0 {
        [quiet_side, loud_side]
    } else {
        [loud_side, quiet_side]
    }
}

fn linear_gain_from_attenuation(mut attenuation_mb: u32) -> i32 {
    if attenuation_mb >= SILENCE_MB {
        return 0;
    }
    // Exponentiate 10^(-1/2000) in fixed point, then round to the PCM multiplier.
    const FRACTION: u32 = 48;
    const MIXER_DROP_FLAG: u32 = FRACTION - MIX_BITS;
    let mut value = 1u128 << FRACTION;
    let mut factor = 281_151_103_140_331u128;
    while attenuation_mb != 0 {
        if attenuation_mb & 1 != 0 {
            value = (value * factor) >> FRACTION;
        }
        factor = (factor * factor) >> FRACTION;
        attenuation_mb >>= 1;
    }
    ((value + (1 << (MIXER_DROP_FLAG - 1))) >> MIXER_DROP_FLAG) as i32
}
