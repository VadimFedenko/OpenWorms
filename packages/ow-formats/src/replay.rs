// SPDX-License-Identifier: 0BSD
//! WAgame header, map and settings chunks, as described in the
//! [replay file reference](https://worms2d.info/index.php?oldid=26603#File_format).
use crate::commands::{CommandContext, CommandSource, command_prefix};
use crate::{Reader, ReplayMessage, Result, Scheme, decode_scheme_settings};

mod versions;

#[derive(Clone, Debug)]
pub struct Replay {
    pub replay_container_version: u16,
    pub header: Header,
    pub map_data: Vec<u8>,
    pub replay_events: Vec<ReplayMessage>,
    pub replay_message_offset: usize,
    /// First unreadable command after the decoded prefix, with a file-relative error.
    pub command_error: Option<(u8, crate::FormatError)>,
}

#[derive(Clone, Debug)]
pub struct Header {
    pub replay_header_version: u16,
    pub emulated_game_engine_version: i32,
    pub online_replay: bool,
    pub network_recording_mode: u8,
    pub recording_timestamps_with_kind: Vec<(u32, u8)>,
    pub teams: Vec<Option<RosterSlot>>,
    pub setup: ReplayRoundSettings,
    pub build: Option<u32>,
    /// Stamp stored by the recorder, not a decoded date or PE timestamp.
    pub executable_timestamp: Option<u32>,
    /// Remaining header bytes, not replay commands or data after the end of playback.
    pub trailing: Vec<u8>,
}

impl Header {
    /// Identify the recorder only from a known build and executable stamp.
    pub fn recorder_version_name(&self) -> Option<&'static str> {
        versions::recorder_version(self.build, self.executable_timestamp)
    }

    /// The version name or range associated with the recorded game logic.
    pub fn logic_version_name(&self) -> Option<&'static str> {
        versions::release_label_for_logic(self.emulated_game_engine_version)
    }

    pub fn requires_implicit_replay_frames(&self, replay_container_version: u16) -> bool {
        self.online_replay && !(self.network_recording_mode != 0 && replay_container_version >= 13)
    }
}

#[derive(Clone, Debug)]
pub struct RosterSlot {
    pub marker: u8,
    pub owner_machine_or_cpu_code: i8,
    pub alliance_colour_index: i8,
    pub wins: u8,
    pub name: Vec<u8>,
    pub roster_worm_names: Vec<Vec<u8>>,
    pub builtin_speech_from_game_data: u8,
    pub voice_soundbank: Vec<u8>,
    /// Raw replay fanfare selection byte. Exact native path handling is unconfirmed.
    pub replay_fanfare_flag_raw: Option<u8>,
    pub fanfare: Vec<u8>,
    pub number_of_worms: u8,
    pub handicap: i8,
    pub non_playing_team_flag: u8,
    pub save_index: i8,
    pub special_team_weapon: i8,
    pub gravestone_selection_raw: i8,
    pub team_flag_palette: Vec<u8>,
    pub team_flag_pixels: Vec<u8>,
    pub gravestone_palette: Vec<u8>,
    pub gravestone_pixels: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct MachineSlot {
    pub marker: u8,
    pub name: Vec<u8>,
    pub connected_client_info: Vec<u8>,
    pub league: Vec<u8>,
    /// Raw word from the connected machine record. Its native meaning is unconfirmed.
    pub machine_field_raw: i16,
    pub number_of_teams: u8,
    pub voice_pack_country: u32,
    /// Historical WormNET flaming health-bar style. See [WormNET ranks](https://worms2d.info/WormNET_ranks).
    pub wormnet_health_bar_flame_style: i8,
}

#[derive(Clone, Debug)]
pub struct AlliedTeamEntry {
    pub initial_team: i8,
    pub weapon_inventory_bytes: Option<Vec<u8>>,
    pub inventory_present_flag: Option<u8>,
}

#[derive(Clone, Debug)]
pub struct ReplayRoundSettings {
    pub scheme: Scheme,
    pub seed: u32,
    pub configured_blood_level: u8,
    pub default_rope_knocking: u8,
    pub recorded_game_id: Vec<u8>,
    pub local_machine_slot: Option<u8>,
    pub players: Vec<Option<MachineSlot>>,
    pub previous_round_count_or_legacy_selector: u16,
    pub starting_alliance_index: Option<i8>,
    pub alliances: Vec<AlliedTeamEntry>,
    pub worm_selection_mode: Option<u8>,
}

/// Host memory limits, applied before retaining a recording or its command list.
#[derive(Clone, Copy, Debug)]
pub struct ReplayLimits {
    pub file_bytes: usize,
    pub header_bytes: usize,
    pub commands: usize,
    pub payload_bytes: usize,
    /// Direct playback offers input through the next frame marker (opcode 2).
    pub batch_commands: usize,
}

impl ReplayLimits {
    pub const WEB: Self = Self {
        file_bytes: 32 << 20,
        header_bytes: 8 << 20,
        commands: 1_000_000,
        payload_bytes: 16 << 20,
        batch_commands: 32_768,
    };
    pub const NATIVE: Self = Self {
        file_bytes: 128 << 20,
        header_bytes: 32 << 20,
        commands: 2_000_000,
        payload_bytes: 64 << 20,
        batch_commands: 65_536,
    };
    pub const LARGE: Self = Self {
        file_bytes: 256 << 20,
        header_bytes: 64 << 20,
        commands: 4_000_000,
        payload_bytes: 128 << 20,
        batch_commands: 131_072,
    };

