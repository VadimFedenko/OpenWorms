// SPDX-License-Identifier: 0BSD
//! Extract the cover model without retaining the replay or its conversation.
use super::{
    cache::Row,
    detector,
    maps::{self, Store},
};
use ow_formats::{Replay, ReplayLimits};
use std::path::Path;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn name(data: &[u8]) -> String {
    const WA: &str = "БГДЖЗИЙКЛПУФЦЧШЩЪЫЬЭЮ�ЯбвгджзийŸ ¡к£�лмнптфцчшщъыьэюяŐőŰűĞğŞşİı¿";
    data.iter()
        .take_while(|&&v| v != 0)
        .map(|&v| {
            if (128..192).contains(&v) {
                WA.chars().nth((v - 128) as usize).unwrap_or('�')
            } else {
                char::from(v)
            }
        })
        .collect::<String>()
        .trim()
        .to_owned()
}
fn stamp(file: &str, time: u64) -> (String, String) {
    let raw = file.as_bytes().windows(19).find(|s| {
        s.starts_with(b"20")
            && s.iter().enumerate().all(|(i, c)| match i {
                4 | 7 => *c == b'-',
                10 => matches!(c, b' ' | b'_'),
                13 | 16 => *c == b'.',
                _ => c.is_ascii_digit(),
            })
    });
    let date = if let Some(s) = raw {
        let d = std::str::from_utf8(s).unwrap();
        format!("{}T{}", &d[..10], d[11..].replace('.', ":"))
    } else {
        let mut days = time.min(4_102_444_799) / 86400;
        let mut y = 1970;
        loop {
            let len = 365 + u64::from(y % 4 == 0);
            if days < len {
                break;
            }
            days -= len;
            y += 1
        }
        let mut m = 1;
        for len in [
            31,
            28 + u64::from(y % 4 == 0),
            31,
            30,
            31,
            30,
            31,
            31,
            30,
            31,
            30,
            31,
        ] {
            if days < len {
                break;
            }
            days -= len;
            m += 1
        }
        format!(
            "{y}-{m:02}-{:02}T{:02}:{:02}:{:02}",
            days + 1,
            time / 3600 % 24,
            time / 60 % 60,
            time % 60
        )
    };
    let month = date[5..7].parse::<usize>().unwrap_or(0);
    let mon = [
        "", "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ]
    .get(month)
    .unwrap_or(&"");
    let day = format!(
        "{mon} {}, {}",
        date[8..10].trim_start_matches('0'),
        &date[..4]
    );
    (date, day)
}
fn number(data: &[u8], i: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        data.get(i..i + 4).ok_or("short header")?.try_into()?,
    ))
}
fn clock(frames: i64, approx: bool) -> String {
    let seconds = frames / 50;
    let hours = if seconds >= 3600 {
        format!("{}:{:02}", seconds / 3600, seconds / 60 % 60)
    } else {
        (seconds / 60).to_string()
    };
    format!(
        "{}{hours}:{:02}",
        if approx { "≈ " } else { "" },
        seconds % 60
    )
}
pub(super) fn read(store: &mut Store, root: &Path, file: String, len: u64, modified: u64) -> Row {
    let mut row = Row {
        file,
        len,
        modified,
        family: "Error".into(),
        time: "–:––".into(),
        frames: -1,
        ..Default::default()
    };
    let (date, day) = stamp(&row.file, modified / 1_000_000_000);
    row.date = date;
    row.day = day;
    let path = root.join(&row.file);
    if parse(store, &path, &mut row).is_err() {
        row.info = "Unreadable recording".into()
    }
    let f = row.family.to_lowercase();
    let (mark, accent) = if f.contains("race") || f == "ttrr" || f.contains("wascar") {
        ("race", 0x97d5ff)
    } else if f.contains("kaos") || f.contains("mine") {
        ("chaos", 0xffb26f)
    } else if f == "elite" {
        ("crown", 0xffda7c)
    } else if f.contains("shopper") || f.contains("team17") {
        ("box", 0x80ebbe)
    } else if f.contains("hysteria") {
        ("flash", 0xf0a8ff)
    } else if f.contains("rope") || f == "warmer" {
        ("rope", 0xacbbff)
    } else {
        ("target", 0x9ae2da)
    };
    row.mark = mark.into();
    row.accent = accent;
    row.logo = format!(
        "{}{}",
        if mark == "chaos" { "chaos" } else { "race" },
        if row.logo.is_empty() {
            "—"
        } else {
            &row.logo
        }
    );
    row.search = [
        &row.file,
        &row.date,
        &row.day,
        &row.family,
        &row.info,
        &row.quote.0,
        &row.quote.1,
        &row.spec,
        &row.search,
    ]
    .map(String::as_str)
    .join(" ")
    .to_lowercase();
    row
}
fn parse(store: &mut Store, path: &Path, row: &mut Row) -> Result<()> {
    let mut data = ReplayLimits::NATIVE.read(path)?;
    let px = data.starts_with(b"\x05SXP");
    // The metadata decoder tolerates wrappers that the actual player rejects.
    let native = data.starts_with(b"WA") && !data.starts_with(b"WA\x137");
    if px {
        let start = data
            .len()
            .checked_sub(number(&data, 4)? as usize)
            .ok_or("short PX")?;
        let i = data[start..]
            .windows(2)
            .take(4096)
            .position(|w| w == b"WA")
            .ok_or("missing WA")?;
        data.drain(..start + i);
    } else if data.starts_with(&[3, 0, 0, 0]) && data.len() >= 16 {
        data.drain(..16);
    }
    if data.starts_with(b"WA\x137") {
        data[3] = 0
    }
    let kind = number(&data, 8)? as i32;
    if matches!(kind, -3 | -4) && data.starts_with(b"WA") {
        row.family = if kind == -3 { "Mission" } else { "Training" }.into();
        row.info = format!("{} {}", row.family, number(&data, 16)?);
        row.logo = "SOLO".into();
        row.quote.1 = row.family.clone();
        let fmt = u16::from_le_bytes([data[2], data[3]]);
        let pos = number(&data, 4)? as usize + 8;
        let end = pos + 4 + number(&data, pos)? as usize;
        let mut at = pos + 4;
        if fmt >= 10 {
            at += 4 + usize::from(fmt >= 12);
            while *data.get(at + 4).ok_or("timestamp")? != 0 {
                at += 5
            }
            let time = number(&data, at)?;
            if time > 1_000_000_000 {
                (row.date, row.day) = stamp(&row.file, time as u64)
            }
            at += 5
        }
        let stream = ow_formats::CommandStream {
            source_machine_or_replay_mode: if fmt < 18 { -3 } else { -1 },
            emulated_game_engine_version: number(&data, at)? as i32,
            replay_container_version: fmt,
        };
        let commands = ow_formats::decode_commands(data.get(end..).ok_or("settings")?, stream)?;
        row.frames = commands.iter().filter(|e| e.opcode == 2).count() as _;
        row.fires = commands.iter().filter(|e| e.opcode == 38).count() as _;
        row.time = clock(row.frames, commands.iter().any(|e| e.opcode == 0));
        return Ok(());
    }
    let mut r = ReplayLimits::NATIVE.parse(&data)?;
    // Check setup without simulating a round. A missing thumbnail alone says
    // nothing about playability. The normal player still validates the full file.
    row.supported = native
        && matches!(kind, -2 | -1 | 1..=3)
        && ow_setup::replay_request(&r, Default::default()).is_ok();
    let h = &r.header;
    let large = kind == 3
        && r.map_data.len() >= 28
        && (number(&r.map_data, 20)?.swap_bytes() > 1920
            || number(&r.map_data, 24)?.swap_bytes() > 696);
    (row.family, row.info) = detector::detect(&h.setup.scheme, kind, large);
    if px || kind == 68 {
        row.info = std::mem::replace(&mut row.family, "Project X".into())
    }
    if let Some(&(time, _)) = h.recording_timestamps_with_kind.last()
        && time > 1_000_000_000
    {
        (row.date, row.day) = stamp(&row.file, time as u64);
    }
    let players: Vec<_> = h
        .setup
        .players
        .iter()
        .map(|m| m.as_ref().map(|p| name(&p.name)).unwrap_or_default())
        .collect();
    row.frames = 0;
    let mut approx = r.command_error.is_some();
    let mut messages = vec![];
    for e in &r.replay_events {
        match e.opcode {
            0 => approx = true,
            2 => row.frames += 1,
            38 => row.fires += 1,
            15 => {
                if let (Some(a), Some(b), Some(-1)) = (e.word(0), e.word(1), e.word(2))
                    && a == b
                    && let Some(nick) = players.get(a as usize)
                    && !nick.is_empty()
                    && !nick.eq_ignore_ascii_case("HostingBuddy")
                {
                    let text = name(&e.decoded_payload[12..])
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ");
                    if !text.is_empty() && !text.starts_with(['/', '!', '*']) {
                        messages.push((row.frames as i32, a as usize, text))
                    }
                }
            }
            _ => {}
        }
    }
    if let Some((i, line)) = headline(&messages, row.frames as i32) {
        row.quote = (players[i].clone(), line.to_owned())
    }
    row.time = clock(row.frames, approx);
    row.map = store.map(&mut r, kind).unwrap_or_default();
    roster(store, &r, &players, row, kind);
    Ok(())
}
struct Person {
    nick: String,
    flag: String,
    color: usize,
}
fn roster(store: &mut Store, r: &Replay, players: &[String], row: &mut Row, kind: i32) {
    let mut sides: Vec<Vec<Person>> = vec![];
    let mut names = vec![];
    let mut extra = vec![];
    let teams = &r.header.teams;
    for t in teams.iter().flatten() {
        let color = (t.alliance_colour_index as usize) % 6;
        let team = name(&t.name);
        extra.extend([team.clone(), name(&t.voice_soundbank)]);
        extra.extend(t.roster_worm_names.iter().map(|n| name(n)));
        let nick = players
            .get(t.owner_machine_or_cpu_code as usize)
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| {
                if t.owner_machine_or_cpu_code < 0 {
                    format!("CPU · {team}")
                } else if players.iter().all(String::is_empty) {
                    "Local player".into()
                } else {
                    team
                }
            });
        if !names.contains(&nick) {
            names.push(nick.clone())
        }
        let idx = sides
            .iter()
            .position(|v| v[0].color == color)
            .unwrap_or(sides.len());
        if idx == sides.len() {
            sides.push(vec![])
        }
        if !sides[idx]
            .iter()
            .any(|p| p.nick.eq_ignore_ascii_case(&nick))
        {
            sides[idx].push(Person {
                nick,
                color,
                flag: store.flag(t).unwrap_or_default(),
            });
        }
    }
    let spec: Vec<_> = players
        .iter()
        .enumerate()
        .filter(|(i, p)| {
            !p.is_empty()
                && !p.eq_ignore_ascii_case("HostingBuddy")
                && !teams
                    .iter()
                    .flatten()
                    .any(|t| t.owner_machine_or_cpu_code as usize == *i)
        })
        .map(|(_, p)| p.as_str())
        .collect();
    if !spec.is_empty() {
        row.spec = format!(
            "Spectator{} · {}",
            if spec.len() > 1 { "s" } else { "" },
            spec.join(", ")
        )
    }
    row.player = names.first().cloned().unwrap_or_default();
    let trio = sides.len() == 3 && sides.iter().all(|s| s.len() == 1);
    let (mode, logo) = if names.len() <= 1 {
        sides.truncate(1);
        if let Some(v) = sides.first_mut() {
            v.truncate(1)
        }
        ("Solo", "SOLO")
    } else {
        match sides.len() {
            1 => ("Co-op", "CO-OP"),
            2 => (if names.len() == 2 { "1 vs 1" } else { "Teams" }, "VS"),
            3 => ("Three-way", if trio { "trio" } else { "3-WAY" }),
            _ => ("Free-for-all", "FFA"),
        }
    };
    row.logo = logo.into();
    let terrain = match kind {
        1 => "BIT",
        2 => "LEV",
        3 => "PNG",
        -1 => "CPU",
        -2 => "Preset",
        _ => "Map",
    };
    if row.quote.1.is_empty() {
        row.quote.1 = format!("{mode} · {} · {terrain}", &row.date[11..])
    }
    row.search = format!(
        "{} {} {mode} {terrain} {}",
        names.join(" "),
        extra.join(" "),
        r.header
            .recorder_version_name()
            .or(r.header.logic_version_name())
            .unwrap_or("")
    );
    let seed = usize::from_str_radix(&maps::id(&row.file)[..4], 16).unwrap();
    let mut figure = |p: &Person, i: usize, j: usize, x: f32, y: f32, k: f32, flip: bool| {
        let gear = match (row.family.as_str(), i, j) {
            ("TTRR", 0, 0) | ("Kaos", 1, 0) => "scarf",
            ("TTRR", 1, 0) | ("Kaos", 0, 0) | ("Team17", _, 0) => "cap",
            ("Elite", 0, 0) => "plain",
            ("Elite", 1, 0) => "shades",
            _ => ["scarf", "cap", "plain", "shades"][(seed + i + j) % 4],
        };
        row.worms
            .push((format!("{gear}{}", p.color), x, y, k, flip))
    };
    let mut plaque = |p: &Person, x, y, w, h, align| {
        row.labels
            .push((p.nick.clone(), p.flag.clone(), x, y, w, h, align))
    };
    if trio {
        for (i, p) in sides.iter().flatten().enumerate() {
            let x = 137. + 263. * i as f32;
            figure(p, i, 0, x, 219., 1.15, i == 2);
            plaque(p, x, 314., 245., 48., 2)
        }
    } else if sides.len() > 2 || mode == "Co-op" {
        let split = sides.iter().map(Vec::len).sum::<usize>().div_ceil(2);
        for (i, p) in sides.iter().flatten().enumerate() {
            let right = i >= split;
            let y = (i % split) as f32 * 81.;
            figure(
                p,
                i,
                0,
                if right { 734. } else { 66. },
                164. + y,
                0.85,
                right,
            );
            plaque(
                p,
                if right { 690. } else { 110. },
                144. + y,
                194.,
                47.,
                right as i32,
            )
        }
    } else {
        for (i, side) in sides.iter().enumerate() {
            let right = i == 1;
            let (x, edge, dir) = if right {
                (680., 779., -1.)
            } else {
                (120., 21., 1.)
            };
            match side.as_slice() {
                [a] => {
                    figure(a, i, 0, x, 228., 1.37, right);
                    plaque(a, edge, 314., 285., 59., i as i32)
                }
                [a, b] => {
                    figure(a, i, 1, x - 32. * dir, 161., 1.03, right);
                    figure(b, i, 0, x + 25. * dir, 216., 1.08, right);
                    plaque(a, edge, 268., 275., 51., i as i32);
                    plaque(b, edge, 323., 275., 51., i as i32)
                }
                _ => {
                    let step = 263. / side.len() as f32;
                    for (j, p) in side.iter().enumerate() {
                        let y = 112. + step * (j as f32 + 0.45);
                        figure(
                            p,
                            i,
                            j,
                            if right { 733. } else { 67. },
                            y,
                            (step / 71.).min(1.09),
                            right,
                        );
                        plaque(
                            p,
                            if right { 683. } else { 117. },
                            y - 22.,
                            195.,
                            47.,
                            i as i32,
                        )
                    }
                }
            }
        }
    }
}
fn headline(messages: &[(i32, usize, String)], frames: i32) -> Option<(usize, &str)> {
    messages
        .iter()
        .enumerate()
        .filter(|(_, (_, _, s))| {
            let len = s.chars().count();
            len >= 4
                && s.chars()
                    .filter(|c| c.is_alphabetic() || *c as u32 >= 128)
                    .take(3)
                    .count()
                    == 3
                && !s.contains("://")
                && !s.contains("www.")
                && !s.contains('@')
        })
        .max_by_key(|(i, (at, author, s))| {
            let mut speakers = 0u32;
            let replies = messages[i + 1..]
                .iter()
                .take(16)
                .take_while(|m| m.0 - at <= 20 * 50)
                .filter(|m| m.1 != *author)
                .inspect(|m| speakers |= 1 << m.1)
                .count();
            let length = s.chars().count();
            let points = length.min(55) as i32 - (length.saturating_sub(75) / 3) as i32
                + replies.min(6) as i32 * 6
                + speakers.count_ones() as i32 * 12
                + (35_i64 * i64::from(*at) / i64::from(frames.max(1))) as i32;
            (s.split_whitespace().count() > 3, s.contains('?'), points)
        })
        .map(|(_, (_, sender, text))| (*sender, text.as_str()))
}
#[cfg(test)]
mod caption_tests {
    use super::*;
    #[test]
    fn prefer_long_lines_even_over_short_questions() {
        let messages = vec![
            (0, 1, "what happened?".into()),
            (120, 2, "I hit the mine!".into()),
            (130, 3, "nice".into()),
        ];
        assert_eq!(headline(&messages, 200), Some((2, "I hit the mine!")));
        assert_eq!(headline(&messages[..1], 200), Some((1, "what happened?")));
    }
    #[test]
    fn prefer_question_when_both_are_long() {
        let messages = vec![
            (0, 1, "how did you survive?".into()),
            (150, 2, "look at the worm on the right".into()),
        ];
        assert_eq!(headline(&messages, 200), Some((1, "how did you survive?")));
    }
}
