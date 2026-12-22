// SPDX-License-Identifier: 0BSD
use std::{
    cell::UnsafeCell,
    ptr::{copy_nonoverlapping, null_mut},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use ow_scene::Language;
use windows_sys::Win32::Media::{
    Audio::{
        CALLBACK_FUNCTION, HWAVEOUT, WAVE_FORMAT_PCM, WAVE_MAPPER, WAVEFORMATEX, WAVEHDR,
        waveOutClose, waveOutOpen, waveOutPrepareHeader, waveOutReset, waveOutUnprepareHeader,
        waveOutWrite,
    },
    MM_WOM_DONE, MMSYSERR_NOERROR,
};

const OUTPUT_AUDIO_CHANNELS: usize = 2;
const MAX_SAMPLES: usize = 3840 * OUTPUT_AUDIO_CHANNELS;
const AUDIO_BUFFER_COUNT: usize = 8;
const WAVE_HEADER_SIZE: u32 = size_of::<WAVEHDR>() as u32;

pub struct Output {
    device: HWAVEOUT,
    language: Arc<Language>,
    buffers: [Buffer; AUDIO_BUFFER_COUNT],
    reset_status: u32,
}

impl Output {
    pub fn open(rate: u32, language: Arc<Language>) -> Result<Self, String> {
        let frame_payload_bytes = (OUTPUT_AUDIO_CHANNELS * size_of::<i16>()) as u16;
        let bytes_per_second = rate
            .checked_mul(u32::from(frame_payload_bytes))
            .filter(|&bytes| bytes != 0)
            .ok_or_else(|| language.text("audio.invalid_rate").to_owned())?;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: OUTPUT_AUDIO_CHANNELS as u16,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: bytes_per_second,
            nBlockAlign: frame_payload_bytes,
            wBitsPerSample: i16::BITS as u16,
            cbSize: 0,
        };
        let mut device = null_mut();
        // SAFETY: The format and handle destination are live for the call. The callback
        // requires no per-device context and other messages carry no buffer that it uses.
        check_waveout_status(&language, "audio.open", unsafe {
            waveOutOpen(
                &mut device,
                WAVE_MAPPER,
                &format,
                on_waveout_buffer_done as *const () as usize,
                0,
                CALLBACK_FUNCTION,
            )
        })?;
        Ok(Self {
            device,
            language,
            buffers: std::array::from_fn(|_| Buffer::new()),
            reset_status: MMSYSERR_NOERROR,
        })
    }

    /// Submit one tick of interleaved stereo PCM, dropping it if the device queue is full.
    pub fn write(&mut self, pcm: &[i16]) -> Result<(), String> {
        if pcm.is_empty() {
            return Ok(());
        }
        if pcm.len() > MAX_SAMPLES || !pcm.len().is_multiple_of(OUTPUT_AUDIO_CHANNELS) {
            return Err(self.language.text("audio.invalid_chunk").into());
        }
        check_waveout_status(&self.language, "audio.reset", self.reset_status)?;
        if let Some(buffer) = self
            .buffers
            .iter_mut()
            .find(|buffer| buffer.completed_audio_buffers())
        {
            buffer.submit(self.device, pcm, &self.language)?;
        }
        Ok(())
    }

    pub fn clear(&mut self) {
        if self.buffers.iter().all(Buffer::completed_audio_buffers) {
            self.reset_status = MMSYSERR_NOERROR;
            return;
        }
        // SAFETY: The device is open and pending storage stays alive during all callbacks.
        self.reset_status = unsafe { waveOutReset(self.device) };
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.clear();
        for buffer in &mut self.buffers {
            if buffer.completed_audio_buffers() {
                buffer.unprepare(self.device);
            }
        }
        // SAFETY: The handle came from waveOutOpen and is used here for the last time.
        // Buffers that the driver could not release retain their allocations.
        unsafe { waveOutClose(self.device) };
    }
}

