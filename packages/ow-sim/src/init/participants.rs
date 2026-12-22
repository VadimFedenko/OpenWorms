use super::{RoundSetupRequest, StartError};
use alloc::vec::Vec;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutableVersionRecord {
    pub build: i32,
    pub logic: Option<i32>,
    /// Raw client TLV value used by legacy status-phrase compatibility; exact native mapping is unverified.
    pub status_phrase_set_raw: i32,
    /// XOR-decoded tag 4 word; no native interpretation is established.
    pub decoded_tag4_word_raw: u32,
    /// Tag 1 word used in the client compatibility signature; native semantics are unverified.
    pub tag1_word_raw: u16,
    /// The observed tag 3/4 byte prefix is part of the legacy client profile check.
    pub has_legacy_tlv_3_4_prefix: bool,
    /// XOR-decoded tag 5 words; checked for zero by the compatibility signature.
    pub decoded_tag5_words_raw: [u32; 2],
}

impl Default for ExecutableVersionRecord {
    fn default() -> Self {
        Self {
            build: -1,
            logic: None,
            status_phrase_set_raw: -1,
            decoded_tag4_word_raw: 0,
            tag1_word_raw: 0,
            has_legacy_tlv_3_4_prefix: false,
            decoded_tag5_words_raw: [0; 2],
        }
    }
}

impl ExecutableVersionRecord {
    /// A client embeds a binary TLV sequence in a zero-terminated player field.
    /// The delimiter chain recovers zeroes before the TLV lengths can be used.
    pub fn decode(bytes: &[u8]) -> Result<Self, StartError> {
        let mut participant_record = [0u8; 64];
        let n = bytes.len().min(63);
        participant_record[..n].copy_from_slice(&bytes[..n]);
        let mut result = Self::default();
        match u32::from_le_bytes(participant_record[..4].try_into().unwrap()) {
            0x4096f86b => {
                result.build = i32::from(participant_record[4]);
                return Ok(result);
            }
            0x697ee15e => {}
            _ => return Ok(result),
        }
        let end = participant_record.iter().position(|&b| b == 0).unwrap();
        let mut pos = 4;
        while pos < end {
            let delta = core::mem::take(&mut participant_record[pos]).cast_signed();
            if delta == 0 {
                return Err(StartError::CyclicVersionRecord);
            }
            pos = pos.wrapping_add_signed(isize::from(delta));
        }
        if pos != end {
            return Ok(result);
        }
        let mut visited_offsets = 0u64;
        pos = 5;
        while pos < end {
            if visited_offsets & (1 << pos) != 0 {
                return Err(StartError::CyclicVersionRecord);
            }
            visited_offsets |= 1 << pos;
            let size = isize::from(participant_record[pos].cast_signed());
            let next = pos.wrapping_add_signed(size + 2);
            if next > end {
                return Ok(Self::default());
            }
            if next >= pos + 2 {
                result.read(
                    participant_record[pos + 1],
                    &participant_record[pos + 2..next],
                );
            }
            pos = next;
        }
        if pos != end {
            return Ok(Self::default());
        }
        result.has_legacy_tlv_3_4_prefix =
            end >= 17 && participant_record[5..7] == [4, 3] && participant_record[11..13] == [4, 4];
        Ok(result)
    }
    fn read(&mut self, tag: u8, value: &[u8]) {
        let read_u32_le = |v: &[u8]| u32::from_le_bytes(v[..4].try_into().unwrap());
        let word = || u16::from_le_bytes([value[0], value[1]]);
        match (tag, value.len()) {
            (0 | 3, 2 | 4) => {
                let x = if value.len() == 2 {
                    i32::from(word().cast_signed())
                } else {
                    read_u32_le(value).cast_signed()
                };
                if tag == 0 {
                    self.build = x;
                } else {
                    self.logic = (x != i32::MIN).then_some(x);
                }
            }
            (1, 2) => self.tag1_word_raw = word(),
            (2, 1 | 2) => {
                let v = if value.len() == 1 {
                    u16::from(value[0])
                } else {
                    word()
                };
                if v < 9 {
                    self.status_phrase_set_raw = v.into()
                }
            }
            (4, 4) => self.decoded_tag4_word_raw = read_u32_le(value) ^ 0xd25899a7,
            (5, 4) => self.decoded_tag5_words_raw = [read_u32_le(value) ^ 0x15e3986b, 0],
            (5, 8) => {
                self.decoded_tag5_words_raw = [
                    read_u32_le(value) ^ 0x14021830,
                    read_u32_le(&value[4..]) ^ 0x59e651eb,
                ]
            }
            _ => {}
        }
    }
}

#[derive(Clone, Debug)]
pub struct Participant {
    pub slot: u8,
    pub name: [u8; 17],
    pub info: [u8; 49],
    pub game_engine_version: i32,
    pub build: i32,
    pub legacy_status_phrase_set_id: i32,
}
#[derive(Clone, Debug)]
pub struct TeamRoster {
    pub slot: u8,
    pub owner_participant_or_cpu_code: i8,
    pub alliance_index: usize,
    pub team_colour_index: u8,
    pub non_playing_team_flag: u8,
    pub wins: u8,
    pub wormnet_health_bar_flame_style: i8,
    pub name: [u8; 17],
    pub number_of_worms: u8,
    pub worms: [[u8; 17]; 8],
    /// Starting hit points per worm, not the combined health of the team.
    pub initial_worm_energy: u16,
    pub artillery: u8,
    pub gravestone_sprite_index: i32,
    pub team_flag_palette: Vec<u8>,
    pub gravestone_palette: Vec<u8>,
    pub team_flag_pixels: Vec<u8>,
    pub gravestone_pixels: Vec<u8>,
}

