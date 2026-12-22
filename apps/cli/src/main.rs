// SPDX-License-Identifier: 0BSD
#![forbid(unsafe_code)]
use ow_playback::{PlaybackEnd, PlaybackSession, ReplayAdvanceResult};
use std::{env, error::Error, fs, io::Write};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1).peekable();
    let limits = if args.next_if(|arg| arg == "--large").is_some() {
        ow_setup::ReplayLimits::LARGE
    } else {
        ow_setup::ReplayLimits::NATIVE
    };
    let path = args
        .next()
        .ok_or("Usage: openworms-cli [--large] REPLAY [POSITION MAP.png]")?;
    let export = match (args.next(), args.next(), args.next()) {
        (None, None, None) => None,
        (Some(at), Some(file), None) => Some((
            at.to_str().ok_or("Invalid position")?.parse::<usize>()?,
            file,
        )),
        _ => return Err("Expected POSITION and MAP.png".into()),
    };
    let replay = limits
        .parse(&limits.read(path)?)
        .map_err(|error| limits.describe_error(&error))?;
    let (game, _) = ow_setup::prepare_replay(replay, Default::default(), |_| Ok(None))?;
    let end = PlaybackEnd::StopAtStreamEnd;
    let mut player = PlaybackSession::new(game, end);
    while export
        .as_ref()
        .is_none_or(|(at, _)| player.location().position.0 < *at)
    {
        if player
            .advance_replay_frame(&mut ())
            .map_err(|error| format!("{error} at {:?}", player.location()))?
            == ReplayAdvanceResult::PlaybackEnded
        {
            break;
        }
    }
    let position = player.location().position.0;
    if let Some((at, file)) = export {
        if at != position {
            return Err(format!("Recording ends at {position}").into());
        }
        let landscape = &player.world().state().landscape;
        let map = ow_formats::mapshot::Mapshot::encode(
            usize::from(landscape.collision_mask.width()),
            usize::from(landscape.collision_mask.height()),
            |x, y| landscape.solid(x, y),
        )?;
        fs::File::create_new(file)?.write_all(&map)?;
    }
    println!(
        "position={position} frame={} sync={} opening={:?}",
        player.world().frame().0,
        player.stats().sync_matched,
        player.checks().status()
    );
    Ok(())
}
