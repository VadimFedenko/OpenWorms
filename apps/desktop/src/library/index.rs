// SPDX-License-Identifier: 0BSD
//! One low-priority writer. Reuse unchanged recordings, publish immutable batches.
//! The mailbox always contains at most one update, even during long playback.
use super::*;
use cache::Row;
use maps::Store;
use std::{
    io::{self, Read, Write},
    sync::Mutex,
    thread,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST,
};

type Rows = Vec<Arc<Row>>;
pub(super) type Mailbox = Arc<Mutex<Option<Result<LibraryData, String>>>>;
fn files(root: &Path) -> io::Result<Vec<(String, u64, u64)>> {
    let mut list = vec![];
    let mut dirs = vec![root.to_owned()];
    while let Some(dir) = dirs.pop() {
        for e in fs::read_dir(dir)?.flatten() {
            let Ok(t) = e.file_type() else { continue };
            let path = e.path();
            if t.is_dir() && !t.is_symlink() {
                use std::os::windows::fs::MetadataExt;
                if e.metadata().is_ok_and(|m| m.file_attributes() & 0x400 == 0) {
                    dirs.push(path)
                }
            } else if t.is_file()
                && path
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("wagame"))
                && let Ok(m) = e.metadata()
            {
                let modified = m
                    .modified()?
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos() as u64;
                let file = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                list.push((file, m.len(), modified));
            }
        }
    }
    list.sort_unstable_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
    Ok(list)
}
fn load(path: &Path, source: &str) -> Option<Rows> {
    let file = fs::File::open(path).ok()?;
    let mut bytes = vec![];
    flate2::read::ZlibDecoder::new(file)
        .take(128_000_000)
        .read_to_end(&mut bytes)
        .ok()?;
    let (version, folder, rows): (u32, String, Vec<Row>) = serde_json::from_slice(&bytes).ok()?;
    if version != VERSION || source.replace('/', "\\") != folder.replace('/', "\\") {
        return None;
    }
    Some(rows.into_iter().map(Arc::new).collect())
}
const VERSION: u32 = 2;
fn save(path: &Path, source: &str, rows: &[Arc<Row>]) -> io::Result<()> {
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    let refs: Vec<_> = rows.iter().map(Arc::as_ref).collect();
    z.write_all(&serde_json::to_vec(&(VERSION, source, refs))?)?;
    let bytes = z.finish()?;
    if bytes.len() > 12_000_000 {
        return Err(io::Error::other("Library metadata exceeds cache budget"));
    }
    let tmp = path.with_extension("part");
    fs::write(&tmp, bytes)?;
    fs::rename(tmp, path)
}
fn valid(store: &Store, r: &Row) -> bool {
    store.has(&r.map) && r.labels.iter().all(|l| store.has(&l.1))
}
struct Scanner {
    store: Store,
    games: PathBuf,
    index: PathBuf,
    source: String,
    rows: Rows,
    first: bool,
}
impl Scanner {
    fn new(dir: PathBuf, games: PathBuf, root: PathBuf) -> io::Result<Self> {
        let source = format!("{}\n{}", games.display(), root.display());
        let index = dir.join("catalog.z");
        let rows = load(&index, &source).unwrap_or_default();
        let store = Store::new(dir, root)?;
        Ok(Self {
            store,
            games,
            index,
            source,
            rows,
            first: true,
        })
    }
    fn scan(&mut self, mut publish: impl FnMut(&Rows, usize)) -> io::Result<usize> {
        let list = files(&self.games)?;
        if !self.first {
            self.store.refresh()?;
        }
        let total = list.len();
        let mut old: HashMap<_, _> = self.rows.iter().map(|r| (&r.file, r)).collect();
        let mut pending = Vec::new();
        let mut rows = Vec::with_capacity(total);
        for (file, len, stamp) in list {
            if let Some(r) = old.remove(&file)
                && r.len == len
                && r.modified == stamp
                && valid(&self.store, r)
            {
                rows.push(r.clone());
            } else {
                pending.push((file, len, stamp))
            }
        }
        let changed = !pending.is_empty() || rows.len() != self.rows.len();
        if !self.first && !changed {
            return Ok(0);
        }
        {
            let keep: HashSet<_> = rows
                .iter()
                .flat_map(|r| {
                    std::iter::once(r.map.as_str()).chain(r.labels.iter().map(|l| l.1.as_str()))
                })
                .collect();
            // On a partial rebuild retain content-addressed images until the pass finishes.
            if pending.is_empty() || self.store.near_limit() {
                self.store.retain(&keep)
            }
        }
        if self.first && !rows.is_empty() && !pending.is_empty() {
            publish(&rows, total)
        }
        self.first = false;
        let count = pending.len();
        let mut batch = Instant::now();
        let mut checkpoint = batch;
        for (file, len, stamp) in pending {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                record::read(&mut self.store, &self.games, file.clone(), len, stamp)
            }));
            let row = result.unwrap_or_else(|_| Row {
                file,
                len,
                modified: stamp,
                family: "Error".into(),
                info: "Unreadable recording".into(),
                ..Default::default()
            });
            rows.push(Arc::new(row));
            if rows.len() < total && (rows.len() == 24 || batch.elapsed() > Duration::from_secs(2))
            {
                publish(&rows, total);
                batch = Instant::now()
            }
            if checkpoint.elapsed() > Duration::from_secs(8) {
                save(&self.index, &self.source, &rows)?;
                checkpoint = Instant::now()
            }
        }
        if changed {
            save(&self.index, &self.source, &rows)?;
            let keep = rows
                .iter()
                .flat_map(|r| {
                    std::iter::once(r.map.as_str()).chain(r.labels.iter().map(|l| l.1.as_str()))
                })
                .collect();
            self.store.retain(&keep)
        }
        self.rows = rows;
        publish(&self.rows, total);
        Ok(count)
    }
}
pub fn start(user: PathBuf, games: PathBuf, root: PathBuf) -> Mailbox {
    let mailbox = Mailbox::default();
    let weak = Arc::downgrade(&mailbox);
    thread::Builder::new()
        .name("library-index".into())
        .spawn(move || {
            // SAFETY: the pseudo handle refers only to the calling thread.
            unsafe {
                SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST);
            }
            let dir = user.join("ReplayCache");
            let mut worker = None;
            let mut lock = None;
            loop {
                if weak.strong_count() == 0 {
                    return;
                }
                let send = |data| {
                    if let Some(m) = weak.upgrade() {
                        *m.lock().unwrap() = Some(data)
                    }
                };
                let mut scan = || -> io::Result<()> {
                    fs::create_dir_all(&dir)?;
                    if lock.is_none() {
                        let file = fs::File::options()
                            .create(true)
                            .truncate(false)
                            .write(true)
                            .open(dir.join("writer.lock"))?;
                        if file.try_lock().is_err() {
                            let source = format!("{}\n{}", games.display(), root.display());
                            if let Some(rows) = load(&dir.join("catalog.z"), &source) {
                                let n = rows.len();
                                send(
                                    LibraryData::new(&user, &games, &dir, rows, n)
                                        .map_err(|e| e.to_string()),
                                );
                                return Ok(());
                            }
                            return Err(io::Error::other(
                                "Waiting for another viewer to finish indexing",
                            ));
                        }
                        lock = Some(file);
                    }
                    if worker.is_none() {
                        worker = Some(Scanner::new(dir.clone(), games.clone(), root.clone())?)
                    }
                    worker.as_mut().unwrap().scan(|rows, total| {
                        send(
                            LibraryData::new(&user, &games, &dir, rows.clone(), total)
                                .map_err(|e| e.to_string()),
                        )
                    })?;
                    Ok(())
                };
                if let Err(e) = scan() {
                    worker = None;
                    send(Err(format!("{} · {e}", games.display())))
                }
                thread::sleep(Duration::from_secs(12));
            }
        })
        .expect("start replay index");
    mailbox
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reconcile_archive() {
        let base = std::env::temp_dir().join(format!(
            "ow-library-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&base).unwrap();
        let games = base.join("Games");
        let nested = games.join("Nested");
        fs::create_dir_all(&nested).unwrap();
        let cache = base.join("ReplayCache");
        let file = nested.join("sample.WAgame");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../User/Games/demo.WAgame");
        fs::copy(&fixture, &file).unwrap();
        let mut scanner = Scanner::new(cache.clone(), games.clone(), base.clone()).unwrap();
        assert_eq!(scanner.scan(|_, _| {}).unwrap(), 1);
        assert!(scanner.rows[0].frames > 0 && scanner.rows[0].playable());
        let mut scanner = Scanner::new(cache.clone(), games, base.clone()).unwrap();
        assert_eq!(scanner.scan(|_, _| {}).unwrap(), 0);
        let map = &scanner.rows[0].map;
        if !map.is_empty() {
            fs::remove_file(cache.join(format!("{map}.png"))).unwrap();
            assert_eq!(scanner.scan(|_, _| {}).unwrap(), 1);
        }
        fs::write(&file, b"broken").unwrap();
        assert_eq!(scanner.scan(|_, _| {}).unwrap(), 1);
        assert_eq!(scanner.rows[0].family, "Error");
        assert!(!scanner.rows[0].playable());
        fs::copy(&fixture, &file).unwrap();
        assert_eq!(scanner.scan(|_, _| {}).unwrap(), 1);
        assert!(scanner.rows[0].frames > 0 && scanner.rows[0].playable());
        fs::remove_file(&file).unwrap();
        assert_eq!(scanner.scan(|_, _| {}).unwrap(), 0);
        assert!(scanner.rows.is_empty());
        assert!(
            !fs::read_dir(cache)
                .unwrap()
                .flatten()
                .any(|e| e.path().extension().is_some_and(|ext| ext == "png"))
        );
        fs::remove_dir_all(base).unwrap();
    }
    #[test]
    #[ignore = "Uses the installed replay collection and updates its local thumbnail cache"]
    fn scan_archive() {
        let user = PathBuf::from(std::env::var_os("OW_LIBRARY_TEST").unwrap());
        let base = user.parent().unwrap().parent().unwrap();
        let mut worker = Scanner::new(
            user.join("ReplayCache"),
            base.join("User/Games"),
            base.to_owned(),
        )
        .unwrap();
        let start = Instant::now();
        let n = worker
            .scan(|rows, total| println!("{}/{} {:?}", rows.len(), total, start.elapsed()))
            .unwrap();
        println!(
            "{} parsed, {} rows, {} maps, {:?}",
            n,
            worker.rows.len(),
            worker.rows.iter().filter(|r| !r.map.is_empty()).count(),
            worker.store.dir
        );
        assert_eq!(worker.scan(|_, _| {}).unwrap(), 0);
    }
}
