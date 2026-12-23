// SPDX-License-Identifier: 0BSD
use super::*;
use ow_formats::{Replay, RosterSlot};
use std::io;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const MAX: u64 = 200_000_000;
pub(super) struct Store {
    pub dir: PathBuf,
    pub root: PathBuf,
    sizes: HashMap<String, u64>,
    used: u64,
}
pub fn id(data: impl std::hash::Hash) -> String {
    use std::hash::{DefaultHasher, Hasher};
    let mut h = DefaultHasher::new();
    data.hash(&mut h);
    format!("{:016x}", h.finish())
}
pub fn key(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|c| c.is_ascii_hexdigit())
}
impl Store {
    pub fn new(dir: PathBuf, root: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&dir)?;
        let mut sizes = HashMap::new();
        for f in fs::read_dir(&dir)?.flatten() {
            if let Some(name) = f
                .file_name()
                .to_str()
                .and_then(|n| n.strip_suffix(".png"))
                .filter(|n| key(n))
            {
                sizes.insert(name.to_owned(), f.metadata()?.len());
            }
        }
        let used = sizes.values().sum();
        Ok(Self {
            dir,
            root,
            sizes,
            used,
        })
    }
    pub fn refresh(&mut self) -> io::Result<()> {
        *self = Self::new(self.dir.clone(), self.root.clone())?;
        Ok(())
    }
    pub fn near_limit(&self) -> bool {
        self.used > MAX - 32_000_000
    }
    pub fn has(&self, k: &str) -> bool {
        k.is_empty() || self.sizes.contains_key(k)
    }
    pub fn retain(&mut self, keys: &HashSet<&str>) {
        self.sizes.retain(|name, size| {
            if !keys.contains(name.as_str())
                && fs::remove_file(self.dir.join(format!("{name}.png"))).is_ok()
            {
                self.used -= *size;
                false
            } else {
                true
            }
        })
    }
    fn put(&mut self, key: &str, data: &[u8]) -> io::Result<()> {
        if self.used + data.len() as u64 > MAX - 24_000_000 {
            return Err(io::Error::other("Thumbnail budget reached"));
        }
        let tmp = self.dir.join("image.part");
        fs::write(&tmp, data)?;
        fs::rename(tmp, self.dir.join(format!("{key}.png")))?;
        self.used += data.len() as u64;
        self.sizes.insert(key.to_owned(), data.len() as u64);
        Ok(())
    }
    pub fn flag(&mut self, t: &RosterSlot) -> Option<String> {
        let mut rgb = Vec::new();
        for y in 1..16 {
            for x in 1..19 {
                let i = 4 * usize::from(*t.team_flag_pixels.get(y * 20 + x)?);
                rgb.extend_from_slice(t.team_flag_palette.get(i..i + 3)?);
            }
        }
        let k = id(&rgb);
        if !self.has(&k) {
            let mut out = Vec::new();
            let mut enc = png::Encoder::new(&mut out, 18, 15);
            enc.set_color(png::ColorType::Rgb);
            enc.write_header().ok()?.write_image_data(&rgb).ok()?;
            self.put(&k, &out).ok()?;
        }
        Some(k)
    }
    pub fn map(&mut self, r: &mut Replay, kind: i32) -> Result<String> {
        let k = if kind == 3 {
            id(&r.map_data)
        } else {
            id((
                &r.map_data,
                &r.header.trailing,
                r.header.emulated_game_engine_version,
            ))
        };
        if !self.has(&k) {
            let data = if kind == 3 {
                let map = ow_formats::maps::parse_map_png(&r.map_data[4..])?;
                encode(
                    map.width as usize,
                    map.height as usize,
                    map.width as usize,
                    &map.pixels,
                    &map.palette[1..],
                )?
            } else {
                // Some marked LEVs encode millions of placement attempts.
                // This copy belongs only to the indexer, never the player.
                if matches!(kind, 1 | 2)
                    && let Some(fields) = r.map_data.get_mut(24..32)
                {
                    for raw in fields.as_chunks_mut::<4>().0 {
                        let value = i32::from_le_bytes(*raw);
                        raw.copy_from_slice(&value.clamp(0, 400).to_le_bytes())
                    }
                }
                match ow_setup::preview_landscape(r, &self.root) {
                    Ok(land) => {
                        let p = land.art;
                        encode(
                            p.width as _,
                            p.height as _,
                            p.stride,
                            &p.pixels,
                            &land.palette,
                        )?
                    }
                    Err(_) if kind == 1 => {
                        let mask =
                            ow_formats::ltri::parse_ltri(r.map_data.get(44..).ok_or("short BIT")?)?;
                        encode(1920, 696, 1920, &mask.pixels, &[[174, 201, 222]])?
                    }
                    Err(e) => return Err(e.into()),
                }
            };
            self.put(&k, &data)?;
        }
        Ok(k)
    }
}
// Keep palette indices and preserve isolated solid pixels on narrow race platforms.
fn encode(
    w: usize,
    h: usize,
    stride: usize,
    pixels: &[u8],
    palette: &[[u8; 3]],
) -> Result<Vec<u8>> {
    if w == 0 || h == 0 || stride < w || pixels.len() < stride.saturating_mul(h) {
        return Err("invalid dimensions".into());
    }
    let scale = (480. / w as f64).min(270. / h as f64).min(1.);
    let (a, b) = (
        ((w as f64 * scale).round() as usize).max(1),
        ((h as f64 * scale).round() as usize).max(1),
    );
    let mut indices = Vec::with_capacity(a * b);
    for y in 0..b {
        let (y0, y1) = (y * h / b, (y + 1) * h / b);
        for x in 0..a {
            let (x0, x1) = (x * w / a, (x + 1) * w / a);
            let mut p = pixels[(y0 + y1) / 2 * stride + (x0 + x1) / 2];
            if p == 0 {
                'search: for j in y0..y1 {
                    for &v in &pixels[j * stride + x0..j * stride + x1] {
                        if v != 0 {
                            p = v;
                            break 'search;
                        }
                    }
                }
            }
            indices.push(p)
        }
    }
    let mut pal = vec![0u8; 768];
    for (i, c) in palette.iter().take(255).enumerate() {
        pal[i * 3 + 3..i * 3 + 6].copy_from_slice(c)
    }
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, a as u32, b as u32);
    enc.set_color(png::ColorType::Indexed);
    enc.set_compression(png::Compression::Balanced);
    enc.set_palette(pal);
    enc.set_trns(vec![0]);
    enc.write_header()?.write_image_data(&indices)?;
    Ok(out)
}