    const FILE_LIMIT: &str = "replay exceeds host file limit";
    const HEADER_LIMIT: &str = "replay header exceeds host limit";
    pub(crate) const COMMAND_LIMIT: &str = "command count exceeds host limit";
    pub(crate) const PAYLOAD_LIMIT: &str = "command payload exceeds host limit";
    pub(crate) const BATCH_LIMIT: &str = "commands per batch exceed host limit";

    /// Include the active budget in host diagnostics without allocating per command.
    pub fn describe_error(self, error: &crate::FormatError) -> String {
        let (limit, unit) = match error.reason {
            Self::FILE_LIMIT => (self.file_bytes, "bytes"),
            Self::HEADER_LIMIT => (self.header_bytes, "bytes"),
            Self::PAYLOAD_LIMIT => (self.payload_bytes, "bytes"),
            Self::COMMAND_LIMIT => (self.commands, "commands"),
            Self::BATCH_LIMIT => (self.batch_commands, "commands"),
            _ => return error.to_string(),
        };
        format!("{error} (maximum {limit} {unit})")
    }

    pub fn read(self, path: impl AsRef<std::path::Path>) -> std::io::Result<Vec<u8>> {
        use std::io::{self, Read};
        let file = std::fs::File::open(path)?;
        let mut bytes = Vec::new();
        file.take((self.file_bytes as u64).saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() > self.file_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Replay exceeds the {} byte limit", self.file_bytes),
            ));
        }
        Ok(bytes)
    }

    pub fn parse(self, bytes: &[u8]) -> Result<Replay> {
        parse_with_limits(bytes, self)
    }
}

/// Validate the entire file, including commands after the last complete frame.
pub fn parse_replay(bytes: &[u8]) -> Result<Replay> {
    let replay = parse_replay_for_playback(bytes)?;
    if let Some((_, error)) = replay.command_error {
        return Err(error);
    }
    Ok(replay)
}

/// Decode up to the first unreadable command. The feed must report this error
/// when it reaches the end of the prefix, before stepping an incomplete frame.
pub fn parse_replay_for_playback(bytes: &[u8]) -> Result<Replay> {
    parse_replay_bounded(bytes, usize::MAX, usize::MAX)
}

/// Resource limits fail immediately. A malformed command still belongs to
/// the end of the readable prefix and is reported only when reached.
pub fn parse_replay_bounded(
    bytes: &[u8],
    max_commands: usize,
    max_payload: usize,
) -> Result<Replay> {
    parse_with_limits(
        bytes,
        ReplayLimits {
            file_bytes: usize::MAX,
            header_bytes: usize::MAX,
            commands: max_commands,
            payload_bytes: max_payload,
            batch_commands: usize::MAX,
        },
    )
}

fn parse_with_limits(bytes: &[u8], limits: ReplayLimits) -> Result<Replay> {
    let mut input = Reader::new(bytes);
    input.check(bytes.len() <= limits.file_bytes, ReplayLimits::FILE_LIMIT)?;
    let valid_magic = input.take(2)? == b"WA";
    input.check(valid_magic, "invalid replay signature")?;
    let replay_container_version = input.u16()?;
    input.check(
        (1..=20).contains(&replay_container_version),
        "unknown replay container format",
    )?;
    let map_data = input.block()?;
    input.check(
        replay_container_version != 1,
        "unsupported structure-dump replay format",
    )?;
    let file_header_bytes = input.block()?;
    input.check(
        file_header_bytes.len() <= limits.header_bytes,
        ReplayLimits::HEADER_LIMIT,
    )?;
    let header =
        decode_file_header(file_header_bytes, replay_container_version).map_err(|mut err| {
            err.offset += input.offset - file_header_bytes.len();
            err
        })?;
    let source = if header.network_recording_mode != 0 {
        CommandSource::RoutedReplay
    } else if header.online_replay {
        CommandSource::OnlineReplay
    } else {
        CommandSource::LocalReplay
    };
    let stream = CommandContext {
        source,
        logic: header.emulated_game_engine_version,
        format: replay_container_version,
    };
    let (replay_events, mut command_error) = command_prefix(
        input.rest,
        stream,
        limits.commands,
        limits.payload_bytes,
        limits.batch_commands,
    )
    .map_err(|mut e| {
        e.offset += input.offset;
        e
    })?;
    if let Some((_, error)) = &mut command_error {
        error.offset += input.offset;
    }
    Ok(Replay {
        replay_container_version,
        header,
        map_data: map_data.to_vec(),
        replay_events,
        replay_message_offset: input.offset,
        command_error,
    })
}

