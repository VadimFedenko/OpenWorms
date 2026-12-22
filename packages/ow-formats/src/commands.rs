// SPDX-License-Identifier: 0BSD
use crate::{Reader, ReplayLimits, Result};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReplayMessage {
    /// Opcode as stored in the replay.
    pub opcode: u8,
    /// Engine command identifier. Blob variants share identifier 112.
    pub engine_message_code: u8,
    /// Position relative to the start of the command stream.
    pub offset: usize,
    pub encoded_byte_length: usize,
    /// Decoded payload using little-endian 32-bit words.
    pub decoded_payload: Vec<u8>,
}

impl ReplayMessage {
    /// Read a little-endian word, padding a partial or absent replay payload with zeroes.
    pub fn zero_padded_word(&self, index: usize) -> i32 {
        let mut bytes = [0; 4];
        if let Some(rest) = index
            .checked_mul(4)
            .and_then(|at| self.decoded_payload.get(at..))
        {
            let count = rest.len().min(4);
            bytes[..count].copy_from_slice(&rest[..count]);
        }
        i32::from_le_bytes(bytes)
    }

    /// Read a complete word. A short payload has no value at this index.
    pub fn word(&self, index: usize) -> Option<i32> {
        let start = index.checked_mul(4)?;
        Some(i32::from_le_bytes(
            self.decoded_payload
                .get(start..start.checked_add(4)?)?
                .try_into()
                .ok()?,
        ))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommandStream {
    /// Legacy source word: a nonnegative machine slot or a negative replay mode.
    pub source_machine_or_replay_mode: i32,
    pub emulated_game_engine_version: i32,
    pub replay_container_version: u16,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommandSource {
    LocalReplay,
    RoutedReplay,
    OnlineReplay,
    OtherReplay(i32),
    NetworkPeer(i32),
}

impl CommandSource {
    fn from_source_word(word: i32) -> Self {
        match word {
            -1 => Self::LocalReplay,
            -2 => Self::RoutedReplay,
            -3 => Self::OnlineReplay,
            word if word < 0 => Self::OtherReplay(word),
            slot => Self::NetworkPeer(slot),
        }
    }

    fn is_replay(self) -> bool {
        !matches!(self, Self::NetworkPeer(_))
    }

    fn source_word(self) -> i32 {
        match self {
            Self::LocalReplay => -1,
            Self::RoutedReplay => -2,
            Self::OnlineReplay => -3,
            Self::OtherReplay(word) | Self::NetworkPeer(word) => word,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct CommandContext {
    pub source: CommandSource,
    pub logic: i32,
    pub format: u16,
}

impl From<CommandStream> for CommandContext {
    fn from(stream: CommandStream) -> Self {
        Self {
            source: CommandSource::from_source_word(stream.source_machine_or_replay_mode),
            logic: stream.emulated_game_engine_version,
            format: stream.replay_container_version,
        }
    }
}

impl CommandContext {
    fn accepts(self, opcode: u8) -> bool {
        let Self {
            source,
            logic,
            format,
        } = self;
        let replay = source.is_replay();
        match opcode {
            2 | 6 | 8 | 9 | 12 | 15 | 17..=19 | 23 | 30..=33 | 36..=39 | 43..=51 | 67 => true,
            0 => replay && source != CommandSource::LocalReplay,
            10 => !replay || (source == CommandSource::RoutedReplay && format >= 13),
            13 => !replay || format >= 5,
            14 | 96 | 97 => logic < -1,
            22 | 58 => replay || logic < -1,
            26 | 27 => logic >= -1,
            98 => logic >= 29,
            99 => replay && (12..=16).contains(&format),
            102 => replay && format == 11,
            103 => replay && format >= 12,
            104 => source == CommandSource::RoutedReplay && format >= 13,
            107 => replay && format >= 15,
            108..=111 => replay && format >= 17,
            112..=115 => {
                if replay {
                    format >= 17
                } else {
                    logic >= 121
                }
            }
            116 => replay && format >= 19,
            _ => false,
        }
    }
}

pub fn decode_commands(body: &[u8], stream: CommandStream) -> Result<Vec<ReplayMessage>> {
    let (commands, error) =
        command_prefix(body, stream.into(), usize::MAX, usize::MAX, usize::MAX)?;
    match error {
        Some((_, error)) => Err(error),
        None => Ok(commands),
    }
}

type CommandPrefix = (Vec<ReplayMessage>, Option<(u8, crate::FormatError)>);
pub(crate) fn command_prefix(
    body: &[u8],
    stream: CommandContext,
    max_commands: usize,
    mut remaining: usize,
    max_batch: usize,
) -> Result<CommandPrefix> {
    let mut input = Reader::new(body);
    let mut commands = Vec::new();
    let mut batch = 0;
    while let Some(&opcode) = input.rest.first() {
        input.check(commands.len() < max_commands, ReplayLimits::COMMAND_LIMIT)?;
        input.check(batch < max_batch, ReplayLimits::BATCH_LIMIT)?;
        match read_command(&mut input, stream) {
            Ok(command) => {
                remaining = remaining
                    .checked_sub(command.decoded_payload.len())
                    .ok_or_else(|| input.error(ReplayLimits::PAYLOAD_LIMIT))?;
                batch = if command.engine_message_code == 2 {
                    0
                } else {
                    batch + 1
                };
                commands.push(command)
            }
            Err(error) => return Ok((commands, Some((opcode, error)))),
        }
    }
    Ok((commands, None))
}

pub fn decode_command(bytes: &[u8], stream: CommandStream) -> Result<ReplayMessage> {
    read_command(&mut Reader::new(bytes), stream.into())
}

fn read_command(input: &mut Reader<'_>, stream: CommandContext) -> Result<ReplayMessage> {
    let start = *input;
    let opcode = input.u8()?;
    start.check(stream.accepts(opcode), "invalid command for stream version")?;
    let CommandContext {
        source,
        logic,
        format,
    } = stream;
    let replay = source.is_replay();
    let named_team = replay && format >= 6;
    let mut data = Vec::new();
    let mut word = |value: i32| data.extend(value.to_le_bytes());
    match opcode {
        0 | 2 | 23 | 58 | 96 | 97 | 108 => {}
        6 | 13 => {
            let team = if named_team {
                i32::from(input.u8()?)
            } else {
                source.source_word()
            };
            // Format 6 reads the team byte but keeps the original source word.
            word(if format == 6 {
                source.source_word()
            } else {
                team
            });
            if opcode == 13 {
                let status = logic >= 17 || (replay && format >= 17);
                word(if status { i32::from(input.i8()?) } else { 128 });
            }
        }
        8 | 99 | 102 => data.extend(input.take(8)?),
        9 => data.extend(input.take(4)?),
        12 | 107 => {
            let first = input.u8()?;
            word(input.i32()?);
            word(first.into());
        }
        15 => {
            let sender = match source {
                CommandSource::NetworkPeer(slot) => slot,
                _ if format >= 5 => input.i8()?.into(),
                _ => i32::from(
                    *input
                        .rest
                        .first()
                        .ok_or_else(|| input.error("truncated chat header"))?,
                ),
            };
            word(sender);
            word(input.i8()?.into());
            word(input.i8()?.into());
            let end = input
                .rest
                .iter()
                .position(|&b| b == 0)
                .ok_or_else(|| input.error("unterminated chat message"))?;
            input.check(
                replay || logic >= 3 || end <= 280,
                "chat exceeds legacy limit",
            )?;
            let text = input.take(end + 1)?;
            data.extend(&text[..end.min(280)]);
            data.push(0);
        }
        17 => {
            word(input.u8()?.into());
            word(input.i16()?.into());
            word(input.i16()?.into());
        }
        18 | 19 => {
            word(input.u8()?.into());
            word(input.i8()?.into());
        }
        22 => {
            word(input.u8()?.into());
            word(1);
        }
        47..=51 => {
            let pair = input.u8()?;
            word((pair >> 4).into());
            word((pair & 15).into());
            if opcode == 50 {
                let a = input.i8()?;
                let b = input.i8()?;
                data.extend(input.take(4)?);
                data.extend(i32::from(a).to_le_bytes());
                data.extend(i32::from(b).to_le_bytes());
            } else {
                let value = input.u8()?;
                word(if opcode == 47 && value == 255 {
                    -1
                } else {
                    value.into()
                });
                if opcode == 51 {
                    word(input.u8()?.into());
                }
            }
        }
        103 | 110 | 111 | 112..=115 => {
            let (sender, length) = if (112..=115).contains(&opcode) {
                let sender = match source {
                    CommandSource::NetworkPeer(slot) => slot,
                    _ => input.i8()?.into(),
                };
                (
                    sender,
                    usize::from(opcode & 3) * 256 + usize::from(input.u8()?) + 1,
                )
            } else {
                (input.u8()?.into(), usize::from(input.u16()?))
            };
            input.check(length <= 1024, "command payload exceeds limit")?;
            word(sender);
            word(length as i32);
            data.extend(input.take(length)?);
        }
        104 => {
            word(input.u8()?.into());
            word(input.i32()?);
        }
        109 => {
            word(input.u8()?.into());
            word(input.u8()?.into());
        }
        116 => {
            word(input.u8()?.into());
            let [a, b, c] = input.array()?;
            word(i32::from_le_bytes([
                a,
                b,
                c,
                if c & 128 == 0 { 0 } else { 255 },
            ]));
        }
        _ => word(input.u8()?.into()),
    }
    let id = if (112..=115).contains(&opcode) {
        112
    } else {
        opcode
    };
    Ok(ReplayMessage {
        opcode,
        engine_message_code: id,
        offset: start.offset,
        encoded_byte_length: input.offset - start.offset,
        decoded_payload: data,
    })
}