#[derive(Clone, Debug, Default)]
pub struct RoundTeamRoster {
    pub participants: Vec<Participant>,
    pub local: Option<usize>,
    /// Client-record signature used by the checksum resynchronization compatibility rule.
    pub legacy_client_record_profile: bool,
    pub roster: Vec<TeamRoster>,
    pub number_of_alliances: usize,
}

fn name(bytes: &[u8], retain_all_17_name_bytes: bool) -> [u8; 17] {
    let n = if retain_all_17_name_bytes {
        bytes.len().min(17)
    } else {
        ow_types::bytes_before_nul(&bytes[..bytes.len().min(16)]).len()
    };
    let mut field = [0; 17];
    field[..n].copy_from_slice(&bytes[..n]);
    field
}
fn palette(bytes: &[u8]) -> Vec<u8> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .take(256)
        .flat_map(|x| x[..3].iter().copied())
        .collect()
}
impl RoundTeamRoster {
    pub(crate) fn same_alliance(&self, first_team: i32, second_team: i32) -> bool {
        let alliance = |number: i32| {
            self.roster
                .get(usize::try_from(number - 1).ok()?)
                .map(|team| team.alliance_index)
        };
        alliance(first_team) == alliance(second_team)
    }

    pub fn select(req: &RoundSetupRequest) -> Result<Self, StartError> {
        let mut teams = Self::default();
        let mut indices = [0i8; 13];
        let raw = req.session.logic.0 < 10;
        for (i, p) in req.players.iter().enumerate() {
            let Some(p) = p else { continue };
            let index = teams.participants.len();
            indices[i] = i8::try_from(index).unwrap();
            if usize::from(req.local_machine_slot) == i {
                teams.local = Some(index)
            }
            let mut info = [0; 49];
            let size = p.info.len().min(48);
            info[..size].copy_from_slice(&p.info[..size]);
            let v = ExecutableVersionRecord::decode(&info)?;
            teams.legacy_client_record_profile = if index == 0 {
                v.decoded_tag5_words_raw == [0, 0]
                    && match v.build {
                        -1 => v.status_phrase_set_raw == -1 && v.tag1_word_raw == 0,
                        29 => v.status_phrase_set_raw == 1 && v.tag1_word_raw != 0,
                        _ => false,
                    }
            } else {
                teams.legacy_client_record_profile && !v.has_legacy_tlv_3_4_prefix
            };
            teams.participants.push(Participant {
                slot: u8::try_from(i).unwrap(),
                name: name(&p.name[..p.name.len().min(16)], raw),
                info,
                game_engine_version: v.logic.unwrap_or(if v.build < 0 {
                    req.session.logic.0
                } else {
                    44
                }),
                build: v.build,
                legacy_status_phrase_set_id: v.status_phrase_set_raw,
            });
        }
        if teams.participants.is_empty() {
            teams.local = Some(0)
        }
        let mut colours = [None; 6];
        let base_starting_hp = i32::from(req.scheme[0x15]);
        for (i, t) in req.teams.iter().enumerate() {
            let Some(t) = t else { continue };
            if !(0..6).contains(&t.alliance_colour_index)
                || t.owner_machine_or_cpu_code >= 13
                || t.number_of_worms > 8
            {
                return Err(StartError::InvalidRoster);
            }
            let colour = t.alliance_colour_index.cast_unsigned();
            let alliance = *colours[usize::from(colour)].get_or_insert_with(|| {
                teams.number_of_alliances += 1;
                teams.number_of_alliances - 1
            });
            let owner = usize::try_from(t.owner_machine_or_cpu_code).ok();
            let wormnet_health_bar_flame_style = owner
                .and_then(|k| req.players[k].as_ref())
                .filter(|_| req.host.wormnet)
                .map_or(0, |p| p.wormnet_health_bar_flame_style);
            let hp = (base_starting_hp + 25 * base_starting_hp * i32::from(t.handicap) / 100)
                .to_le_bytes();
            teams.roster.push(TeamRoster {
                slot: u8::try_from(i).unwrap(),
                owner_participant_or_cpu_code: owner
                    .map_or(t.owner_machine_or_cpu_code, |k| indices[k]),
                team_colour_index: colour,
                alliance_index: alliance,
                wormnet_health_bar_flame_style,
                non_playing_team_flag: t.non_playing_team_flag,
                wins: t.wins,
                name: name(&t.name, raw),
                worms: core::array::from_fn(|k| name(&t.worms[k], raw)),
                initial_worm_energy: u16::from_le_bytes([hp[0], hp[1]]),
                artillery: req.scheme[6],
                gravestone_sprite_index: t.gravestone_selection_raw.wrapping_add(1),
                number_of_worms: t.number_of_worms,
                team_flag_palette: palette(&t.team_flag_palette),
                gravestone_palette: palette(&t.gravestone_palette),
                team_flag_pixels: t.team_flag_pixels.clone(),
                gravestone_pixels: t.gravestone_pixels.clone(),
            });
        }
        Ok(teams)
    }

    pub fn local_machine_player(&self) -> Option<&Participant> {
        self.local.and_then(|i| self.participants.get(i))
    }
}