// The header is the first field so the completion callback can find its buffer.
#[repr(C)]
struct Storage {
    header: UnsafeCell<WAVEHDR>,
    completed_audio_buffers: AtomicBool,
    pcm: UnsafeCell<[i16; MAX_SAMPLES]>,
}

struct Buffer {
    // Keep an owning raw pointer while WinMM holds an alias to the allocation.
    storage: *mut Storage,
    prepared: bool,
}

impl Buffer {
    fn new() -> Self {
        let storage = Box::new(Storage {
            header: UnsafeCell::new(WAVEHDR::default()),
            completed_audio_buffers: AtomicBool::new(true),
            pcm: UnsafeCell::new([0; MAX_SAMPLES]),
        });
        Self {
            storage: Box::into_raw(storage),
            prepared: false,
        }
    }

    fn completed_audio_buffers(&self) -> bool {
        // SAFETY: This allocation lives at a stable address and the flag is atomic.
        unsafe {
            (*self.storage)
                .completed_audio_buffers
                .load(Ordering::Acquire)
        }
    }

    fn submit(&mut self, device: HWAVEOUT, pcm: &[i16], language: &Language) -> Result<(), String> {
        check_waveout_status(language, "audio.unprepare", self.unprepare(device))?;
        // SAFETY: The storage is no longer prepared or queued. The caller limits PCM
        // length to capacity. The header and PCM stay fixed through completion.
        unsafe {
            let header = self.storage.cast::<WAVEHDR>();
            let samples = (*self.storage).pcm.get().cast::<i16>();
            copy_nonoverlapping(pcm.as_ptr(), samples, pcm.len());
            header.write(WAVEHDR {
                lpData: samples.cast(),
                dwBufferLength: size_of_val(pcm) as u32,
                ..WAVEHDR::default()
            });
            check_waveout_status(
                language,
                "audio.prepare",
                waveOutPrepareHeader(device, header, WAVE_HEADER_SIZE),
            )?;
            self.prepared = true;
            (*self.storage)
                .completed_audio_buffers
                .store(false, Ordering::Relaxed);
            let status = waveOutWrite(device, header, WAVE_HEADER_SIZE);
            if status != MMSYSERR_NOERROR {
                (*self.storage)
                    .completed_audio_buffers
                    .store(true, Ordering::Release);
            }
            check_waveout_status(language, "audio.submit", status)
        }
    }

    fn unprepare(&mut self, device: HWAVEOUT) -> u32 {
        if !self.prepared {
            return MMSYSERR_NOERROR;
        }
        // SAFETY: Callers have observed return of the queued buffer or submission failed.
        let status = unsafe {
            waveOutUnprepareHeader(device, self.storage.cast::<WAVEHDR>(), WAVE_HEADER_SIZE)
        };
        self.prepared = status != MMSYSERR_NOERROR;
        status
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        if !self.prepared {
            // SAFETY: No driver references remain. Reclaim the unique allocation.
            unsafe { drop(Box::from_raw(self.storage)) };
        }
    }
}

unsafe extern "system" fn on_waveout_buffer_done(
    _device: HWAVEOUT,
    message: u32,
    _instance: usize,
    header: usize,
    _reserved: usize,
) {
    if message == MM_WOM_DONE {
        // SAFETY: WinMM returns the submitted header. This is the first field of a
        // live Storage, and publishing return is the callback's final access to it.
        unsafe {
            (*(header as *const Storage))
                .completed_audio_buffers
                .store(true, Ordering::Release)
        };
    }
}

fn check_waveout_status(language: &Language, operation: &str, status: u32) -> Result<(), String> {
    if status == MMSYSERR_NOERROR {
        Ok(())
    } else {
        Err(language.message(
            "audio.windows_error",
            &[
                ("operation", language.text(operation)),
                ("status", &status.to_string()),
            ],
        ))
    }
}
