// SPDX-License-Identifier: 0BSD
//! Animation clocks supplied by a recording-local TerrainSync theme.

use crate::RoundSetupError;
use ow_formats::{
    dir::WaDirArchive,
    spr::decode_sprite_record,
    sprite_registry::{SpriteBank, sprites},
};
use ow_sim::round_game_resources::{MAX_SPRITE_ID_SLOTS, SpriteTiming};

pub(crate) const DEBRIS_SPRITE_ID: usize = 622;

pub(crate) fn use_embedded_debris_timing(
    level: &[u8],
    timings: &mut [Option<SpriteTiming>; MAX_SPRITE_ID_SLOTS],
) -> Result<(), RoundSetupError> {
    let archive = WaDirArchive::parse(level)?;
    register(&archive, DEBRIS_SPRITE_ID, "debris.spr", 0, timings)
}

pub(crate) fn use_embedded_water_timings(
    water: &[u8],
    logic: i32,
    timings: &mut [Option<SpriteTiming>; MAX_SPRITE_ID_SLOTS],
) -> Result<(), RoundSetupError> {
    let archive = WaDirArchive::parse(water)?;
    for entry in sprites().filter(|entry| matches!(entry.bank, SpriteBank::Water)) {
        timings[entry.id] = None;
        register(
            &archive,
            entry.id,
            entry.file_names(),
            entry.frame_limit(logic),
            timings,
        )?;
    }
    Ok(())
}

fn register(
    archive: &WaDirArchive<'_>,
    id: usize,
    name: &str,
    animation_frame_limit: u16,
    sprite_timings: &mut [Option<SpriteTiming>; MAX_SPRITE_ID_SLOTS],
) -> Result<(), RoundSetupError> {
    let Ok(entry) = archive.find(name) else {
        return Ok(());
    };
    let animation = decode_sprite_record(archive.record(entry)?, |_| 1)
        .map_err(|error| {
            RoundSetupError::InvalidResource(format!("{name} (sprite {id}): {error}"))
        })?
        .animation
        .with_frame_limit(animation_frame_limit);
    let frames = i32::from(animation.frame_count());
    sprite_timings[id] = Some(SpriteTiming {
        playback_rate_fixed: i32::from_ne_bytes(animation.rate.to_ne_bytes()),
        wraps: animation.playback & 1 != 0,
        divisor: if animation.playback & 2 != 0 {
            2 * frames - 1
        } else {
            frames
        },
    });
    Ok(())
}
