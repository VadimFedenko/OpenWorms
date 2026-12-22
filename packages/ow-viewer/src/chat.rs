// SPDX-License-Identifier: 0BSD
use ow_playback::{CommandOrigin, QueuedCommand};
use ow_playback::{DivergenceKind, ReplayDivergence};
use std::collections::VecDeque;

use ow_formats::{Replay, ReplayMessage};
use ow_scene::{ChatColour, ChatMessageLine, HudChatLine, Language};
use ow_scene::{ChatPlayer, Scene, decode_label_bytes};
use ow_sim::init::RoundTeamRoster;

const ALLIANCES: [&[u8]; 6] = [b"red", b"blue", b"green", b"yellow", b"magenta", b"cyan"];

#[derive(Debug, PartialEq, Eq)]
pub enum Command<'a> {
    Anonymous(&'a [u8]),
    Alliance(u8, &'a [u8]),
    Away,
    Exclude(bool, &'a [u8]),
}

pub fn parse(input: &[u8]) -> Option<Command<'_>> {
    let mut parts = input.strip_prefix(b"/")?.splitn(2, u8::is_ascii_whitespace);
    let name = parts.next()?.to_ascii_lowercase();
    let arg = parts.next().unwrap_or_default().trim_ascii();
    Some(match name.as_slice() {
        b"ex" | b"ignore" => Command::Exclude(true, arg),
        b"inc" | b"unignore" => Command::Exclude(false, arg),
        b"afk" | b"away" if arg.is_empty() => Command::Away,
        b"anon" => Command::Anonymous(arg),
        _ => Command::Alliance(ALLIANCES.iter().position(|&n| n == name)? as u8, arg),
    })
}

/// Local preferences stay outside replay snapshots and never affect the simulation.
pub struct ChatUi {
    players: Vec<ChatPlayer>,
    draft: String,
    pub(super) now_ms: u64,
    edited_at: u64,
    notice: &'static str,
}

impl ChatUi {
    pub fn new(teams: &RoundTeamRoster) -> Self {
        let players = teams
            .participants
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let colours = teams
                    .roster
                    .iter()
                    .filter(|t| {
                        t.owner_participant_or_cpu_code == i as i8
                            && t.non_playing_team_flag == 0
                            && t.number_of_worms > 0
                    })
                    .fold(0, |mask, t| mask | (1 << t.team_colour_index));
                ChatPlayer {
                    name: ow_types::bytes_before_nul(&p.name).to_vec(),
                    colours,
                    connection: None,
                    excluded: false,
                }
            })
            .collect();
        Self {
            players,
            draft: String::new(),
            now_ms: 0,
            edited_at: 0,
            notice: "",
        }
    }

    pub fn set_connection(&mut self, slot: usize, status: Option<ow_scene::ConnectionStatus>) {
        if let Some(player) = self.players.get_mut(slot) {
            player.connection = status;
        }
    }
    pub fn players(&self) -> &[ChatPlayer] {
        &self.players
    }

    pub fn toggle(&mut self, index: usize) {
        if let Some(p) = self.players.get_mut(index) {
            p.excluded ^= true;
        }
        self.notice = "";
    }

    pub fn editing(&self) -> bool {
        !self.draft.is_empty()
    }
    pub fn cancel(&mut self) {
        self.draft.clear();
        self.notice = "";
    }

    fn typing_command(&self) -> bool {
        self.editing() && !self.draft.contains(char::is_whitespace)
    }

    pub fn input(&mut self, ch: char) {
        self.edited_at = self.now_ms;
        if !self.editing() {
            if matches!(ch, '/' | '\r') {
                self.notice = "";
                self.draft.push('/');
            }
            return;
        }
        self.notice = "";
        // Accept command names typed with the Russian keyboard layout.
        // Leave the argument untouched, including non-Latin player names.
        let ch = if self.typing_command() && !ch.is_ascii() {
            "йцукенгшщзфывапролдячсмить"
                .chars()
                .zip("qwertyuiopasdfghjklzxcvbnm".chars())
                .find(|(ru, _)| Some(*ru) == ch.to_lowercase().next())
                .map_or(ch, |(_, en)| en)
        } else {
            ch
        };
        match ch {
            '\u{1b}' => self.cancel(),
            '\u{8}' => {
                self.draft.pop();
            }
            '\r' => {
                let draft = std::mem::take(&mut self.draft);
                if draft == "/" {
                    return;
                }
                self.notice = match parse(draft.as_bytes()) {
                    Some(Command::Exclude(value, name)) => {
                        let mut found = false;
                        for p in &mut self.players {
                            if name.is_empty()
                                || decode_label_bytes(&p.name)
                                    .as_bytes()
                                    .eq_ignore_ascii_case(name)
                            {
                                p.excluded = value;
                                found = true;
                            }
                        }
                        if found { "" } else { "hud.chat_unknown_player" }
                    }
                    Some(_) => "hud.chat_readonly",
                    None => "hud.chat_unknown_command",
                };
            }
            c if !c.is_control() && self.draft.len() < 280 => self.draft.push(c),
            _ => {}
        }
    }

    pub(super) fn populate(&self, scene: &mut Scene<'_>, history: &ChatHistory) {
        scene.chat_players.clone_from(&self.players);
        if self.editing() {
            scene.chat_prompt.clone_from(&self.draft);
            scene.chat_caret = (self.now_ms.saturating_sub(self.edited_at) / 500).is_multiple_of(2);
        } else if !self.notice.is_empty() {
            scene.chat_prompt = scene.language().text(self.notice).to_owned();
        }
        let language = scene.language();
        scene.chat.extend(
            history
                .lines
                .iter()
                .filter(|(sender, _)| {
                    !sender
                        .and_then(|i| scene.chat_players.get(i))
                        .is_some_and(|p| p.excluded)
                })
                .map(|(_, line)| line.caption(language)),
        );
    }
}

