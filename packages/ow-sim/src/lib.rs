//! The deterministic Worms Armageddon match simulation.
//!
//! Start a round with [RoundWorld::start] and a prepared [RoundSpecification].
//! Advance it with [RoundWorld::step], supplying the ordered actions and logical
//! timing for that call. The simulation owns the task tree, terrain and random
//! streams; it does not read replay files, devices or the wall clock.
//!
//! Use [RoundWorld::state] for read-only inspection. The state streams in
//! [sync] are used for checksum verification and in-memory restoration.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic, clippy::float_cmp, clippy::as_conversions)]

extern crate alloc;

mod audio;
pub use audio::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelBounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}
mod messages;
pub use messages::GameMessageCode;

mod sprite_wire;
mod stage;
pub use stage::*;
pub mod physics;
mod round_manager;
mod step;
mod team;
pub use step::{RoundConclusion, RoundConclusionQuery, RoundEndPhase, RoundTransition};
pub use team::WeaponBehaviourFlags;
pub mod environment_forces;
pub mod init;
pub mod landgen;
pub mod objects;
pub mod round_game_resources;
pub mod state;
pub mod sync;
pub mod tasks;
pub mod weapons;
pub mod worms;
pub use state::{
    Faulted, ReloadError, RoundSimulationState, RoundSnapshot, RoundSpecification, RoundWorld,
};
