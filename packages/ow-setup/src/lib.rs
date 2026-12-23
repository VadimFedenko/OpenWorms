//! Match setup from built-in game data and the recording's own map.
//!
//! For a local match use [active_scheme] and [landscape_request] to fill the request,
//! then pass [prepare_match]'s result directly to [RoundWorld::start].
//! For maps with external inputs, use [prepare_match_with_resources] instead.
//! Stock replay geometry, collision shapes and animation clocks are built in.
//! Stock indexed terrain is built in for old versions that hash it.
//! TerrainSync may supply its own map inputs inside the recording.
#![forbid(unsafe_code)]

use ow_formats::{Replay, ReplayMessage, terrain_sync::EmbeddedTerrain};
use ow_sim::{
    RoundSpecification, RoundWorld,
    init::{RoundInitialization, RoundSetupRequest, initialize_game_settings},
    sync::Checksum,
};
use std::sync::Arc;

pub use ow_formats::ReplayLimits;

/// Map names are single components, regardless of the host filesystem.
pub fn named_map_path(raw: &[u8]) -> Result<String, RoundSetupError> {
    let name = std::str::from_utf8(ow_types::bytes_before_nul(raw))
        .map_err(|_| RoundSetupError::InvalidMap)?;
    if matches!(name, "" | "." | "..")
        || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        || name.chars().any(char::is_control)
    {
        return Err(RoundSetupError::InvalidMap);
    }
    Ok(ow_sim::landgen::named_landscape_path(name, "Data").replace('\\', "/"))
}

mod embedded_timings;
pub mod land;
mod legacy_foreground;
mod replay;
mod stock_game_resources;
mod stock_replay;
mod stock_terrain_geometry;
pub use stock_game_resources::stock_game_resources;
pub use stock_replay::{
    IndexedForeground, indexed_stock_artwork, load_replay, load_replay_with_map_source,
    prepare_match, prepare_match_with_resources, prepare_replay, prepare_replay_with_indices,
    preview_landscape,
};
mod terrain_theme;
pub use replay::{active_scheme, landscape_request, replay_request};

#[derive(Debug)]
pub enum RoundSetupError {
    InvalidResource(String),
    InvalidMap,
    StockIndicesRequired,
    IndexedTerrainRequired { directory: String, logic: i32 },
    NamedLandscapeRequired(String),
    InvalidScheme,
    UnsupportedMap,
    CpuControlledTeam,
    Format(ow_formats::FormatError),
    Land(ow_sim::landgen::BuildError),
    Start(ow_sim::init::StartError),
    Faulted(ow_sim::Faulted),
}
impl From<ow_formats::FormatError> for RoundSetupError {
    fn from(e: ow_formats::FormatError) -> Self {
        Self::Format(e)
    }
}
impl From<ow_sim::landgen::BuildError> for RoundSetupError {
    fn from(e: ow_sim::landgen::BuildError) -> Self {
        Self::Land(e)
    }
}
impl From<ow_sim::init::StartError> for RoundSetupError {
    fn from(e: ow_sim::init::StartError) -> Self {
        Self::Start(e)
    }
}

impl std::fmt::Display for RoundSetupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidResource(name) => write!(f, "Missing or invalid game resource {name}"),
            Self::InvalidMap => f.write_str("Invalid map descriptor"),
            Self::StockIndicesRequired => f.write_str("Stock terrain index data is required"),
            Self::IndexedTerrainRequired { directory, logic } => write!(
                f,
                "Logic {logic} replay requires indexed terrain for {directory}, which is not built in or embedded."
            ),
            Self::NamedLandscapeRequired(name) => write!(
                f,
                "Map {name:?} is referenced by name; its IMG data is required"
            ),
            Self::InvalidScheme => f.write_str("Invalid game scheme"),
            Self::UnsupportedMap => f.write_str("Unsupported map type"),
            Self::CpuControlledTeam => f.write_str("Computer-controlled team in replay"),
            Self::Format(e) => write!(f, "Failed to decode game data ({e:?})"),
            Self::Land(e) => write!(f, "Failed to build terrain ({e:?})"),
            Self::Start(e) => write!(f, "Failed to initialize the match ({e:?})"),
            Self::Faulted(_) => f.write_str("The world is faulted"),
        }
    }
}
impl std::error::Error for RoundSetupError {}

/// The replay remains intact for the command reader. Recorded checksums never
/// supply inputs to the world constructor.
pub struct LoadedReplay {
    pub replay: Replay,
    pub world: RoundWorld,
    pub frame_zero_checksum: Checksum,
    pub(crate) map_resources: RoundMapResources,
}

/// Opening record rules shared by profile selection and playback verification.
#[derive(Clone, Copy)]
pub struct ReplayOpening {
    pub required: bool,
    participant_count: usize,
    checked_sizes: bool,
}

impl ReplayOpening {
    pub fn new(world: &RoundWorld) -> Self {
        let state = world.state();
        let session = state.round_initialization.session;
        let version = session.replay_container_version;
        Self {
            required: version >= 9 && (version < 13 || session.network_recording_mode == 0),
            participant_count: state.round_initialization.teams.participants.len(),
            checked_sizes: state.participants.validate_message_lengths,
        }
    }

    pub fn allowed_before_start(&self, c: &ReplayMessage) -> bool {
        match c.engine_message_code {
            9 | 10 => true,
            15 => !self.checked_sizes || self.participant_count <= 1,
            112 if self.checked_sizes => {
                self.participant_count > 1 && c.decoded_payload.get(8) == Some(&1)
            }
            6 if !self.checked_sizes => true,
            13 if !self.checked_sizes => matches!(c.word(1), Some(1 | -1 | 2 | 5)),
            _ => false,
        }
    }
}

/// Resource locations and indexed colors from the map produced by setup.
/// The live pixel indices are available from the match's presentation scene.
#[derive(Clone, Debug, Default)]
pub struct LandscapeArtwork {
    pub foreground_palette_offset: u8,
    pub palette: Vec<[u8; 3]>,
    pub terrain_theme_directory: String,
    pub water_graphics_directory: String,
    pub themed: bool,
    /// Resources owned by this recording, shared with the graphics pack.
    pub embedded: Option<Arc<EmbeddedTerrain>>,
}

/// Additional data for the selected map, not an instruction to read a file.
#[derive(Clone, Debug, Default)]
pub enum RoundMapResources {
    /// The descriptor and built-in resources contain everything needed.
    #[default]
    Stock,
    /// The image already resolved for a descriptor that refers to a map by name.
    NamedImage(Arc<[u8]>),
    /// The theme already resolved from a TerrainSync recording.
    TerrainSync(Arc<EmbeddedTerrain>),
}

struct PreparedMatch {
    spec: RoundSpecification,
    themed: bool,
    foreground_palette_offset: u8,
}

fn initialize_map_header(
    request: &RoundSetupRequest,
    map_descriptor_bytes: &[u8],
) -> Result<RoundInitialization, RoundSetupError> {
    let mut pre = initialize_game_settings(request)?;
    let selection = landscape_request(map_descriptor_bytes)?;
    if pre.map.kind == 0 {
        pre.map = selection
    } else if pre.map.kind != selection.kind
        || (pre.map.kind == -2 && pre.map.name != selection.name)
    {
        return Err(RoundSetupError::InvalidMap);
    }
    Ok(pre)
}
