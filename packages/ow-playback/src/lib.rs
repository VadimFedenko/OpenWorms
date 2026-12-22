//! Replay feed, command provenance, and verification.
//!
//! Run a recording to its last command. Verification happens before a
//! submitted batch can mutate the world.
#![forbid(unsafe_code)]

/// Approximate until the feed drains: implicit frames and returned input can
/// move the endpoint. A final unterminated batch can still take one step.
pub fn estimated_positions(replay: &ow_formats::Replay) -> usize {
    let events = &replay.replay_events;
    let boundary = |c: &ow_formats::ReplayMessage| matches!(c.engine_message_code, 2 | 108);
    events.iter().filter(|c| boundary(c)).count()
        + usize::from(events.last().is_some_and(|c| !boundary(c)))
}

mod action;
mod feed;
mod player;
pub mod replay;

pub use feed::{CommandOrigin, CommandQueue, FeedError, QueuedCommand, ReplayFeed, ReplayStep};
pub use player::{
    ForeignPlaybackPoint, PlaybackEnd, PlaybackError, PlaybackLocation, PlaybackPoint,
    PlaybackPosition, PlaybackSession, Player, RecordIndex, ReplayAdvanceResult, ReplayPlayer,
    StreamOffset,
};
pub use replay::{
    CheckStats, ChecksumVerifier, DivergenceKind, FrameZeroChecksum, ReplayDivergence,
};
