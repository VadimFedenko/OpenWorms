// SPDX-License-Identifier: 0BSD
//! WGT team records and the paletted BMPs used by the team editor.

use crate::{FormatError, Reader, Result};

pub const MAXIMUM_TEAM_SLOTS: usize = 32;
pub const BASE_RECORD_SIZE: usize = 2032;
pub const CUSTOM_GRAVE_SIZE: usize = 1824;
pub const DECODED_TEAM_RECORD_SIZE: usize = 3856;
pub type RosterTeamName = [u8; 17];
pub type TeamRosterPath = [u8; 32];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamRosterPicture<const N: usize> {
    /// RGB and the original fourth byte of each entry.
    pub palette: [[u8; 4]; 256],
    pub pixels: [u8; N],
}

impl<const N: usize> Default for TeamRosterPicture<N> {
    fn default() -> Self {
        Self {
            palette: [[0; 4]; 256],
            pixels: [0; N],
        }
    }
}

pub type TeamFlagPicture = TeamRosterPicture<340>;
pub type TeamGravePicture = TeamRosterPicture<768>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserGravestone {
    pub file: TeamRosterPath,
    pub picture: TeamGravePicture,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TeamStatisticsPair {
    pub regular_play_count: u32,
    pub deathmatch_count: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Team {
    pub name: RosterTeamName,
    pub roster_worm_names: [RosterTeamName; 8],
    pub computer_difficulty_level: u8,
    pub voice_soundbank: TeamRosterPath,
    /// Raw WGT soundbank location flag. Exact bit and directory semantics are unverified.
    pub soundbank_location_flag_raw: u8,
    pub fanfare: TeamRosterPath,
    /// Raw WGT fanfare flag; native sound selection semantics require confirmation.
    pub fanfare_selection_flag_raw: u8,
    pub gravestone_selection_raw: i8,
    pub user_gravestone: Option<UserGravestone>,
    pub special_team_weapon: u8,
    /// Pairs of regular-play and deathmatch counts in WGT order.
    /// Indices: 0 = losses, 1 = wins, 2 = draws, 3 = kills, 4 = deaths.
    /// <https://worms2d.info/index.php?oldid=35806>
    pub loss_win_draw_kill_death_counts: [TeamStatisticsPair; 5],
    pub reserved_progress: [u8; 264],
    pub team_flag_file: TeamRosterPath,
    /// Raw WGT flag location byte; the native bit meanings are unverified.
    pub flag_location_flag_raw: u8,
    pub flag: TeamFlagPicture,
    pub deathmatch_rank: i8,
    /// First six words are training times; the other ten words are undocumented.
    /// Preserve all sixteen words in the WGT record. See <https://worms2d.info/index.php?oldid=35806>.
    pub training_result_words: [i32; 16],
    /// First six bytes are training medals; the remaining ten are undocumented.
    pub training_medal_bytes: [i8; 16],
    /// Preserve the trailing 28 WGT bytes; their native meaning is unverified.
    pub unidentified_record_tail_bytes: [u8; 28],
}

impl Default for Team {
    fn default() -> Self {
        Self {
            name: [0; 17],
            roster_worm_names: [[0; 17]; 8],
            computer_difficulty_level: 0,
            voice_soundbank: [0; 32],
            soundbank_location_flag_raw: 0,
            fanfare: [0; 32],
            fanfare_selection_flag_raw: 0,
            gravestone_selection_raw: 0,
            user_gravestone: None,
            special_team_weapon: 0,
            loss_win_draw_kill_death_counts: [TeamStatisticsPair::default(); 5],
            reserved_progress: [0; 264],
            team_flag_file: [0; 32],
            flag_location_flag_raw: 0,
            flag: TeamFlagPicture::default(),
            deathmatch_rank: 0,
            training_result_words: [0; 16],
            training_medal_bytes: [0; 16],
            unidentified_record_tail_bytes: [0; 28],
        }
    }
}

impl Team {
    pub fn record_byte_count(&self) -> usize {
        BASE_RECORD_SIZE
            + if self.gravestone_selection_raw < 0 {
                CUSTOM_GRAVE_SIZE
            } else {
                0
            }
    }

    pub fn lobby_player_code(&self) -> i8 {
        self.computer_difficulty_level
            .wrapping_mul(236)
            .cast_signed()
    }

    pub fn roster_gravestone(&self) -> i32 {
        i32::from(self.gravestone_selection_raw) + 1
    }
}

pub fn encoded_name_bytes(name: &RosterTeamName) -> &[u8] {
    path_bytes(&name[..16])
}

pub use ow_types::bytes_before_nul as path_bytes;

pub fn format_team_name(text: &[u8]) -> RosterTeamName {
    let mut field = [0; 17];
    let length = text.len().min(16);
    field[..length].copy_from_slice(&text[..length]);
    field
}

pub fn roster_file_path(text: &[u8]) -> TeamRosterPath {
    let mut field = [0; 32];
    let length = text.len().min(32);
    field[..length].copy_from_slice(&text[..length]);
    field
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamRosterFile {
    pub reserved_header_byte: i8,
    /// WGT header byte +0x04, possibly a format version. Native meaning is unconfirmed.
    pub header_version_raw: u8,
    pub cheat_unlock_flags: [bool; 19],
    pub teams: Vec<Team>,
}

impl Default for TeamRosterFile {
    fn default() -> Self {
        Self {
            reserved_header_byte: 0,
            header_version_raw: 4,
            cheat_unlock_flags: [false; 19],
            teams: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeamRosterWarning {
    UnknownUnlockFlagBits,
    CountExceedsLimit,
    NegativeEntryCount,
    UnexpectedTrailingBytes,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamRosterRead {
    pub file: TeamRosterFile,
    pub warnings: Vec<TeamRosterWarning>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeamRosterError {
    ObfuscatedTeamFile,
    IncompleteFileHeader,
    InvalidFileSignature,
    IncompleteDataRecord,
    IncompleteCustomGravestone,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamRosterFailure {
    pub kind: TeamRosterError,
    pub team: usize,
    pub offset: usize,
    /// Complete team records decoded before the failing record.
    pub partial: TeamRosterFile,
}

impl std::fmt::Display for TeamRosterFailure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            out,
            "{:?} in WGT, record {} at byte {}",
            self.kind, self.team, self.offset
        )
    }
}

impl std::error::Error for TeamRosterFailure {}

const UNLOCK_LAYOUT: [(usize, u8); 19] = [
    (2, 1),
    (2, 2),
    (2, 0),
    (0, 0),
    (0, 1),
    (0, 2),
    (0, 3),
    (0, 4),
    (1, 0),
    (1, 4),
    (1, 1),
    (1, 2),
    (1, 3),
    (3, 0),
    (3, 1),
    (4, 0),
    (4, 1),
    (4, 2),
    (4, 3),
];

const UNLOCK_MASKS: [u8; 5] = [31, 31, 7, 3, 15];

pub fn decode_team_roster_file(
    input: &[u8],
) -> std::result::Result<TeamRosterRead, TeamRosterFailure> {
    use TeamRosterError::*;
    let failure = |kind, offset| TeamRosterFailure {
        kind,
        offset,
        team: 0,
        partial: TeamRosterFile::default(),
    };
    if input.len() >= 2 && !input.starts_with(b"WG") {
        return Err(failure(ObfuscatedTeamFile, 0));
    }
    let Some(header) = input.get(..11) else {
        return Err(failure(IncompleteFileHeader, input.len()));
    };
    if header[2] != b'T' {
        return Err(failure(InvalidFileSignature, 2));
    }

    let cheat_unlock_flags = UNLOCK_LAYOUT.map(|(index, bit)| header[6 + index] & (1 << bit) != 0);
    let mut file = TeamRosterFile {
        reserved_header_byte: header[3].cast_signed(),
        header_version_raw: header[4],
        cheat_unlock_flags,
        teams: Vec::new(),
    };
    let mut warnings = Vec::new();
    if header[6..11]
        .iter()
        .zip(UNLOCK_MASKS)
        .any(|(&byte, mask)| byte & !mask != 0)
    {
        warnings.push(TeamRosterWarning::UnknownUnlockFlagBits);
    }

    let signed = header[5].cast_signed();
    let count = usize::try_from(signed).unwrap_or_default();
    if signed < 0 {
        warnings.push(TeamRosterWarning::NegativeEntryCount);
    } else if count > MAXIMUM_TEAM_SLOTS {
        warnings.push(TeamRosterWarning::CountExceedsLimit);
    }
    let mut reader = Reader::new(&input[11..]);
    reader.offset = 11;
    for team in 0..count.min(MAXIMUM_TEAM_SLOTS) {
        match decode_team_record(&mut reader) {
            Ok(team) => file.teams.push(team),
            Err(error) => {
                return Err(TeamRosterFailure {
                    kind: error.kind,
                    team,
                    offset: error.offset,
                    partial: file,
                });
            }
        }
    }
    if !reader.rest.is_empty() {
        warnings.push(TeamRosterWarning::UnexpectedTrailingBytes);
    }
    Ok(TeamRosterRead { file, warnings })
}

struct TeamRecordFailure {
    kind: TeamRosterError,
    offset: usize,
}

impl From<FormatError> for TeamRecordFailure {
    fn from(error: FormatError) -> Self {
        Self {
            kind: TeamRosterError::IncompleteDataRecord,
            offset: error.offset,
        }
    }
}

fn decode_team_record(reader: &mut Reader<'_>) -> std::result::Result<Team, TeamRecordFailure> {
    let name = reader.array()?;
    let mut roster_worm_names = [[0; 17]; 8];
    for worm_name in &mut roster_worm_names {
        *worm_name = reader.array()?;
    }
    let computer_difficulty_level = reader.u8()?;
    let voice_soundbank = reader.array()?;
    let soundbank_location_flag_raw = reader.u8()?;
    let fanfare = reader.array()?;
    let fanfare_selection_flag_raw = reader.u8()?;
    let gravestone_selection_raw = reader.i8()?;
    let user_gravestone = if gravestone_selection_raw < 0 {
        Some(
            decode_custom_gravestone(reader).map_err(|error| TeamRecordFailure {
                kind: TeamRosterError::IncompleteCustomGravestone,
                offset: error.offset,
            })?,
        )
    } else {
        None
    };
    let special_team_weapon = reader.u8()?;
    let mut loss_win_draw_kill_death_counts = [TeamStatisticsPair::default(); 5];
    for stat in &mut loss_win_draw_kill_death_counts {
        *stat = TeamStatisticsPair {
            regular_play_count: reader.u32()?,
            deathmatch_count: reader.u32()?,
        };
    }
    let reserved_progress = reader.array()?;
    let team_flag_file = reader.array()?;
    let flag_location_flag_raw = reader.u8()?;
    let flag = decode_picture_payload(reader)?;
    let deathmatch_rank = reader.i8()?;
    let mut training_result_words = [0; 16];
    for training_result_word in &mut training_result_words {
        *training_result_word = reader.i32()?;
    }
    let training_medal_bytes = reader.array::<16>()?.map(u8::cast_signed);
    let unidentified_record_tail_bytes = reader.array()?;
    Ok(Team {
        name,
        roster_worm_names,
        computer_difficulty_level,
        voice_soundbank,
        soundbank_location_flag_raw,
        fanfare,
        fanfare_selection_flag_raw,
        gravestone_selection_raw,
        user_gravestone,
        special_team_weapon,
        loss_win_draw_kill_death_counts,
        reserved_progress,
        team_flag_file,
        flag_location_flag_raw,
        flag,
        deathmatch_rank,
        training_result_words,
        training_medal_bytes,
        unidentified_record_tail_bytes,
    })
}

fn decode_custom_gravestone(reader: &mut Reader<'_>) -> Result<UserGravestone> {
    Ok(UserGravestone {
        file: reader.array()?,
        picture: decode_picture_payload(reader)?,
    })
}

fn decode_picture_payload<const N: usize>(reader: &mut Reader<'_>) -> Result<TeamRosterPicture<N>> {
    let palette = reader
        .take(1024)?
        .as_chunks::<4>()
        .0
        .try_into()
        .expect("full palette");
    Ok(TeamRosterPicture {
        palette,
        pixels: reader.array()?,
    })
}

pub fn encode_team_roster_file(file: &TeamRosterFile) -> Result<Vec<u8>> {
    if file.teams.len() > MAXIMUM_TEAM_SLOTS {
        return Err(FormatError {
            offset: 5,
            reason: "WGT team count exceeds 32",
        });
    }
    let mut unlock_flag_bytes = [0; 5];
    for ((index, bit), granted) in UNLOCK_LAYOUT.into_iter().zip(file.cheat_unlock_flags) {
        if granted {
            unlock_flag_bytes[index] |= 1 << bit;
        }
    }
    let capacity = 11
        + file
            .teams
            .iter()
            .map(Team::record_byte_count)
            .sum::<usize>();
    let mut out = Vec::with_capacity(capacity);
    out.extend(b"WGT");
    out.extend([
        file.reserved_header_byte.cast_unsigned(),
        4,
        u8::try_from(file.teams.len()).expect("32 teams"),
    ]);
    out.extend(unlock_flag_bytes);
    for team in &file.teams {
        out.extend(team.name);
        out.extend(team.roster_worm_names.as_flattened());
        out.push(team.computer_difficulty_level);
        out.extend(team.voice_soundbank);
        out.push(team.soundbank_location_flag_raw);
        out.extend(team.fanfare);
        out.extend([
            team.fanfare_selection_flag_raw,
            team.gravestone_selection_raw.cast_unsigned(),
        ]);
        if team.gravestone_selection_raw < 0 {
            if let Some(grave) = &team.user_gravestone {
                out.extend(grave.file);
                out.extend(grave.picture.palette.as_flattened());
                out.extend(grave.picture.pixels);
            } else {
                out.resize(out.len() + CUSTOM_GRAVE_SIZE, 0);
            }
        }
        out.push(team.special_team_weapon);
        for stat in &team.loss_win_draw_kill_death_counts {
            out.extend(stat.regular_play_count.to_le_bytes());
            out.extend(stat.deathmatch_count.to_le_bytes());
        }
        out.extend(team.reserved_progress);
        out.extend(team.team_flag_file);
        out.push(team.flag_location_flag_raw);
        out.extend(team.flag.palette.as_flattened());
        out.extend(team.flag.pixels);
        out.push(team.deathmatch_rank.cast_unsigned());
        for score in team.training_result_words {
            out.extend(score.to_le_bytes());
        }
        out.extend(team.training_medal_bytes.map(i8::cast_unsigned));
        out.extend(team.unidentified_record_tail_bytes);
    }
    Ok(out)
}

pub fn decoded_team_roster(team: &Team) -> [u8; DECODED_TEAM_RECORD_SIZE] {
    let mut bytes = [0; DECODED_TEAM_RECORD_SIZE];
    let mut put = |offset: usize, data: &[u8]| {
        bytes[offset..offset + data.len()].copy_from_slice(data);
    };
    put(0, &[1]);
    put(1, &team.name[..16]);
    for (index, worm) in team.roster_worm_names.iter().enumerate() {
        put(18 + index * 17, &worm[..16]);
    }
    put(154, &[team.computer_difficulty_level]);
    put(155, &team.voice_soundbank);
    put(188, &[team.soundbank_location_flag_raw]);
    put(189, &team.fanfare);
    put(
        222,
        &[
            team.fanfare_selection_flag_raw,
            team.gravestone_selection_raw.cast_unsigned(),
        ],
    );
    if let Some(grave) = &team.user_gravestone {
        put(224, &grave.file);
        put(257, grave.picture.palette.as_flattened());
        put(1281, &grave.picture.pixels);
    }
    put(2049, &[team.special_team_weapon]);
    for (index, stat) in team.loss_win_draw_kill_death_counts.iter().enumerate() {
        put(2052 + 12 * index, &stat.regular_play_count.to_le_bytes());
        put(2056 + 12 * index, &stat.deathmatch_count.to_le_bytes());
    }
    put(2112, &team.reserved_progress);
    put(2376, &team.team_flag_file);
    put(2409, &[team.flag_location_flag_raw]);
    put(2410, team.flag.palette.as_flattened());
    put(3434, &team.flag.pixels);
    put(3774, &[team.deathmatch_rank.cast_unsigned()]);
    for (index, score) in team.training_result_words.iter().enumerate() {
        put(3776 + 4 * index, &score.to_le_bytes());
    }
    put(3840, &team.training_medal_bytes.map(i8::cast_unsigned));
    bytes
}

pub fn decode_obfuscated_roster(input: &[u8], seed: u8) -> Vec<u8> {
    let mut bytes = input.to_vec();
    if bytes.len() < 2 || bytes.starts_with(b"WG") {
        return bytes;
    }
    bytes[0] = bytes[0].wrapping_sub(seed);
    let last = bytes.len() - 1;
    for i in 0..last {
        bytes[i] = bytes[i].wrapping_sub(bytes[i + 1]);
    }
    bytes[last] >>= 1;
    for i in (1..=last).rev() {
        bytes[i] = bytes[i].wrapping_sub(bytes[i - 1]);
    }
    bytes[..2].copy_from_slice(b"WG");
    bytes
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeamRosterProblem {
    ComputerDifficulty,
    Grave,
    IntrinsicTeamWeapon,
    TrainingMedal,
}

pub fn validate_team_record(team: &Team) -> Vec<TeamRosterProblem> {
    [
        (
            team.computer_difficulty_level > 5,
            TeamRosterProblem::ComputerDifficulty,
        ),
        (
            !(-1..6).contains(&team.gravestone_selection_raw),
            TeamRosterProblem::Grave,
        ),
        (
            team.special_team_weapon >= 8,
            TeamRosterProblem::IntrinsicTeamWeapon,
        ),
        (
            team.training_medal_bytes
                .iter()
                .any(|medal| !(0..=3).contains(medal)),
            TeamRosterProblem::TrainingMedal,
        ),
    ]
    .into_iter()
    .filter_map(|(invalid, issue)| invalid.then_some(issue))
    .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedRosterPicture<const N: usize> {
    pub picture: TeamRosterPicture<N>,
    pub short_declared_palette: bool,
}

pub fn decode_team_flag(bmp: &[u8]) -> Result<DecodedRosterPicture<340>> {
    decode_bmp_picture(bmp, 20, 17)
}

pub fn decode_gravestone(bmp: &[u8]) -> Result<DecodedRosterPicture<768>> {
    decode_bmp_picture(bmp, 24, 32)
}

fn decode_bmp_picture<const N: usize>(
    bmp: &[u8],
    width: usize,
    height: usize,
) -> Result<DecodedRosterPicture<N>> {
    let mut reader = Reader::new(bmp);
    reader.check(
        bmp.len() >= 54 && bmp.starts_with(b"BM"),
        "invalid team BMP header",
    )?;
    reader.take(10)?;
    let pixel_byte_offset = reader.u32()? as usize;
    let dib_size = reader.u32()?;
    let columns = reader.i32()?;
    let rows = reader.i32()?;
    let planes = reader.u16()?;
    let depth = reader.u16()?;
    let compression = reader.u32()?;
    reader.take(12)?;
    let colours = reader.u32()? as usize;
    reader.take(4)?;
    let colours = if colours == 0 { 256 } else { colours };
    reader.check(
        dib_size == 40 && planes == 1 && colours <= 256 && pixel_byte_offset == 54 + colours * 4,
        "unsupported team BMP header",
    )?;
    reader.check(compression == 0, "compressed team BMP")?;
    reader.check(depth == 8, "team BMP must have 8-bit pixels")?;
    reader.check(rows >= 0, "top-down team BMP")?;
    reader.check(
        usize::try_from(columns) == Ok(width) && usize::try_from(rows) == Ok(height),
        "incorrect team BMP dimensions",
    )?;
    let table = reader.take(1024)?.as_chunks::<4>().0;
    let mut picture = TeamRosterPicture::default();
    let mut index_map = [0; 256];
    for (i, (out, src)) in picture.palette.iter_mut().zip(table).enumerate() {
        *out = [src[2], src[1], src[0], 0];
        if i < colours {
            let first = table[..=i]
                .iter()
                .position(|color| color[..3] == src[..3])
                .expect("current color is in prefix");
            index_map[i] = u8::try_from(first).expect("8-bit color index");
        }
    }
    let indices = bmp
        .get(pixel_byte_offset..pixel_byte_offset + N)
        .ok_or(FormatError {
            offset: pixel_byte_offset,
            reason: "truncated team BMP pixels",
        })?;
    for (y, line) in picture.pixels.chunks_exact_mut(width).enumerate() {
        let offset = (height - 1 - y) * width;
        for (x, pixel) in line.iter_mut().enumerate() {
            let index = usize::from(indices[offset + x]);
            if index >= colours {
                return Err(FormatError {
                    offset: pixel_byte_offset + offset + x,
                    reason: "team BMP pixel outside palette",
                });
            }
            *pixel = index_map[index];
        }
    }
    Ok(DecodedRosterPicture {
        picture,
        short_declared_palette: colours < 256,
    })
}
