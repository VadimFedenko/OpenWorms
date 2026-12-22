// SPDX-License-Identifier: 0BSD
//! Match resources in gameplay priority order. IDs are independent of load order.
use SpriteBank::{Bungee, Graphics, Water};

pub const BUNGEE_SPRITE_ID: usize = 146;
pub const BUNGEE_TIMING_COMPATIBILITY_LOGIC: i32 = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SpriteBank {
    Graphics,
    Water,
    Bungee,
}

#[derive(Clone, Copy)]
pub struct SpriteRegistryEntry {
    pub id: usize,
    pub bank: SpriteBank,
    pub limit: u16,
    pub round: bool,
    names: &'static str,
}

impl SpriteRegistryEntry {
    /// Ordered alternatives in DIR lookup syntax.
    pub const fn file_names(self) -> &'static str {
        self.names
    }
    pub const fn frame_limit(self, logic: i32) -> u16 {
        match self.bank {
            Bungee if logic >= BUNGEE_TIMING_COMPATIBILITY_LOGIC => 16,
            _ => self.limit,
        }
    }
}

const fn sprite(id: usize, names: &'static str, bank: SpriteBank) -> SpriteRegistryEntry {
    SpriteRegistryEntry {
        id,
        names,
        bank,
        limit: 0,
        round: false,
    }
}
mod combat;
mod damage;
mod environment;
mod equipment;
mod expressions;
mod interface;
mod movement;
mod objects;
mod particles;
mod projectiles;
mod stances;
mod traversal;

static GROUPS: &[&[SpriteRegistryEntry]] = &[
    stances::ENTRIES,
    movement::ENTRIES,
    traversal::ENTRIES,
    combat::ENTRIES,
    equipment::ENTRIES,
    projectiles::ENTRIES,
    objects::ENTRIES,
    damage::ENTRIES,
    interface::ENTRIES,
    environment::ENTRIES,
    expressions::ENTRIES,
    particles::ENTRIES,
];

pub fn sprites() -> impl Iterator<Item = &'static SpriteRegistryEntry> {
    GROUPS.iter().flat_map(|group| group.iter())
}

/// Look up a registered sprite by its gameplay ID.
pub fn sprite_entry(id: usize) -> Option<&'static SpriteRegistryEntry> {
    ENTRIES_BY_ID.get(id).copied().flatten()
}

static ENTRIES_BY_ID: [Option<&SpriteRegistryEntry>; 1024] = {
    let mut entries: [Option<&SpriteRegistryEntry>; 1024] = [None; 1024];
    let mut i = 0;
    while i < GROUPS.len() {
        let mut j = 0;
        while j < GROUPS[i].len() {
            let entry = &GROUPS[i][j];
            assert!(entries[entry.id].is_none(), "duplicate sprite ID");
            entries[entry.id] = Some(entry);
            j += 1;
        }
        i += 1;
    }
    entries
};