#[derive(Clone, Default)]
pub(super) struct ChatHistory {
    lines: VecDeque<(Option<usize>, ChatEntry)>,
    pub ui_ms: u64,
    last: Option<(usize, i128)>,
}

impl ChatHistory {
    pub fn age(&self, step: usize, now: Option<u64>) -> Option<u32> {
        let (last, received_at) = self.last?;
        if let Some(now) = now {
            u32::try_from((i128::from(now) - received_at).max(0) / 20).ok()
        } else {
            u32::try_from(step.checked_sub(last)?).ok()
        }
    }

    /// Restore the notification age when jumping to a point in the recording.
    pub fn align_notification(&mut self, step: usize) {
        if let Some((last, received_at)) = &mut self.last {
            let age = step.saturating_sub(*last).min(160) as u64;
            *received_at = i128::from(self.ui_ms) - i128::from(age) * 20;
        }
    }

    fn push(&mut self, sender: Option<usize>, message: ChatEntry, step: usize) {
        if self.lines.len() == 32 {
            self.lines.pop_front();
        }
        self.lines.push_back((sender, message));
        self.last = Some((step, i128::from(self.ui_ms)));
    }

    pub fn checksum_warning(&mut self, error: ReplayDivergence, step: usize) {
        self.push(None, ChatEntry::Sync(error), step);
    }

    pub fn observe_replay_message(
        &mut self,
        commands: &[QueuedCommand],
        replay: &Replay,
        ui: &ChatUi,
        step: usize,
    ) {
        for command in commands.iter().filter(|command| command.id == 15) {
            if let CommandOrigin::RecordedMessage { index, .. } = command.origin
                && let Some(message) = line_for(&replay.replay_events[index], &ui.players, None)
            {
                let event = &replay.replay_events[index];
                let public = event.word(2).is_some_and(|t| t < 0)
                    && !matches!(message.colour, ChatColour::Team(_));
                let sender = event
                    .word(0)
                    .and_then(|i| usize::try_from(i).ok())
                    .filter(|_| public);
                let entry = if message.text == b"*Whisper*"
                    && matches!(message.colour, ChatColour::Team(_))
                {
                    // This exact output has no author prefix: it is the placeholder from line_for.
                    ChatEntry::Whisper(message.colour)
                } else {
                    ChatEntry::Recorded(message)
                };
                self.push(sender, entry, step);
            }
        }
    }
}

#[derive(Clone)]
enum ChatEntry {
    Recorded(ChatMessageLine),
    Sync(ReplayDivergence),
    Whisper(ChatColour),
}

pub fn sync_warning_key(kind: DivergenceKind) -> &'static str {
    match kind {
        DivergenceKind::FrameZeroChecksum => "sync.frame_zero_checksum",
        DivergenceKind::FrameChecksum => "sync.frame_checksum",
        DivergenceKind::MissingReplayCheckpoint => "sync.checkpoint_missing",
        DivergenceKind::FrameZeroCheckMissing => "sync.frame_zero_missing",
        DivergenceKind::ReplayChecksumMissing => "sync.replay_checksum_missing",
    }
}

