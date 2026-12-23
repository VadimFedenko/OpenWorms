// SPDX-License-Identifier: 0BSD
//! Cover workers read embedded sprites and compressed thumbnails on demand.
use super::*;
use serde::Deserialize;
use std::{
    io::{self, Read},
    sync::{Condvar, Mutex, mpsc},
    thread,
};

#[derive(Default, serde::Serialize, Deserialize)]
pub(super) struct Row {
    pub supported: bool,
    // Preserve a load failure across live index updates, but retry after restart.
    #[serde(skip)]
    pub failed: std::sync::atomic::AtomicBool,
    pub modified: u64,
    pub len: u64,
    pub file: String,
    pub map: String,
    pub family: String,
    pub info: String,
    pub date: String,
    pub day: String,
    pub time: String,
    pub frames: i64,
    pub fires: i64,
    pub player: String,
    pub search: String,
    pub quote: (String, String),
    pub spec: String,
    pub mark: String,
    pub accent: u32,
    pub logo: String,
    pub worms: Vec<(String, f32, f32, f32, bool)>,
    pub labels: Vec<(String, String, f32, f32, f32, f32, i32)>,
}
impl Row {
    pub fn playable(&self) -> bool {
        self.supported && !self.failed.load(std::sync::atomic::Ordering::Relaxed)
    }
}
pub(super) struct Pack {
    pub rows: Vec<Arc<Row>>,
}
// Static UI art only, embedded in the executable. No recordings or maps.
static SPRITES: std::sync::LazyLock<HashMap<&str, &[u8]>> = std::sync::LazyLock::new(|| {
    let mut blob = include_bytes!("sprites.bin").as_slice();
    let mut sprites = HashMap::new();
    while !blob.is_empty() {
        let n = blob[0] as usize;
        let size = u32::from_le_bytes(blob[1..5].try_into().unwrap()) as usize;
        let key = std::str::from_utf8(&blob[5..5 + n]).unwrap();
        sprites.insert(key, &blob[5 + n..5 + n + size]);
        blob = &blob[5 + n + size..]
    }
    sprites
});
pub(super) struct Image {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}
pub(super) struct Source {
    dir: PathBuf,
    icons: HashMap<String, Image>,
}
impl Source {
    pub fn icon(&mut self, key: &str) -> Option<&Image> {
        if !self.icons.contains_key(key) {
            let img = self.read(key)?;
            if self.icons.len() >= 160 {
                self.icons.clear()
            }
            self.icons.insert(key.to_owned(), img);
        }
        self.icons.get(key)
    }
    pub fn read(&mut self, key: &str) -> Option<Image> {
        let mut owned = Vec::new();
        let bytes = if let Some(&sprite) = SPRITES.get(key) {
            sprite
        } else {
            if !maps::key(key) {
                return None;
            }
            fs::File::open(self.dir.join(format!("{key}.png")))
                .ok()?
                .take(2_000_000)
                .read_to_end(&mut owned)
                .ok()?;
            &owned
        };
        let mut d = png::Decoder::new(io::Cursor::new(bytes));
        d.set_transformations(
            png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
        );
        let mut reader = d.read_info().ok()?;
        let (w, h) = reader.info().size();
        if w > 1024 || h > 512 {
            return None;
        }
        let mut data = vec![0; reader.output_buffer_size()?];
        let meta = reader.next_frame(&mut data).ok()?;
        if meta.color_type != png::ColorType::Rgba {
            return None;
        }
        Some(Image {
            width: w as _,
            height: h as _,
            data,
        })
    }
}
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(super) struct Key(pub usize, pub i32, pub u8);
#[derive(Default)]
struct Queue {
    jobs: Vec<Key>,
    busy: Vec<Key>,
    stop: bool,
}
type Shared = Arc<(Mutex<Queue>, Condvar)>;
pub(super) struct Cache {
    queue: Shared,
    ready: mpsc::Receiver<(Key, Vec<u32>)>,
    tiles: HashMap<Key, (u64, Vec<u32>)>,
    stamp: u64,
    bytes: usize,
}
const LIMIT: usize = 96 * 1024 * 1024;
impl Cache {
    pub fn new(path: &Path, pack: &Arc<Pack>) -> io::Result<Self> {
        let queue = Shared::default();
        let (tx, ready) = mpsc::sync_channel(6);
        let cache = Self {
            queue: queue.clone(),
            ready,
            tiles: HashMap::new(),
            stamp: 0,
            bytes: 0,
        };
        for n in 0..2 {
            let shared = queue.clone();
            let tx = tx.clone();
            let pack = pack.clone();
            let mut source = Source {
                dir: path.to_owned(),
                icons: HashMap::new(),
            };
            thread::Builder::new()
                .name(format!("cover-{n}"))
                .spawn(move || {
                    let (lock, wake) = &*shared;
                    loop {
                        let job = {
                            let mut q = lock.lock().unwrap();
                            while !q.stop && q.jobs.is_empty() {
                                q = wake.wait(q).unwrap()
                            }
                            if q.stop {
                                return;
                            }
                            let k = q.jobs.pop().unwrap();
                            q.busy.push(k);
                            k
                        };
                        let pixels = art::cover(&pack.rows[job.0], job, &mut source);
                        if tx.send((job, pixels)).is_err() {
                            return;
                        }
                    }
                })?;
        }
        Ok(cache)
    }
    pub fn reuse(&mut self, old: &mut Cache, before: &Pack, after: &Pack) {
        let lookup: HashMap<_, _> = after
            .rows
            .iter()
            .enumerate()
            .map(|(i, r)| (Arc::as_ptr(r), i))
            .collect();
        for (Key(i, w, z), (_, pixels)) in old.tiles.drain() {
            if let Some(&id) = lookup.get(&Arc::as_ptr(&before.rows[i])) {
                self.bytes += pixels.len() * 4;
                self.tiles.insert(Key(id, w, z), (0, pixels));
            }
        }
    }
    pub fn schedule(&mut self, keys: &[Key]) -> (bool, bool) {
        self.stamp += 1;
        let (lock, wake) = &*self.queue;
        let mut q = lock.lock().unwrap();
        let mut changed = false;
        while let Ok((key, pixels)) = self.ready.try_recv() {
            q.busy.retain(|k| *k != key);
            if self.tiles.contains_key(&key) {
                continue;
            }
            self.bytes += pixels.len() * 4;
            self.tiles.insert(key, (self.stamp, pixels));
            changed = true;
        }
        q.jobs.clear();
        for &k in keys.iter().rev() {
            if let Some((stamp, _)) = self.tiles.get_mut(&k) {
                *stamp = self.stamp
            } else if !q.busy.contains(&k) {
                q.jobs.push(k)
            }
        }
        let pending = !q.jobs.is_empty() || !q.busy.is_empty();
        if !q.jobs.is_empty() {
            wake.notify_all()
        }
        drop(q);
        while self.bytes > LIMIT || self.tiles.len() > 320 {
            let Some((&k, _)) = self.tiles.iter().min_by_key(|(_, v)| v.0) else {
                break;
            };
            self.bytes -= self.tiles.remove(&k).unwrap().1.len() * 4;
        }
        (changed, pending)
    }
    pub fn get(&self, key: Key) -> Option<&[u32]> {
        self.tiles
            .get(&key)
            .map(|p| p.1.as_slice())
            .filter(|p| !p.is_empty())
    }
}
impl Drop for Cache {
    fn drop(&mut self) {
        self.queue.0.lock().unwrap().stop = true;
        self.queue.1.notify_all();
    }
}
