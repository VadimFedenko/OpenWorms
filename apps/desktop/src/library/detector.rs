// SPDX-License-Identifier: 0BSD
//! Native SchemeDetector. schemes.bin contains the WSC templates from catalog.json.
//! Each entry is name length (u8), WSC length (u16 LE), baseline flag, UTF-8 name, WSC.
use ow_formats::Scheme;
use std::sync::LazyLock;
const NORMAL: &str = "Intermediate/Normal";
const SHOP: &str = "Shopper/WxW";
struct Profile {
    bytes: Vec<u8>,
    stock: u64,
    ammo: [u8; 64],
    power: [u16; 64],
    delay: [u8; 64],
    multi: bool,
    rate: u8,
}
fn mask(items: &[usize]) -> u64 {
    items.iter().fold(0, |bits, i| bits | (1u64 << i))
}
impl Profile {
    fn new(bytes: Vec<u8>) -> Self {
        let get = |i: usize| bytes.get(i).copied().unwrap_or_default();
        let delay = std::array::from_fn(|i| get(43 + i * 4));
        let ammo = std::array::from_fn(|i| match get(41 + i * 4) {
            _ if delay[i] >= 128 => 0,
            128.. => 10,
            q => q,
        });
        let power = std::array::from_fn(|i| u16::from(get(42 + i * 4)) + 1);
        let stock = ammo
            .iter()
            .enumerate()
            .fold(0u64, |m, (i, &a)| m | ((a != 0) as u64) << i);
        let (multi, rate) = if bytes[4] == 3 {
            (get(340) != 0, get(392))
        } else {
            (get(272) & 1 != 0, get(260))
        };
        Self {
            bytes,
            stock,
            ammo,
            power,
            delay,
            multi,
            rate,
        }
    }
    fn distance(&self, b: &Self) -> f64 {
        let mut d = 64. * (self.stock ^ b.stock).count_ones() as f64
            / (self.stock | b.stock).count_ones().max(1) as f64;
        if d > 35. {
            return 100.;
        }
        let mut common = self.stock & b.stock;
        while common != 0 {
            let i = common.trailing_zeros() as usize;
            common &= common - 1;
            if self.ammo[i] != b.ammo[i] {
                d += 1.7
            }
            if self.power[i] != b.power[i] {
                d += 0.8
            }
            if self.delay[i] != b.delay[i] {
                d += 0.6
            }
        }
        let (x, y) = (&self.bytes[5..], &b.bytes[5..]);
        for (i, p) in [
            (1, 1),
            (2, 1),
            (5, 3),
            (6, 7),
            (8, 1),
            (9, 2),
            (10, 3),
            (11, 2),
            (18, 1),
            (19, 1),
            (20, 2),
            (21, 3),
            (26, 1),
            (28, 8),
            (29, 8),
            (34, 3),
            (35, 1),
        ] {
            if x[i] != y[i] {
                d += p as f64
            }
        }
        for i in [12, 14, 16] {
            if x[i] != y[i] {
                d += if x[i] == 0 || y[i] == 0 { 6. } else { 1. }
            }
        }
        let (a, t) = (x[22], y[22]);
        if a != t && a.min(t) < 128 {
            d += if a.max(t) >= 128 {
                15.
            } else {
                (a.abs_diff(t) as f64 * 0.45 + 2.).min(12.)
            }
        }
        if x[23] != y[23] {
            d += 3.
        }
        if self.multi != b.multi {
            d += 12.
        }
        if self.rate != b.rate {
            d += 2.
        }
        if x[12] != 0 && y[12] != 0 {
            d += ((39..216).step_by(4).filter(|&i| x[i] != y[i]).count() as f64 / 6.).min(5.)
        }
        d
    }
    fn nearest(&self) -> (&'static str, f64, f64) {
        let mut scores = std::collections::BTreeMap::new();
        for (family, p, _) in REFS.iter() {
            let score = scores.entry(*family).or_insert(f64::INFINITY);
            *score = score.min(self.distance(p));
        }
        let (mut name, mut best, mut next) = ("", f64::INFINITY, f64::INFINITY);
        for (family, score) in scores {
            if score < best {
                next = best;
                best = score;
                name = family
            } else {
                next = next.min(score)
            }
        }
        (name, best, next - best)
    }
    fn classify(&self, builtin: i8, kind: i32, large: bool) -> (&'static str, &'static str) {
        let exact = REFS
            .iter()
            .find(|(_, p, _)| p.bytes == self.bytes)
            .map_or("", |r| r.0);
        let (a, s, o, p) = (&self.ammo, self.stock, &self.bytes[5..], &self.power);
        let (w, h, u, t) = (o[12], o[14], o[16], o[22]);
        let none = w | h | u == 0;
        let (fixed, solid) = (o[28] != 0, o[29] != 0);
        let has = |v: &[usize]| mask(v) & s == mask(v);
        let only = |v: &[usize]| s & !mask(v) == 0;
        let n = s.count_ones();
        if a[24] == 10
            && a[25] == 10
            && p[24] >= 5
            && solid
            && none
            && only(&[24, 25, 40, 55])
            && matches!(kind, 1 | 3)
            && matches!(exact, "" | "Warmer" | "Rope Race" | "TTRR")
        {
            if t >= 128 {
                return ("TTRR", "Unlimited turn time");
            }
            if (45..=90).contains(&t) {
                return ("Warmer", "Long turns");
            }
            if (15..=40).contains(&t) && fixed {
                let (family, d, gap) = self.nearest();
                if matches!(family, "Wascar" | "Trick Race") && d <= 22. && gap >= 4. {
                    return (family, "Variant");
                }
                if kind == 1 {
                    return ("Warmer", "Short turns");
                }
                if large {
                    return ("Big Rope Race", "Turn-based");
                }
            }
        }
        if !exact.is_empty() {
            return (exact, "");
        }
        let preset = match builtin {
            1 => "Beginner",
            2 => NORMAL,
            3 => "Pro",
            7 => "Classic",
            8 => "Armageddon",
            15 => "Tournament",
            17 => "The Full Wormage",
            _ => "",
        };
        if self.bytes[4] == 1
            && REFS.iter().any(|(name, r, _)| {
                *name == preset && (s ^ (r.stock & ((1 << 45) - 1))).count_ones() <= 2
            })
        {
            return (preset, "Built-in");
        }
        let delta = ((s & !mask(&[39, 40, 55, 60])) ^ REFS.iter().find(|r| r.2).unwrap().1.stock)
            .count_ones();
        if delta <= 6 && has(&[0, 3, 9, 24, 27]) && !fixed {
            if o[34] == 0 && a[33] == 2 && self.delay[33] == 2 && none {
                return ("Abnormal", "");
            }
            if a[24] == 2 && p[24] <= 2 && o[20] != 0 && (t == 20 || o[11] == 3 && p[4] == 1) {
                return ("Elite", "");
            }
            if a[24] == 5 && a[9] == 10 && o[10] == 2 && delta <= 2 && !self.multi {
                return (NORMAL, "");
            }
        }
        if w != 0
            && !solid
            && a[24] == 1
            && a[27] == 10
            && has(&[16, 17, 19, 21, 22, 23, 25])
            && n <= 16
        {
            return (
                if has(&[38, 40, 42]) {
                    "Dynamic Team17"
                } else {
                    "Team17"
                },
                "",
            );
        }
        if w != 0
            && h != 0
            && u != 0
            && a[26] == 10
            && self.multi
            && self.rate >= 2
            && !solid
            && t >= 15
            && n <= 9
        {
            return ("Kaos", "");
        }
        if t == 2 && a[39] == 10 && s == mask(&[6, 27, 39, 40]) && w != 0 && h != 0 {
            return ("Petrolia", "");
        }
        if t == 3
            && a[39] == 10
            && has(&[0, 2, 3, 4, 9, 23])
            && a[24] == 0
            && w != 0
            && h != 0
            && u != 0
        {
            return ("Aerial", "");
        }
        if t == 10 && s & !(1 << 55) == mask(&[1, 32, 40]) && none {
            return ("Russian Roulette", "");
        }
        if fixed && solid && none {
            if s == 1 << 39 {
                return ("Jetpack Race", "");
            }
            if has(&[3, 24, 27, 40]) && only(&[3, 4, 24, 27, 34, 39, 40, 42]) && t == 15 {
                return ("Golf", "");
            }
            if has(&[15, 26, 42]) && only(&[15, 19, 25, 26, 27, 39, 40, 42, 55]) {
                return ("Bungee Race", "");
            }
            if has(&[0, 1, 2, 3, 4, 9, 24, 28, 29, 33, 37]) && a[24] == 2 && n >= 24 {
                return ("Plop War", "");
            }
        }
        if a.iter().filter(|&&q| q == 1).count() >= 48
            && a.iter().filter(|&&q| q == 10).count() <= 1
        {
            return ("One of Everything", "");
        }
        if a[38] == 10 && has(&[21, 22, 23, 25]) && self.multi && w != 0 && self.rate != 0 {
            return ("Kaos Mole Shopper", "");
        }
        if a[24] == 10 && p[24] >= 5 {
            if s == mask(&[24, 25]) && !solid && w != 0 && self.multi && self.rate != 0 {
                return ("Rope n Crates", "RubberWorm");
            }
            let race = only(&[24, 25, 27, 40, 55]) && a[25] != 0 && none;
            if race && o[20] != 0 && t >= 128 && !solid {
                return ("TTRR", "Destructible map");
            }
            if solid && fixed && none {
                if has(&[7, 25]) && only(&[7, 24, 25, 27, 40, 55]) {
                    return ("Cannon Rope Race", "");
                }
                if race && (5..=40).contains(&t) && a[55] != 0 {
                    return ("Rope Race", "Turn-based");
                }
                if race && t >= 128 {
                    return ("TTRR", "Unlimited turn time");
                }
            }
            if solid
                && !fixed
                && w >= 50
                && h == 0
                && a[25] != 0
                && only(&[0, 3, 15, 18, 19, 22, 24, 25, 26, 27, 40, 45, 55])
                && t < 128
                && !self.multi
            {
                return (SHOP, "");
            }
            if solid
                && h != 0
                && w == 0
                && has(&[0, 3, 15, 25])
                && only(&[0, 3, 15, 24, 25, 40, 46, 55])
                && (5..=25).contains(&t)
            {
                return ("Roper", "");
            }
            if fixed && solid && has(&[22, 40]) && only(&[22, 24, 27, 40, 55]) {
                return ("Darts", "");
            }
        }
        if none
            && ((a[0] == 10
                && a[3] == 10
                && has(&[21, 22, 27])
                && only(&[0, 3, 16, 21, 22, 23, 27, 40])
                && (10..=30).contains(&t))
                || (o[6] != 0 && has(&[0, 3, 21, 27]) && only(&[0, 3, 9, 16, 21, 22, 23, 27, 40])))
        {
            return ("BnG", "");
        }
        if fixed && solid && has(&[16, 17, 19]) && only(&[3, 9, 10, 15, 16, 17, 19, 27, 30, 40]) {
            return ("Battle Race", "");
        }
        let (mut name, d, gap) = self.nearest();
        let incomplete = name == "Team17" && (w == 0 || !has(&[27, 21, 22]));
        if d <= 22.
            && gap >= 4.
            && s != 0
            && !incomplete
            && !matches!(name, "Abnormal" | "TTRR")
            && (name != NORMAL || a[24] == 5 && a[9] == 10)
        {
            return (name, "Variant");
        }
        if d <= 35. || incomplete {
            if matches!(name, "TTRR" | "Rope Race") && has(&[24, 25]) && t < 128 {
                name = if (45..=90).contains(&t) {
                    "Warmer"
                } else if large && t <= 40 {
                    "Big Rope Race"
                } else {
                    "Rope Race"
                };
            }
            return (name, "Likely");
        }
        ("Unknown", "")
    }
}
static REFS: LazyLock<Vec<(&str, Profile, bool)>> = LazyLock::new(|| {
    let mut bytes = include_bytes!("schemes.bin").as_slice();
    let mut refs = vec![];
    while !bytes.is_empty() {
        let n = bytes[0] as usize;
        let len = u16::from_le_bytes([bytes[1], bytes[2]]) as usize;
        let name = std::str::from_utf8(&bytes[4..4 + n]).unwrap();
        refs.push((
            name,
            Profile::new(bytes[4 + n..4 + n + len].to_vec()),
            bytes[3] != 0,
        ));
        bytes = &bytes[4 + n + len..];
    }
    refs
});
pub fn detect(s: &Scheme, kind: i32, large: bool) -> (String, String) {
    let mut bytes = b"SCHM".to_vec();
    bytes.push(s.version);
    bytes.extend(s.options);
    for w in &s.weapons {
        bytes.extend([
            w.ammo as u8,
            w.power as u8,
            w.delay as u8,
            w.crate_drop_probability,
        ]);
    }
    bytes.extend(&s.extended);
    let p = Profile::new(bytes);
    let builtin = s.builtin.unwrap_or(-1);
    let (mut name, mut variant) = p.classify(builtin, kind, large);
    let o = &s.options;
    let (t, r) = (o[22], o[23]);
    let turn = if t >= 128 {
        "∞".into()
    } else {
        format!("{t}s")
    };
    let round = if r >= 128 {
        format!("{}s", 256 - u16::from(r))
    } else {
        format!("{r} min")
    };
    let none = o[12] | o[14] | o[16] == 0;
    if variant == "Likely" {
        variant = ""
    } else if name == "Rope Race" && large && (1..=40).contains(&t) {
        name = "Big Rope Race";
        variant = "Turn-based"
    } else if name == "BnG" && p.ammo[40] == 0 {
        variant = "No Low Gravity"
    } else if name == "Normal Kaos" && p.multi && none {
        variant = "WO 2012"
    } else if name == NORMAL {
        variant = if builtin == 2 {
            "Built-in {{02}}"
        } else if none && p.power[2] == 2 && p.power[4] == 2 {
            if p.ammo[60] != 0 {
                "Tournament · with Suicide Bomber"
            } else {
                "Tournament · CWT/ONL/TUS profile"
            }
        } else if none {
            "No crates"
        } else if (o[12], o[14], o[16], p.power[2], p.power[4]) == (20, 10, 10, 3, 3) {
            "Standard · with crates"
        } else {
            "Modified"
        }
    } else if name == "Kaos" && variant.is_empty() {
        variant = if s.version == 3 { "3.8" } else { "RubberWorm" }
    }
    let info = match variant {
        "" => format!("{turn} turns · {round} rounds"),
        "Variant" => format!("{turn} turns"),
        _ if name.contains("Kaos") => format!("{turn} turns · {variant}"),
        _ => variant.to_owned(),
    };
    (name.into(), info)
}
