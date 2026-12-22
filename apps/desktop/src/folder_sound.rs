use ow_audio::*;
use ow_formats::wav::Mode;
use std::{collections::HashMap, fs, path::PathBuf, sync::Arc};
/// A flat folder of WAV files, indexed by name when opened. Effects use
/// `<id>.wav` or the classic effect name. Music uses `music-<track>.wav` or
/// the classic stream name. Numeric filenames take precedence.
#[derive(Clone)]
pub struct FolderSoundPack {
    files: HashMap<String, PathBuf>,
}

impl FolderSoundPack {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let mut files = HashMap::new();
        if let Ok(entries) = fs::read_dir(root.into()) {
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
                    continue;
                };
                if path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("wav"))
                    && path.is_file()
                {
                    let current = files
                        .entry(stem.to_ascii_lowercase())
                        .or_insert_with(|| path.clone());
                    if path < *current {
                        *current = path;
                    }
                }
            }
        }
        Self { files }
    }

    /// Try the folder first, then another pack for missing or invalid WAVs.
    pub fn with_fallback(self, fallback: impl SoundPack) -> impl SoundPack {
        FallbackSoundPack {
            primary: self,
            fallback,
        }
    }

    fn sample(&self, name: &str, mode: Mode) -> Option<Arc<Sample>> {
        let bytes = fs::read(self.files.get(&name.to_ascii_lowercase())?).ok()?;
        Sample::from_wav(&bytes, mode).map(Arc::new)
    }
}

impl SoundPack for FolderSoundPack {
    fn effect(&self, id: i32) -> Option<Arc<Sample>> {
        if id <= 0 {
            return None;
        }
        self.sample(&id.to_string(), Mode::Match)
            .or_else(|| self.sample(effect_name(id)?, Mode::Match))
    }

    fn music(&self, track: i32) -> Option<Arc<Sample>> {
        if track <= 0 {
            return None;
        }
        self.sample(&format!("music-{track}"), Mode::Frontend)
            .or_else(|| self.sample(music_name(track)?, Mode::Frontend))
    }
}

struct FallbackSoundPack<F> {
    primary: FolderSoundPack,
    fallback: F,
}

impl<F: SoundPack> SoundPack for FallbackSoundPack<F> {
    fn effect(&self, id: i32) -> Option<Arc<Sample>> {
        self.primary.effect(id).or_else(|| self.fallback.effect(id))
    }

    fn music(&self, track: i32) -> Option<Arc<Sample>> {
        self.primary
            .music(track)
            .or_else(|| self.fallback.music(track))
    }
    fn music_with_loop(&self, track: i32) -> Option<(Arc<Sample>, usize)> {
        self.primary
            .music_with_loop(track)
            .or_else(|| self.fallback.music_with_loop(track))
    }
}

/// A standalone folder can also supply lines by category number or by filename.
impl Soundbank for FolderSoundPack {
    fn line(&self, category: i32) -> Option<Arc<Sample>> {
        let names = speech_names(category)?;
        self.sample(&category.to_string(), Mode::Match)
            .or_else(|| names.iter().find_map(|name| self.sample(name, Mode::Match)))
    }
}

use std::{
    cell::Cell,
    sync::mpsc::{self, Receiver, SyncSender, TryRecvError},
};

/// Each pack owns its channels. Dropping the pack disconnects any stale load.
pub struct BufferedPack {
    effects: PreparedEffects,
    request: SyncSender<i32>,
    result: Receiver<(i32, MusicLoad)>,
    pending: Cell<Option<i32>>,
}

impl BufferedPack {
    pub fn load(source: impl SoundPack + Send + 'static) -> std::io::Result<Self> {
        let effects = PreparedEffects::load(&source);
        let (request, rx) = mpsc::sync_channel(1);
        let (tx, result) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("music-loader".into())
            .spawn(move || {
                while let Ok(track) = rx.recv() {
                    if tx.send((track, source.request_music(track))).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            effects,
            request,
            result,
            pending: Cell::new(None),
        })
    }
}
impl SoundPack for BufferedPack {
    fn effect(&self, id: i32) -> Option<Arc<Sample>> {
        self.effects.effect(id)
    }
    fn request_music(&self, id: i32) -> MusicLoad {
        if self.pending.get().is_some() {
            match self.result.try_recv() {
                Ok((track, result)) => {
                    self.pending.set(None);
                    if track == id {
                        return result;
                    }
                }
                Err(TryRecvError::Empty) => return MusicLoad::Pending,
                Err(TryRecvError::Disconnected) => return MusicLoad::Missing,
            }
        }
        if self.request.try_send(id).is_err() {
            return MusicLoad::Missing;
        }
        self.pending.set(Some(id));
        MusicLoad::Pending
    }
}