pub fn decode_file_header(bytes: &[u8], replay_container_version: u16) -> Result<Header> {
    let mut input = Reader::new(bytes);
    input.check(
        (2..=20).contains(&replay_container_version),
        "unsupported replay container format",
    )?;
    let mut replay_header_version = replay_container_version;
    let mut online_replay = replay_container_version >= 8;
    let mut network_recording_mode = 0;
    let mut recording_timestamps_with_kind = Vec::new();
    if replay_container_version >= 10 {
        let current_frame_counter = input.u16()?;
        input.check(current_frame_counter == 0, "nonzero initial frame counter")?;
        if replay_container_version >= 12 {
            let code = input.u8()?;
            if replay_container_version >= 18 {
                input.check(code <= 3, "invalid online session code")?;
                online_replay = code != 0;
                network_recording_mode = code.saturating_sub(1);
            } else {
                input.check(code <= 2, "invalid peer count")?;
                network_recording_mode = code;
            }
        }
        replay_header_version = input.u16()?;
        input.check(
            (1..=replay_container_version).contains(&replay_header_version),
            "invalid replay header format",
        )?;
        loop {
            let time = input.u32()?;
            let kind = input.u8()?;
            input.check(kind <= 2, "invalid timestamp type")?;
            recording_timestamps_with_kind.push((time, kind));
            if kind == 0 {
                break;
            }
        }
    }
    let emulated_game_engine_version = input.i32()?;
    input.check(
        (-4..=500).contains(&emulated_game_engine_version),
        "invalid game logic version",
    )?;
    let replay_kind_code = input.u8()?;
    input.check(replay_kind_code == 1, "unsupported replay kind")?;
    if (7..=9).contains(&replay_container_version) {
        recording_timestamps_with_kind.push((input.u32()?, 0));
    }

    let mut setup = parse_match_record(&mut input, replay_header_version, network_recording_mode)?;
    let (build, executable_timestamp) = if replay_header_version >= 16 {
        (Some(input.u32()? ^ 0xef5b5c49), Some(input.u32()?))
    } else {
        (None, None)
    };
    let mut teams = Vec::with_capacity(6);
    let mut present = 0;
    let mut used = [false; 6];
    for _ in 0..6 {
        let marker = input.u8()?;
        let team = (marker != 0)
            .then(|| {
                decode_team_record(
                    &mut input,
                    marker,
                    replay_header_version,
                    emulated_game_engine_version,
                )
            })
            .transpose()?;
        if let Some(team) = &team {
            present += 1;
            used[team.alliance_colour_index as usize] = true;
        }
        teams.push(team);
    }
    input.check(present != 0, "empty team roster")?;
    let number_of_alliances = used.into_iter().filter(|used| *used).count() as i8;
    setup.previous_round_count_or_legacy_selector = input.u16()?;
    if setup.previous_round_count_or_legacy_selector != 0 {
        let starting_alliance_index = input.i8()?;
        input.check(
            (0..number_of_alliances).contains(&starting_alliance_index),
            "invalid lead alliance",
        )?;
        setup.starting_alliance_index = Some(starting_alliance_index);
        for _ in 0..number_of_alliances {
            let initial_team = input.i8()?;
            input.check(
                (0..present).contains(&initial_team),
                "invalid first team in alliance",
            )?;
            let inventory_present_flag = (setup.scheme.options[8] != 0)
                .then(|| input.u8())
                .transpose()?;
            let weapon_inventory_bytes = inventory_present_flag
                .filter(|&marker| marker != 0)
                .map(|_| input.take(142).map(<[u8]>::to_vec))
                .transpose()?;
            setup.alliances.push(AlliedTeamEntry {
                initial_team,
                weapon_inventory_bytes,
                inventory_present_flag,
            });
        }
        if replay_header_version >= 12
            && (-1..=1).contains(&emulated_game_engine_version)
            && setup.scheme.options[9] != 0
        {
            let mode = input.u8()?;
            input.check(mode <= 1, "invalid worm select mode")?;
            setup.worm_selection_mode = Some(mode);
        }
    }
    Ok(Header {
        replay_header_version,
        emulated_game_engine_version,
        online_replay,
        network_recording_mode,
        recording_timestamps_with_kind,
        teams,
        setup,
        build,
        executable_timestamp,
        trailing: input.rest.to_vec(),
    })
}

