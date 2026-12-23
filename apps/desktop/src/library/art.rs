// SPDX-License-Identifier: 0BSD
//! Each worker owns its DIB and GDI objects. Cross the channel only with finished pixels.
use super::*;
use crate::platform::surface::Toolbar;
use cache::{Image, Row, Source};
use windows_sys::{
    Win32::Foundation::{RECT, SIZE},
    core::w,
};
pub(super) fn text(
    dc: HDC,
    [x, y, w, h]: [i32; 4],
    s: &str,
    size: i32,
    color: u32,
    bold: bool,
    center: bool,
) -> i32 {
    if s.is_empty() || w <= 0 {
        return 0;
    }
    let mut chars: Vec<_> = s.encode_utf16().collect();
    let mut area = RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    };
    let mut measured = SIZE::default();
    // SAFETY: restore the DC's previous font before deleting our owned font.
    unsafe {
        let font = CreateFontW(
            -size,
            0,
            0,
            0,
            if bold { 700 } else { 400 },
            0,
            0,
            0,
            DEFAULT_CHARSET.into(),
            0,
            0,
            CLEARTYPE_QUALITY.into(),
            0,
            w!("Segoe UI"),
        );
        let old = SelectObject(dc, font);
        SetTextColor(dc, color.swap_bytes() >> 8);
        GetTextExtentPoint32W(dc, chars.as_ptr(), chars.len() as i32, &mut measured);
        if w > 1 {
            DrawTextW(
                dc,
                chars.as_mut_ptr(),
                chars.len() as i32,
                &mut area,
                DT_NOPREFIX
                    | DT_SINGLELINE
                    | DT_END_ELLIPSIS
                    | DT_VCENTER
                    | if center { DT_CENTER } else { 0 },
            );
        }
        SelectObject(dc, old);
        DeleteObject(font);
    }
    measured.cx
}
fn mix(a: u32, b: u32, t: u32) -> u32 {
    let ch = |mask| (((a & mask) * (256 - t) + (b & mask) * t) >> 8) & mask;
    ch(0xff00ff) | ch(0xff00)
}
struct Scene<'a> {
    pixels: &'a mut [u32],
    width: i32,
    height: i32,
}
impl Scene<'_> {
    fn image(&mut self, img: Option<&Image>, [x, y, w, h]: [i32; 4], flip: bool, bright: bool) {
        let Some(img) = img else { return };
        if w <= 0 || h <= 0 {
            return;
        }
        let axis = |v: i32, extent: usize, out: i32| {
            let f = (((2 * v + 1) as usize * extent * 128 / out as usize).saturating_sub(128))
                .min((extent - 1) * 256);
            (f >> 8, ((f >> 8) + 1).min(extent - 1), (f & 255) as u32)
        };
        let xs: Vec<_> = (x.max(0)..(x + w).min(self.width))
            .map(|i| {
                let v = if flip { w - 1 - (i - x) } else { i - x };
                axis(v, img.width, w)
            })
            .collect();
        for j in y.max(0)..(y + h).min(self.height) {
            let (v, bottom, ty) = axis(j - y, img.height, h);
            for (i, &(u, right, tx)) in xs.iter().enumerate() {
                let dst = &mut self.pixels[(j * self.width + x.max(0)) as usize + i];
                // Composite before filtering so transparent texels cannot introduce black fringes.
                let sample = |col: usize, row: usize| {
                    let index: usize = (row * img.width + col) * 4;
                    let p = &img.data[index..index + 4];
                    if p[3] == 0 {
                        return *dst;
                    }
                    let c = |x: u8| {
                        if bright {
                            (x as u32 * 15 / 10).min(255)
                        } else {
                            x as u32
                        }
                    };
                    let rgb = c(p[0]) << 16 | c(p[1]) << 8 | c(p[2]);
                    mix(*dst, rgb, p[3] as u32 + 1)
                };
                *dst = mix(
                    mix(sample(u, v), sample(right, v), tx),
                    mix(sample(u, bottom), sample(right, bottom), tx),
                    ty,
                );
            }
        }
    }
}
pub(super) fn cover(r: &Row, Key(_, w, zoom): Key, source: &mut Source) -> Vec<u32> {
    let h = w * 9 / 16;
    let Some(buf) = Toolbar::new(w, h) else {
        return vec![];
    };
    let dc = buf.dc;
    let s = |v: f32| (v * w as f32 / 800.).round() as i32;
    let tint = match r.mark.as_str() {
        "race" => 0x1465a5,
        "chaos" => 0xbe5217,
        "crown" => 0x7238ad,
        "flash" => 0xa5286c,
        "box" => 0x15745d,
        "rope" => 0x304caa,
        _ => 0x24998e,
    };
    let len = (w * h) as usize;
    // SAFETY: Toolbar owns a top-down 32-bit bitmap of this size. No GDI calls
    // while the pixels are mutably borrowed. Flush before reading back the text.
    let mut scene = Scene {
        width: w,
        height: h,
        pixels: unsafe { std::slice::from_raw_parts_mut(buf.bits, len) },
    };
    for (j, row) in scene.pixels.chunks_exact_mut(w as usize).enumerate() {
        let y = 2. * j as f32 / h as f32 - 1.;
        for (i, p) in row.iter_mut().enumerate() {
            let x = 2. * i as f32 / w as f32 - 1.;
            *p = mix(
                0x060913,
                tint,
                (115. * (1. - (x * x + y * y) * 0.57)).max(0.) as u32,
            )
        }
    }
    if let Some(map) = source.read(&r.map) {
        let scale = (w as f32 / map.width as f32).min(h as f32 * 0.68 / map.height as f32)
            * (1. + zoom as f32 * 0.011);
        let (mw, mh) = (
            (scale * map.width as f32) as i32,
            (scale * map.height as f32) as i32,
        );
        scene.image(
            Some(&map),
            [(w - mw) / 2, (h - mh) / 2, mw, mh],
            false,
            r.mark == "race",
        )
    }
    for (j, row) in scene.pixels.chunks_exact_mut(w as usize).enumerate() {
        let y = j as f32 / h as f32;
        let shade = if y < 0.36 {
            0.42 * (1. - ((y - 0.18) / 0.18).abs())
        } else {
            ((y - 0.54) * 3.2).clamp(0., 0.93)
        };
        for p in row {
            *p = mix(*p, 0x020407, (shade * 256.) as u32)
        }
    }
    for (name, x, y, k, flip) in &r.worms {
        let side = s(112. * k.clamp(0., 2.));
        scene.image(
            source.icon(name),
            [
                s(x.clamp(0., 800.)) - side / 2,
                s(y.clamp(0., 450.)) - side / 2,
                side,
                side,
            ],
            *flip,
            false,
        )
    }
    scene.image(
        source.icon(&r.logo),
        [s(200.), s(110.), s(400.), s(200.)],
        false,
        false,
    );
    let fs = s(42.);
    let title = text(dc, [0, 0, 1, 1], &r.family, fs, r.accent, true, true).min(s(564.));
    scene.image(
        source.icon(&r.mark),
        [(w - title - s(58.)) / 2, s(19.), s(45.), s(45.)],
        false,
        false,
    );
    let mut plaques = Vec::new();
    for (name, flag, x, y, max, h, align) in &r.labels {
        let (x, y, max, h) = (
            s(x.clamp(0., 800.)),
            s(y.clamp(0., 450.)),
            s(max.clamp(80., 315.)),
            s(h.clamp(30., 65.)),
        );
        let mut font = (h * 65 / 100).max(10);
        let measured = text(dc, [0, 0, 1, 1], name, font, 0, true, false);
        let padding = h * 13 / 10;
        let width = (padding + measured).min(max);
        if width < measured + padding {
            font = (font * (width - padding) / measured.max(1)).max(10)
        }
        let x = x - match align {
            1 => width,
            2 => width / 2,
            _ => 0,
        };
        for j in 0..h {
            for i in 0..width {
                let dx = i.min(width - i - 1);
                let dy = j.min(h - j - 1);
                let radius = s(10.);
                let d = (radius - dx).max(0).pow(2) + (radius - dy).max(0).pow(2);
                if d > radius * radius || x + i >= w || y + j >= scene.height {
                    continue;
                }
                let p = &mut scene.pixels[((y + j) * w + x + i) as usize];
                *p = if dx == 0 || dy == 0 || d > (radius - 1).pow(2) {
                    mix(*p, 0x8692ac, 98)
                } else {
                    mix(*p, 0x080c16, 208)
                }
            }
        }
        scene.image(
            source.icon(flag),
            [x + h / 6, y + h / 5, h * 7 / 10, h * 6 / 10],
            false,
            false,
        );
        plaques.push((name, [x + h, y, width - h, h], font));
    }
    let radius = s(22.);
    for y in 0..radius {
        for x in 0..radius {
            if (radius - x).pow(2) + (radius - y).pow(2) > radius.pow(2) {
                for i in [x, w - x - 1] {
                    for j in [y, h - y - 1] {
                        scene.pixels[(j * w + i) as usize] = BG
                    }
                }
            }
        }
    }
    let center = |x, y, width, height, txt: &str, font, color, bold| {
        text(
            dc,
            [x, y + 1, width, height],
            txt,
            font,
            0x000000,
            bold,
            true,
        );
        text(dc, [x, y, width, height], txt, font, color, bold, true);
    };
    center(
        (w - title + s(58.)) / 2,
        s(14.),
        title + 2,
        s(54.),
        &r.family,
        fs,
        r.accent,
        true,
    );
    center(
        s(70.),
        s(67.),
        s(660.),
        s(39.),
        if r.info == "Built-in {{02}}" {
            "Built-in · 02"
        } else {
            &r.info
        },
        s(27.),
        0xe3e5ea,
        false,
    );
    rounded(dc, s(299.), s(276.), s(202.), s(43.), 5, 0x0d1320);
    center(
        s(299.),
        s(276.),
        s(202.),
        s(43.),
        &r.day,
        s(27.),
        WHITE,
        false,
    );
    center(
        if r.playable() { s(145.) } else { s(238.) },
        s(398.),
        if r.playable() { s(510.) } else { s(410.) },
        s(40.),
        &r.spec,
        s(24.),
        0xd3d9e3,
        false,
    );
    let tw = text(dc, [0, 0, 1, 1], &r.time, s(30.), WHITE, true, false) + s(18.);
    rounded(dc, w - tw - s(13.), h - s(51.), tw, s(42.), 4, 0x05070c);
    center(
        w - tw - s(13.),
        h - s(51.),
        tw,
        s(42.),
        &r.time,
        s(30.),
        WHITE,
        true,
    );
    for (name, area, font) in plaques {
        text(dc, area, name, font, WHITE, true, false);
    }
    unsafe {
        GdiFlush();
        std::slice::from_raw_parts(buf.bits, len).to_vec()
    }
}
