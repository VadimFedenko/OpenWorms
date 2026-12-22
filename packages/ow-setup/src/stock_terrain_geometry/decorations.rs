// SPDX-License-Identifier: 0BSD
//! Stock terrain-object simulation footprints in native placement order.
//!
//! Every object participates in placement, reserves its cells and stamps
//! collision, but does not stamp the visibility mask. Do not lose that
//! distinction: the terrain may be solid even where visibility has no stamp.
//!
//! Data provenance: RopeReplay's measured stock alpha occupancy and placement
//! parameters. No RGB, palette, texture, original sprite names or archive
//! entries are stored. The neutral colour is defined by OpenWorms.

use super::TerrainFootprint;
use crate::terrain_theme::TerrainObjectAsset;
use ow_sim::landgen::{Anchor, Picture};

const NEUTRAL: [u8; 3] = [159, 158, 148];

// Record layout: little-endian u16 width and height, u8 weight and anchor,
// u16 run count, then pairs of unsigned LEB128 (empty pixels, solid pixels).
// Runs are in row-major logical coordinates; trailing empty pixels are implicit.
// This table is trusted compile-time data, not a file or replay-supplied format.
const OCCUPANCIES: &[u8] = include_bytes!("decoration_occupancy.bin");

pub(super) fn stock_decorations(theme_name: &str) -> Option<Vec<TerrainObjectAsset>> {
    let (offset, count) = theme_slice(theme_name)?;
    let mut bytes = OCCUPANCIES[offset..].iter().copied();
    Some((0..count).map(|_| object(&mut bytes)).collect())
}

fn object(bytes: &mut impl Iterator<Item = u8>) -> TerrainObjectAsset {
    let (width, height) = (word(bytes), word(bytes));
    let weight = i32::from(byte(bytes));
    let anchor = match byte(bytes) {
        0 => Anchor::Left,
        1 => Anchor::Right,
        2 => Anchor::Up,
        3 => Anchor::Down,
        _ => unreachable!("invalid stock decoration anchor"),
    };
    let mut picture = Picture::new(width, height);
    let mut position = 0;
    for _ in 0..word(bytes) {
        position += number(bytes);
        let mut length = number(bytes);
        let width = usize::from(width);
        while length != 0 {
            let column = position % width;
            let row = position / width;
            let fill = length.min(width - column);
            let start = row * picture.stride + column;
            picture.pixels[start..start + fill].fill(1);
            position += fill;
            length -= fill;
        }
    }
    TerrainObjectAsset {
        image: TerrainFootprint::new(picture, NEUTRAL),
        anchor,
        weight,
        behind: true,
        reserve: true,
        stamp_collision: true,
        stamp_display: false,
    }
}

fn byte(bytes: &mut impl Iterator<Item = u8>) -> u8 {
    bytes.next().expect("truncated stock decoration table")
}

fn word(bytes: &mut impl Iterator<Item = u8>) -> u16 {
    u16::from_le_bytes([byte(bytes), byte(bytes)])
}

fn number(bytes: &mut impl Iterator<Item = u8>) -> usize {
    let mut value = 0;
    for shift in (0..usize::BITS).step_by(7) {
        let next = byte(bytes);
        value |= usize::from(next & 0x7f) << shift;
        if next & 0x80 == 0 {
            return value;
        }
    }
    unreachable!("invalid stock decoration run length")
}

fn theme_slice(theme_name: &str) -> Option<(usize, usize)> {
    Some(match theme_name {
        "-Beach" => (0, 9),
        "-Desert" => (2336, 14),
        "-Farm" => (6366, 10),
        "-Forest" => (9607, 8),
        "-Hell" => (11991, 6),
        "Art" => (15785, 21),
        "Cheese" => (26524, 22),
        "Construction" => (34551, 21),
        "Desert" => (43102, 16),
        "Dungeon" => (56342, 25),
        "Easter" => (65445, 19),
        "Forest" => (73391, 16),
        "Fruit" => (76185, 20),
        "Gulf" => (83499, 17),
        "Hell" => (89663, 24),
        "Hospital" => (97949, 15),
        "Jungle" => (106617, 20),
        "Manhattan" => (119087, 13),
        "Medieval" => (124617, 19),
        "Music" => (131472, 16),
        "Pirate" => (142347, 16),
        "Snow" => (151141, 14),
        "Space" => (156788, 13),
        "Sports" => (165023, 15),
        "Tentacle" => (173520, 13),
        "Time" => (179526, 15),
        "Tools" => (186254, 16),
        "Tribal" => (194860, 12),
        "Urban" => (207246, 12),
        _ => return None,
    })
}