fn parse_match_record(
    input: &mut Reader<'_>,
    header_layout_version: u16,
    network_recording_mode: u8,
) -> Result<ReplayRoundSettings> {
    let builtin_scheme_id = (header_layout_version >= 3)
        .then(|| input.i8())
        .transpose()?;
    let scheme_byte_count = (header_layout_version >= 20)
        .then(|| input.u32().map(|n| n as usize))
        .transpose()?;
    let scheme = decode_scheme_settings(input, builtin_scheme_id, scheme_byte_count, false)?;
    let seed = input.u32()?;
    let configured_blood_level = input.u8()?;
    let default_rope_knocking = input.u8()?;
    let recorded_game_id = input.counted(40)?;
    let local_machine_slot = (header_layout_version >= 9)
        .then(|| input.u8())
        .transpose()?;
    let mut machine_slots = Vec::with_capacity(13);
    for _ in 0..13 {
        let marker = input.u8()?;
        machine_slots.push(if marker == 0 {
            None
        } else {
            Some(MachineSlot {
                marker,
                name: input.counted(16)?,
                connected_client_info: input.counted(48)?,
                league: input.counted(40)?,
                machine_field_raw: input.i16()?,
                number_of_teams: input.u8()?,
                voice_pack_country: input.u32()?,
                wormnet_health_bar_flame_style: input.i8()?,
            })
        });
    }
    let occupied_machine_count = machine_slots.iter().flatten().count();
    input.check(
        network_recording_mode == 0 || occupied_machine_count >= 2,
        "too few players for peer session",
    )?;
    input.check(
        occupied_machine_count == 0 || machine_slots[0].is_some(),
        "first player slot is empty",
    )?;
    if let Some(slot) = local_machine_slot {
        input.check(
            if occupied_machine_count == 0 {
                slot == 0
            } else {
                machine_slots
                    .get(slot as usize)
                    .is_some_and(Option::is_some)
            },
            "invalid local player slot",
        )?;
    }
    Ok(ReplayRoundSettings {
        scheme,
        seed,
        configured_blood_level,
        default_rope_knocking,
        recorded_game_id,
        local_machine_slot,
        players: machine_slots,
        previous_round_count_or_legacy_selector: 0,
        starting_alliance_index: None,
        alliances: Vec::new(),
        worm_selection_mode: None,
    })
}

fn decode_team_record(
    input: &mut Reader<'_>,
    marker: u8,
    header_layout_version: u16,
    logic: i32,
) -> Result<RosterSlot> {
    let player = input.i8()?;
    input.check((-100..=12).contains(&player), "invalid team player")?;
    let alliance = input.i8()?;
    input.check((0..=5).contains(&alliance), "invalid team alliance")?;
    let wins = input.u8()?;
    let mut decode_stored_name = || {
        if logic < 10 {
            Ok(input.take(17)?.to_vec())
        } else {
            input.counted(16)
        }
    };
    let name = decode_stored_name()?;
    let roster_worm_names = (0..8)
        .map(|_| decode_stored_name())
        .collect::<Result<_>>()?;
    let builtin_speech_from_game_data = input.u8()?;
    let voice_soundbank = input.counted(64)?;
    let replay_fanfare_flag_raw = (header_layout_version >= 14)
        .then(|| input.u8())
        .transpose()?;
    let fanfare = input.counted(64)?;
    let number_of_worms = input.u8()?;
    input.check((1..=8).contains(&number_of_worms), "invalid worm count")?;
    Ok(RosterSlot {
        marker,
        owner_machine_or_cpu_code: player,
        alliance_colour_index: alliance,
        wins,
        name,
        roster_worm_names,
        builtin_speech_from_game_data,
        voice_soundbank,
        replay_fanfare_flag_raw,
        fanfare,
        number_of_worms,
        handicap: input.i8()?,
        non_playing_team_flag: input.u8()?,
        save_index: input.i8()?,
        special_team_weapon: input.i8()?,
        gravestone_selection_raw: input.i8()?,
        team_flag_palette: input.take(1024)?.to_vec(),
        team_flag_pixels: input.take(340)?.to_vec(),
        gravestone_palette: input.take(1024)?.to_vec(),
        gravestone_pixels: input.take(768)?.to_vec(),
    })
}