impl ChatEntry {
    fn caption(&self, language: &Language) -> HudChatLine {
        match self {
            Self::Recorded(line) => HudChatLine::Recorded(line.clone()),
            Self::Whisper(ink) => {
                HudChatLine::Caption(language.text("hud.chat_whisper").to_owned(), *ink)
            }
            Self::Sync(error) => {
                let key = match error.kind {
                    DivergenceKind::FrameZeroChecksum | DivergenceKind::FrameChecksum => {
                        "hud.chat_checksum_mismatch"
                    }
                    DivergenceKind::MissingReplayCheckpoint => "hud.chat_checkpoint_missing",
                    DivergenceKind::FrameZeroCheckMissing
                    | DivergenceKind::ReplayChecksumMissing => "hud.chat_checksum_missing",
                };
                HudChatLine::Caption(
                    language.message(
                        key,
                        &[
                            ("frame", &error.frame.0.to_string()),
                            ("recorded", &format!("{:08X}", error.recorded)),
                            ("computed", &format!("{:08X}", error.computed.0)),
                        ],
                    ),
                    ChatColour::Warning,
                )
            }
        }
    }
}

/// Without a recorded local slot, show only what the recording contains.
pub fn line_for(
    command: &ReplayMessage,
    participants: &[ChatPlayer],
    local: Option<usize>,
) -> Option<ChatMessageLine> {
    let name = |index: i32| {
        let p = participants.get(usize::try_from(index).ok()?)?;
        Some(p.name.as_slice())
    };
    let sender = command.word(0)?;
    let display = command.word(1)?;
    let target = command.word(2)?;
    let body = ow_types::bytes_before_nul(command.decoded_payload.get(12..)?);
    let anonymous = |body: &[u8]| ChatMessageLine {
        text: [b"[".as_slice(), body, b"]"].concat(),
        colour: ChatColour::Anonymous,
    };
    let mut target = target;
    let mut body = body;
    if target < 0 {
        match parse(body) {
            Some(Command::Anonymous(msg)) => return Some(anonymous(msg)),
            Some(Command::Alliance(c, msg)) => {
                let player = participants.get(usize::try_from(sender).ok()?)?;
                if player.colours & (1 << c) == 0 {
                    return None;
                }
                target = 16 + i32::from(c);
                body = msg;
            }
            Some(Command::Away | Command::Exclude(..)) => return None,
            None if display == -1 => return Some(anonymous(body)),
            None => {}
        }
    }
    if (16..=21).contains(&target)
        && (body.is_empty()
            || body == b"*Whisper*"
            || local
                .and_then(|i| participants.get(i))
                .is_some_and(|p| p.colours & (1 << (target - 16)) == 0))
    {
        return Some(ChatMessageLine {
            text: b"*Whisper*".to_vec(),
            colour: ChatColour::Team((target - 16) as u8),
        });
    }
    let author = name(sender).unwrap_or_default();
    let mut text = Vec::new();
    let mut colour = ChatColour::Plain;
    if let Some(to) = name(target) {
        text.extend_from_slice(author);
        text.extend_from_slice(b"..");
        text.extend_from_slice(to);
        text.extend_from_slice(b": ");
        colour = ChatColour::Team(1);
    } else if let Some(nick) = name(display) {
        if sender != display {
            text.push(b'{');
            text.extend_from_slice(author);
            text.extend_from_slice(b"} ");
        }
        let (prefix, suffix): (&[u8], &[u8]) = match target {
            -2 => (b"", b" "),
            16..=21 => {
                colour = ChatColour::Team((target - 16) as u8);
                (b"<<", b">> ")
            }
            t if t < 0 => (b"[", b"] "),
            _ => return None,
        };
        text.extend_from_slice(prefix);
        text.extend_from_slice(nick);
        text.extend_from_slice(suffix);
    } else {
        if !author.is_empty() {
            text.extend_from_slice(author);
            text.push(b' ');
        }
        text.push(b'[');
        text.extend_from_slice(body);
        text.push(b']');
        return Some(ChatMessageLine { text, colour });
    }
    text.extend_from_slice(body);
    Some(ChatMessageLine { text, colour })
}
