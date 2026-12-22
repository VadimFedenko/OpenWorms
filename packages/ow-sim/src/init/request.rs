use alloc::vec::Vec;
use ow_types::{EmulatedEngineVersion, WeaponCode};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartError {
    UnsupportedLogic(i32),
    InvalidRoster,
    MissingAlliedTeams,
    CyclicVersionRecord,
    InvalidStrength,
    InvalidLand,
    InvalidGameData,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SessionRules {
    pub logic: EmulatedEngineVersion,
    pub replay_container_version: u16,
    pub replay_header_version: u16,
    pub build: i32,
    pub online_replay: bool,
    pub network_recording_mode: u8,
    pub playback: bool,
    pub network: bool,
    pub suppress_online_settle_auto_finish: bool,
}

/// Historical RubberWorm compatibility. Modern built-in rules do not depend on this policy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LegacyRubberWormPolicy {
    Off,
    #[default]
    FromReplay,
    AtTimestamp(u64),
}

#[derive(Clone, Debug)]
pub struct HostConfigurationFlags {
    pub legacy_rubberworm: LegacyRubberWormPolicy,
    pub legacy_build_165_compatibility: bool,
    pub wormnet: bool,
}
impl Default for HostConfigurationFlags {
    fn default() -> Self {
        Self {
            legacy_rubberworm: LegacyRubberWormPolicy::FromReplay,
            legacy_build_165_compatibility: false,
            wormnet: false,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct PlayerSetupEntry {
    pub name: Vec<u8>,
    pub info: Vec<u8>,
    pub voice_pack_country: u32,
    pub wormnet_health_bar_flame_style: i8,
}

#[derive(Clone, Debug, Default)]
pub struct TeamSetupEntry {
    pub owner_machine_or_cpu_code: i8,
    pub alliance_colour_index: i8,
    pub wins: u8,
    pub name: Vec<u8>,
    pub worms: [Vec<u8>; 8],
    pub number_of_worms: u8,
    pub handicap: i8,
    pub non_playing_team_flag: u8,
    pub special_team_weapon: i8,
    pub gravestone_selection_raw: i32,
    pub speech_from_data: bool,
    pub voice_soundbank: Vec<u8>,
    pub fanfare: Vec<u8>,
    pub replay_fanfare_flag_raw: Option<u8>,
    pub save_index: i32,
    pub team_flag_palette: Vec<u8>,
    pub gravestone_palette: Vec<u8>,
    pub team_flag_pixels: Vec<u8>,
    pub gravestone_pixels: Vec<u8>,
}

#[derive(Clone, Debug, Default)]
pub struct AllianceSetupEntry {
    pub previous_round_count_or_legacy_selector: u16,
    pub starting_alliance_index: i8,
    pub worm_selection_mode: Option<u8>,
    pub rows: Vec<(i8, Option<[i16; 71]>)>,
}

#[derive(Clone, Debug, Default)]
pub struct LandscapeSetupRequest {
    pub kind: i32,
    pub seed: u32,
    pub name: Vec<u8>,
}

/// Additional inventory rules of a recorded built-in scheme.
#[derive(Clone, Copy, Debug)]
pub struct PresetWeaponStock {
    pub weapon: WeaponCode,
    /// Ten means the preset's infinite-stock value.
    pub ammo_bonus_or_preset_unlimited: i8,
    /// Zero leaves the recorded scheme's delay unchanged.
    pub delay_override: i8,
}

impl PresetWeaponStock {
    pub const fn new(weapon: i32, ammo_bonus_or_preset_unlimited: i8, delay_override: i8) -> Self {
        Self {
            weapon: WeaponCode(weapon),
            ammo_bonus_or_preset_unlimited,
            delay_override,
        }
    }
}

#[derive(Clone, Debug)]
pub struct RoundSetupRequest {
    pub session: SessionRules,
    pub host: HostConfigurationFlags,
    pub replay_timestamp_history: Vec<(u32, u8)>,
    pub scheme: [u8; 402],
    pub preset_weapon_stock: &'static [PresetWeaponStock],
    pub default_blood_level: u8,
    pub default_rope_knocking_setting: u8,
    pub recorded_game_id: Vec<u8>,
    pub local_machine_slot: u8,
    pub players: [Option<PlayerSetupEntry>; 13],
    pub teams: [Option<TeamSetupEntry>; 6],
    pub alliances: AllianceSetupEntry,
    pub setup_random_seed: u32,
    pub map: LandscapeSetupRequest,
}

impl RoundSetupRequest {
    pub fn new(session: SessionRules, scheme: [u8; 402], setup_random_seed: u32) -> Self {
        Self {
            session,
            scheme,
            setup_random_seed,
            host: HostConfigurationFlags::default(),
            replay_timestamp_history: Vec::new(),
            preset_weapon_stock: &[],
            default_blood_level: 0,
            default_rope_knocking_setting: 0,
            recorded_game_id: Vec::new(),
            local_machine_slot: 0,
            players: Default::default(),
            teams: Default::default(),
            alliances: Default::default(),
            map: Default::default(),
        }
    }
}
